use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use image::imageops::{self, FilterType};
use image::{ImageBuffer, Rgba, RgbaImage};

use crate::render::{annotation_bounds, bake_ink_layer};

/// Smallest width or height an image may have after an edit.
pub const MIN_IMAGE_DIM: u32 = 1;
/// Largest width or height an image may have after an edit.
pub const MAX_IMAGE_DIM: u32 = 16384;

/// Axis-aligned rectangle of an annotation, in image pixels.
///
/// The corners may sit outside the image: annotations are allowed to extend past
/// the canvas, and crop and resize translate and scale them like the pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnnotationRect {
    /// Top-left corner; each component is at most the matching `max` one.
    pub min: [f32; 2],
    /// Bottom-right corner; each component is at least the matching `min` one.
    pub max: [f32; 2],
}

impl AnnotationRect {
    /// Order two opposite corners componentwise.
    ///
    /// Returns `None` when a coordinate is not finite, so a pointer that went
    /// astray cannot enter the document.
    pub fn from_corners(a: [f32; 2], b: [f32; 2]) -> Option<Self> {
        if !a[0].is_finite() || !a[1].is_finite() || !b[0].is_finite() || !b[1].is_finite() {
            return None;
        }
        Some(Self {
            min: [a[0].min(b[0]), a[1].min(b[1])],
            max: [a[0].max(b[0]), a[1].max(b[1])],
        })
    }

    /// Width of the box in image pixels.
    pub fn width(&self) -> f32 {
        self.max[0] - self.min[0]
    }

    /// Height of the box in image pixels.
    pub fn height(&self) -> f32 {
        self.max[1] - self.min[1]
    }

    /// Whether the box covers no area.
    pub fn is_empty(&self) -> bool {
        self.width() <= 0.0 || self.height() <= 0.0
    }

    /// Centre of the box in image pixels.
    pub fn centre(&self) -> [f32; 2] {
        [
            (self.min[0] + self.max[0]) * 0.5,
            (self.min[1] + self.max[1]) * 0.5,
        ]
    }

    /// The four corners in clockwise order from the top-left one.
    pub fn corners(&self) -> [[f32; 2]; 4] {
        [
            self.min,
            [self.max[0], self.min[1]],
            self.max,
            [self.min[0], self.max[1]],
        ]
    }

    /// Whether an image-space point lies inside the box, edges included.
    pub fn contains(&self, point: [f32; 2]) -> bool {
        point[0] >= self.min[0]
            && point[0] <= self.max[0]
            && point[1] >= self.min[1]
            && point[1] <= self.max[1]
    }

    /// Translate the box by a signed image offset.
    pub fn shift(&mut self, delta: [f32; 2]) {
        self.min[0] += delta[0];
        self.max[0] += delta[0];
        self.min[1] += delta[1];
        self.max[1] += delta[1];
    }

    /// Scale the box independently on each axis.
    fn scale(&mut self, scale_x: f32, scale_y: f32) {
        self.min[0] *= scale_x;
        self.max[0] *= scale_x;
        self.min[1] *= scale_y;
        self.max[1] *= scale_y;
    }
}

/// Process-unique identity of one image layer.
///
/// The editor caches a GPU texture per layer by this id, so an id is never
/// reused after its layer is removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LayerId(pub u64);

/// Next identity handed out by [`LayerId::next`].
static NEXT_LAYER_ID: AtomicU64 = AtomicU64::new(1);

impl LayerId {
    /// Allocate the next unused layer identity.
    pub fn next() -> Self {
        Self(NEXT_LAYER_ID.fetch_add(1, Ordering::Relaxed))
    }
}

/// One screenshot in the document, placed on the canvas by `rect`.
///
/// Scaling a layer changes `rect` only: `pixels` is shared through an `Arc` and
/// never resampled, so repeated resizes keep the original sharpness.
#[derive(Debug, Clone)]
pub struct ImageLayer {
    /// Identity used by history and the GPU texture cache.
    pub id: LayerId,
    /// Full-resolution source pixels, shared with snapshots and export workers.
    pub pixels: Arc<RgbaImage>,
    /// Position and display size on the canvas, in image pixels.
    pub rect: AnnotationRect,
    /// Whether the layer is drawn and included in the canvas bounds.
    pub visible: bool,
    /// Name shown in the Layers panel, for example `Image 1`.
    pub name: String,
}

/// One annotation on the canvas.
///
/// Most variants draw vector ink above the screenshot. [`Annotation::Blur`] and
/// [`Annotation::Spotlight`] are different: they change the screenshot pixels
/// below the ink.
#[derive(Debug, Clone, PartialEq)]
pub enum Annotation {
    Arrow {
        start: [f32; 2],
        end: [f32; 2],
        color: [u8; 4],
        stroke_width: f32,
    },
    Highlight {
        points: Vec<[f32; 2]>,
        color: [u8; 4],
        stroke_width: f32,
    },
    Text {
        /// Unrotated top-left corner of the label.
        position: [f32; 2],
        content: String,
        color: [u8; 4],
        font_size: f32,
        /// Clockwise rotation around the label box centre, in radians.
        rotation_radians: f32,
    },
    Rectangle {
        /// Corners in image pixels.
        rect: AnnotationRect,
        /// Outline and fill ink.
        color: [u8; 4],
        /// Width of the centred outline, in image pixels.
        stroke_width: f32,
        /// Whether the interior is filled with the same ink.
        filled: bool,
    },
    Ellipse {
        /// Bounding box in image pixels.
        rect: AnnotationRect,
        /// Outline and fill ink.
        color: [u8; 4],
        /// Width of the centred outline, in image pixels.
        stroke_width: f32,
        /// Whether the interior is filled with the same ink.
        filled: bool,
    },
    Callout {
        /// Centre of the text block.
        anchor: [f32; 2],
        /// Arrow tip, away from the text block.
        head: [f32; 2],
        /// Text drawn in the bundled face.
        content: String,
        /// Text and arrow ink.
        color: [u8; 4],
        /// Font size in image pixels; the arrow width follows it.
        font_size: f32,
    },
    Blur {
        /// Area that is blurred, in image pixels.
        rect: AnnotationRect,
        /// Gaussian sigma in image pixels.
        strength: f32,
    },
    Spotlight {
        /// Area left undimmed.
        rect: AnnotationRect,
    },
}

impl Annotation {
    /// Whether the annotation changes screenshot pixels rather than drawing ink.
    ///
    /// Blur and Spotlight paint into the base pixels and stay sharp-free: every
    /// vector annotation draws above them whatever its position in the list.
    pub fn is_pixel_effect(&self) -> bool {
        matches!(self, Self::Blur { .. } | Self::Spotlight { .. })
    }

    /// Whether the annotation paints vector ink.
    pub fn is_ink(&self) -> bool {
        !self.is_pixel_effect()
    }
}

/// Identity of the pixel effect at `index` among the effects before it.
///
/// The ordinal counts pixel effects rather than raw annotations, so adding or
/// removing vector ink leaves it unchanged. Moving the effect or changing its
/// strength keeps it too; adding or removing an effect changes the revision and
/// with it the texture key.
pub fn effect_ordinal(annotations: &[Annotation], index: usize) -> Option<usize> {
    let annotation = annotations.get(index)?;
    annotation.is_pixel_effect().then(|| {
        annotations[..index]
            .iter()
            .filter(|earlier| earlier.is_pixel_effect())
            .count()
    })
}

/// Crop region in image pixel coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CropRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Axis an aspect-ratio locked resize keeps fixed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeAxis {
    Width,
    Height,
}

/// Target dimensions for a resize.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResizeSpec {
    pub width: u32,
    pub height: u32,
}

/// What an imported image needs before it can enter the editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportSize {
    /// Both sides are already inside the dimension bounds.
    Fits,
    /// The image must be resized to these dimensions to fit the bounds.
    Downscale { width: u32, height: u32 },
    /// A zero side makes the image unreadable.
    Invalid,
}

/// One reversible edit applied to an [`ImageDocument`].
#[derive(Debug, Clone)]
pub enum EditCommand {
    /// Append a new annotation.
    AddAnnotation(Annotation),
    /// Replace the annotation at `index` with `annotation`.
    UpdateAnnotation {
        /// Position of the annotation to replace.
        index: usize,
        /// Complete replacement, so every kind keeps its own fields.
        annotation: Annotation,
    },
    /// Remove the annotation at `index`.
    RemoveAnnotation {
        /// Position of the annotation to remove.
        index: usize,
    },
    /// Add a new image layer on top of the stack.
    AddLayer {
        /// Source pixels.
        pixels: Arc<RgbaImage>,
        /// Position and display size on the canvas.
        rect: AnnotationRect,
        /// Name shown in the Layers panel.
        name: String,
    },
    /// Move or scale one layer; the pixel buffer is untouched.
    TransformLayer {
        /// Layer to change.
        id: LayerId,
        /// New position and display size.
        rect: AnnotationRect,
    },
    /// Show or hide one layer.
    SetLayerVisibility {
        /// Layer to change.
        id: LayerId,
        /// Whether the layer should be drawn.
        visible: bool,
    },
    /// Move one layer to a new stack index; the last index is the top.
    ReorderLayer {
        /// Layer to move.
        id: LayerId,
        /// Destination index in the stack.
        to_index: usize,
    },
    /// Remove one layer from the document.
    RemoveLayer {
        /// Layer to remove.
        id: LayerId,
    },
    /// Crop the image to `rect`.
    Crop(CropRect),
    /// Resize the image to `spec`.
    Resize(ResizeSpec),
}

/// Reasons an edit is rejected.
#[derive(Debug, thiserror::Error)]
pub enum DocumentError {
    #[error("crop must cover at least one pixel inside the image")]
    InvalidCrop,
    #[error("resize dimensions {width}x{height} must be within 1..=16384 pixels")]
    InvalidResizeDimensions { width: u32, height: u32 },
    #[error("annotation index {index} is out of range")]
    InvalidAnnotationIndex { index: usize },
    #[error("annotation geometry must be finite and its box must have area")]
    InvalidAnnotationGeometry,
    #[error("layer {id:?} does not exist")]
    InvalidLayerId { id: LayerId },
    #[error("layer geometry must be finite and its box must have area")]
    InvalidLayerGeometry,
    #[error("the last visible layer cannot be hidden")]
    CannotHideLastVisibleLayer,
    #[error("the last visible layer cannot be removed")]
    CannotRemoveLastVisibleLayer,
    #[error("canvas {width}x{height} must be within 1..=16384 pixels")]
    CanvasTooLarge { width: u32, height: u32 },
    #[error("could not measure the annotation: {0}")]
    AnnotationBounds(String),
    #[error("could not render the cropped annotations: {0}")]
    RenderAnnotations(String),
}

#[derive(Clone)]
enum UndoSnapshot {
    /// Only annotations changed; the pixel buffers are shared with the live
    /// document.
    Annotations(Vec<Annotation>),
    /// The layer stack, the canvas size, the frozen ink, or the annotations
    /// changed. `undo_offset` is the signed canvas shift the edit applied, and
    /// `refit` says whether undo and redo report it as a shifted step.
    Structural {
        layers: Vec<ImageLayer>,
        canvas_size: [u32; 2],
        undo_offset: [i32; 2],
        frozen_ink: Option<Arc<RgbaImage>>,
        annotations: Vec<Annotation>,
        refit: bool,
    },
}

/// What one undo or redo step changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryStep {
    /// The history was empty, so nothing changed.
    Empty,
    /// Only annotations changed; the pixel buffer and its dimensions are
    /// unchanged, so the editor keeps its texture and its view.
    Annotations,
    /// Only the pixel effects (blur, spotlight dim) changed; the raster the
    /// editor shows must be rebuilt, while the size and the view stay.
    Effects,
    /// A structural edit without a refit shift. The editor refreshes its crop
    /// draft and Resize popover when the size changed.
    Stationary,
    /// The edit moved the original pixels by this signed image offset. A
    /// right- or bottom-only growth reports `offset: [0, 0]` and still needs
    /// the view correction for its size change.
    Shifted { offset: [i32; 2] },
}

/// What one edit changed in the document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppliedEdit {
    /// Whether the image dimensions changed.
    pub size_changed: bool,
    /// Whether the pixels the editor uploads as its texture must be rebuilt:
    /// the composed layers, the frozen ink layer, or the ordered effect
    /// sequence.
    pub texture_changed: bool,
    /// Signed `[left, top]` shift the edit applied to the canvas, otherwise
    /// `[0, 0]`.
    pub offset: [i32; 2],
}

/// Image pixels plus annotations and undo/redo history.
pub struct ImageDocument {
    /// Image layers, bottom of the stack first.
    layers: Vec<ImageLayer>,
    /// Size of the canvas the layers are composed onto.
    canvas_size: [u32; 2],
    /// Vector ink frozen into pixels by an earlier crop.
    ///
    /// The layer is canvas-sized and transparent outside the frozen ink, so the
    /// screenshot can carry pixel effects without blurring that ink.
    pub frozen_ink: Option<Arc<RgbaImage>>,
    pub annotations: Vec<Annotation>,
    undo_stack: Vec<UndoSnapshot>,
    redo_stack: Vec<UndoSnapshot>,
    /// Number the next added layer takes in its name.
    next_layer_number: u64,
}

/// Compute the missing dimension of an aspect-ratio locked resize.
pub fn compute_locked_resize(
    orig_w: u32,
    orig_h: u32,
    changed: ResizeAxis,
    value: u32,
) -> (u32, u32) {
    let orig_w = orig_w.max(MIN_IMAGE_DIM) as f64;
    let orig_h = orig_h.max(MIN_IMAGE_DIM) as f64;
    let value = value.clamp(MIN_IMAGE_DIM, MAX_IMAGE_DIM) as f64;

    let (mut width, mut height) = match changed {
        ResizeAxis::Width => (value, (orig_h * value / orig_w).round()),
        ResizeAxis::Height => ((orig_w * value / orig_h).round(), value),
    };

    let largest = width.max(height);
    if largest > MAX_IMAGE_DIM as f64 {
        let factor = MAX_IMAGE_DIM as f64 / largest;
        width *= factor;
        height *= factor;
    }

    (
        (width.round() as u32).clamp(MIN_IMAGE_DIM, MAX_IMAGE_DIM),
        (height.round() as u32).clamp(MIN_IMAGE_DIM, MAX_IMAGE_DIM),
    )
}

/// Decide whether an imported image fits the editor or must be scaled down.
///
/// A zero side is refused as [`ImportSize::Invalid`]. An image that overflows
/// [`MAX_IMAGE_DIM`] keeps its aspect ratio: the longer side becomes the limit
/// and the shorter side is rounded and clamped to at least [`MIN_IMAGE_DIM`].
pub fn compute_import_size(width: u32, height: u32) -> ImportSize {
    if width == 0 || height == 0 {
        return ImportSize::Invalid;
    }

    if in_dimension_bounds(width) && in_dimension_bounds(height) {
        return ImportSize::Fits;
    }

    let axis = if width >= height {
        ResizeAxis::Width
    } else {
        ResizeAxis::Height
    };
    let (width, height) = compute_locked_resize(width, height, axis, MAX_IMAGE_DIM);
    ImportSize::Downscale { width, height }
}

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

impl ImageDocument {
    /// Open an image without checking its size.
    ///
    /// The editor needs a size inside [`MIN_IMAGE_DIM`]..=[`MAX_IMAGE_DIM`], so
    /// an imported image goes through [`compute_import_size`] first.
    pub fn new(image: RgbaImage) -> Self {
        let width = image.width();
        let height = image.height();
        let layer = ImageLayer {
            id: LayerId::next(),
            pixels: Arc::new(image),
            rect: AnnotationRect {
                min: [0.0, 0.0],
                max: [width as f32, height as f32],
            },
            visible: true,
            name: "Image 1".to_string(),
        };
        Self {
            layers: vec![layer],
            canvas_size: [width, height],
            frozen_ink: None,
            annotations: Vec::new(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            next_layer_number: 2,
        }
    }

    pub fn width(&self) -> u32 {
        self.canvas_size[0]
    }

    pub fn height(&self) -> u32 {
        self.canvas_size[1]
    }

    /// The layers in stack order, bottom first.
    pub fn layers(&self) -> &[ImageLayer] {
        &self.layers
    }

    /// Number of layers that are currently drawn.
    pub fn visible_layer_count(&self) -> usize {
        self.layers.iter().filter(|layer| layer.visible).count()
    }

    /// Look up a layer by identity.
    pub fn layer_by_id(&self, id: LayerId) -> Option<&ImageLayer> {
        self.layers.iter().find(|layer| layer.id == id)
    }

    /// Position of a layer in the stack.
    pub fn layer_index(&self, id: LayerId) -> Option<usize> {
        self.layers.iter().position(|layer| layer.id == id)
    }

    /// Name the next added layer takes, for example `Image 2`.
    pub fn next_layer_name(&self) -> String {
        format!("Image {}", self.next_layer_number)
    }

    /// Every layer identity the document or its history still references.
    pub fn referenced_layer_ids(&self) -> HashSet<LayerId> {
        let mut ids: HashSet<LayerId> = self.layers.iter().map(|layer| layer.id).collect();
        for snapshot in self.undo_stack.iter().chain(self.redo_stack.iter()) {
            if let UndoSnapshot::Structural { layers, .. } = snapshot {
                ids.extend(layers.iter().map(|layer| layer.id));
            }
        }
        ids
    }

    /// Copy the pixels and annotations without the undo or redo history.
    ///
    /// A worker that copies, saves, or uploads uses this as its input, so it
    /// sees the same pixel buffers the editor shows.
    pub fn snapshot_without_history(&self) -> Self {
        Self {
            layers: self.layers.clone(),
            canvas_size: self.canvas_size,
            frozen_ink: self.frozen_ink.clone(),
            annotations: self.annotations.clone(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            next_layer_number: self.next_layer_number,
        }
    }

    /// Keep the current image and annotations and release all undo and redo history.
    pub fn without_history(mut self) -> Self {
        self.undo_stack = Vec::new();
        self.redo_stack = Vec::new();
        self
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// Apply one edit and report whether it changed the size, the canvas
    /// offset, or the pixels the editor draws as its texture.
    pub fn apply(&mut self, cmd: EditCommand) -> Result<AppliedEdit, DocumentError> {
        let old_size = self.canvas_size;
        let mut offset = [0, 0];

        let texture_changed = match cmd {
            EditCommand::AddAnnotation(annotation) => {
                validate_annotation(&annotation)?;
                // Only the new item can change the ordered effect sequence.
                let effect_changed = annotation.is_pixel_effect();
                let bounds = if annotation.is_pixel_effect() {
                    // Effects never grow the canvas: they write only inside the
                    // pixels that exist.
                    None
                } else {
                    annotation_bounds(&annotation)
                        .map_err(|err| DocumentError::AnnotationBounds(err.to_string()))?
                };
                match bounds {
                    Some(bounds) => {
                        let (padding, new) = growth_padding(bounds, old_size[0], old_size[1]);
                        if new == old_size {
                            self.push_annotation_snapshot();
                            self.annotations.push(annotation);
                        } else {
                            let delta = [padding[0] as i32, padding[1] as i32];
                            self.push_structural_snapshot(delta, true);
                            shift_layers(&mut self.layers, padding[0] as f32, padding[1] as f32);
                            self.frozen_ink = self
                                .frozen_ink
                                .take()
                                .map(|layer| Arc::new(place_on_canvas(&layer, new, delta)));
                            self.canvas_size = new;
                            self.annotations.push(annotation);
                            shift_annotations(
                                &mut self.annotations,
                                padding[0] as f32,
                                padding[1] as f32,
                            );
                            offset = delta;
                        }
                        new != old_size || effect_changed
                    }
                    None => {
                        self.push_annotation_snapshot();
                        self.annotations.push(annotation);
                        effect_changed
                    }
                }
            }
            EditCommand::UpdateAnnotation { index, annotation } => {
                if index >= self.annotations.len() {
                    return Err(DocumentError::InvalidAnnotationIndex { index });
                }
                validate_annotation(&annotation)?;
                // The replacement is the only item that can affect the sequence.
                let effect_changed = one_effect_changed(&self.annotations[index], &annotation);
                self.push_annotation_snapshot();
                self.annotations[index] = annotation;
                effect_changed
            }
            EditCommand::RemoveAnnotation { index } => {
                if index >= self.annotations.len() {
                    return Err(DocumentError::InvalidAnnotationIndex { index });
                }
                // Only the removed item can change the ordered effect sequence.
                let effect_changed = self.annotations[index].is_pixel_effect();
                self.push_annotation_snapshot();
                self.annotations.remove(index);
                effect_changed
            }
            EditCommand::AddLayer { pixels, rect, name } => {
                validate_layer_rect(rect)?;
                if pixels.width() == 0 || pixels.height() == 0 {
                    return Err(DocumentError::InvalidLayerGeometry);
                }
                let bounds = union_content_bounds(
                    self.layers
                        .iter()
                        .filter(|layer| layer.visible)
                        .map(|layer| layer.rect)
                        .chain(std::iter::once(rect)),
                    self.frozen_ink.as_deref(),
                    &self.annotations,
                )?;
                let (new_size, delta) = canvas_for_bounds(bounds)?;
                self.push_structural_snapshot(delta, true);
                self.next_layer_number += 1;
                self.layers.push(ImageLayer {
                    id: LayerId::next(),
                    pixels,
                    rect,
                    visible: true,
                    name,
                });
                self.apply_refit(new_size, delta);
                offset = delta;
                true
            }
            EditCommand::TransformLayer { id, rect } => {
                let Some(index) = self.layer_index(id) else {
                    return Err(DocumentError::InvalidLayerId { id });
                };
                validate_layer_rect(rect)?;
                if self.layers[index].rect == rect {
                    return Ok(AppliedEdit {
                        size_changed: false,
                        texture_changed: false,
                        offset: [0, 0],
                    });
                }
                let bounds = union_content_bounds(
                    self.layers
                        .iter()
                        .filter(|layer| layer.visible)
                        .map(|layer| if layer.id == id { rect } else { layer.rect }),
                    self.frozen_ink.as_deref(),
                    &self.annotations,
                )?;
                let (new_size, delta) = canvas_for_bounds(bounds)?;
                self.push_structural_snapshot(delta, true);
                self.layers[index].rect = rect;
                self.apply_refit(new_size, delta);
                offset = delta;
                true
            }
            EditCommand::SetLayerVisibility { id, visible } => {
                let Some(index) = self.layer_index(id) else {
                    return Err(DocumentError::InvalidLayerId { id });
                };
                if self.layers[index].visible == visible {
                    return Ok(AppliedEdit {
                        size_changed: false,
                        texture_changed: false,
                        offset: [0, 0],
                    });
                }
                if !visible && self.visible_layer_count() == 1 {
                    return Err(DocumentError::CannotHideLastVisibleLayer);
                }
                let bounds = union_content_bounds(
                    self.layers
                        .iter()
                        .filter(|layer| {
                            if layer.id == id {
                                visible
                            } else {
                                layer.visible
                            }
                        })
                        .map(|layer| layer.rect),
                    self.frozen_ink.as_deref(),
                    &self.annotations,
                )?;
                let (new_size, delta) = canvas_for_bounds(bounds)?;
                self.push_structural_snapshot(delta, true);
                self.layers[index].visible = visible;
                self.apply_refit(new_size, delta);
                offset = delta;
                true
            }
            EditCommand::ReorderLayer { id, to_index } => {
                let Some(index) = self.layer_index(id) else {
                    return Err(DocumentError::InvalidLayerId { id });
                };
                let last = self.layers.len().saturating_sub(1);
                let to_index = to_index.min(last);
                if to_index == index {
                    return Ok(AppliedEdit {
                        size_changed: false,
                        texture_changed: false,
                        offset: [0, 0],
                    });
                }
                self.push_structural_snapshot([0, 0], false);
                let layer = self.layers.remove(index);
                self.layers.insert(to_index, layer);
                true
            }
            EditCommand::RemoveLayer { id } => {
                let Some(index) = self.layer_index(id) else {
                    return Err(DocumentError::InvalidLayerId { id });
                };
                if self.layers[index].visible && self.visible_layer_count() == 1 {
                    return Err(DocumentError::CannotRemoveLastVisibleLayer);
                }
                let bounds = union_content_bounds(
                    self.layers
                        .iter()
                        .filter(|layer| layer.id != id && layer.visible)
                        .map(|layer| layer.rect),
                    self.frozen_ink.as_deref(),
                    &self.annotations,
                )?;
                let (new_size, delta) = canvas_for_bounds(bounds)?;
                self.push_structural_snapshot(delta, true);
                self.layers.remove(index);
                self.apply_refit(new_size, delta);
                offset = delta;
                true
            }
            EditCommand::Crop(rect) => {
                let (x, y, width, height) = self.clamped_crop(rect)?;
                let crop = self.plan_crop(x, y, width, height)?;
                // The blur prefix runs on the screenshot before the crop, so
                // its kernel keeps the neighbourhood outside the new edge. Only
                // the crop rect plus the kernel reach has to be composed.
                let reach = crate::effects::blur_prefix_reach(&crop.blur_prefix);
                let source_x = x.saturating_sub(reach);
                let source_y = y.saturating_sub(reach);
                let source_width = (x + width)
                    .saturating_add(reach)
                    .min(self.width())
                    .saturating_sub(source_x);
                let source_height = (y + height)
                    .saturating_add(reach)
                    .min(self.height())
                    .saturating_sub(source_y);
                // A single native layer already is the canvas, so crop its
                // buffer directly; other layers are composed over the region
                // alone.
                let composed = match self.native_single_layer() {
                    Some(layer) => imageops::crop_imm(
                        layer.pixels.as_ref(),
                        source_x,
                        source_y,
                        source_width,
                        source_height,
                    )
                    .to_image(),
                    None => crate::render::compose_layers_region(
                        &self.layers,
                        self.canvas_size,
                        (source_x, source_y, source_width, source_height),
                    ),
                };

                let mut cropped_base = if crop.blur_prefix.is_empty() {
                    composed
                } else {
                    let mut prefix = crop.blur_prefix;
                    shift_annotations(&mut prefix, -(source_x as f32), -(source_y as f32));
                    let blurred = crate::effects::apply_effects(&composed, &prefix);
                    imageops::crop_imm(&blurred, x - source_x, y - source_y, width, height)
                        .to_image()
                };
                if crop.bake_full_dim {
                    crate::effects::dim_image(&mut cropped_base);
                }

                let mut frozen = self.frozen_ink.as_deref().map(|layer| {
                    Arc::new(imageops::crop_imm(layer, x, y, width, height).to_image())
                });
                if !crop.baked_ink.is_empty() {
                    let mut baked = crop.baked_ink;
                    shift_annotations(&mut baked, -(x as f32), -(y as f32));
                    let layer = bake_ink_layer(&baked, width, height)
                        .map_err(|err| DocumentError::RenderAnnotations(err.to_string()))?;
                    match frozen.as_mut() {
                        Some(base) => {
                            let mut composed = (**base).clone();
                            crate::effects::composite_over(&mut composed, &layer);
                            *base = Arc::new(composed);
                        }
                        None => frozen = Some(Arc::new(layer)),
                    }
                }

                self.push_structural_snapshot([0, 0], false);
                self.layers = vec![ImageLayer {
                    id: LayerId::next(),
                    pixels: Arc::new(cropped_base),
                    rect: AnnotationRect {
                        min: [0.0, 0.0],
                        max: [width as f32, height as f32],
                    },
                    visible: true,
                    name: "Image 1".to_string(),
                }];
                self.canvas_size = [width, height];
                self.frozen_ink = frozen;
                self.annotations = crop.kept;
                true
            }
            EditCommand::Resize(spec) => {
                if !in_dimension_bounds(spec.width) || !in_dimension_bounds(spec.height) {
                    return Err(DocumentError::InvalidResizeDimensions {
                        width: spec.width,
                        height: spec.height,
                    });
                }

                let scale_x = spec.width as f32 / self.width() as f32;
                let scale_y = spec.height as f32 / self.height() as f32;
                self.push_structural_snapshot([0, 0], false);
                for layer in &mut self.layers {
                    layer.rect.scale(scale_x, scale_y);
                }
                self.canvas_size = [spec.width, spec.height];
                if let Some(frozen) = self.frozen_ink.as_ref() {
                    self.frozen_ink =
                        Some(Arc::new(resample_image(frozen, spec.width, spec.height)));
                }
                scale_annotations(&mut self.annotations, scale_x, scale_y);
                true
            }
        };

        self.redo_stack.clear();
        let new_size = self.canvas_size;
        Ok(AppliedEdit {
            size_changed: new_size != old_size,
            texture_changed: texture_changed || new_size != old_size,
            offset,
        })
    }

    /// Shift the whole canvas so its content starts at `[0, 0]`.
    fn apply_refit(&mut self, new_size: [u32; 2], delta: [i32; 2]) {
        if delta == [0, 0] && new_size == self.canvas_size {
            return;
        }
        shift_layers(&mut self.layers, delta[0] as f32, delta[1] as f32);
        shift_annotations(&mut self.annotations, delta[0] as f32, delta[1] as f32);
        self.frozen_ink = self
            .frozen_ink
            .take()
            .map(|layer| Arc::new(place_on_canvas(&layer, new_size, delta)));
        self.canvas_size = new_size;
    }

    /// Undo one edit and report what the step changed in the document.
    pub fn undo(&mut self) -> HistoryStep {
        let Some(previous) = self.undo_stack.pop() else {
            return HistoryStep::Empty;
        };
        let (current, step) = self.swap_snapshot(previous, true);
        self.redo_stack.push(current);
        step
    }

    /// Redo one edit and report what the step changed in the document.
    pub fn redo(&mut self) -> HistoryStep {
        let Some(next) = self.redo_stack.pop() else {
            return HistoryStep::Empty;
        };
        let (current, step) = self.swap_snapshot(next, false);
        self.undo_stack.push(current);
        step
    }

    /// Swap a snapshot with the live state and report the step the swap makes.
    fn swap_snapshot(
        &mut self,
        snapshot: UndoSnapshot,
        undoing: bool,
    ) -> (UndoSnapshot, HistoryStep) {
        match snapshot {
            UndoSnapshot::Annotations(annotations) => {
                let effects_changed =
                    effect_signature(&annotations) != effect_signature(&self.annotations);
                let current = std::mem::replace(&mut self.annotations, annotations);
                (
                    UndoSnapshot::Annotations(current),
                    if effects_changed {
                        HistoryStep::Effects
                    } else {
                        HistoryStep::Annotations
                    },
                )
            }
            UndoSnapshot::Structural {
                layers,
                canvas_size,
                undo_offset,
                frozen_ink,
                annotations,
                refit,
            } => {
                let old_size = self.canvas_size;
                let current = UndoSnapshot::Structural {
                    layers: std::mem::replace(&mut self.layers, layers),
                    canvas_size: std::mem::replace(&mut self.canvas_size, canvas_size),
                    undo_offset,
                    frozen_ink: std::mem::replace(&mut self.frozen_ink, frozen_ink),
                    annotations: std::mem::replace(&mut self.annotations, annotations),
                    refit,
                };
                let step = if refit && (old_size != self.canvas_size || undo_offset != [0, 0]) {
                    let sign = if undoing { -1 } else { 1 };
                    HistoryStep::Shifted {
                        offset: [sign * undo_offset[0], sign * undo_offset[1]],
                    }
                } else {
                    HistoryStep::Stationary
                };
                (current, step)
            }
        }
    }

    /// The visible layer when it alone fills the canvas at native resolution.
    fn native_single_layer(&self) -> Option<&ImageLayer> {
        let mut visible = self.layers.iter().filter(|layer| layer.visible);
        match (visible.next(), visible.next()) {
            (Some(layer), None) if crate::render::layer_fills_canvas(layer, self.canvas_size) => {
                Some(layer)
            }
            _ => None,
        }
    }

    fn clamped_crop(&self, rect: CropRect) -> Result<(u32, u32, u32, u32), DocumentError> {
        if rect.width == 0 || rect.height == 0 || rect.x >= self.width() || rect.y >= self.height()
        {
            return Err(DocumentError::InvalidCrop);
        }

        Ok((
            rect.x,
            rect.y,
            rect.width.min(self.width() - rect.x),
            rect.height.min(self.height() - rect.y),
        ))
    }

    fn push_annotation_snapshot(&mut self) {
        self.undo_stack
            .push(UndoSnapshot::Annotations(self.annotations.clone()));
    }

    /// Record the current layer stack and canvas before an edit replaces them.
    fn push_structural_snapshot(&mut self, undo_offset: [i32; 2], refit: bool) {
        self.undo_stack.push(UndoSnapshot::Structural {
            layers: self.layers.clone(),
            canvas_size: self.canvas_size,
            undo_offset,
            frozen_ink: self.frozen_ink.clone(),
            annotations: self.annotations.clone(),
            refit,
        });
    }

    /// Split the annotations into the plans a crop runs, without touching the
    /// document yet.
    ///
    /// Blur and ink have independent prefixes: a blur that crosses the edge is
    /// applied to the screenshot before the crop, while a crossing ink prefix is
    /// baked onto the transparent frozen-ink layer. Spotlights are clipped to the
    /// crop and shifted. A crop that lies completely outside every spotlight has
    /// no reachable spotlight left, so its dim is baked into the cropped base
    /// instead of keeping an effect the user can no longer select.
    fn plan_crop(
        &self,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    ) -> Result<CropPlan, DocumentError> {
        let mut placements = Vec::with_capacity(self.annotations.len());
        let mut last_blur_crossing = None;
        let mut last_ink_crossing = None;
        let mut any_spotlight = false;
        let mut any_spotlight_covers = false;
        for (index, annotation) in self.annotations.iter().enumerate() {
            let placement = match annotation_bounds(annotation)
                .map_err(|err| DocumentError::AnnotationBounds(err.to_string()))?
            {
                Some(bounds) => crop_placement(bounds, x, y, width, height),
                None => CropPlacement::Outside,
            };
            if placement == CropPlacement::Crossing {
                if matches!(annotation, Annotation::Blur { .. }) {
                    last_blur_crossing = Some(index);
                } else if annotation.is_ink() {
                    last_ink_crossing = Some(index);
                }
            }
            if let Annotation::Spotlight { rect } = annotation {
                any_spotlight = true;
                any_spotlight_covers |= spotlight_covers_crop(*rect, x, y, width, height);
            }
            placements.push(placement);
        }

        let blur_prefix = self
            .annotations
            .iter()
            .take(last_blur_crossing.map_or(0, |index| index + 1))
            .filter(|annotation| matches!(annotation, Annotation::Blur { .. }))
            .cloned()
            .collect();

        let baked_ink = self
            .annotations
            .iter()
            .take(last_ink_crossing.map_or(0, |index| index + 1))
            .filter(|annotation| annotation.is_ink())
            .cloned()
            .collect();

        let bake_full_dim = any_spotlight && !any_spotlight_covers;
        let shift = [-(x as f32), -(y as f32)];
        let crop_rect = tiny_skia::Rect::from_xywh(x as f32, y as f32, width as f32, height as f32);
        let mut kept = Vec::with_capacity(self.annotations.len());
        for (index, annotation) in self.annotations.iter().enumerate() {
            let placement = placements[index];
            let after_ink_prefix = last_ink_crossing.is_none_or(|last| index > last);
            match annotation {
                Annotation::Blur { .. } => {
                    let in_prefix = last_blur_crossing.is_some_and(|last| index <= last);
                    if !in_prefix && placement == CropPlacement::Inside {
                        let mut annotation = annotation.clone();
                        shift_annotation(&mut annotation, shift);
                        kept.push(annotation);
                    }
                }
                Annotation::Spotlight { rect } => {
                    if !spotlight_covers_crop(*rect, x, y, width, height) {
                        continue;
                    }
                    let clipped = match (rect_to_skia(*rect), crop_rect) {
                        (Some(rect), Some(crop)) => rect.intersect(&crop),
                        _ => None,
                    };
                    if let Some(clipped) = clipped {
                        let mut shifted = AnnotationRect {
                            min: [clipped.left(), clipped.top()],
                            max: [clipped.right(), clipped.bottom()],
                        };
                        shifted.shift(shift);
                        kept.push(Annotation::Spotlight { rect: shifted });
                    }
                }
                _ if annotation.is_ink()
                    && after_ink_prefix
                    && placement == CropPlacement::Inside =>
                {
                    let mut annotation = annotation.clone();
                    shift_annotation(&mut annotation, shift);
                    kept.push(annotation);
                }
                _ => {}
            }
        }

        Ok(CropPlan {
            blur_prefix,
            baked_ink,
            kept,
            bake_full_dim,
        })
    }
}

/// What a crop must do with the annotations it covers.
struct CropPlan {
    /// Blur annotations applied to the screenshot before the crop.
    blur_prefix: Vec<Annotation>,
    /// Ink annotations baked onto the frozen-ink layer.
    baked_ink: Vec<Annotation>,
    /// Annotations kept editable after the crop, in document order.
    kept: Vec<Annotation>,
    /// Whether the crop lay outside every spotlight and takes its dim with it.
    bake_full_dim: bool,
}

/// Whether replacing one annotation changes the ordered pixel effect sequence.
fn one_effect_changed(before: &Annotation, after: &Annotation) -> bool {
    match (before.is_pixel_effect(), after.is_pixel_effect()) {
        (true, true) => before != after,
        (false, false) => false,
        (true, false) | (false, true) => true,
    }
}

/// Whether two annotation lists carry the same ordered pixel effects.
fn effect_signature(annotations: &[Annotation]) -> Vec<Annotation> {
    annotations
        .iter()
        .filter(|annotation| annotation.is_pixel_effect())
        .cloned()
        .collect()
}

/// Reject geometry the document cannot draw or hit-test.
fn validate_annotation(annotation: &Annotation) -> Result<(), DocumentError> {
    let rect = match annotation {
        Annotation::Rectangle {
            rect, stroke_width, ..
        }
        | Annotation::Ellipse {
            rect, stroke_width, ..
        } => {
            if !stroke_width.is_finite() || *stroke_width <= 0.0 {
                return Err(DocumentError::InvalidAnnotationGeometry);
            }
            Some(*rect)
        }
        Annotation::Blur { rect, strength } => {
            if !strength.is_finite() || *strength <= 0.0 {
                return Err(DocumentError::InvalidAnnotationGeometry);
            }
            Some(*rect)
        }
        Annotation::Spotlight { rect } => Some(*rect),
        Annotation::Callout {
            anchor,
            head,
            font_size,
            ..
        } => {
            if !anchor[0].is_finite()
                || !anchor[1].is_finite()
                || !head[0].is_finite()
                || !head[1].is_finite()
                || !font_size.is_finite()
                || *font_size <= 0.0
            {
                return Err(DocumentError::InvalidAnnotationGeometry);
            }
            None
        }
        Annotation::Arrow { .. } | Annotation::Highlight { .. } | Annotation::Text { .. } => None,
    };
    if let Some(rect) = rect
        && (rect.is_empty()
            || !rect.min[0].is_finite()
            || !rect.min[1].is_finite()
            || !rect.max[0].is_finite()
            || !rect.max[1].is_finite())
    {
        return Err(DocumentError::InvalidAnnotationGeometry);
    }
    Ok(())
}

fn in_dimension_bounds(value: u32) -> bool {
    (MIN_IMAGE_DIM..=MAX_IMAGE_DIM).contains(&value)
}

/// Union of the bounds of every visible piece of content, in canvas pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ContentBounds {
    /// Top-left corner.
    min: [f32; 2],
    /// Bottom-right corner.
    max: [f32; 2],
}

impl ContentBounds {
    /// Grow the union so it also covers `rect`.
    fn merge_rect(&mut self, rect: AnnotationRect) {
        self.min[0] = self.min[0].min(rect.min[0]);
        self.min[1] = self.min[1].min(rect.min[1]);
        self.max[0] = self.max[0].max(rect.max[0]);
        self.max[1] = self.max[1].max(rect.max[1]);
    }
}

/// Add `rect` to the union, starting one when it holds nothing yet.
fn merge_content_rect(bounds: &mut Option<ContentBounds>, rect: AnnotationRect) {
    match bounds {
        Some(current) => current.merge_rect(rect),
        None => {
            *bounds = Some(ContentBounds {
                min: rect.min,
                max: rect.max,
            });
        }
    }
}

/// Bounds of visible layers, frozen ink, and vector ink, in canvas pixels.
fn union_content_bounds<I>(
    layer_rects: I,
    frozen_ink: Option<&RgbaImage>,
    annotations: &[Annotation],
) -> Result<Option<ContentBounds>, DocumentError>
where
    I: IntoIterator<Item = AnnotationRect>,
{
    let mut bounds: Option<ContentBounds> = None;
    for rect in layer_rects {
        merge_content_rect(&mut bounds, rect);
    }
    if let Some(frozen) = frozen_ink
        && let Some(rect) = opaque_bounds(frozen)
    {
        merge_content_rect(&mut bounds, rect);
    }
    for annotation in annotations {
        if !annotation.is_ink() {
            continue;
        }
        let measured = annotation_bounds(annotation)
            .map_err(|err| DocumentError::AnnotationBounds(err.to_string()))?;
        if let Some(rect) = measured.and_then(annotation_rect) {
            merge_content_rect(&mut bounds, rect);
        }
    }
    Ok(bounds)
}

/// Turn a canvas-space content union into a canvas size and its signed offset.
///
/// The offset moves the top-left of the content to `[0, 0]`; a content union
/// that is wider or taller than [`MAX_IMAGE_DIM`] is rejected.
fn canvas_for_bounds(bounds: Option<ContentBounds>) -> Result<([u32; 2], [i32; 2]), DocumentError> {
    let Some(bounds) = bounds else {
        return Err(DocumentError::InvalidLayerGeometry);
    };
    let min_x = bounds.min[0].floor();
    let min_y = bounds.min[1].floor();
    let max_x = bounds.max[0].ceil();
    let max_y = bounds.max[1].ceil();
    let width = (max_x - min_x).round() as u32;
    let height = (max_y - min_y).round() as u32;
    if !in_dimension_bounds(width) || !in_dimension_bounds(height) {
        return Err(DocumentError::CanvasTooLarge { width, height });
    }
    Ok(([width, height], [(-min_x) as i32, (-min_y) as i32]))
}

/// Reject layer geometry the document cannot compose or hit-test.
fn validate_layer_rect(rect: AnnotationRect) -> Result<(), DocumentError> {
    if rect.is_empty()
        || !rect.min[0].is_finite()
        || !rect.min[1].is_finite()
        || !rect.max[0].is_finite()
        || !rect.max[1].is_finite()
    {
        return Err(DocumentError::InvalidLayerGeometry);
    }
    Ok(())
}

/// Bounds of the non-transparent pixels of an image, or `None` when it is
/// completely transparent.
fn opaque_bounds(image: &RgbaImage) -> Option<AnnotationRect> {
    let mut min = [u32::MAX; 2];
    let mut max = [0_u32; 2];
    let mut any = false;
    for (x, y, pixel) in image.enumerate_pixels() {
        if pixel[3] == 0 {
            continue;
        }
        any = true;
        min[0] = min[0].min(x);
        min[1] = min[1].min(y);
        max[0] = max[0].max(x + 1);
        max[1] = max[1].max(y + 1);
    }
    any.then(|| AnnotationRect {
        min: [min[0] as f32, min[1] as f32],
        max: [max[0] as f32, max[1] as f32],
    })
}

/// Convert a tiny-skia rectangle into a document rectangle.
fn annotation_rect(rect: tiny_skia::Rect) -> Option<AnnotationRect> {
    AnnotationRect::from_corners([rect.left(), rect.top()], [rect.right(), rect.bottom()])
}

/// Where an annotation lies relative to a crop region.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CropPlacement {
    Inside,
    Crossing,
    Outside,
}

fn crop_placement(
    bounds: tiny_skia::Rect,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
) -> CropPlacement {
    let left = x as f32;
    let top = y as f32;
    let right = (x + width) as f32;
    let bottom = (y + height) as f32;

    if bounds.right() <= left
        || bounds.left() >= right
        || bounds.bottom() <= top
        || bounds.top() >= bottom
    {
        return CropPlacement::Outside;
    }

    if bounds.left() >= left
        && bounds.top() >= top
        && bounds.right() <= right
        && bounds.bottom() <= bottom
    {
        CropPlacement::Inside
    } else {
        CropPlacement::Crossing
    }
}

/// Whether a spotlight covers at least one pixel centre inside the crop.
///
/// The dim uses the same half-open pixel rule, so a geometric sliver that keeps
/// no centre must not count as a spotlight the crop still holds.
fn spotlight_covers_crop(rect: AnnotationRect, x: u32, y: u32, width: u32, height: u32) -> bool {
    let left = x as f32;
    let top = y as f32;
    let right = (x + width) as f32;
    let bottom = (y + height) as f32;
    let x0 = ((rect.min[0] - 0.5).ceil()).clamp(left, right);
    let x1 = ((rect.max[0] - 0.5).ceil()).clamp(left, right);
    let y0 = ((rect.min[1] - 0.5).ceil()).clamp(top, bottom);
    let y1 = ((rect.max[1] - 0.5).ceil()).clamp(top, bottom);
    x1 > x0 && y1 > y0
}

/// Copy an image onto a canvas of `size`, shifted by the signed `offset`.
///
/// Parts of the image that land outside the new canvas are dropped, and the
/// transparent border stays transparent.
fn place_on_canvas(image: &RgbaImage, size: [u32; 2], offset: [i32; 2]) -> RgbaImage {
    let mut placed = RgbaImage::new(size[0], size[1]);
    imageops::replace(
        &mut placed,
        image,
        i64::from(offset[0]),
        i64::from(offset[1]),
    );
    placed
}

/// Shift every layer rect by a signed image offset.
fn shift_layers(layers: &mut [ImageLayer], dx: f32, dy: f32) {
    for layer in layers {
        layer.rect.shift([dx, dy]);
    }
}

/// Padding on each side and the resulting size for an annotation that leaves
/// the image. Left and top padding have priority when the cap is reached.
fn growth_padding(bounds: tiny_skia::Rect, width: u32, height: u32) -> ([u32; 2], [u32; 2]) {
    let min_x = bounds.left().min(0.0).floor();
    let min_y = bounds.top().min(0.0).floor();
    let max_x = bounds.right().max(width as f32).ceil();
    let max_y = bounds.bottom().max(height as f32).ceil();

    let capacity_x = MAX_IMAGE_DIM.saturating_sub(width);
    let left = ((-min_x).max(0.0) as u32).min(capacity_x);
    let right = ((max_x - width as f32).max(0.0) as u32).min(capacity_x - left);

    let capacity_y = MAX_IMAGE_DIM.saturating_sub(height);
    let top = ((-min_y).max(0.0) as u32).min(capacity_y);
    let bottom = ((max_y - height as f32).max(0.0) as u32).min(capacity_y - top);

    ([left, top], [width + left + right, height + top + bottom])
}

fn shift_annotations(annotations: &mut [Annotation], dx: f32, dy: f32) {
    for annotation in annotations {
        shift_annotation(annotation, [dx, dy]);
    }
}

fn shift_annotation(annotation: &mut Annotation, delta: [f32; 2]) {
    match annotation {
        Annotation::Arrow { start, end, .. } => {
            start[0] += delta[0];
            start[1] += delta[1];
            end[0] += delta[0];
            end[1] += delta[1];
        }
        Annotation::Highlight { points, .. } => {
            for point in points {
                point[0] += delta[0];
                point[1] += delta[1];
            }
        }
        Annotation::Text { position, .. } => {
            position[0] += delta[0];
            position[1] += delta[1];
        }
        Annotation::Rectangle { rect, .. }
        | Annotation::Ellipse { rect, .. }
        | Annotation::Blur { rect, .. }
        | Annotation::Spotlight { rect } => rect.shift(delta),
        Annotation::Callout { anchor, head, .. } => {
            anchor[0] += delta[0];
            anchor[1] += delta[1];
            head[0] += delta[0];
            head[1] += delta[1];
        }
    }
}

/// The rectangle as a tiny-skia rectangle, or `None` for a degenerate box.
fn rect_to_skia(rect: AnnotationRect) -> Option<tiny_skia::Rect> {
    tiny_skia::Rect::from_ltrb(rect.min[0], rect.min[1], rect.max[0], rect.max[1])
}

fn scale_annotations(annotations: &mut [Annotation], scale_x: f32, scale_y: f32) {
    // Stroke and font widths follow the mean axis scale. A blur strength follows
    // the geometric mean, which round-trips exactly, so alternating a
    // non-uniform resize cannot inflate it.
    let scale = (scale_x + scale_y) * 0.5;
    let effect_scale = (scale_x * scale_y).sqrt();
    for annotation in annotations {
        match annotation {
            Annotation::Arrow {
                start,
                end,
                stroke_width,
                ..
            } => {
                start[0] *= scale_x;
                start[1] *= scale_y;
                end[0] *= scale_x;
                end[1] *= scale_y;
                *stroke_width *= scale;
            }
            Annotation::Highlight {
                points,
                stroke_width,
                ..
            } => {
                for point in points {
                    point[0] *= scale_x;
                    point[1] *= scale_y;
                }
                *stroke_width *= scale;
            }
            Annotation::Text {
                position,
                font_size,
                ..
            } => {
                position[0] *= scale_x;
                position[1] *= scale_y;
                *font_size *= scale;
            }
            Annotation::Rectangle {
                rect, stroke_width, ..
            }
            | Annotation::Ellipse {
                rect, stroke_width, ..
            } => {
                rect.scale(scale_x, scale_y);
                *stroke_width *= scale;
            }
            Annotation::Callout {
                anchor,
                head,
                font_size,
                ..
            } => {
                anchor[0] *= scale_x;
                anchor[1] *= scale_y;
                head[0] *= scale_x;
                head[1] *= scale_y;
                *font_size *= scale;
            }
            Annotation::Blur { rect, strength } => {
                rect.scale(scale_x, scale_y);
                *strength *= effect_scale;
            }
            Annotation::Spotlight { rect } => rect.scale(scale_x, scale_y),
        }
    }
}

#[cfg(test)]
#[path = "document_tests.rs"]
mod tests;
