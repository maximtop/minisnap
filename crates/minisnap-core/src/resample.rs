use image::imageops::{self, FilterType};
use image::{ImageBuffer, Rgba, RgbaImage};

/// Factor that maps an 8-bit channel value onto a 16-bit one.
const CHANNEL_8_TO_16_FACTOR: u16 = 257;
/// Largest value of an 8-bit channel.
const CHANNEL_8_MAX: u32 = 255;
/// Support radius of the Lanczos3 filter `imageops::resize` applies.
const LANCZOS3_SUPPORT: f32 = 3.0;
/// Offset from a pixel index to the centre of that pixel.
const PIXEL_CENTRE: f32 = 0.5;

/// Pixel rectangle `(left, top, width, height)` inside an image.
pub(crate) type PixelRegion = (u32, u32, u32, u32);

/// Resize an image with premultiplied alpha.
///
/// `imageops::resize` averages straight RGBA channels, so a translucent edge
/// darkens against transparent pixels. This helper multiplies each colour
/// channel by the alpha value, resizes the result with the Lanczos3 filter,
/// and divides the colour back out. A fully opaque image, such as a
/// screenshot, needs no premultiplication and is resized directly, which saves
/// the 16-bit copy. The size must be at least one pixel on each side.
pub fn resample_image(image: &RgbaImage, width: u32, height: u32) -> RgbaImage {
    if image.pixels().all(|pixel| pixel.0[3] == u8::MAX) {
        return imageops::resize(image, width, height, FilterType::Lanczos3);
    }
    let premultiplied = premultiply_image(image);
    let resized = imageops::resize(&premultiplied, width, height, FilterType::Lanczos3);

    RgbaImage::from_fn(width, height, |x, y| {
        unpremultiply_pixel(*resized.get_pixel(x, y))
    })
}

/// Resize an image with premultiplied alpha, keeping only `region`.
///
/// `region` is a rectangle of the resized output. The sampler keeps the ratio,
/// the phase and the filter taps of the whole resize, so the result equals the
/// same rectangle of [`resample_image`] without sampling the rest of it.
pub(crate) fn resample_image_region(
    image: &RgbaImage,
    width: u32,
    height: u32,
    region: PixelRegion,
) -> RgbaImage {
    let (left, top, region_width, region_height) = region;
    if region_width == 0 || region_height == 0 {
        return RgbaImage::new(0, 0);
    }
    if image.dimensions() == (width, height) {
        return imageops::crop_imm(image, left, top, region_width, region_height).to_image();
    }

    if image.pixels().all(|pixel| pixel.0[3] == u8::MAX) {
        let samples = sample_region(image, image.dimensions(), (width, height), region);
        return RgbaImage::from_fn(region_width, region_height, |x, y| {
            let channels = samples[(y * region_width + x) as usize];
            Rgba(channels.map(|channel| channel.clamp(0.0, u8::MAX as f32).round() as u8))
        });
    }

    let samples = sample_region(
        &Premultiplied(image),
        image.dimensions(),
        (width, height),
        region,
    );
    RgbaImage::from_fn(region_width, region_height, |x, y| {
        let channels = samples[(y * region_width + x) as usize];
        let resized =
            Rgba(channels.map(|channel| channel.clamp(0.0, u16::MAX as f32).round() as u16));
        unpremultiply_pixel(resized)
    })
}

/// Multiply every colour channel of `image` by its alpha into 16 bits.
fn premultiply_image(image: &RgbaImage) -> ImageBuffer<Rgba<u16>, Vec<u16>> {
    ImageBuffer::from_fn(image.width(), image.height(), |x, y| {
        let [red, green, blue, alpha] = image.get_pixel(x, y).0;
        let alpha = u16::from(alpha) * CHANNEL_8_TO_16_FACTOR;
        Rgba([
            premultiply_channel(red, alpha),
            premultiply_channel(green, alpha),
            premultiply_channel(blue, alpha),
            alpha,
        ])
    })
}

/// Divide a premultiplied 16-bit pixel back into straight 8-bit channels.
fn unpremultiply_pixel(pixel: Rgba<u16>) -> Rgba<u8> {
    let [red, green, blue, alpha] = pixel.0;
    Rgba([
        unpremultiply_channel(red, alpha),
        unpremultiply_channel(green, alpha),
        unpremultiply_channel(blue, alpha),
        unpremultiply_alpha(alpha),
    ])
}

/// A source image whose pixels a region resample reads as float channels.
trait SampledSource {
    /// Channels of the pixel at `(x, y)`.
    fn channels(&self, x: u32, y: u32) -> [f32; 4];
}

impl SampledSource for RgbaImage {
    fn channels(&self, x: u32, y: u32) -> [f32; 4] {
        self.get_pixel(x, y).0.map(f32::from)
    }
}

/// Straight-alpha source whose pixels are premultiplied as the sampler reads
/// them, so a translucent layer is never copied whole.
struct Premultiplied<'a>(&'a RgbaImage);

impl SampledSource for Premultiplied<'_> {
    fn channels(&self, x: u32, y: u32) -> [f32; 4] {
        let [red, green, blue, alpha] = self.0.get_pixel(x, y).0;
        let alpha = u16::from(alpha) * CHANNEL_8_TO_16_FACTOR;
        [
            f32::from(premultiply_channel(red, alpha)),
            f32::from(premultiply_channel(green, alpha)),
            f32::from(premultiply_channel(blue, alpha)),
            f32::from(alpha),
        ]
    }
}

/// Sample the `region` of a Lanczos3 resize without computing the rest.
///
/// The two passes mirror `imageops::resize`, so every output pixel equals the
/// one the whole resize would produce at the same coordinates: only the source
/// columns and rows the region's taps read are touched.
fn sample_region<S: SampledSource>(
    source: &S,
    source_size: (u32, u32),
    target_size: (u32, u32),
    region: PixelRegion,
) -> Vec<[f32; 4]> {
    let (source_width, source_height) = source_size;
    let (target_width, target_height) = target_size;
    let (region_x, region_y, region_width, region_height) = region;
    let (column_start, column_end) =
        tapped_range(region_x, region_width, source_width, target_width);
    let (row_start, row_end) = tapped_range(region_y, region_height, source_height, target_height);
    let window_width = (column_end - column_start) as usize;
    let mut window = vec![[0.0_f32; 4]; window_width * (row_end - row_start) as usize];
    for y in row_start..row_end {
        for x in column_start..column_end {
            window[(y - row_start) as usize * window_width + (x - column_start) as usize] =
                source.channels(x, y);
        }
    }

    let mut intermediate = vec![[0.0_f32; 4]; window_width * region_height as usize];
    for (row, output_y) in (region_y..region_y + region_height).enumerate() {
        let (top, weights) = filter_weights(output_y, source_height, target_height);
        for column in 0..window_width {
            let mut channels = [0.0_f32; 4];
            for (offset, weight) in weights.iter().enumerate() {
                let source_row = (top + offset as u32 - row_start) as usize;
                let pixel = window[source_row * window_width + column];
                for (channel, value) in channels.iter_mut().zip(pixel.iter()) {
                    *channel += value * weight;
                }
            }
            intermediate[row * window_width + column] = channels;
        }
    }

    let mut result = vec![[0.0_f32; 4]; region_width as usize * region_height as usize];
    for (column, output_x) in (region_x..region_x + region_width).enumerate() {
        let (left, weights) = filter_weights(output_x, source_width, target_width);
        for row in 0..region_height as usize {
            let mut channels = [0.0_f32; 4];
            for (offset, weight) in weights.iter().enumerate() {
                let source_column = (left + offset as u32 - column_start) as usize;
                let pixel = intermediate[row * window_width + source_column];
                for (channel, value) in channels.iter_mut().zip(pixel.iter()) {
                    *channel += value * weight;
                }
            }
            result[row * region_width as usize + column] = channels;
        }
    }
    result
}

/// Source pixels one axis of a `region` reads, as a half-open `[start, end)`.
fn tapped_range(region_start: u32, region_length: u32, source: u32, target: u32) -> (u32, u32) {
    let mut start = source;
    let mut end = 0;
    for output in region_start..region_start + region_length {
        let (left, right) = filter_taps(output, source, target);
        start = start.min(left);
        end = end.max(right);
    }
    (start, end)
}

/// Source pixel range one output pixel samples, with `imageops::resize`'s taps.
fn filter_taps(output: u32, source: u32, target: u32) -> (u32, u32) {
    let ratio = source as f32 / target as f32;
    let support = LANCZOS3_SUPPORT * ratio.max(1.0);
    let centre = (output as f32 + PIXEL_CENTRE) * ratio;
    let left = ((centre - support).floor() as i64).clamp(0, i64::from(source) - 1) as u32;
    let right =
        ((centre + support).ceil() as i64).clamp(i64::from(left) + 1, i64::from(source)) as u32;
    (left, right)
}

/// Normalised Lanczos3 weights one output pixel samples along an axis.
fn filter_weights(output: u32, source: u32, target: u32) -> (u32, Vec<f32>) {
    let ratio = source as f32 / target as f32;
    let sratio = ratio.max(1.0);
    let (left, right) = filter_taps(output, source, target);
    let centre = (output as f32 + PIXEL_CENTRE) * ratio - PIXEL_CENTRE;
    let mut weights = Vec::with_capacity((right - left) as usize);
    let mut sum = 0.0;
    for index in left..right {
        let weight = lanczos3((index as f32 - centre) / sratio);
        weights.push(weight);
        sum += weight;
    }
    for weight in &mut weights {
        *weight /= sum;
    }
    (left, weights)
}

/// Ideal sampling filter, `sin(pi t) / (pi t)`.
fn sinc(t: f32) -> f32 {
    let angle = t * std::f32::consts::PI;
    if t == 0.0 { 1.0 } else { angle.sin() / angle }
}

/// Lanczos3 kernel, the same one `imageops::resize` filters with.
fn lanczos3(x: f32) -> f32 {
    if x.abs() < LANCZOS3_SUPPORT {
        sinc(x) * sinc(x / LANCZOS3_SUPPORT)
    } else {
        0.0
    }
}

/// Scale an 8-bit colour channel by a 16-bit alpha value.
fn premultiply_channel(channel: u8, alpha: u16) -> u16 {
    let scaled = u32::from(channel) * u32::from(alpha);
    let rounded = (scaled + CHANNEL_8_MAX / 2) / CHANNEL_8_MAX;
    rounded.min(u32::from(u16::MAX)) as u16
}

/// Divide a premultiplied 16-bit colour channel by its alpha value.
fn unpremultiply_channel(channel: u16, alpha: u16) -> u8 {
    if alpha == 0 {
        return 0;
    }
    let scaled = u32::from(channel) * CHANNEL_8_MAX;
    let rounded = (scaled + u32::from(alpha) / 2) / u32::from(alpha);
    rounded.min(CHANNEL_8_MAX) as u8
}

/// Convert a 16-bit alpha value back to 8 bits.
fn unpremultiply_alpha(alpha: u16) -> u8 {
    let rounded = (u32::from(alpha) + u32::from(CHANNEL_8_TO_16_FACTOR) / 2)
        / u32::from(CHANNEL_8_TO_16_FACTOR);
    rounded.min(CHANNEL_8_MAX) as u8
}
