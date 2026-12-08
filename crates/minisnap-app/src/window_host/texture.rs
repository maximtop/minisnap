use std::collections::HashMap;
use std::sync::Arc;

use image::RgbaImage;

use minisnap_core::document::{ImageDocument, LayerId, effect_ordinal};
use winit::window::WindowId;

use super::{WindowContent, WindowHost};
use crate::document_texture::{EditorTextures, TextureJobId, TextureSource, document_color_image};
use crate::editor_state::{EditorState, TextureKey};

/// Name of the texture that holds the document pixels of an editor window.
const DOCUMENT_TEXTURE_NAME: &str = "minisnap-document";

/// Name of one image layer's GPU texture.
const LAYER_TEXTURE_NAME: &str = "minisnap-layer";

/// Smallest width or height a downscaled document preview keeps.
const MIN_TEXTURE_SIDE: u32 = 1;

/// Width and height of the transparent texture shown before a layer or the
/// composition has a texture.
const PLACEHOLDER_TEXTURE_SIDE: usize = 1;

/// Largest layer or document, in pixels, whose texture is converted in the
/// frame that needs it, and only when the whole image also fits the device
/// texture limit.
///
/// A conversion costs about 0.8 ns per pixel, so 8 MP costs about 6.4 ms. A
/// larger layer, or one whose downscaled preview is needed, is converted on a
/// worker thread instead.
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

/// Identity, preview size, and device limit of one layer texture conversion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayerTextureConversion {
    /// Layer whose pixels a worker converts.
    pub layer_id: LayerId,
    /// Size the texture is uploaded at.
    pub preview: [u32; 2],
    /// Device texture limit at the frame that requested the conversion.
    pub max_side: u32,
}

/// Pixels of an editor document as an egui texture.
#[derive(Default)]
enum DocumentTexture {
    /// No composite texture has been uploaded yet.
    #[default]
    Missing,
    /// The uploaded committed composite and the [`TextureKey`] it was built
    /// from.
    Uploaded {
        handle: egui::TextureHandle,
        key: TextureKey,
    },
}

/// Work state of one window's composite texture conversion.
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

/// Work state of one image layer's GPU texture.
#[derive(Default)]
enum LayerTextureJob {
    /// The layer has no conversion in flight.
    #[default]
    Idle,
    /// A worker is converting the layer's pixels.
    Converting { id: TextureJobId },
}

/// One layer's GPU texture and the work that builds it.
#[derive(Default)]
struct LayerTextureState {
    /// Uploaded texture, absent until the first upload.
    handle: Option<egui::TextureHandle>,
    /// Conversion worker state.
    job: LayerTextureJob,
    /// Whether a redraw already asked the app loop to start the conversion.
    queued: bool,
    /// Converted pixels waiting for the next frame's upload.
    ready: Option<egui::ColorImage>,
}

/// Textures of one editor document and the conversion work around them.
#[derive(Default)]
pub(super) struct DocumentTextureState {
    /// Committed composite texture, painted while a layer drag runs without one.
    texture: DocumentTexture,
    /// One texture per image layer, retained while history can still reach it.
    layers: HashMap<LayerId, LayerTextureState>,
    /// Neutral 1x1 texture shown while a layer has no handle yet.
    placeholder: Option<egui::TextureHandle>,
    /// At most one temporary handle for the key a live effect drag omits.
    omission: Option<(TextureKey, egui::TextureHandle)>,
    /// Conversion job for the composite pixels.
    job: TextureJob,
    /// Composite conversion a redraw requested, waiting for the app loop.
    pub(super) requested: Option<TextureConversion>,
    /// Layer conversions a redraw requested, waiting for the app loop.
    pub(super) requested_layers: Vec<LayerTextureConversion>,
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

    /// Committed composite handle, which may show an older revision.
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
    fn has_pending_job(&self) -> bool {
        !matches!(&self.job, TextureJob::Idle)
    }

    /// Whether a redraw must start a conversion for `key`.
    fn needs_conversion(&self, key: TextureKey) -> bool {
        self.handle_for(key).is_none() && !self.has_pending_job()
    }

    /// Start a composite conversion job for `key` and return its identity.
    fn start_job(&mut self, key: TextureKey) -> TextureJobId {
        let id = TextureJobId::next();
        self.job = TextureJob::Converting { id, key };
        id
    }

    /// Take converted composite pixels ready to upload for `key`.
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

    /// Apply a finished composite conversion result to this window's job state.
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

    /// Drop layer textures that neither the document nor its history reaches.
    fn retain_layers(&mut self, referenced: &std::collections::HashSet<LayerId>) {
        self.layers.retain(|id, _| referenced.contains(id));
    }

    /// Take the layer conversions a redraw requested.
    fn take_layer_conversions(&mut self) -> Vec<LayerTextureConversion> {
        std::mem::take(&mut self.requested_layers)
    }

    /// Start a layer conversion job and return its identity.
    fn start_layer(&mut self, layer_id: LayerId) -> Option<TextureJobId> {
        let entry = self.layers.get_mut(&layer_id)?;
        if matches!(entry.job, LayerTextureJob::Converting { .. }) {
            return None;
        }
        let id = TextureJobId::next();
        entry.job = LayerTextureJob::Converting { id };
        entry.queued = false;
        Some(id)
    }

    /// Apply a finished layer conversion result.
    fn apply_layer(
        &mut self,
        layer_id: LayerId,
        job_id: TextureJobId,
        color_image: egui::ColorImage,
    ) -> bool {
        let Some(entry) = self.layers.get_mut(&layer_id) else {
            return false;
        };
        if !matches!(entry.job, LayerTextureJob::Converting { id } if id == job_id) {
            return false;
        }
        entry.job = LayerTextureJob::Idle;
        entry.ready = Some(color_image);
        true
    }

    /// Clear a layer conversion job whose worker could not start.
    fn abandon_layer(&mut self, layer_id: LayerId, job_id: TextureJobId) {
        if let Some(entry) = self.layers.get_mut(&layer_id)
            && matches!(entry.job, LayerTextureJob::Converting { id } if id == job_id)
        {
            entry.job = LayerTextureJob::Idle;
            entry.queued = false;
        }
    }

    /// Conversion a worker must run for one editor frame, if any.
    ///
    /// Only a document with pixel effects or frozen ink needs a composite
    /// texture; a plain multi-layer document paints its layer textures instead.
    pub(super) fn conversion(
        &self,
        state: &EditorState,
        max_side: u32,
    ) -> Option<TextureConversion> {
        if !state.needs_composite_texture() || state.is_live_layer_drag() {
            return None;
        }
        let key = state.texture_key();
        if !self.needs_conversion(key) {
            return None;
        }
        let original = state.document.canvas_size;
        let preview = texture_size_within_limit(original, max_side);
        Some(TextureConversion {
            key,
            preview,
            max_side,
        })
    }

    /// Clear a composite conversion job that could not start.
    fn abandon_job(&mut self, job_id: TextureJobId) {
        if matches!(
            &self.job,
            TextureJob::Converting { id, .. } if *id == job_id
        ) {
            self.job = TextureJob::Idle;
        }
    }
}

/// Whether a whole image fits the device limit and the in-frame budget.
fn can_convert_synchronously(image: [u32; 2], max_side: u32) -> bool {
    let pixels = u64::from(image[0]) * u64::from(image[1]);
    texture_size_within_limit(image, max_side) == image && pixels <= SYNC_TEXTURE_PIXELS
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

/// Transparent pixel shown before the first conversion of a texture.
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
        layers: document.layers.clone(),
        canvas_size: document.canvas_size,
        frozen_ink: document.frozen_ink.clone(),
        effects,
    }
}

/// Whether the raster for `key` has no pixel effect and no frozen ink.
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

/// Upload converted composite pixels into the handle for `key` and record the
/// key.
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

/// Upload converted pixels into one layer's texture handle.
fn upload_layer_image(
    ctx: &egui::Context,
    layer: &mut LayerTextureState,
    color_image: egui::ColorImage,
) -> egui::TextureId {
    let handle = match layer.handle.take() {
        Some(mut handle) => {
            handle.set(color_image, egui::TextureOptions::LINEAR);
            handle
        }
        None => ctx.load_texture(
            LAYER_TEXTURE_NAME,
            color_image,
            egui::TextureOptions::LINEAR,
        ),
    };
    let id = handle.id();
    layer.handle = Some(handle);
    id
}

/// Upload layers and the composite the frame paints, and return their ids.
///
/// Every visible layer gets its own texture, uploaded in-frame once its pixels
/// fit the device limit and the sync budget, or on a worker otherwise. A
/// document with pixel effects or frozen ink instead needs one baked composite
/// texture; while a layer drag runs the composite is withheld so the canvas
/// falls back to the layer textures.
pub(super) fn sync_document_texture(
    ctx: &egui::Context,
    state: &mut EditorState,
    texture: &mut DocumentTextureState,
) -> EditorTextures {
    let max_side = ctx.input(|input| input.max_texture_side as u32);
    texture.retain_layers(&state.document.referenced_layer_ids());

    let mut layers = HashMap::new();
    for layer in state.document.layers() {
        if !layer.visible {
            continue;
        }
        let id = layer.id;
        texture.layers.entry(id).or_default();

        let ready = texture
            .layers
            .get_mut(&id)
            .and_then(|entry| entry.ready.take());
        if let Some(color_image) = ready {
            upload_layer_image(
                ctx,
                texture.layers.get_mut(&id).expect("the layer entry exists"),
                color_image,
            );
        }

        if let Some(texture_id) = texture
            .layers
            .get(&id)
            .and_then(|entry| entry.handle.as_ref().map(egui::TextureHandle::id))
        {
            layers.insert(id, texture_id);
            continue;
        }

        let original = [layer.pixels.width(), layer.pixels.height()];
        let preview = texture_size_within_limit(original, max_side);
        let pixels = u64::from(original[0]) * u64::from(original[1]);
        if preview == original && pixels <= SYNC_TEXTURE_PIXELS {
            let color_image = document_color_image(&layer.pixels, preview, max_side);
            let texture_id = upload_layer_image(
                ctx,
                texture.layers.get_mut(&id).expect("the layer entry exists"),
                color_image,
            );
            layers.insert(id, texture_id);
        } else {
            let queue = {
                let entry = texture.layers.get_mut(&id).expect("the layer entry exists");
                if !entry.queued && matches!(entry.job, LayerTextureJob::Idle) {
                    entry.queued = true;
                    true
                } else {
                    false
                }
            };
            if queue {
                texture.requested_layers.push(LayerTextureConversion {
                    layer_id: id,
                    preview,
                    max_side,
                });
            }
        }
    }

    let key = state.texture_key();
    let mut composite = None;
    if state.needs_composite_texture() && !state.is_live_layer_drag() {
        if let Some(color_image) = texture.take_ready(key) {
            composite = Some(upload_document_image(ctx, texture, key, color_image));
            if key.omitted_effect.is_none() {
                state.clear_pending_effect();
            }
        } else if let Some(id) = texture.handle_for(key) {
            composite = Some(id);
        } else if source_is_plain(state, key)
            && can_convert_synchronously(state.document.canvas_size, max_side)
        {
            // A live effect drag omits its effect, which leaves a plain raster
            // that a small document can still convert in this frame.
            let preview = texture_size_within_limit(state.document.canvas_size, max_side);
            let source = texture_source_for(&state.document, key);
            let pixels = source.into_pixels();
            let color_image = document_color_image(&pixels, preview, max_side);
            composite = Some(upload_document_image(ctx, texture, key, color_image));
        } else if let Some(effect) = state.pending_effect()
            && let Some((omitted, handle)) = &texture.omission
            && omitted.omitted_effect == Some(effect)
            && Some(omitted.revision) == state.pending_effect_revision()
        {
            composite = Some(handle.id());
        } else if state.document.frozen_ink.is_some()
            && let Some(id) = texture.committed_id()
        {
            // Without frozen ink the live layers match the new revision better
            // than the old composite, so they stand in until the worker returns.
            composite = Some(id);
        }
    }

    EditorTextures {
        composite,
        layers,
        placeholder: placeholder_texture_id(ctx, texture),
    }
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
    /// Start the composite conversion job for one texture key.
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

    /// Full-resolution pixels of one layer, for its texture worker.
    pub fn layer_pixels(&self, window_id: WindowId, layer_id: LayerId) -> Option<Arc<RgbaImage>> {
        let managed = self.windows.get(&window_id)?;
        let WindowContent::Editor(state) = &managed.content else {
            return None;
        };
        state
            .document
            .layer_by_id(layer_id)
            .map(|layer| Arc::clone(&layer.pixels))
    }

    /// Pixels and effects a worker needs to convert one composite texture key.
    pub fn texture_source(&self, window_id: WindowId, key: TextureKey) -> Option<TextureSource> {
        let managed = self.windows.get(&window_id)?;
        let WindowContent::Editor(state) = &managed.content else {
            return None;
        };
        Some(texture_source_for(&state.document, key))
    }

    /// Take the composite conversion a redraw requested, if any.
    pub fn take_texture_conversion(&mut self, window_id: WindowId) -> Option<TextureConversion> {
        self.windows
            .get_mut(&window_id)?
            .document_texture
            .requested
            .take()
    }

    /// Take the layer conversions a redraw requested.
    pub fn take_layer_texture_conversions(
        &mut self,
        window_id: WindowId,
    ) -> Vec<LayerTextureConversion> {
        self.windows
            .get_mut(&window_id)
            .map(|managed| managed.document_texture.take_layer_conversions())
            .unwrap_or_default()
    }

    /// Start the conversion job for one layer and return its identity.
    pub fn start_layer_texture(
        &mut self,
        window_id: WindowId,
        layer_id: LayerId,
    ) -> Option<TextureJobId> {
        self.windows
            .get_mut(&window_id)?
            .document_texture
            .start_layer(layer_id)
    }

    /// Clear a composite conversion job whose worker could not start.
    pub fn abandon_document_texture(&mut self, window_id: WindowId, job_id: TextureJobId) {
        if let Some(managed) = self.windows.get_mut(&window_id) {
            managed.document_texture.abandon_job(job_id);
        }
    }

    /// Clear a layer conversion job whose worker could not start.
    pub fn abandon_layer_texture(
        &mut self,
        window_id: WindowId,
        layer_id: LayerId,
        job_id: TextureJobId,
    ) {
        if let Some(managed) = self.windows.get_mut(&window_id) {
            managed.document_texture.abandon_layer(layer_id, job_id);
        }
    }

    /// Apply a finished composite conversion and report what happened.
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

    /// Apply a finished layer conversion and request a redraw when it fits.
    pub fn apply_layer_texture(
        &mut self,
        window_id: WindowId,
        layer_id: LayerId,
        job_id: TextureJobId,
        color_image: egui::ColorImage,
    ) -> bool {
        let Some(managed) = self.windows.get_mut(&window_id) else {
            return false;
        };
        let applied = managed
            .document_texture
            .apply_layer(layer_id, job_id, color_image);
        if applied {
            managed.window.request_redraw();
        }
        applied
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
