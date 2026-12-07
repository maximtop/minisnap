use std::path::Path;
use std::sync::Mutex;
use std::sync::mpsc;
use std::time::Duration;

use block2::RcBlock;
use objc2::AnyThread;
use objc2_av_foundation::{AVAssetImageGenerator, AVURLAsset};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo, CGImageByteOrderInfo,
};
use objc2_core_media::CMTime;
use objc2_foundation::NSError;

use crate::media::player::{cm_time, file_url, zero_time};
use crate::media::{MediaError, MediaInfo, Thumbnailer};

/// Longest side of a thumbnail, in pixels.
const THUMBNAIL_MAX_SIZE: f64 = 160.0;
/// Longest one thumbnail request may take.
const THUMBNAIL_TIMEOUT: Duration = Duration::from_secs(10);
/// Bits per component of the RGBA rasterization buffer.
const RASTER_BITS_PER_COMPONENT: usize = 8;
/// Bytes per pixel of the RGBA rasterization buffer.
const RASTER_BYTES_PER_PIXEL: usize = 4;

/// Thumbnail strips through `AVAssetImageGenerator`.
pub struct MacOsThumbnailer;

impl MacOsThumbnailer {
    /// Build the real thumbnailer.
    pub fn new() -> Self {
        Self
    }
}

impl Default for MacOsThumbnailer {
    fn default() -> Self {
        Self::new()
    }
}

impl Thumbnailer for MacOsThumbnailer {
    fn strip(
        &self,
        path: &Path,
        info: &MediaInfo,
        count: usize,
    ) -> Result<Vec<image::RgbaImage>, MediaError> {
        let times = thumbnail_times(info.duration, count);
        if times.is_empty() {
            return Ok(Vec::new());
        }

        let url = file_url(path)?;
        // SAFETY: the URL comes from a path we own, and a fresh asset and
        // generator live for the whole call. Nothing is shared between threads.
        let asset = unsafe { AVURLAsset::URLAssetWithURL_options(&url, None) };
        // SAFETY: `alloc` and `initWithAsset:` are matched exactly once, and the
        // asset outlives the generator.
        let generator =
            unsafe { AVAssetImageGenerator::initWithAsset(AVAssetImageGenerator::alloc(), &asset) };
        // SAFETY: the generator is a valid live object from this thread. The
        // maximum size is a positive finite value, and the zero tolerances keep
        // each frame at the requested time.
        unsafe {
            generator.setAppliesPreferredTrackTransform(true);
            generator.setMaximumSize(CGSize::new(THUMBNAIL_MAX_SIZE, THUMBNAIL_MAX_SIZE));
            generator.setRequestedTimeToleranceBefore(zero_time());
            generator.setRequestedTimeToleranceAfter(zero_time());
        }

        let mut thumbnails = Vec::with_capacity(times.len());
        for time in times {
            thumbnails.push(generate_one(&generator, time)?);
        }
        Ok(thumbnails)
    }
}

/// Ask the generator for one frame and wait for its asynchronous answer.
fn generate_one(
    generator: &AVAssetImageGenerator,
    time: Duration,
) -> Result<image::RgbaImage, MediaError> {
    let (sender, receiver) = mpsc::channel::<Result<Rasterized, String>>();
    let sender = Mutex::new(sender);
    // SAFETY: the block stays alive until the answer arrives, and every pointer
    // the callback receives is only used inside it. The captured sender is
    // thread-safe.
    let block = RcBlock::new(
        move |image: *mut CGImage, _actual: CMTime, error: *mut NSError| {
            let result = if image.is_null() {
                let message = if error.is_null() {
                    "the generator returned no image".to_string()
                } else {
                    // SAFETY: a non-null error pointer handed to the block is a
                    // valid object for the duration of the callback.
                    unsafe { (*error).localizedDescription().to_string() }
                };
                Err(message)
            } else {
                // SAFETY: the generator documents the image as borrowed for the
                // duration of the callback, and it is non-null here.
                unsafe { rasterize(&*image) }
            };
            let _ = sender
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .send(result);
        },
    );

    // SAFETY: the generator is valid, the time is finite and non-negative, and
    // the block is a valid dyn block. The generator retains the block until the
    // single callback fires.
    unsafe {
        generator.generateCGImageAsynchronouslyForTime_completionHandler(cm_time(time), &block);
    }

    let raster = receiver
        .recv_timeout(THUMBNAIL_TIMEOUT)
        .map_err(|_| MediaError::Thumbnails(format!("a thumbnail at {time:?} timed out")))?
        .map_err(MediaError::Thumbnails)?;
    image::RgbaImage::from_raw(raster.width, raster.height, raster.pixels)
        .ok_or_else(|| MediaError::Thumbnails("the thumbnail buffer has a wrong size".to_string()))
}

/// An owned RGBA image produced by rasterizing a `CGImage`.
struct Rasterized {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

/// Draw a borrowed `CGImage` into an owned RGBA buffer.
///
/// # Safety
///
/// `image` must be a valid image for the duration of the call.
unsafe fn rasterize(image: &CGImage) -> Result<Rasterized, String> {
    let width = CGImage::width(Some(image));
    let height = CGImage::height(Some(image));
    if width == 0 || height == 0 {
        return Err("the thumbnail image is empty".to_string());
    }
    if width > u32::MAX as usize || height > u32::MAX as usize {
        return Err("the thumbnail image is too large".to_string());
    }
    let bytes_per_row = width
        .checked_mul(RASTER_BYTES_PER_PIXEL)
        .ok_or_else(|| "the thumbnail row is too long".to_string())?;
    let mut pixels = vec![0u8; bytes_per_row * height];
    let color_space = CGColorSpace::new_device_rgb()
        .ok_or_else(|| "the thumbnail color space is unavailable".to_string())?;
    let bitmap_info = CGImageAlphaInfo::PremultipliedLast.0 | CGImageByteOrderInfo::Order32Big.0;

    // SAFETY: the buffer is allocated for the whole bitmap, the color space
    // outlives the context, and the context copies nothing beyond it.
    let context = unsafe {
        CGBitmapContextCreate(
            pixels.as_mut_ptr().cast(),
            width,
            height,
            RASTER_BITS_PER_COMPONENT,
            bytes_per_row,
            Some(&color_space),
            bitmap_info,
        )
    }
    .ok_or_else(|| "the thumbnail context could not be created".to_string())?;

    // The context, the image, and the destination rectangle are valid, and the
    // rectangle matches the bitmap.
    CGContext::draw_image(
        Some(&context),
        CGRect::new(
            CGPoint::new(0.0, 0.0),
            CGSize::new(width as f64, height as f64),
        ),
        Some(image),
    );

    Ok(Rasterized {
        width: width as u32,
        height: height as u32,
        pixels,
    })
}

/// Evenly spaced times before the end of the recording.
fn thumbnail_times(duration: Duration, count: usize) -> Vec<Duration> {
    if count == 0 || duration.is_zero() {
        return Vec::new();
    }

    let total = duration.as_nanos();
    (0..count)
        .map(|index| {
            // Sample the middle of each equal slice, so the last thumbnail is
            // never exactly at the end where the generator has nothing to show.
            let numerator = total.saturating_mul(2 * index as u128 + 1);
            let denominator = 2 * count as u128;
            let nanos = numerator / denominator;
            Duration::from_nanos(nanos.min(u128::from(u64::MAX)) as u64)
        })
        .collect()
}

#[cfg(test)]
#[path = "thumbnails_tests.rs"]
mod tests;
