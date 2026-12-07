use minisnap_core::document::{ImageDocument, effect_ordinal};
use winit::window::WindowId;

use super::{WindowContent, WindowHost};
use crate::document_texture::{TextureJobId, TextureSource, document_color_image};
use crate::editor_state::{EditorState, TextureKey};

/// Name of the texture that holds the document pixels of an editor window.
const DOCUMENT_TEXTURE_NAME: &str = "minisnap-document";

/// Smallest width or height a downscaled document preview keeps.
const MIN_TEXTURE_SIDE: u32 = 1;

/// Width and height of the transparent texture shown before a large document's
/// first conversion arrives.
const PLACEHOLDER_TEXTURE_SIDE: usize = 1;

/// Largest document, in pixels, whose texture is converted in the frame that
/// needs it, and only when the whole image also fits the device texture limit.
///
/// A conversion costs about 0.8 ns per pixel, so 8 MP costs about 6.4 ms. A
/// larger document, or one whose downscaled preview is needed, is converted on
/// a worker thread instead.
const SYNC_TEXTURE_PIXELS: u64 = 8_000_000;

/// Texture identity, preview size, and device limit a worker converts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextureConversion {
    /// Raster identity the converted pixels belong to.
    pub key: TextureKey,
    /// Size the texture is uploaded at, smaller than the image when it exceeds
    /// the device texture limit.
    pub preview: [u32; 2],
    /// Device texture limit at the frame that requested the conversion.
    pub max_side: u32,
}

/// Pixels of an editor document as an egui texture.
#[derive(Default)]
enum DocumentTexture {
    /// No texture has been uploaded yet.
    #[default]
    Missing,
    /// The uploaded committed texture and the [`TextureKey`] it was built from.
    Uploaded {
        handle: egui::TextureHandle,
        key: TextureKey,
    },
}

/// Work state of one window's document texture conversion.
#[derive(Default)]
enum TextureJob {
    /// No conversion has been requested.
    #[default]
    Idle,
    /// A worker is converting the given key.
    Converting { id: TextureJobId, key: TextureKey },
    /// Converted pixels for one key wait for the next frame's upload.
    Ready {
        key: TextureKey,
        image: egui::ColorImage,
    },
}

/// Texture of one editor document and the conversion work around it.
#[derive(Default)]
pub(super) struct DocumentTextureState {
    /// Texture the window paints with for the committed key.
    texture: DocumentTexture,
    /// Neutral 1x1 texture shown while a key has no handle yet.
    placeholder: Option<egui::TextureHandle>,
    /// At most one temporary handle for the key a live effect drag omits.
    omission: Option<(TextureKey, egui::TextureHandle)>,
    /// Conversion job for the document pixels.
    job: TextureJob,
    /// Conversion a redraw requested, waiting for the app loop to start it.
    pub(super) requested: Option<TextureConversion>,
}

impl DocumentTextureState {
    /// Handle already built for `key`, committed or temporary.
    fn handle_for(&self, key: TextureKey) -> Option<egui::TextureId> {
        if key.omitted_effect.is_some() {
            return self
                .omission
                .as_ref()
                .filter(|(omitted, _)| *omitted == key)
                .map(|(_, handle)| handle.id());
        }
        match &self.texture {
            DocumentTexture::Uploaded {
                handle,
                key: uploaded,
            } if *uploaded == key => Some(handle.id()),
            DocumentTexture::Missing | DocumentTexture::Uploaded { .. } => None,
        }
    }

    /// Committed handle, which may show an older revision.
    fn committed_id(&self) -> Option<egui::TextureId> {
        match &self.texture {
            DocumentTexture::Uploaded { handle, .. } => Some(handle.id()),
            DocumentTexture::Missing => None,
        }
    }

    /// Whether a worker is converting a key.
    fn is_converting(&self) -> bool {
        matches!(&self.job, TextureJob::Converting { .. })
    }

    /// Whether a conversion is running or its ready pixels wait for upload.
    ///
    /// This covers any converting or ready job, not only the current key.
    fn has_pending_job(&self) -> bool {
        !matches!(&self.job, TextureJob::Idle)
    }

    /// Whether a redraw must start a conversion for `key`.
    fn needs_conversion(&self, key: TextureKey) -> bool {
        self.handle_for(key).is_none() && !self.has_pending_job()
    }

    /// Start a conversion job for `key` and return its identity.
    fn start_job(&mut self, key: TextureKey) -> TextureJobId {
        let id = TextureJobId::next();
        self.job = TextureJob::Converting { id, key };
        id
    }

    /// Take converted pixels ready to upload for `key`.
    ///
    /// Pixels for any other key are dropped. Pixels are consumed once, so the
    /// next frame falls back to an existing handle or the placeholder.
    fn take_ready(&mut self, key: TextureKey) -> Option<egui::ColorImage> {
        let job = std::mem::replace(&mut self.job, TextureJob::Idle);
        match job {
            TextureJob::Ready { key: ready, image } => {
                if ready == key {
                    Some(image)
                } else {
                    None
                }
            }
            other => {
                self.job = other;
                None
            }
        }
    }

    /// Apply a finished conversion result to this window's job state.
    fn apply_result(
        &mut self,
        job_id: TextureJobId,
        key: TextureKey,
        current_key: TextureKey,
        color_image: egui::ColorImage,
    ) -> TextureApply {
        let TextureJob::Converting {
            id,
            key: converting,
        } = &self.job
        else {
            return TextureApply::Dropped;
        };
        if *id != job_id || *converting != key {
            return TextureApply::Dropped;
        }

        if key == current_key {
            self.job = TextureJob::Ready {
                key,
                image: color_image,
            };
            TextureApply::Applied
        } else {
            self.job = TextureJob::Idle;
            TextureApply::Restarted
        }
    }

    /// Conversion a worker must run for one editor frame, if any.
    ///
    /// The in-frame path also needs the whole image to fit the device texture
    /// limit and a source that is only the base image; an effect, the frozen ink
    /// layer, or a downscaled preview always goes to a worker.
    pub(super) fn conversion(
        &self,
        state: &EditorState,
        max_side: u32,
    ) -> Option<TextureConversion> {
        let key = state.texture_key();
        if !self.needs_conversion(key) {
            return None;
        }

        let image = &state.document.base_image;
        let original = [image.width(), image.height()];
        let preview = texture_size_within_limit(original, max_side);
        if source_is_plain(state, key) && convert_synchronously(original, preview) {
            return None;
        }

        Some(TextureConversion {
            key,
            preview,
            max_side,
        })
    }

    /// Clear a conversion job that could not start.
    fn abandon_job(&mut self, job_id: TextureJobId) {
        if matches!(
            &self.job,
            TextureJob::Converting { id, .. } if *id == job_id
        ) {
            self.job = TextureJob::Idle;
        }
    }
}

/// Largest size of a texture that keeps the document's aspect ratio.
///
/// An image whose longest side fits `max_side` is returned unchanged. A larger
/// image is scaled by `max_side / longest`, rounded, with each side at least
/// one pixel.
pub fn texture_size_within_limit(image: [u32; 2], max_side: u32) -> [u32; 2] {
    let longest = image[0].max(image[1]);
    if longest <= max_side {
        return image;
    }

    let factor = f64::from(max_side) / f64::from(longest);
    [
        ((f64::from(image[0]) * factor).round() as u32).max(MIN_TEXTURE_SIDE),
        ((f64::from(image[1]) * factor).round() as u32).max(MIN_TEXTURE_SIDE),
    ]
}

/// Whether a document texture can be converted in the frame that needs it.
///
/// The whole image must fit the device texture limit (`preview == image`) and
/// stay at or below [`SYNC_TEXTURE_PIXELS`]. A downscaled preview always goes
/// to a worker.
fn convert_synchronously(image: [u32; 2], preview: [u32; 2]) -> bool {
    let pixels = u64::from(image[0]) * u64::from(image[1]);
    preview == image && pixels <= SYNC_TEXTURE_PIXELS
}

/// What a converted texture did to one window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextureApply {
    /// The result belongs to the window's pending job and current revision, and
    /// waits for the next frame's upload.
    Applied,
    /// The job finished for a revision the window no longer shows. The next
    /// frame starts a conversion only if the current revision still needs one.
    Restarted,
    /// The result does not belong to the window's pending job, so nothing
    /// changed.
    Dropped,
}

impl TextureApply {
    /// Whether applying the result changed what the window can show next.
    pub fn needs_redraw(self) -> bool {
        matches!(self, Self::Applied | Self::Restarted)
    }
}

/// Transparent pixel shown before the first conversion of a large document.
fn placeholder_color_image() -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied(
        [PLACEHOLDER_TEXTURE_SIDE, PLACEHOLDER_TEXTURE_SIDE],
        &[0, 0, 0, 0],
    )
}

/// Build the texture source for one document and key.
fn texture_source_for(document: &ImageDocument, key: TextureKey) -> TextureSource {
    let effects = document
        .annotations
        .iter()
        .enumerate()
        .filter(|(index, annotation)| {
            annotation.is_pixel_effect()
                && effect_ordinal(&document.annotations, *index) != key.omitted_effect
        })
        .map(|(_, annotation)| annotation.clone())
        .collect();
    TextureSource {
        base: document.base_image.clone(),
        frozen_ink: document.frozen_ink.clone(),
        effects,
    }
}

/// Whether the raster for `key` is the base image unchanged.
fn source_is_plain(state: &EditorState, key: TextureKey) -> bool {
    state.document.frozen_ink.is_none()
        && !state
            .document
            .annotations
            .iter()
            .enumerate()
            .any(|(index, annotation)| {
                annotation.is_pixel_effect()
                    && effect_ordinal(&state.document.annotations, index) != key.omitted_effect
            })
}

/// Reuse or create the neutral texture shown while a key has no handle.
fn placeholder_texture_id(
    ctx: &egui::Context,
    texture: &mut DocumentTextureState,
) -> egui::TextureId {
    if let Some(handle) = &texture.placeholder {
        return handle.id();
    }
    let handle = ctx.load_texture(
        DOCUMENT_TEXTURE_NAME,
        placeholder_color_image(),
        egui::TextureOptions::NEAREST,
    );
    let id = handle.id();
    texture.placeholder = Some(handle);
    id
}

/// Upload converted pixels into the handle for `key` and record the key.
///
/// A committed upload reuses the committed handle or the placeholder. An
/// omitted-effect upload keeps the committed handle untouched and stores one
/// temporary handle.
fn upload_document_image(
    ctx: &egui::Context,
    texture: &mut DocumentTextureState,
    key: TextureKey,
    color_image: egui::ColorImage,
) -> egui::TextureId {
    let existing = if key.omitted_effect.is_some() {
        texture.omission.take().map(|(_, handle)| handle)
    } else {
        match std::mem::replace(&mut texture.texture, DocumentTexture::Missing) {
            DocumentTexture::Uploaded { handle, .. } => Some(handle),
            DocumentTexture::Missing => None,
        }
    }
    .or_else(|| texture.placeholder.take());
    let handle = match existing {
        Some(mut handle) => {
            handle.set(color_image, egui::TextureOptions::LINEAR);
            handle
        }
        None => ctx.load_texture(
            DOCUMENT_TEXTURE_NAME,
            color_image,
            egui::TextureOptions::LINEAR,
        ),
    };
    let id = handle.id();
    if key.omitted_effect.is_some() {
        texture.omission = Some((key, handle));
    } else {
        // The committed raster carries every effect, so the omission handle has
        // no use left and its texels can be freed.
        texture.omission = None;
        texture.texture = DocumentTexture::Uploaded { handle, key };
    }
    id
}

/// Upload the editor document when the stored key is missing or stale.
///
/// Returns the texture id the frame must paint with. A frame calls this before
/// drawing and again afterwards, so a commit that grows the image replaces the
/// texture before the painted result reaches the renderer. The upload runs
/// inside a frame, where `max_texture_side` is the device limit rather than the
/// egui default. A small plain image is converted here; an effect, the frozen
/// ink layer, or a large image keeps the committed texture, or a transparent
/// placeholder when it has none, until a worker returns the converted pixels.
/// While a live drag omits an effect, the ready omission handle is shown once it
/// exists; until then the committed texture stays visible, with the effect at
/// its previous position, so a large screenshot never blanks. After a moved or
/// added effect is committed, the omission raster and the effect's outline stay
/// until the new committed raster arrives, so the effect never shows at its old
/// position. The placeholder appears only before the first committed upload.
pub(super) fn sync_document_texture(
    ctx: &egui::Context,
    state: &mut EditorState,
    texture: &mut DocumentTextureState,
) -> egui::TextureId {
    let key = state.texture_key();

    if let Some(color_image) = texture.take_ready(key) {
        let id = upload_document_image(ctx, texture, key, color_image);
        if key.omitted_effect.is_none() {
            state.clear_pending_effect();
        }
        return id;
    }

    if let Some(id) = texture.handle_for(key) {
        return id;
    }

    let image = &state.document.base_image;
    let original = [image.width(), image.height()];
    let max_side = ctx.input(|input| input.max_texture_side as u32);
    let preview = texture_size_within_limit(original, max_side);

    if source_is_plain(state, key) && convert_synchronously(original, preview) {
        let color_image = document_color_image(image, preview, max_side);
        let id = upload_document_image(ctx, texture, key, color_image);
        if key.omitted_effect.is_none() {
            state.clear_pending_effect();
        }
        return id;
    }

    // While the new raster for a committed effect is pending, its omission
    // raster is the last pixels that did not contain it. The revision check
    // keeps an older omission from standing in for a different edit.
    if let Some(effect) = state.pending_effect()
        && let Some((omitted, handle)) = &texture.omission
        && omitted.omitted_effect == Some(effect)
        && Some(omitted.revision) == state.pending_effect_revision()
    {
        return handle.id();
    }

    if let Some(id) = texture.committed_id() {
        return id;
    }

    placeholder_texture_id(ctx, texture)
}

/// Image document shown by a window, when it shows one.
pub fn document_for_content(content: &WindowContent) -> Option<&ImageDocument> {
    match content {
        WindowContent::Editor(state) => Some(&state.document),
        WindowContent::Preferences(_)
        | WindowContent::HostKeyPrompt(_)
        | WindowContent::Onboarding(_)
        | WindowContent::Selection(_)
        | WindowContent::RecordingPanel(_)
        | WindowContent::Clip(_) => None,
    }
}

impl WindowHost {
    /// Start the conversion job for one texture key and return its identity.
    pub fn start_document_texture(
        &mut self,
        window_id: WindowId,
        key: TextureKey,
    ) -> Option<TextureJobId> {
        let managed = self.windows.get_mut(&window_id)?;
        if !matches!(&managed.content, WindowContent::Editor(_)) {
            return None;
        }
        if managed.document_texture.is_converting() {
            return None;
        }
        Some(managed.document_texture.start_job(key))
    }

    /// Pixels and effects a worker needs to convert one texture key.
    ///
    /// Vector ink is filtered out before cloning, so a large label or highlight
    /// never travels to the worker. An effect the drag omits is left out of the
    /// ordered sequence.
    pub fn texture_source(&self, window_id: WindowId, key: TextureKey) -> Option<TextureSource> {
        let managed = self.windows.get(&window_id)?;
        let WindowContent::Editor(state) = &managed.content else {
            return None;
        };
        Some(texture_source_for(&state.document, key))
    }

    /// Take the texture conversion a redraw requested, if any.
    pub fn take_texture_conversion(&mut self, window_id: WindowId) -> Option<TextureConversion> {
        self.windows
            .get_mut(&window_id)?
            .document_texture
            .requested
            .take()
    }

    /// Clear a conversion job whose worker could not start.
    pub fn abandon_document_texture(&mut self, window_id: WindowId, job_id: TextureJobId) {
        if let Some(managed) = self.windows.get_mut(&window_id) {
            managed.document_texture.abandon_job(job_id);
        }
    }

    /// Apply a finished document texture conversion and report what happened.
    ///
    /// A current result is stored for the next frame. A stale result requests a
    /// redraw so the next frame can start the current key, but only if that key
    /// still needs a conversion.
    pub fn apply_document_texture(
        &mut self,
        window_id: WindowId,
        job_id: TextureJobId,
        key: TextureKey,
        color_image: egui::ColorImage,
    ) -> TextureApply {
        let Some(managed) = self.windows.get_mut(&window_id) else {
            return TextureApply::Dropped;
        };
        let WindowContent::Editor(state) = &managed.content else {
            return TextureApply::Dropped;
        };
        let current_key = state.texture_key();
        let outcome = managed
            .document_texture
            .apply_result(job_id, key, current_key, color_image);
        if outcome.needs_redraw() {
            managed.window.request_redraw();
        }
        outcome
    }

    /// Read the document of one editor window.
    pub fn document_for(&self, window_id: WindowId) -> Option<&ImageDocument> {
        self.windows
            .get(&window_id)
            .and_then(|managed| document_for_content(&managed.content))
    }
}

#[cfg(test)]
#[path = "texture_tests.rs"]
mod tests;
