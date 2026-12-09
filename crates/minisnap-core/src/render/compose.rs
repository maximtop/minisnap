use image::{RgbaImage, imageops};

use crate::document::{Annotation, AnnotationRect, ImageLayer};
use crate::resample::{PixelRegion, resample_image, resample_image_region};

/// Share of a scaled layer's output above which a region compose resizes the
/// whole layer instead of sampling only the region.
///
/// The region sampler holds its float window, its horizontal intermediate, and
/// its result at the same time, so over most of a layer it peaks higher than
/// the full resize, which holds one intermediate and the output.
const REGION_RESAMPLE_MAX_COVERAGE: f32 = 0.5;

/// Compose every visible image layer onto transparent pixels of `canvas_size`.
///
/// A single visible layer that fills the canvas at its native pixel size is
/// copied directly, so a single screenshot is not resampled and keeps its exact
/// pixels. Otherwise each scaled layer is resampled with `Lanczos3` and blended
/// bottom to top.
pub fn compose_layers(layers: &[ImageLayer], canvas_size: [u32; 2]) -> RgbaImage {
    let visible: Vec<&ImageLayer> = layers.iter().filter(|layer| layer.visible).collect();

    if let [layer] = visible.as_slice()
        && layer_fills_canvas(layer, canvas_size)
    {
        return (*layer.pixels).clone();
    }

    let mut canvas = RgbaImage::new(canvas_size[0], canvas_size[1]);
    for layer in visible {
        compose_layer(&mut canvas, layer);
    }
    canvas
}

/// Whether a layer sits at the origin and fills the canvas at its own size.
pub(crate) fn layer_fills_canvas(layer: &ImageLayer, canvas_size: [u32; 2]) -> bool {
    layer.rect.min == [0.0, 0.0]
        && layer.pixels.width() == canvas_size[0]
        && layer.pixels.height() == canvas_size[1]
        && layer.rect.width() == canvas_size[0] as f32
        && layer.rect.height() == canvas_size[1] as f32
}

/// Integer pixels one layer covers, from its fractional edges.
///
/// A pixel is covered when its centre lies inside the layer rectangle, the same
/// half-open rule the preview and the pixel effects use. Rounding the origin and
/// the width separately would drop or shift layers thinner than one pixel. The
/// editor sizes and places a committed layer preview by this coverage.
pub fn layer_pixel_coverage(rect: AnnotationRect) -> Option<(i64, i64, u32, u32)> {
    let start_x = crate::effects::pixel_centre_edge(rect.min[0]);
    let start_y = crate::effects::pixel_centre_edge(rect.min[1]);
    let end_x = crate::effects::pixel_centre_edge(rect.max[0]);
    let end_y = crate::effects::pixel_centre_edge(rect.max[1]);
    let width = (end_x - start_x).max(0.0) as u32;
    let height = (end_y - start_y).max(0.0) as u32;
    if width == 0 || height == 0 {
        return None;
    }
    Some((start_x as i64, start_y as i64, width, height))
}

/// Draw one layer into a composed canvas, resampling when it is scaled.
fn compose_layer(canvas: &mut RgbaImage, layer: &ImageLayer) {
    let Some((x, y, target_width, target_height)) = layer_pixel_coverage(layer.rect) else {
        return;
    };
    if layer.pixels.width() == target_width && layer.pixels.height() == target_height {
        crate::effects::composite_over_at(canvas, &layer.pixels, x, y);
    } else {
        let scaled = resample_image(&layer.pixels, target_width, target_height);
        crate::effects::composite_over_at(canvas, &scaled, x, y);
    }
}

/// Compose the visible layers into one rectangle of the canvas.
///
/// The result is exactly `region` of [`compose_layers`] for the same layers:
/// layers outside the region are skipped, and a scaled layer is resampled with
/// the ratio, phase, and filter taps of the whole layer, sampling only the
/// region's pixels or resizing the whole layer and cutting it when the region
/// covers most of it.
pub(crate) fn compose_layers_region(
    layers: &[ImageLayer],
    canvas_size: [u32; 2],
    region: PixelRegion,
) -> RgbaImage {
    let (region_x, region_y, region_width, region_height) = region;
    let visible: Vec<&ImageLayer> = layers.iter().filter(|layer| layer.visible).collect();

    if let [layer] = visible.as_slice()
        && layer_fills_canvas(layer, canvas_size)
    {
        return imageops::crop_imm(
            layer.pixels.as_ref(),
            region_x,
            region_y,
            region_width,
            region_height,
        )
        .to_image();
    }

    let mut canvas = RgbaImage::new(region_width, region_height);
    for layer in visible {
        compose_layer_region(&mut canvas, layer, region);
    }
    canvas
}

/// Share of a layer's output pixels that a region covers.
fn region_coverage(width: u32, height: u32, target_width: u32, target_height: u32) -> f32 {
    (width as f32 * height as f32) / (target_width as f32 * target_height as f32)
}

/// Draw the part of one layer that lands inside `region` into a region canvas.
fn compose_layer_region(canvas: &mut RgbaImage, layer: &ImageLayer, region: PixelRegion) {
    let Some((x, y, target_width, target_height)) = layer_pixel_coverage(layer.rect) else {
        return;
    };
    let (region_x, region_y, region_width, region_height) = region;
    let left = x.max(i64::from(region_x));
    let top = y.max(i64::from(region_y));
    let right = (x + i64::from(target_width)).min(i64::from(region_x + region_width));
    let bottom = (y + i64::from(target_height)).min(i64::from(region_y + region_height));
    if right <= left || bottom <= top {
        return;
    }
    let target_x = (left - x) as u32;
    let target_y = (top - y) as u32;
    let width = (right - left) as u32;
    let height = (bottom - top) as u32;
    let pixels = if layer.pixels.width() == target_width && layer.pixels.height() == target_height {
        imageops::crop_imm(layer.pixels.as_ref(), target_x, target_y, width, height).to_image()
    } else if region_coverage(width, height, target_width, target_height)
        > REGION_RESAMPLE_MAX_COVERAGE
    {
        let scaled = resample_image(&layer.pixels, target_width, target_height);
        imageops::crop_imm(&scaled, target_x, target_y, width, height).to_image()
    } else {
        resample_image_region(
            &layer.pixels,
            target_width,
            target_height,
            (target_x, target_y, width, height),
        )
    };
    crate::effects::composite_over_at(
        canvas,
        &pixels,
        left - i64::from(region_x),
        top - i64::from(region_y),
    );
}

/// Apply the pixel effects and composite the frozen-ink layer, without drawing
/// the live vector annotations.
///
/// The editor's texture source uses this to produce the pixels below its canvas
/// painter.
pub fn compose_document_pixels(
    image: &RgbaImage,
    frozen_ink: Option<&RgbaImage>,
    annotations: &[Annotation],
) -> RgbaImage {
    let mut composed = crate::effects::apply_effects(image, annotations);
    if let Some(layer) = frozen_ink {
        crate::effects::composite_over(&mut composed, layer);
    }
    composed
}

#[cfg(test)]
#[path = "compose_tests.rs"]
mod tests;
