//! Convert document pixels into the color images egui uploads as a texture.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use image::{Rgba, RgbaImage};
use minisnap_core::document::{Annotation, ImageLayer, LayerId, resample_image};
use minisnap_core::render::{compose_document_pixels, compose_layers};

/// Full-resolution layers and the ordered effects a texture conversion needs.
///
/// The source drops every live vector annotation, so a worker copies the layers
/// and at most the frozen-ink layer and the effect rectangles, never unrelated
/// labels or highlights.
#[derive(Debug, Clone)]
pub struct TextureSource {
    /// Image layers, bottom of the stack first; hidden ones are skipped.
    pub layers: Vec<ImageLayer>,
    /// Size of the canvas the layers compose onto.
    pub canvas_size: [u32; 2],
    /// Ink frozen by an earlier crop, if one exists.
    pub frozen_ink: Option<RgbaImage>,
    /// Blur and spotlight annotations, already filtered by an omitted index.
    pub effects: Vec<Annotation>,
}

impl TextureSource {
    /// Compose the visible layers, then apply the effects and the frozen ink.
    ///
    /// A source with no effects and no frozen ink is already the composed
    /// layers, so it skips the extra copy `compose_document_pixels` makes.
    pub fn into_pixels(self) -> RgbaImage {
        let composed = compose_layers(&self.layers, self.canvas_size);
        if self.effects.is_empty() && self.frozen_ink.is_none() {
            return composed;
        }
        compose_document_pixels(&composed, self.frozen_ink.as_ref(), &self.effects)
    }
}

/// Baked composite frame and the canvas size its pixels were composed for.
///
/// The canvas checks the size at paint time, because an edit during the frame
/// can change the canvas after the texture was synced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompositeTexture {
    /// GPU texture of the baked frame.
    pub id: egui::TextureId,
    /// Document canvas size the frame was composed at.
    pub canvas_size: [u32; 2],
}

/// Whether every visible layer that has an area has a texture in `textures`.
///
/// Until then a frame cannot be painted from the layer textures alone.
pub fn layers_drawable(
    layers: &[ImageLayer],
    textures: &HashMap<LayerId, egui::TextureId>,
) -> bool {
    layers
        .iter()
        .all(|layer| !layer.visible || layer.rect.is_empty() || textures.contains_key(&layer.id))
}

/// GPU textures one editor frame paints with.
///
/// `composite` is the baked frame for a document with pixel effects or frozen
/// ink. Without those, `layers` holds one texture per visible layer and the
/// canvas draws them itself. `thumbnails` holds one small texture per layer for
/// the `Layers` panel, visible or not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorTextures {
    /// Baked composition, when the document has pixel effects or frozen ink.
    pub composite: Option<CompositeTexture>,
    /// One texture per image layer, keyed by the layer identity.
    pub layers: HashMap<LayerId, egui::TextureId>,
    /// One small panel thumbnail per image layer, keyed by the layer identity.
    pub thumbnails: HashMap<LayerId, egui::TextureId>,
    /// Transparent 1x1 texture shown while a layer or the composition converts.
    pub placeholder: egui::TextureId,
}

impl EditorTextures {
    /// Textures that hold only the placeholder.
    pub fn placeholder(id: egui::TextureId) -> Self {
        Self {
            composite: None,
            layers: HashMap::new(),
            thumbnails: HashMap::new(),
            placeholder: id,
        }
    }

    /// Texture painted for one image layer.
    pub fn layer_id(&self, id: LayerId) -> Option<egui::TextureId> {
        self.layers.get(&id).copied()
    }

    /// Panel thumbnail painted for one image layer.
    pub fn thumbnail_id(&self, id: LayerId) -> Option<egui::TextureId> {
        self.thumbnails.get(&id).copied()
    }
}

/// Identity of one cross-thread document texture conversion.
///
/// The counter is process-wide, so a result for a closed window cannot match a
/// new window that reuses its [`winit::window::WindowId`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextureJobId(u64);

impl TextureJobId {
    /// Allocate the next process-wide conversion identity.
    pub fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// Convert document pixels into an egui texture source.
fn image_to_egui_color_image(image: &RgbaImage) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied(
        [image.width() as usize, image.height() as usize],
        image.as_raw(),
    )
}

/// Downscale a document into a premultiplied egui texture source.
///
/// [`image::imageops::thumbnail`] averages straight RGBA, and egui premultiplies
/// that average afterwards, so a half-covered red edge came out at
/// `#5D_00_00_80`. Premultiplying the pixels before the average removes that
/// second premultiplication and gives `#80_00_00_80`. The average itself is
/// still taken in gamma space, so partly covered edges stay slightly darker
/// than the `#BC_00_00_80` of a linear-light average, which this path does not
/// compute.
fn thumbnail_to_egui_color_image(image: &RgbaImage, size: [u32; 2]) -> egui::ColorImage {
    let premultiplied = RgbaImage::from_fn(image.width(), image.height(), |x, y| {
        let [r, g, b, a] = image.get_pixel(x, y).0;
        Rgba(egui::Color32::from_rgba_unmultiplied(r, g, b, a).to_array())
    });
    let preview = image::imageops::thumbnail(&premultiplied, size[0], size[1]);
    egui::ColorImage::from_rgba_premultiplied(
        [preview.width() as usize, preview.height() as usize],
        preview.as_raw(),
    )
}

/// Convert a document image into the color image uploaded for one texture.
///
/// `preview` is the whole-image size or the downscaled size that fits the
/// device texture limit, as returned by
/// [`crate::window_host::texture_size_within_limit`]. `max_side` is that device
/// limit, kept for the downscale log. A preview smaller than the image is
/// averaged down before the conversion.
pub fn document_color_image(
    image: &RgbaImage,
    preview: [u32; 2],
    max_side: u32,
) -> egui::ColorImage {
    let original = [image.width(), image.height()];
    if preview == original {
        image_to_egui_color_image(image)
    } else {
        tracing::warn!(
            original_width = original[0],
            original_height = original[1],
            preview_width = preview[0],
            preview_height = preview[1],
            max_side,
            "converting a downscaled preview of a document above the maximum texture side"
        );
        thumbnail_to_egui_color_image(image, preview)
    }
}

/// Convert one layer's pixels into the color image uploaded as its texture.
///
/// `size` is the size the layer paints at in the document, capped by the device
/// texture limit. A layer already at that size is converted without resampling;
/// any other goes through the same `Lanczos3` path export uses.
pub fn layer_color_image(image: &RgbaImage, size: [u32; 2]) -> egui::ColorImage {
    if [image.width(), image.height()] == size {
        image_to_egui_color_image(image)
    } else {
        image_to_egui_color_image(&resample_image(image, size[0], size[1]))
    }
}

/// Convert one layer's pixels into the small image the `Layers` panel shows.
pub fn layer_thumbnail_color_image(image: &RgbaImage, size: [u32; 2]) -> egui::ColorImage {
    if [image.width(), image.height()] == size {
        image_to_egui_color_image(image)
    } else {
        thumbnail_to_egui_color_image(image, size)
    }
}

#[cfg(test)]
#[path = "document_texture_tests.rs"]
mod tests;
