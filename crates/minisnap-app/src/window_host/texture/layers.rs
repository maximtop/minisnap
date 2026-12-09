//! GPU textures of the image layers and their panel thumbnails.
//!
//! An editor keeps a device-capped source texture and, for a scaled layer, a
//! resampled preview, plus one small panel thumbnail per layer. They are
//! retained while the document or its history can still reach the layer. The
//! composite texture of a document with pixel effects lives in the parent
//! module.

use std::collections::HashMap;

use minisnap_core::document::{ImageLayer, LayerId};
use minisnap_core::render::layer_pixel_coverage;

use crate::document_texture::{TextureJobId, document_color_image};
use crate::editor_state::EditorState;

use super::{DocumentTextureState, MIN_TEXTURE_SIDE, texture_size_within_limit};

/// Name of one image layer's GPU texture.
const LAYER_TEXTURE_NAME: &str = "minisnap-layer";

/// Longest side, in pixels, of a layer thumbnail the `Layers` panel shows.
///
/// About twice the 28-point thumbnail, so it stays sharp on a Retina display.
pub(super) const LAYER_THUMBNAIL_SIDE: u32 = 56;

/// Identity and target size of one layer texture conversion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayerTextureConversion {
    /// Layer whose pixels a worker converts.
    pub layer_id: LayerId,
    /// Size the texture is converted to, either the device-capped source or the
    /// committed raster preview.
    pub size: [u32; 2],
}

/// Identity and thumbnail size of one `Layers` panel thumbnail conversion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayerThumbnailConversion {
    /// Layer whose pixels a worker converts.
    pub layer_id: LayerId,
    /// Size of the thumbnail the worker builds.
    pub size: [u32; 2],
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

/// One layer's GPU textures and the work that builds them.
///
/// The source texture holds the layer's pixels at their own size, capped by the
/// device limit, and stands in during a live transform or while the committed
/// preview is missing. The preview holds the resampled raster the layer paints
/// at once the drag commits. The thumbnail cache uses the source slot for its
/// only texture.
#[derive(Default)]
pub(super) struct LayerTextureState {
    /// Device-capped source texture, absent until the first upload.
    source: Option<egui::TextureHandle>,
    /// Size in pixels of the raster in `source`.
    source_size: Option<[u32; 2]>,
    /// Resampled preview of a scaled layer, absent while the source serves.
    preview: Option<egui::TextureHandle>,
    /// Size in pixels of the raster in `preview`, so a stale preview is rebuilt
    /// when the layer paints at another size.
    preview_size: Option<[u32; 2]>,
    /// Conversion worker state.
    job: LayerTextureJob,
    /// Whether a redraw already asked the app loop to start the conversion.
    queued: bool,
    /// Converted pixels waiting for the next frame's upload.
    ready: Option<egui::ColorImage>,
}

impl DocumentTextureState {
    /// Drop layer textures and thumbnails that neither the document nor its
    /// history reaches.
    pub(super) fn retain_layers(&mut self, referenced: &std::collections::HashSet<LayerId>) {
        self.layers.retain(|id, _| referenced.contains(id));
        self.thumbnails.retain(|id, _| referenced.contains(id));
    }

    /// Take the layer conversions a redraw requested.
    ///
    /// Draining every request clears its `queued` flag, so a request the app
    /// loop cannot start, because the layer left the document before the drain,
    /// is asked for again after undo or redo.
    pub(super) fn take_layer_conversions(&mut self) -> Vec<LayerTextureConversion> {
        let requested = std::mem::take(&mut self.requested_layers);
        for conversion in &requested {
            if let Some(entry) = self.layers.get_mut(&conversion.layer_id) {
                entry.queued = false;
            }
        }
        requested
    }

    /// Take the panel thumbnail conversions a redraw requested.
    pub(super) fn take_thumbnail_conversions(&mut self) -> Vec<LayerThumbnailConversion> {
        let requested = std::mem::take(&mut self.requested_thumbnails);
        for conversion in &requested {
            if let Some(entry) = self.thumbnails.get_mut(&conversion.layer_id) {
                entry.queued = false;
            }
        }
        requested
    }

    /// Start a layer conversion job and return its identity.
    pub(super) fn start_layer(&mut self, layer_id: LayerId) -> Option<TextureJobId> {
        start_layer_job(&mut self.layers, layer_id)
    }

    /// Start a panel thumbnail conversion job and return its identity.
    pub(super) fn start_thumbnail(&mut self, layer_id: LayerId) -> Option<TextureJobId> {
        start_layer_job(&mut self.thumbnails, layer_id)
    }

    /// Apply a finished layer conversion result.
    pub(super) fn apply_layer(
        &mut self,
        layer_id: LayerId,
        job_id: TextureJobId,
        color_image: egui::ColorImage,
    ) -> bool {
        apply_layer_job(&mut self.layers, layer_id, job_id, color_image)
    }

    /// Apply a finished panel thumbnail conversion result.
    pub(super) fn apply_thumbnail(
        &mut self,
        layer_id: LayerId,
        job_id: TextureJobId,
        color_image: egui::ColorImage,
    ) -> bool {
        apply_layer_job(&mut self.thumbnails, layer_id, job_id, color_image)
    }

    /// Clear a layer conversion job whose worker could not start.
    pub(super) fn abandon_layer(&mut self, layer_id: LayerId, job_id: TextureJobId) {
        abandon_layer_job(&mut self.layers, layer_id, job_id);
    }

    /// Clear a panel thumbnail conversion job whose worker could not start.
    pub(super) fn abandon_thumbnail(&mut self, layer_id: LayerId, job_id: TextureJobId) {
        abandon_layer_job(&mut self.thumbnails, layer_id, job_id);
    }
}

/// Start a conversion job in one layer cache and return its identity.
fn start_layer_job(
    cache: &mut HashMap<LayerId, LayerTextureState>,
    layer_id: LayerId,
) -> Option<TextureJobId> {
    let entry = cache.get_mut(&layer_id)?;
    if matches!(entry.job, LayerTextureJob::Converting { .. }) {
        return None;
    }
    let id = TextureJobId::next();
    entry.job = LayerTextureJob::Converting { id };
    entry.queued = false;
    Some(id)
}

/// Store a finished conversion in one layer cache.
fn apply_layer_job(
    cache: &mut HashMap<LayerId, LayerTextureState>,
    layer_id: LayerId,
    job_id: TextureJobId,
    color_image: egui::ColorImage,
) -> bool {
    let Some(entry) = cache.get_mut(&layer_id) else {
        return false;
    };
    if !matches!(entry.job, LayerTextureJob::Converting { id } if id == job_id) {
        return false;
    }
    entry.job = LayerTextureJob::Idle;
    entry.ready = Some(color_image);
    true
}

/// Clear a conversion job in one layer cache whose worker could not start.
fn abandon_layer_job(
    cache: &mut HashMap<LayerId, LayerTextureState>,
    layer_id: LayerId,
    job_id: TextureJobId,
) {
    if let Some(entry) = cache.get_mut(&layer_id)
        && matches!(entry.job, LayerTextureJob::Converting { id } if id == job_id)
    {
        entry.job = LayerTextureJob::Idle;
        entry.queued = false;
    }
}

/// Size of the resampled preview the editor builds for one layer.
///
/// The size comes from the integer pixel coverage export composites, capped by
/// the device texture limit. A layer whose rectangle equals its pixel size is
/// converted without resampling, and a whole-pixel move keeps the coverage so
/// it never rebuilds the texture.
pub(super) fn layer_preview_size(layer: &ImageLayer, max_side: u32) -> [u32; 2] {
    let Some((_, _, width, height)) = layer_pixel_coverage(layer.rect) else {
        return [MIN_TEXTURE_SIDE, MIN_TEXTURE_SIDE];
    };
    texture_size_within_limit([width, height], max_side)
}

/// Size of the small thumbnail the `Layers` panel shows for one layer.
fn layer_thumbnail_size(layer: &ImageLayer) -> [u32; 2] {
    texture_size_within_limit(
        [layer.pixels.width(), layer.pixels.height()],
        LAYER_THUMBNAIL_SIDE,
    )
}

/// Size of a converted color image, in pixels.
fn color_image_size(color_image: &egui::ColorImage) -> [u32; 2] {
    [color_image.size[0] as u32, color_image.size[1] as u32]
}

/// Upload converted pixels into one texture slot of a layer cache.
fn upload_texture(
    ctx: &egui::Context,
    slot: &mut Option<egui::TextureHandle>,
    color_image: egui::ColorImage,
) -> egui::TextureId {
    let handle = match slot.take() {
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
    *slot = Some(handle);
    id
}

/// Upload converted pixels into one layer's source texture.
fn upload_layer_image(
    ctx: &egui::Context,
    layer: &mut LayerTextureState,
    color_image: egui::ColorImage,
) -> egui::TextureId {
    upload_texture(ctx, &mut layer.source, color_image)
}

/// Upload converted pixels into one layer's resampled preview.
fn upload_layer_preview(
    ctx: &egui::Context,
    layer: &mut LayerTextureState,
    color_image: egui::ColorImage,
) -> egui::TextureId {
    upload_texture(ctx, &mut layer.preview, color_image)
}

/// Upload the textures of every visible layer and request what the rest need.
///
/// A source texture that needs no resampling is uploaded in-frame while the
/// redraw's shared [`SYNC_TEXTURE_PIXELS`](super::SYNC_TEXTURE_PIXELS) budget
/// lasts; anything else goes to a worker. The canvas paints the resampled
/// preview only once it covers the committed raster, so a pending or stale
/// preview, and every live transform, paints the device-capped source instead.
pub(super) fn sync_layer_textures(
    ctx: &egui::Context,
    state: &EditorState,
    texture: &mut DocumentTextureState,
    max_side: u32,
    sync_budget: &mut u64,
) -> HashMap<LayerId, egui::TextureId> {
    let mut layers = HashMap::new();
    for layer in state.document.layers() {
        if !layer.visible || layer.rect.is_empty() {
            continue;
        }
        let id = layer.id;
        let entry = texture.layers.entry(id).or_default();
        let preview = layer_preview_size(layer, max_side);
        let source =
            texture_size_within_limit([layer.pixels.width(), layer.pixels.height()], max_side);
        let pixels = u64::from(layer.pixels.width()) * u64::from(layer.pixels.height());

        if let Some(color_image) = entry.ready.take() {
            let size = color_image_size(&color_image);
            if size == source && entry.source_size != Some(source) {
                entry.source_size = Some(source);
                upload_layer_image(ctx, entry, color_image);
            } else if size == preview && entry.preview_size != Some(preview) {
                entry.preview_size = Some(preview);
                upload_layer_preview(ctx, entry, color_image);
            }
        }

        let original = [layer.pixels.width(), layer.pixels.height()];
        if entry.source.is_none() && source == original && pixels <= *sync_budget {
            *sync_budget -= pixels;
            let color_image = document_color_image(&layer.pixels, source, max_side);
            entry.source_size = Some(source);
            upload_layer_image(ctx, entry, color_image);
        }

        // The source is built first: it is the only fallback a live transform
        // or a missing preview may paint, so a scaled layer waits for it before
        // asking for the resampled preview.
        let requested_size = if entry.source.is_none() {
            Some(source)
        } else if preview != source && entry.preview_size != Some(preview) {
            Some(preview)
        } else {
            None
        };
        if let Some(size) = requested_size
            && !entry.queued
            && matches!(entry.job, LayerTextureJob::Idle)
        {
            entry.queued = true;
            texture
                .requested_layers
                .push(LayerTextureConversion { layer_id: id, size });
        }

        // A source-sized layer has no separate preview: the source already holds
        // the committed raster, and an older preview handle may still exist for
        // another size. Outside a matching preview the source is the only
        // fallback, so a stale preview is never stretched.
        let preview_matches = preview != source && entry.preview_size == Some(preview);
        let texture = if preview_matches && !state.is_layer_transforming(id) {
            entry.preview.as_ref()
        } else {
            entry.source.as_ref()
        };
        if let Some(handle) = texture {
            layers.insert(id, handle.id());
        }
    }
    layers
}

/// Upload the panel thumbnail of every layer and request what the rest need.
///
/// Every layer, visible or hidden, gets a thumbnail while the `Layers` panel is
/// open, so a hidden row still shows its image under the dim overlay.
pub(super) fn sync_layer_thumbnails(
    ctx: &egui::Context,
    state: &EditorState,
    texture: &mut DocumentTextureState,
) -> HashMap<LayerId, egui::TextureId> {
    let mut thumbnails = HashMap::new();
    if !state.layers_panel_open {
        return thumbnails;
    }
    for layer in state.document.layers() {
        let id = layer.id;
        let entry = texture.thumbnails.entry(id).or_default();

        if let Some(color_image) = entry.ready.take() {
            upload_layer_image(ctx, entry, color_image);
        }
        if let Some(texture_id) = entry.source.as_ref().map(egui::TextureHandle::id) {
            thumbnails.insert(id, texture_id);
            continue;
        }

        let mut request_thumbnail = false;
        if !entry.queued && matches!(entry.job, LayerTextureJob::Idle) {
            entry.queued = true;
            request_thumbnail = true;
        }
        if request_thumbnail {
            texture.requested_thumbnails.push(LayerThumbnailConversion {
                layer_id: id,
                size: layer_thumbnail_size(layer),
            });
        }
    }
    thumbnails
}
