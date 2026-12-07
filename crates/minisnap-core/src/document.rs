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

/// One annotation on the base image.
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
    #[error("could not measure the annotation: {0}")]
    AnnotationBounds(String),
    #[error("could not render the cropped annotations: {0}")]
    RenderAnnotations(String),
}

#[derive(Clone)]
enum UndoSnapshot {
    /// Only annotations changed; the pixel buffer is shared with the live document.
    Annotations(Vec<Annotation>),
    /// The image gained transparent padding for an annotation. No pixels are
    /// copied; the snapshot keeps the annotations of the state it restores.
    Growth {
        before_size: [u32; 2],
        after_size: [u32; 2],
        padding: [u32; 2],
        annotations: Vec<Annotation>,
    },
    /// The pixel buffer changed, so the whole document has to be restored.
    Full {
        base_image: RgbaImage,
        /// Ink frozen by an earlier crop, full-size and transparent elsewhere.
        frozen_ink: Option<RgbaImage>,
        annotations: Vec<Annotation>,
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
    /// The base image changed without an annotation-growth offset. The editor
    /// refreshes its crop draft and Resize popover when the size changed.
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
    /// the base image, the frozen ink layer, or the ordered effect sequence.
    pub texture_changed: bool,
    /// `[left, top]` padding added by annotation growth, otherwise `[0, 0]`.
    pub offset: [u32; 2],
}

/// Image pixels plus annotations and undo/redo history.
pub struct ImageDocument {
    pub base_image: RgbaImage,
    /// Vector ink frozen into pixels by an earlier crop.
    ///
    /// The layer is full-size and transparent outside the frozen ink, so the
    /// screenshot base can carry pixel effects without blurring that ink.
    pub frozen_ink: Option<RgbaImage>,
    pub annotations: Vec<Annotation>,
    undo_stack: Vec<UndoSnapshot>,
    redo_stack: Vec<UndoSnapshot>,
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
    let premultiplied: ImageBuffer<Rgba<u16>, Vec<u16>> =
        ImageBuffer::from_fn(image.width(), image.height(), |x, y| {
            let [red, green, blue, alpha] = image.get_pixel(x, y).0;
            let alpha = u16::from(alpha) * CHANNEL_8_TO_16_FACTOR;
            Rgba([
                premultiply_channel(red, alpha),
                premultiply_channel(green, alpha),
                premultiply_channel(blue, alpha),
                alpha,
            ])
        });

    let resized = imageops::resize(&premultiplied, width, height, FilterType::Lanczos3);

    RgbaImage::from_fn(width, height, |x, y| {
        let [red, green, blue, alpha] = resized.get_pixel(x, y).0;
        Rgba([
            unpremultiply_channel(red, alpha),
            unpremultiply_channel(green, alpha),
            unpremultiply_channel(blue, alpha),
            unpremultiply_alpha(alpha),
        ])
    })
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
        Self {
            base_image: image,
            frozen_ink: None,
            annotations: Vec::new(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }

    pub fn width(&self) -> u32 {
        self.base_image.width()
    }

    pub fn height(&self) -> u32 {
        self.base_image.height()
    }

    /// Copy the pixels and annotations without the undo or redo history.
    ///
    /// A worker that copies, saves, or uploads uses this as its input, so it
    /// sees the same pixel buffers the editor shows.
    pub fn snapshot_without_history(&self) -> Self {
        Self {
            base_image: self.base_image.clone(),
            frozen_ink: self.frozen_ink.clone(),
            annotations: self.annotations.clone(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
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

    /// Apply one edit and report whether it changed the size, the padding, or
    /// the pixels the editor draws as its texture.
    pub fn apply(&mut self, cmd: EditCommand) -> Result<AppliedEdit, DocumentError> {
        let old_size = [self.width(), self.height()];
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
                let old = old_size;
                let (padding, new) = match bounds {
                    Some(bounds) => growth_padding(bounds, old[0], old[1]),
                    None => ([0, 0], old),
                };

                if new == old {
                    self.push_annotation_snapshot();
                    self.annotations.push(annotation);
                } else {
                    let before_annotations = self.annotations.clone();
                    self.base_image = padded_image(&self.base_image, new, padding);
                    if let Some(frozen) = self.frozen_ink.as_ref() {
                        self.frozen_ink = Some(padded_image(frozen, new, padding));
                    }
                    self.annotations.push(annotation);
                    shift_annotations(&mut self.annotations, padding[0] as f32, padding[1] as f32);
                    self.undo_stack.push(UndoSnapshot::Growth {
                        before_size: old,
                        after_size: new,
                        padding,
                        annotations: before_annotations,
                    });
                    offset = padding;
                }
                new != old || effect_changed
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
            EditCommand::Crop(rect) => {
                let (x, y, width, height) = self.clamped_crop(rect)?;
                let crop = self.plan_crop(x, y, width, height)?;

                let mut cropped_base = if crop.blur_prefix.is_empty() {
                    imageops::crop_imm(&self.base_image, x, y, width, height).to_image()
                } else {
                    // The blur prefix runs on the screenshot before the crop, so
                    // its kernel keeps the neighbourhood outside the new edge.
                    // Only the crop rect plus the kernel reach has to be blurred.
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
                    let sub_image = imageops::crop_imm(
                        &self.base_image,
                        source_x,
                        source_y,
                        source_width,
                        source_height,
                    )
                    .to_image();
                    let mut prefix = crop.blur_prefix;
                    shift_annotations(&mut prefix, -(source_x as f32), -(source_y as f32));
                    let blurred = crate::effects::apply_effects(&sub_image, &prefix);
                    imageops::crop_imm(&blurred, x - source_x, y - source_y, width, height)
                        .to_image()
                };
                if crop.bake_full_dim {
                    crate::effects::dim_image(&mut cropped_base);
                }

                let mut frozen = self
                    .frozen_ink
                    .as_ref()
                    .map(|layer| imageops::crop_imm(layer, x, y, width, height).to_image());
                if !crop.baked_ink.is_empty() {
                    let mut baked = crop.baked_ink;
                    shift_annotations(&mut baked, -(x as f32), -(y as f32));
                    let layer = bake_ink_layer(&baked, width, height)
                        .map_err(|err| DocumentError::RenderAnnotations(err.to_string()))?;
                    match frozen.as_mut() {
                        Some(base) => crate::effects::composite_over(base, &layer),
                        None => frozen = Some(layer),
                    }
                }

                let old_image = std::mem::replace(&mut self.base_image, cropped_base);
                let old_frozen = std::mem::replace(&mut self.frozen_ink, frozen);
                let old_annotations = std::mem::replace(&mut self.annotations, crop.kept);
                self.undo_stack.push(UndoSnapshot::Full {
                    base_image: old_image,
                    frozen_ink: old_frozen,
                    annotations: old_annotations,
                });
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
                let old_image = std::mem::replace(&mut self.base_image, RgbaImage::new(0, 0));
                let old_frozen = std::mem::take(&mut self.frozen_ink);
                let old_annotations = self.annotations.clone();
                self.base_image = resample_image(&old_image, spec.width, spec.height);
                self.frozen_ink = old_frozen
                    .as_ref()
                    .map(|layer| resample_image(layer, spec.width, spec.height));
                scale_annotations(&mut self.annotations, scale_x, scale_y);
                self.undo_stack.push(UndoSnapshot::Full {
                    base_image: old_image,
                    frozen_ink: old_frozen,
                    annotations: old_annotations,
                });
                true
            }
        };

        self.redo_stack.clear();
        let new_size = [self.width(), self.height()];
        Ok(AppliedEdit {
            size_changed: new_size != old_size,
            texture_changed: texture_changed || new_size != old_size,
            offset,
        })
    }

    /// Undo one edit and report what the step changed in the document.
    pub fn undo(&mut self) -> HistoryStep {
        let Some(previous) = self.undo_stack.pop() else {
            return HistoryStep::Empty;
        };

        match previous {
            UndoSnapshot::Growth {
                before_size,
                after_size,
                padding,
                annotations,
            } => {
                let current = std::mem::replace(&mut self.annotations, annotations);
                self.base_image = imageops::crop_imm(
                    &self.base_image,
                    padding[0],
                    padding[1],
                    before_size[0],
                    before_size[1],
                )
                .to_image();
                if let Some(frozen) = self.frozen_ink.as_ref() {
                    self.frozen_ink = Some(
                        imageops::crop_imm(
                            frozen,
                            padding[0],
                            padding[1],
                            before_size[0],
                            before_size[1],
                        )
                        .to_image(),
                    );
                }
                self.redo_stack.push(UndoSnapshot::Growth {
                    before_size,
                    after_size,
                    padding,
                    annotations: current,
                });
                HistoryStep::Shifted {
                    offset: [-(padding[0] as i32), -(padding[1] as i32)],
                }
            }
            other => {
                let (current, step) = self.swap_plain(other);
                self.redo_stack.push(current);
                step
            }
        }
    }

    /// Redo one edit and report what the step changed in the document.
    pub fn redo(&mut self) -> HistoryStep {
        let Some(next) = self.redo_stack.pop() else {
            return HistoryStep::Empty;
        };

        match next {
            UndoSnapshot::Growth {
                before_size,
                after_size,
                padding,
                annotations,
            } => {
                let current = std::mem::replace(&mut self.annotations, annotations);
                self.base_image = padded_image(&self.base_image, after_size, padding);
                if let Some(frozen) = self.frozen_ink.as_ref() {
                    self.frozen_ink = Some(padded_image(frozen, after_size, padding));
                }
                self.undo_stack.push(UndoSnapshot::Growth {
                    before_size,
                    after_size,
                    padding,
                    annotations: current,
                });
                HistoryStep::Shifted {
                    offset: [padding[0] as i32, padding[1] as i32],
                }
            }
            other => {
                let (current, step) = self.swap_plain(other);
                self.undo_stack.push(current);
                step
            }
        }
    }

    /// Swap an annotation or full snapshot with the live state and report the
    /// step the swap makes.
    fn swap_plain(&mut self, snapshot: UndoSnapshot) -> (UndoSnapshot, HistoryStep) {
        match snapshot {
            UndoSnapshot::Annotations(annotations) => {
                let effects_changed =
                    effect_signature(&annotations) != effect_signature(&self.annotations);
                (
                    UndoSnapshot::Annotations(std::mem::replace(
                        &mut self.annotations,
                        annotations,
                    )),
                    if effects_changed {
                        HistoryStep::Effects
                    } else {
                        HistoryStep::Annotations
                    },
                )
            }
            UndoSnapshot::Full {
                base_image,
                frozen_ink,
                annotations,
            } => (
                UndoSnapshot::Full {
                    base_image: std::mem::replace(&mut self.base_image, base_image),
                    frozen_ink: std::mem::replace(&mut self.frozen_ink, frozen_ink),
                    annotations: std::mem::replace(&mut self.annotations, annotations),
                },
                HistoryStep::Stationary,
            ),
            // Callers match `Growth` before swapping, so this step is unused.
            UndoSnapshot::Growth { .. } => (snapshot, HistoryStep::Stationary),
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

/// Copy an image onto transparent padding at `[left, top]`.
fn padded_image(image: &RgbaImage, size: [u32; 2], padding: [u32; 2]) -> RgbaImage {
    let mut grown = RgbaImage::new(size[0], size[1]);
    imageops::replace(
        &mut grown,
        image,
        i64::from(padding[0]),
        i64::from(padding[1]),
    );
    grown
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
