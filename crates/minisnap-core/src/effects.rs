//! Pixel effects applied to screenshot pixels: gaussian blur and spotlight
//! dimming.
//!
//! Vector annotations never enter this module, so every drawn arrow, shape,
//! label, and callout stays sharp above a blur whatever its position in the
//! annotation list.

use image::{Rgba, RgbaImage};

use crate::document::{Annotation, AnnotationRect};

/// Number of box passes that approximate a gaussian.
const BOX_PASSES: usize = 3;
/// Alpha of the black dim drawn outside a spotlight.
pub const SPOTLIGHT_DIM_ALPHA: u8 = 128;
/// Offset from a pixel index to the centre of that pixel.
const PIXEL_CENTRE: f32 = 0.5;
/// Rows one box pass processes at a time, keeping its scratch buffer bounded.
const BLUR_BAND_ROWS: usize = 64;
/// Largest box radius one pass applies; a larger strength blurs like this cap.
const MAX_BLUR_RADIUS: usize = 1024;

/// Sigma of the gaussian shown for a Blur annotation's strength.
pub fn blur_sigma(strength: f32) -> f32 {
    strength.max(0.0)
}

/// Box radius of one of the [`BOX_PASSES`] passes that approximate `sigma`.
pub fn box_radius(sigma: f32) -> usize {
    let radius = ((1.0 + 4.0 * sigma * sigma).sqrt() - 1.0) * 0.5;
    radius.round().max(0.0) as usize
}

/// Pixels outside the crop a blur prefix can read through its kernel.
///
/// A crop only has to apply the prefix to its own rect plus this reach, because
/// every pixel the crop keeps samples no farther than this from the rect.
pub fn blur_prefix_reach(annotations: &[Annotation]) -> u32 {
    annotations
        .iter()
        .filter_map(|annotation| match annotation {
            Annotation::Blur { strength, .. } => Some(
                BOX_PASSES as u32 * box_radius(blur_sigma(*strength)).min(MAX_BLUR_RADIUS) as u32,
            ),
            _ => None,
        })
        .fold(0, u32::saturating_add)
}

/// Apply every pixel effect to a copy of `image`.
///
/// Blurs run in document order, each reading the pixels the earlier ones left,
/// and one spotlight pass dims everything outside their union afterwards.
pub fn apply_effects(image: &RgbaImage, annotations: &[Annotation]) -> RgbaImage {
    let mut output = image.clone();

    for annotation in annotations {
        if let Annotation::Blur { rect, strength } = annotation {
            blur_region(&mut output, *rect, blur_sigma(*strength));
        }
    }

    dim_outside_spotlights(&mut output, annotations);
    output
}

/// Dim every pixel of `image` by the spotlight dim.
pub fn dim_image(image: &mut RgbaImage) {
    let dim = u32::from(u8::MAX - SPOTLIGHT_DIM_ALPHA);
    for pixel in image.pixels_mut() {
        dim_pixel(pixel, dim);
    }
}

/// Composite a straight-alpha layer over a straight-alpha base, source over.
pub fn composite_over(base: &mut RgbaImage, layer: &RgbaImage) {
    for (target, source) in base.pixels_mut().zip(layer.pixels()) {
        blend_pixel(target, *source);
    }
}

/// Composite a straight-alpha layer over a straight-alpha base at `(x, y)`.
///
/// Source pixels that land outside the base are clipped away.
pub fn composite_over_at(base: &mut RgbaImage, layer: &RgbaImage, x: i64, y: i64) {
    let (base_width, base_height) = base.dimensions();
    let base_width = i64::from(base_width);
    let base_height = i64::from(base_height);
    for (source_x, source_y, source) in layer.enumerate_pixels() {
        let target_x = x + i64::from(source_x);
        let target_y = y + i64::from(source_y);
        if target_x < 0 || target_y < 0 || target_x >= base_width || target_y >= base_height {
            continue;
        }
        blend_pixel(
            base.get_pixel_mut(target_x as u32, target_y as u32),
            *source,
        );
    }
}

/// Blend one straight-alpha source pixel over one straight-alpha base pixel.
pub fn blend_pixel(base: &mut Rgba<u8>, source: Rgba<u8>) {
    let source_alpha = u32::from(source[3]);
    if source_alpha == 0 {
        return;
    }
    let target_alpha = u32::from(base[3]);
    let inverse = 255 - source_alpha;
    // The source alpha above is positive, so the output alpha is too.
    let output_alpha = source_alpha + (target_alpha * inverse + 127) / 255;
    let denominator = u64::from(output_alpha) * 255;
    for channel in 0..3 {
        let source_term = u64::from(source[channel]) * u64::from(source_alpha) * 255;
        let target_term = u64::from(base[channel]) * u64::from(target_alpha) * u64::from(inverse);
        let blended = (source_term + target_term + denominator / 2) / denominator;
        base[channel] = blended.min(255) as u8;
    }
    base[3] = output_alpha.min(255) as u8;
}

/// First pixel index whose centre lies at or past `edge`.
///
/// The value is unclamped, so a caller with a smaller image or canvas clamps it
/// to that content's extent.
pub(crate) fn pixel_centre_edge(edge: f32) -> f32 {
    (edge - PIXEL_CENTRE).ceil()
}

/// Half-open pixel-centre bounds of a rectangle clipped to an image.
///
/// A pixel index `i` is inside when `min <= i + 0.5 < max`, so a fractional
/// edge selects the same pixels on export and on the canvas.
fn clipped_region(rect: AnnotationRect, width: u32, height: u32) -> Option<(u32, u32, u32, u32)> {
    let x0 = pixel_centre_edge(rect.min[0]).clamp(0.0, width as f32) as u32;
    let x1 = pixel_centre_edge(rect.max[0]).clamp(0.0, width as f32) as u32;
    let y0 = pixel_centre_edge(rect.min[1]).clamp(0.0, height as f32) as u32;
    let y1 = pixel_centre_edge(rect.max[1]).clamp(0.0, height as f32) as u32;
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    Some((x0, y0, x1 - x0, y1 - y0))
}

/// Scratch buffers one banded box pass reuses.
#[derive(Default)]
struct BlurScratch {
    /// Premultiplied horizontal results for one band plus its halo.
    rows: Vec<f32>,
    /// Last horizontal rows of the previous band, used as the top halo.
    carry: Vec<f32>,
}

/// Gaussian-approximated blur of one clipped rectangle.
///
/// The region is blurred in horizontal bands: a band keeps only its own rows
/// plus the kernel halo, so its scratch grows with the band width instead of
/// the whole region. One narrower 16-bit working buffer keeps the premultiplied
/// pixels across the three passes, and the radius is clamped so a large strength
/// cannot make one pass walk the same border pixels for every row.
fn blur_region(image: &mut RgbaImage, rect: AnnotationRect, sigma: f32) {
    let (width, height) = image.dimensions();
    let Some((left, top, region_width, region_height)) = clipped_region(rect, width, height) else {
        return;
    };
    let radius = box_radius(sigma).min(MAX_BLUR_RADIUS);
    if radius == 0 {
        return;
    }

    let horizontal_radius = radius.min(region_width as usize);
    let vertical_radius = radius.min(region_height as usize);
    let mut working = vec![0_u16; region_width as usize * region_height as usize * 4];
    load_region(image, left, top, region_width, region_height, &mut working);

    let region = BlurRegion {
        width: region_width,
        height: region_height,
        horizontal_radius,
        vertical_radius,
    };
    let mut scratch = BlurScratch::default();
    for _ in 0..BOX_PASSES {
        box_pass_banded(&mut working, &region, &mut scratch);
    }

    store_region(image, left, top, region_width, region_height, &working);
}

/// Read a clipped region into premultiplied 16-bit channels.
fn load_region(
    image: &RgbaImage,
    left: u32,
    top: u32,
    width: u32,
    height: u32,
    target: &mut [u16],
) {
    for y in 0..height {
        for x in 0..width {
            let pixel = image.get_pixel(left + x, top + y).0;
            let alpha = u32::from(pixel[3]) * 257;
            let offset = ((y * width + x) * 4) as usize;
            for channel in 0..3 {
                target[offset + channel] = ((u32::from(pixel[channel]) * alpha + 127) / 255) as u16;
            }
            target[offset + 3] = alpha as u16;
        }
    }
}

/// Write premultiplied 16-bit channels back as straight RGBA.
fn store_region(
    image: &mut RgbaImage,
    left: u32,
    top: u32,
    width: u32,
    height: u32,
    source: &[u16],
) {
    for y in 0..height {
        for x in 0..width {
            let offset = ((y * width + x) * 4) as usize;
            let alpha = u32::from(source[offset + 3]);
            let mut pixel = [0_u8; 4];
            if let Some(nonzero) = std::num::NonZeroU32::new(alpha) {
                let alpha = nonzero.get();
                for channel in 0..3 {
                    let value = (u32::from(source[offset + channel]) * 255 + alpha / 2) / alpha;
                    pixel[channel] = value.min(255) as u8;
                }
            }
            pixel[3] = ((alpha + 128) / 257) as u8;
            image.put_pixel(left + x, top + y, Rgba(pixel));
        }
    }
}

/// One horizontal box pass for a row of the working buffer.
fn horizontal_row(
    source: &[u16],
    row: usize,
    width: usize,
    radius: usize,
    window: f32,
    target: &mut [f32],
) {
    let base = row * width * 4;
    let mut sum = [0.0_f32; 4];
    for channel in 0..4 {
        sum[channel] = f32::from(source[base + channel]) * (radius + 1) as f32;
    }
    for offset in 1..=radius {
        let index = base + offset.min(width - 1) * 4;
        for channel in 0..4 {
            sum[channel] += f32::from(source[index + channel]);
        }
    }
    for x in 0..width {
        for channel in 0..4 {
            target[x * 4 + channel] = sum[channel] / window;
        }
        let add = base + (x + radius + 1).min(width - 1) * 4;
        let subtract = base + x.saturating_sub(radius) * 4;
        for channel in 0..4 {
            sum[channel] +=
                f32::from(source[add + channel]) - f32::from(source[subtract + channel]);
        }
    }
}

/// The clipped rectangle one blur covers and the two clamped box radii.
struct BlurRegion {
    width: u32,
    height: u32,
    horizontal_radius: usize,
    vertical_radius: usize,
}

/// One separable box pass along y, followed by a horizontal one, band by band.
fn box_pass_banded(source: &mut [u16], region: &BlurRegion, scratch: &mut BlurScratch) {
    let BlurRegion {
        width: region_width,
        height: region_height,
        horizontal_radius,
        vertical_radius,
        ..
    } = *region;
    let width = region_width as usize;
    let height = region_height as usize;
    let stride = width * 4;
    let band = BLUR_BAND_ROWS.max(vertical_radius).min(height);
    let rows = band + 2 * vertical_radius;
    scratch.rows.resize(rows * stride, 0.0);
    scratch.carry.resize(vertical_radius * stride, 0.0);
    let horizontal_window = (2 * horizontal_radius + 1) as f32;
    let vertical_window = (2 * vertical_radius + 1) as f32;

    let mut band_start = 0;
    let mut first = true;
    while band_start < height {
        let band_end = (band_start + band).min(height);
        let buffer_top = band_start as isize - vertical_radius as isize;

        if !first {
            scratch.rows[..vertical_radius * stride].copy_from_slice(&scratch.carry);
        }

        let compute_end = (band_end + vertical_radius).min(height);
        for y in band_start..compute_end {
            let row = (y as isize - buffer_top) as usize * stride;
            horizontal_row(
                source,
                y,
                width,
                horizontal_radius,
                horizontal_window,
                &mut scratch.rows[row..row + stride],
            );
        }

        for x in 0..width {
            let offset = x * 4;
            let mut sum = [0.0_f32; 4];
            for delta in -(vertical_radius as isize)..=(vertical_radius as isize) {
                let y = (band_start as isize + delta).clamp(0, height as isize - 1) as usize;
                let row = (y as isize - buffer_top) as usize * stride + offset;
                for (channel, total) in sum.iter_mut().enumerate() {
                    *total += scratch.rows[row + channel];
                }
            }

            for y in band_start..band_end {
                let target = y * stride + offset;
                for channel in 0..4 {
                    source[target + channel] = (sum[channel] / vertical_window).round() as u16;
                }
                if y + 1 == band_end {
                    break;
                }
                let add = (y + vertical_radius + 1).min(height - 1);
                let subtract = y.saturating_sub(vertical_radius);
                let add = (add as isize - buffer_top) as usize * stride + offset;
                let subtract = (subtract as isize - buffer_top) as usize * stride + offset;
                for (channel, total) in sum.iter_mut().enumerate() {
                    *total += scratch.rows[add + channel] - scratch.rows[subtract + channel];
                }
            }
        }

        if band_end < height {
            // The next band reads these rows as its top halo; the vertical pass
            // overwrote their pixels with the pass output.
            let core_rows = band_end - band_start;
            let start = core_rows * stride;
            scratch
                .carry
                .copy_from_slice(&scratch.rows[start..start + vertical_radius * stride]);
        }

        band_start = band_end;
        first = false;
    }
}

/// Dim every pixel outside the union of the spotlights, once.
fn dim_outside_spotlights(image: &mut RgbaImage, annotations: &[Annotation]) {
    let spotlights: Vec<AnnotationRect> = annotations
        .iter()
        .filter_map(|annotation| match annotation {
            Annotation::Spotlight { rect } => Some(*rect),
            _ => None,
        })
        .collect();
    if spotlights.is_empty() {
        return;
    }

    let (width, height) = image.dimensions();
    let dim = u32::from(u8::MAX - SPOTLIGHT_DIM_ALPHA);
    let mut intervals = Vec::with_capacity(spotlights.len());
    for y in 0..height {
        let row_centre = y as f32 + PIXEL_CENTRE;
        intervals.clear();
        for rect in &spotlights {
            if row_centre < rect.min[1] || row_centre >= rect.max[1] {
                continue;
            }
            let start = pixel_centre_edge(rect.min[0]).clamp(0.0, width as f32) as u32;
            let end = pixel_centre_edge(rect.max[0]).clamp(0.0, width as f32) as u32;
            if end > start {
                intervals.push((start, end));
            }
        }
        intervals.sort_unstable();

        let mut cursor = 0;
        for &(start, end) in &intervals {
            dim_row_range(image, y, cursor, start, dim);
            cursor = cursor.max(end);
        }
        dim_row_range(image, y, cursor, width, dim);
    }
}

/// Multiply the RGB channels of one row span by the dim factor, keeping alpha.
fn dim_row_range(image: &mut RgbaImage, y: u32, start: u32, end: u32, dim: u32) {
    if end <= start {
        return;
    }
    for x in start..end {
        dim_pixel(image.get_pixel_mut(x, y), dim);
    }
}

/// Multiply the RGB channels of one pixel by the dim factor, keeping alpha.
fn dim_pixel(pixel: &mut Rgba<u8>, dim: u32) {
    for channel in &mut pixel.0[..3] {
        let value = u32::from(*channel);
        *channel = ((value * dim + 127) / 255) as u8;
    }
}

#[cfg(test)]
#[path = "effects_tests.rs"]
mod tests;
