use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use image::RgbaImage;

use super::canvas::union_content_bounds;
use super::{AnnotationRect, DocumentError, ImageDocument, validate_layer_rect};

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

impl ImageDocument {
    /// Append a layer on top of the stack and refit the canvas around it.
    pub(super) fn add_layer(
        &mut self,
        pixels: Arc<RgbaImage>,
        rect: AnnotationRect,
        name: String,
    ) -> Result<Option<[i32; 2]>, DocumentError> {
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
        let delta = self.commit_layer_refit(bounds, |doc| {
            doc.next_layer_number += 1;
            doc.layers.push(ImageLayer {
                id: LayerId::next(),
                pixels,
                rect,
                visible: true,
                name,
            });
        })?;
        Ok(Some(delta))
    }

    /// Move or scale one layer and refit the canvas around the new bounds.
    pub(super) fn transform_layer(
        &mut self,
        id: LayerId,
        rect: AnnotationRect,
    ) -> Result<Option<[i32; 2]>, DocumentError> {
        let Some(index) = self.layer_index(id) else {
            return Err(DocumentError::InvalidLayerId { id });
        };
        validate_layer_rect(rect)?;
        if self.layers[index].rect == rect {
            return Ok(None);
        }
        let bounds = union_content_bounds(
            self.layers
                .iter()
                .filter(|layer| layer.visible)
                .map(|layer| if layer.id == id { rect } else { layer.rect }),
            self.frozen_ink.as_deref(),
            &self.annotations,
        )?;
        let delta = self.commit_layer_refit(bounds, |doc| doc.layers[index].rect = rect)?;
        Ok(Some(delta))
    }

    /// Show or hide one layer and refit the canvas around the visible bounds.
    pub(super) fn set_layer_visibility(
        &mut self,
        id: LayerId,
        visible: bool,
    ) -> Result<Option<[i32; 2]>, DocumentError> {
        let Some(index) = self.layer_index(id) else {
            return Err(DocumentError::InvalidLayerId { id });
        };
        if self.layers[index].visible == visible {
            return Ok(None);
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
        let delta = self.commit_layer_refit(bounds, |doc| doc.layers[index].visible = visible)?;
        Ok(Some(delta))
    }

    /// Move one layer to a new stack index; the last index is the top.
    pub(super) fn reorder_layer(
        &mut self,
        id: LayerId,
        to_index: usize,
    ) -> Result<Option<[i32; 2]>, DocumentError> {
        let Some(index) = self.layer_index(id) else {
            return Err(DocumentError::InvalidLayerId { id });
        };
        let last = self.layers.len().saturating_sub(1);
        let to_index = to_index.min(last);
        if to_index == index {
            return Ok(None);
        }
        self.push_structural_snapshot([0, 0], false);
        let layer = self.layers.remove(index);
        self.layers.insert(to_index, layer);
        Ok(Some([0, 0]))
    }

    /// Remove one layer and refit the canvas around the remaining bounds.
    pub(super) fn remove_layer(&mut self, id: LayerId) -> Result<Option<[i32; 2]>, DocumentError> {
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
        let delta = self.commit_layer_refit(bounds, |doc| {
            doc.layers.remove(index);
        })?;
        Ok(Some(delta))
    }
}

#[cfg(test)]
#[path = "layers_tests.rs"]
mod tests;
