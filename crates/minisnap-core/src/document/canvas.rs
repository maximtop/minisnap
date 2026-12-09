use image::{RgbaImage, imageops};

use crate::render::annotation_bounds;

use super::{Annotation, AnnotationRect, MAX_IMAGE_DIM, in_dimension_bounds};

/// Union of the bounds of every visible piece of content, in canvas pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ContentBounds {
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
pub(super) fn union_content_bounds<I>(
    layer_rects: I,
    frozen_ink: Option<&RgbaImage>,
    annotations: &[Annotation],
) -> Result<Option<ContentBounds>, super::DocumentError>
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
            .map_err(|err| super::DocumentError::AnnotationBounds(err.to_string()))?;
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
pub(super) fn canvas_for_bounds(
    bounds: Option<ContentBounds>,
) -> Result<([u32; 2], [i32; 2]), super::DocumentError> {
    let Some(bounds) = bounds else {
        return Err(super::DocumentError::InvalidLayerGeometry);
    };
    let min_x = bounds.min[0].floor();
    let min_y = bounds.min[1].floor();
    let max_x = bounds.max[0].ceil();
    let max_y = bounds.max[1].ceil();
    let width = (max_x - min_x).round() as u32;
    let height = (max_y - min_y).round() as u32;
    if !in_dimension_bounds(width) || !in_dimension_bounds(height) {
        return Err(super::DocumentError::CanvasTooLarge { width, height });
    }
    Ok(([width, height], [(-min_x) as i32, (-min_y) as i32]))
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

/// Copy an image onto a canvas of `size`, shifted by the signed `offset`.
///
/// Parts of the image that land outside the new canvas are dropped, and the
/// transparent border stays transparent.
pub(super) fn place_on_canvas(image: &RgbaImage, size: [u32; 2], offset: [i32; 2]) -> RgbaImage {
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
pub(super) fn shift_layers(layers: &mut [super::ImageLayer], dx: f32, dy: f32) {
    for layer in layers {
        layer.rect.shift([dx, dy]);
    }
}

/// Padding on each side and the resulting size for an annotation that leaves
/// the image. Left and top padding have priority when the cap is reached.
pub(super) fn growth_padding(
    bounds: tiny_skia::Rect,
    width: u32,
    height: u32,
) -> ([u32; 2], [u32; 2]) {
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

/// Shift every annotation by a signed image offset.
pub(super) fn shift_annotations(annotations: &mut [Annotation], dx: f32, dy: f32) {
    for annotation in annotations {
        shift_annotation(annotation, [dx, dy]);
    }
}

/// Shift one annotation by a signed image offset.
pub(super) fn shift_annotation(annotation: &mut Annotation, delta: [f32; 2]) {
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

/// Scale every annotation field by its independent axis scale.
pub(super) fn scale_annotations(annotations: &mut [Annotation], scale_x: f32, scale_y: f32) {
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
#[path = "canvas_tests.rs"]
mod tests;
