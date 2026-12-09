mod canvas;
mod crop;
mod history;
mod layers;

use std::collections::HashSet;
use std::sync::Arc;

use image::RgbaImage;

use crate::render::annotation_bounds;

use canvas::{
    ContentBounds, canvas_for_bounds, growth_padding, place_on_canvas, scale_annotations,
    shift_annotations, shift_layers,
};
use history::UndoSnapshot;

pub use crate::resample::resample_image;
pub use history::HistoryStep;
pub use layers::{ImageLayer, LayerId};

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
}

impl ImageDocument {
    /// Apply one edit and report whether it changed the size, the canvas
    /// offset, or the pixels the editor draws as its texture.
    pub fn apply(&mut self, cmd: EditCommand) -> Result<AppliedEdit, DocumentError> {
        let old_size = self.canvas_size;
        let applied = match cmd {
            EditCommand::AddAnnotation(annotation) => Some(self.add_annotation(annotation)?),
            EditCommand::UpdateAnnotation { index, annotation } => {
                Some((self.update_annotation(index, annotation)?, [0, 0]))
            }
            EditCommand::RemoveAnnotation { index } => {
                Some((self.remove_annotation(index)?, [0, 0]))
            }
            EditCommand::AddLayer { pixels, rect, name } => self
                .add_layer(pixels, rect, name)?
                .map(|offset| (true, offset)),
            EditCommand::TransformLayer { id, rect } => {
                self.transform_layer(id, rect)?.map(|offset| (true, offset))
            }
            EditCommand::SetLayerVisibility { id, visible } => self
                .set_layer_visibility(id, visible)?
                .map(|offset| (true, offset)),
            EditCommand::ReorderLayer { id, to_index } => self
                .reorder_layer(id, to_index)?
                .map(|offset| (true, offset)),
            EditCommand::RemoveLayer { id } => self.remove_layer(id)?.map(|offset| (true, offset)),
            EditCommand::Crop(rect) => {
                self.apply_crop(rect)?;
                Some((true, [0, 0]))
            }
            EditCommand::Resize(spec) => {
                self.apply_resize(spec)?;
                Some((true, [0, 0]))
            }
        };
        let Some((texture_changed, offset)) = applied else {
            return Ok(AppliedEdit {
                size_changed: false,
                texture_changed: false,
                offset: [0, 0],
            });
        };

        self.redo_stack.clear();
        let new_size = self.canvas_size;
        Ok(AppliedEdit {
            size_changed: new_size != old_size,
            texture_changed: texture_changed || new_size != old_size,
            offset,
        })
    }

    /// Append an annotation, growing the canvas when its ink crosses an edge.
    fn add_annotation(
        &mut self,
        annotation: Annotation,
    ) -> Result<(bool, [i32; 2]), DocumentError> {
        validate_annotation(&annotation)?;
        let old_size = self.canvas_size;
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
        let mut offset = [0, 0];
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
                    shift_annotations(&mut self.annotations, padding[0] as f32, padding[1] as f32);
                    offset = delta;
                }
                Ok((new != old_size || effect_changed, offset))
            }
            None => {
                self.push_annotation_snapshot();
                self.annotations.push(annotation);
                Ok((effect_changed, [0, 0]))
            }
        }
    }

    /// Replace the annotation at `index` with `annotation`.
    fn update_annotation(
        &mut self,
        index: usize,
        annotation: Annotation,
    ) -> Result<bool, DocumentError> {
        if index >= self.annotations.len() {
            return Err(DocumentError::InvalidAnnotationIndex { index });
        }
        validate_annotation(&annotation)?;
        // The replacement is the only item that can affect the sequence.
        let effect_changed = one_effect_changed(&self.annotations[index], &annotation);
        self.push_annotation_snapshot();
        self.annotations[index] = annotation;
        Ok(effect_changed)
    }

    /// Remove the annotation at `index`.
    fn remove_annotation(&mut self, index: usize) -> Result<bool, DocumentError> {
        if index >= self.annotations.len() {
            return Err(DocumentError::InvalidAnnotationIndex { index });
        }
        // Only the removed item can change the ordered effect sequence.
        let effect_changed = self.annotations[index].is_pixel_effect();
        self.push_annotation_snapshot();
        self.annotations.remove(index);
        Ok(effect_changed)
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

    /// Record the stack, run `mutate`, and refit the canvas to `bounds`.
    fn commit_layer_refit(
        &mut self,
        bounds: Option<ContentBounds>,
        mutate: impl FnOnce(&mut Self),
    ) -> Result<[i32; 2], DocumentError> {
        let (new_size, delta) = canvas_for_bounds(bounds)?;
        self.push_structural_snapshot(delta, true);
        mutate(self);
        self.apply_refit(new_size, delta);
        Ok(delta)
    }

    /// Resize the canvas and scale every layer, annotation, and the frozen ink.
    fn apply_resize(&mut self, spec: ResizeSpec) -> Result<(), DocumentError> {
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
            self.frozen_ink = Some(Arc::new(resample_image(frozen, spec.width, spec.height)));
        }
        scale_annotations(&mut self.annotations, scale_x, scale_y);
        Ok(())
    }
}

fn one_effect_changed(before: &Annotation, after: &Annotation) -> bool {
    match (before.is_pixel_effect(), after.is_pixel_effect()) {
        (true, true) => before != after,
        (false, false) => false,
        (true, false) | (false, true) => true,
    }
}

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

#[cfg(test)]
#[path = "test_helpers.rs"]
mod test_helpers;

#[cfg(test)]
#[path = "document_tests.rs"]
mod tests;
