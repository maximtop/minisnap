//! GPU textures of the image layers and their panel thumbnails.
//!
//! An editor keeps one texture per layer and one small panel thumbnail per
//! layer, retained while the document or its history can still reach the layer.
//! The composite texture of a document with pixel effects lives in the parent
//! module.

use std::collections::HashMap;

use minisnap_core::document::{ImageLayer, LayerId};

use crate::document_texture::{TextureJobId, document_color_image};
use crate::editor_state::EditorState;

use super::{DocumentTextureState, MIN_TEXTURE_SIDE, texture_size_within_limit};

/// Name of one image layer's GPU texture.
const LAYER_TEXTURE_NAME: &str = "minisnap-layer";

/// Longest side, in pixels, of a layer thumbnail the `Layers` panel shows.
///
/// About twice the 28-point thumbnail, so it stays sharp on a Retina display.
const LAYER_THUMBNAIL_SIDE: u32 = 56;

/// Identity and preview size of one layer texture conversion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayerTextureConversion {
    /// Layer whose pixels a worker converts.
    pub layer_id: LayerId,
    /// Size the texture is uploaded at.
    pub preview: [u32; 2],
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

/// One layer's GPU texture and the work that builds it.
#[derive(Default)]
pub(super) struct LayerTextureState {
    /// Uploaded texture, absent until the first upload.
    handle: Option<egui::TextureHandle>,
    /// Size in pixels of the raster in `handle`, so a stale preview is rebuilt
    /// when the layer paints at another size.
    size: Option<[u32; 2]>,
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
    pub(super) fn take_layer_conversions(&mut self) -> Vec<LayerTextureConversion> {
        std::mem::take(&mut self.requested_layers)
    }

    /// Take the panel thumbnail conversions a redraw requested.
    pub(super) fn take_thumbnail_conversions(&mut self) -> Vec<LayerThumbnailConversion> {
        std::mem::take(&mut self.requested_thumbnails)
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

/// Size of the texture the editor builds for one layer's canvas pixels.
///
/// The layer is resampled to the whole-pixel size it paints at, capped by the
/// device texture limit. A layer whose rectangle equals its pixel size is
/// converted without resampling, and a pure move keeps the rectangle's size so
/// it never rebuilds the texture.
pub(super) fn layer_preview_size(layer: &ImageLayer, max_side: u32) -> [u32; 2] {
    texture_size_within_limit(layer_display_size(layer), max_side)
}

/// Whole-pixel size one layer paints at, independent of where it sits.
fn layer_display_size(layer: &ImageLayer) -> [u32; 2] {
    [
        (layer.rect.width().round() as u32).max(MIN_TEXTURE_SIDE),
        (layer.rect.height().round() as u32).max(MIN_TEXTURE_SIDE),
    ]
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

/// Upload the texture of every visible layer and request what the rest need.
///
/// A layer already at the size it paints at is uploaded in-frame while the
/// redraw's shared [`SYNC_TEXTURE_PIXELS`](super::SYNC_TEXTURE_PIXELS) budget
/// lasts; anything that needs resampling goes to a worker. A stale preview
/// keeps painting until the fresh one arrives, so undo and resize never fall
/// back to the placeholder.
pub(super) fn sync_layer_textures(
    ctx: &egui::Context,
    state: &EditorState,
    texture: &mut DocumentTextureState,
    max_side: u32,
    sync_budget: &mut u64,
) -> HashMap<LayerId, egui::TextureId> {
    let mut layers = HashMap::new();
    for layer in state.document.layers() {
        if !layer.visible {
            continue;
        }
        let id = layer.id;
        let entry = texture.layers.entry(id).or_default();
        let preview = layer_preview_size(layer, max_side);

        if let Some(color_image) = entry.ready.take()
            && color_image_size(&color_image) == preview
        {
            entry.size = Some(preview);
            upload_layer_image(ctx, entry, color_image);
        }

        if let Some(texture_id) = entry.handle.as_ref().map(egui::TextureHandle::id) {
            layers.insert(id, texture_id);
            if entry.size == Some(preview) {
                continue;
            }
        }

        let source = [layer.pixels.width(), layer.pixels.height()];
        let pixels = u64::from(source[0]) * u64::from(source[1]);
        let mut request_layer = false;
        if preview == source && pixels <= *sync_budget {
            *sync_budget -= pixels;
            let color_image = document_color_image(&layer.pixels, preview, max_side);
            entry.size = Some(color_image_size(&color_image));
            let texture_id = upload_layer_image(ctx, entry, color_image);
            layers.insert(id, texture_id);
        } else if !entry.queued && matches!(entry.job, LayerTextureJob::Idle) {
            entry.queued = true;
            request_layer = true;
        }
        if request_layer {
            texture.requested_layers.push(LayerTextureConversion {
                layer_id: id,
                preview,
            });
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
        if let Some(texture_id) = entry.handle.as_ref().map(egui::TextureHandle::id) {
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
