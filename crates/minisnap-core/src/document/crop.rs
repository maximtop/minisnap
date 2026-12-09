use std::sync::Arc;

use image::imageops;
use tiny_skia::Rect;

use crate::effects::{apply_effects, blur_prefix_reach, composite_over, dim_image};
use crate::render::{annotation_bounds, bake_ink_layer, compose_layers_region, layer_fills_canvas};

use super::canvas::{shift_annotation, shift_annotations};
use super::{
    Annotation, AnnotationRect, CropRect, DocumentError, ImageDocument, ImageLayer, LayerId,
};

impl ImageDocument {
    /// Crop the document to `rect`, keeping its covered annotations.
    pub(super) fn apply_crop(&mut self, rect: CropRect) -> Result<(), DocumentError> {
        let (x, y, width, height) = self.clamped_crop(rect)?;
        let crop = self.plan_crop(x, y, width, height)?;
        // The blur prefix runs on the screenshot before the crop, so its kernel
        // keeps the neighbourhood outside the new edge. Only the crop rect plus
        // the kernel reach has to be composed.
        let reach = blur_prefix_reach(&crop.blur_prefix);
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
        // A single native layer already is the canvas, so crop its buffer
        // directly; other layers are composed over the region alone.
        let composed = match self.native_single_layer() {
            Some(layer) => imageops::crop_imm(
                layer.pixels.as_ref(),
                source_x,
                source_y,
                source_width,
                source_height,
            )
            .to_image(),
            None => compose_layers_region(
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
            let blurred = apply_effects(&composed, &prefix);
            imageops::crop_imm(&blurred, x - source_x, y - source_y, width, height).to_image()
        };
        if crop.bake_full_dim {
            dim_image(&mut cropped_base);
        }

        let mut frozen = self
            .frozen_ink
            .as_deref()
            .map(|layer| Arc::new(imageops::crop_imm(layer, x, y, width, height).to_image()));
        if !crop.baked_ink.is_empty() {
            let mut baked = crop.baked_ink;
            shift_annotations(&mut baked, -(x as f32), -(y as f32));
            let layer = bake_ink_layer(&baked, width, height)
                .map_err(|err| DocumentError::RenderAnnotations(err.to_string()))?;
            match frozen.as_mut() {
                Some(base) => {
                    let mut composed = (**base).clone();
                    composite_over(&mut composed, &layer);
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
        Ok(())
    }

    /// The visible layer when it alone fills the canvas at native resolution.
    fn native_single_layer(&self) -> Option<&ImageLayer> {
        let mut visible = self.layers.iter().filter(|layer| layer.visible);
        match (visible.next(), visible.next()) {
            (Some(layer), None) if layer_fills_canvas(layer, self.canvas_size) => Some(layer),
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
        let crop_rect = Rect::from_xywh(x as f32, y as f32, width as f32, height as f32);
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

/// The rectangle as a tiny-skia rectangle, or `None` for a degenerate box.
fn rect_to_skia(rect: AnnotationRect) -> Option<Rect> {
    Rect::from_ltrb(rect.min[0], rect.min[1], rect.max[0], rect.max[1])
}

#[cfg(test)]
#[path = "crop_tests.rs"]
mod tests;
