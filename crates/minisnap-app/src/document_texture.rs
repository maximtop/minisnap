//! Convert document pixels into the color images egui uploads as a texture.

use std::sync::atomic::{AtomicU64, Ordering};

use image::{Rgba, RgbaImage};
use minisnap_core::document::Annotation;
use minisnap_core::render::compose_document_pixels;

/// Full-resolution pixels and the ordered effects a texture conversion needs.
///
/// The source drops every live vector annotation, so a worker copies the
/// screenshot and at most the frozen-ink layer and the effect rectangles, never
/// unrelated labels or highlights.
#[derive(Debug, Clone)]
pub struct TextureSource {
    /// Screenshot pixels before any effect.
    pub base: RgbaImage,
    /// Ink frozen by an earlier crop, if one exists.
    pub frozen_ink: Option<RgbaImage>,
    /// Blur and spotlight annotations, already filtered by an omitted index.
    pub effects: Vec<Annotation>,
}

impl TextureSource {
    /// Apply the effects and composite the frozen-ink layer.
    ///
    /// A source with no effects and no frozen ink is already the base image, so
    /// it is returned without the extra copy `compose_document_pixels` makes.
    pub fn into_pixels(self) -> RgbaImage {
        if self.effects.is_empty() && self.frozen_ink.is_none() {
            return self.base;
        }
        compose_document_pixels(&self.base, self.frozen_ink.as_ref(), &self.effects)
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

#[cfg(test)]
#[path = "document_texture_tests.rs"]
mod tests;
