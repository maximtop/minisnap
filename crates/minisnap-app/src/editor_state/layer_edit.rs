use std::sync::Arc;

use image::RgbaImage;
use minisnap_core::document::{
    Annotation, AnnotationRect, AppliedEdit, DocumentError, EditCommand, LayerId, MAX_IMAGE_DIM,
};

use super::draft::{ActiveDraft, Corner, Grip, LayerGrip};
use super::tools::ToolKind;
use super::viewport::pan_after_growth;
use super::{EditorState, ViewportTransform};

/// Smallest shorter side a layer may keep while it is resized from a corner.
pub const MIN_LAYER_SIDE: f32 = 16.0;

/// Fewest layers at which the `Layers` panel, its toolbar toggle, and the
/// trailing history group appear.
pub(crate) const MIN_LAYERS_FOR_PANEL: usize = 2;

/// The annotation or image layer the editor keeps selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectedItem {
    /// Index into the document's annotations.
    Annotation(usize),
    /// Identity of an image layer.
    Layer(LayerId),
}

/// What the `Select` tool found under the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SelectTarget {
    /// A committed annotation and the part of it to drag.
    Annotation(usize, Grip),
    /// A visible image layer and the part of it to drag.
    Layer(LayerId, LayerGrip),
}

impl EditorState {
    /// What the `Select` tool acts on at `point`.
    ///
    /// Annotations come first, whatever their drawing order relative to the
    /// layers, so a label above a screenshot is picked before the screenshot.
    /// A miss falls back to the topmost visible layer under the pointer.
    ///
    /// `inside_image` tells whether the pointer is over the image. A body hit
    /// in the grey margin has no visible ink and falls through to the layers,
    /// while a corner handle reaches past the edge and still counts. Hover and
    /// press both use this check, so they never disagree about the target.
    pub(crate) fn select_for_select_tool(
        &self,
        point: [f32; 2],
        tolerance: f32,
        points_per_pixel: f32,
        inside_image: bool,
    ) -> Option<SelectTarget> {
        let annotation = self
            .target_at(point, tolerance, points_per_pixel)
            .filter(|(_, grip)| inside_image || *grip != Grip::Body)
            .map(|(index, grip)| SelectTarget::Annotation(index, grip));
        annotation.or_else(|| {
            self.layer_target_at(point, tolerance)
                .map(|(id, grip)| SelectTarget::Layer(id, grip))
        })
    }

    /// The visible layer under `point`, and the part of it to drag.
    ///
    /// The selected layer exposes its corner handles first; every other layer
    /// responds only to its body. Layers are tried top to bottom, so the
    /// topmost visible one wins.
    pub(crate) fn layer_target_at(
        &self,
        point: [f32; 2],
        tolerance: f32,
    ) -> Option<(LayerId, LayerGrip)> {
        if let Some(id) = self.selected_layer_id()
            && let Some(layer) = self.document.layer_by_id(id)
            && layer.visible
            && let Some(grip) = layer_corner_grip(layer.rect, point, tolerance)
        {
            return Some((id, grip));
        }

        self.document
            .layers()
            .iter()
            .rev()
            .find(|layer| layer.visible && layer.rect.contains(point))
            .map(|layer| (layer.id, LayerGrip::Body))
    }

    /// Arm a layer drag from `anchor`.
    pub fn begin_layer_drag(&mut self, id: LayerId, grip: LayerGrip, anchor: [f32; 2]) {
        let Some(original) = self.document.layer_by_id(id).map(|layer| layer.rect) else {
            return;
        };
        self.active_draft = Some(ActiveDraft::LayerDrag {
            id,
            original,
            preview: original,
            grip,
            anchor,
            travelled: false,
        });
    }

    /// Keep the armed layer drag alive once the pointer crossed the click
    /// distance, so a click never commits a move.
    pub fn mark_layer_drag_travelled(&mut self) {
        if let Some(ActiveDraft::LayerDrag { travelled, .. }) = self.active_draft.as_mut() {
            *travelled = true;
        }
    }

    /// Move or proportionally resize the live layer preview to follow `point`.
    pub fn update_layer_drag(&mut self, point: [f32; 2]) {
        let Some(ActiveDraft::LayerDrag {
            original,
            preview,
            grip,
            anchor,
            ..
        }) = self.active_draft.as_mut()
        else {
            return;
        };
        let delta = [point[0] - anchor[0], point[1] - anchor[1]];
        *preview = match grip {
            LayerGrip::Body => {
                let mut rect = *original;
                rect.shift(delta);
                rect
            }
            LayerGrip::Corner(corner) => {
                let grabbed = corner.point(*original);
                let grab = [anchor[0] - grabbed[0], anchor[1] - grabbed[1]];
                resized_layer_rect(*original, *corner, [point[0] - grab[0], point[1] - grab[1]])
            }
        };
    }

    /// Turn the live layer drag into one undoable transform.
    pub fn finish_layer_drag(&mut self) -> Result<bool, DocumentError> {
        let (id, original, preview) = match self.active_draft.take() {
            Some(ActiveDraft::LayerDrag {
                id,
                original,
                preview,
                ..
            }) => (id, original, preview),
            other => {
                self.active_draft = other;
                return Ok(false);
            }
        };
        if preview == original {
            return Ok(false);
        }
        self.apply_layer_edit(EditCommand::TransformLayer { id, rect: preview })?;
        self.selection = Some(SelectedItem::Layer(id));
        Ok(true)
    }

    /// Drop a live layer drag without committing it.
    pub fn cancel_layer_edit(&mut self) {
        if matches!(self.active_draft, Some(ActiveDraft::LayerDrag { .. })) {
            self.active_draft = None;
        }
    }

    /// Whether the armed layer drag has moved past egui's click distance.
    ///
    /// A press that has not travelled is still a selection click, so the canvas
    /// keeps painting the composite instead of falling back to the layers.
    pub fn is_layer_drag_travelled(&self) -> bool {
        matches!(
            self.active_draft,
            Some(ActiveDraft::LayerDrag {
                travelled: true,
                ..
            })
        )
    }

    /// Whether a live drag has moved this layer past egui's click distance.
    ///
    /// A transformed layer paints its device-capped source texture over the
    /// fractional rectangle until the drag commits.
    pub fn is_layer_transforming(&self, id: LayerId) -> bool {
        matches!(
            &self.active_draft,
            Some(ActiveDraft::LayerDrag {
                id: drag_id,
                travelled: true,
                ..
            }) if *drag_id == id
        )
    }

    /// Rectangle a layer paints at, including a live drag preview.
    pub fn displayed_layer_rect(&self, id: LayerId) -> Option<AnnotationRect> {
        if let Some(ActiveDraft::LayerDrag {
            id: drag_id,
            preview,
            ..
        }) = &self.active_draft
            && *drag_id == id
        {
            return Some(*preview);
        }
        self.document.layer_by_id(id).map(|layer| layer.rect)
    }

    /// Add a clipboard image as a new top layer, centred in the viewport.
    ///
    /// The paste cancels any live draft, selects the new layer, and switches to
    /// the `Select` tool, so the pasted image can be moved straight away.
    pub fn paste_clipboard_image(&mut self, image: RgbaImage) -> Result<(), DocumentError> {
        if image.width() == 0 || image.height() == 0 {
            return Ok(());
        }
        // A label typed while the clipboard read ran is committed as its own
        // edit before the draft is cleared.
        self.commit_open_text();
        self.interrupt_canvas_gesture();
        self.active_draft = None;

        let centre = self.viewport_centre_image();
        let size = [image.width() as f32, image.height() as f32];
        // Snap the top-left corner, not both edges, so a viewport centre on a
        // half pixel cannot round a full-width image one pixel past the limit.
        let min = [
            (centre[0] - size[0] * 0.5).round(),
            (centre[1] - size[1] * 0.5).round(),
        ];
        let rect = AnnotationRect {
            min,
            max: [min[0] + size[0], min[1] + size[1]],
        };
        let name = self.document.next_layer_name();
        if let Err(err) = self.apply_layer_edit(EditCommand::AddLayer {
            pixels: Arc::new(image),
            rect,
            name,
        }) {
            self.set_status(err.to_string(), true);
            return Err(err);
        }

        if let Some(id) = self.document.layers().last().map(|layer| layer.id) {
            self.select_layer(id);
        }
        // A paste always leaves at least two layers, so it opens the panel even
        // when the user collapsed it before.
        self.layers_panel_open = true;
        Ok(())
    }

    /// Select a layer and switch to the `Select` tool.
    ///
    /// The tool switch clears any annotation selection, so it has to happen
    /// before the layer selection is stored.
    pub fn select_layer(&mut self, id: LayerId) {
        if self.document.layer_by_id(id).is_none() {
            self.selection = None;
            return;
        }
        self.select_tool(ToolKind::Select);
        self.selection = Some(SelectedItem::Layer(id));
    }

    /// Show or hide one layer, clearing its selection when it hides.
    pub fn toggle_layer_visibility(&mut self, id: LayerId) -> Result<(), DocumentError> {
        let Some(layer) = self.document.layer_by_id(id) else {
            return Err(DocumentError::InvalidLayerId { id });
        };
        let visible = !layer.visible;
        self.apply_layer_edit(EditCommand::SetLayerVisibility { id, visible })?;
        if !visible && self.selected_layer_id() == Some(id) {
            self.selection = None;
        }
        Ok(())
    }

    /// Remove one layer, clearing its selection and hiding the panel at one.
    pub fn remove_layer(&mut self, id: LayerId) -> Result<(), DocumentError> {
        let previous_layers = self.document.layers().len();
        self.apply_layer_edit(EditCommand::RemoveLayer { id })?;
        if self.selected_layer_id() == Some(id) {
            self.selection = None;
        }
        self.sync_layers_panel_after_layer_count_change(previous_layers);
        Ok(())
    }

    /// Move one layer to `to_index` in the stack and select it.
    ///
    /// One call is one undoable edit; dropping a layer where it already is
    /// still selects it but records no history.
    pub fn reorder_layer(&mut self, id: LayerId, to_index: usize) -> Result<(), DocumentError> {
        if self.document.layer_index(id).is_none() {
            return Ok(());
        }
        self.apply_layer_edit(EditCommand::ReorderLayer { id, to_index })?;
        self.select_layer(id);
        Ok(())
    }

    /// Apply one layer edit and keep the viewport steady through a canvas refit.
    pub(super) fn apply_layer_edit(
        &mut self,
        cmd: EditCommand,
    ) -> Result<AppliedEdit, DocumentError> {
        let old = [self.document.width(), self.document.height()];
        let edit = self.document.apply(cmd)?;
        let new = [self.document.width(), self.document.height()];
        if edit.size_changed || edit.offset != [0, 0] {
            self.pan = pan_after_growth(
                self.pan,
                old,
                new,
                edit.offset,
                self.view_points_per_pixel(),
            );
        }
        if edit.size_changed {
            self.refresh_resize_after_size_change(old, new);
        }
        if edit.texture_changed {
            self.texture_revision += 1;
            self.protect_pending_effect();
        }
        Ok(edit)
    }

    /// Record the size of the canvas the editor drew last.
    pub fn set_last_canvas_size(&mut self, size: [f32; 2]) {
        self.last_canvas_size = size;
    }

    /// Whether the document has a pixel effect or frozen ink above its layers.
    pub fn needs_composite_texture(&self) -> bool {
        self.document.frozen_ink.is_some()
            || self
                .document
                .annotations
                .iter()
                .any(Annotation::is_pixel_effect)
    }

    /// Update the panel after an edit that may add or remove layers.
    ///
    /// Only the transition from one layer to two opens it; a user-collapsed
    /// panel stays collapsed while two or more layers remain.
    pub(super) fn sync_layers_panel_after_layer_count_change(&mut self, previous_count: usize) {
        let count = self.document.layers().len();
        if count < MIN_LAYERS_FOR_PANEL {
            self.layers_panel_open = false;
        } else if previous_count < MIN_LAYERS_FOR_PANEL {
            self.layers_panel_open = true;
        }
    }

    /// Image-space point at the centre of the canvas the editor drew last.
    fn viewport_centre_image(&self) -> [f32; 2] {
        let canvas = if self.last_canvas_size[0] > 0.0 && self.last_canvas_size[1] > 0.0 {
            self.last_canvas_size
        } else {
            [self.document.width() as f32, self.document.height() as f32]
        };
        let transform = ViewportTransform::new(
            [0.0, 0.0],
            canvas,
            [self.document.width(), self.document.height()],
            self.zoom,
            self.pan,
            self.window_scale_factor,
        );
        transform.screen_to_image([canvas[0] * 0.5, canvas[1] * 0.5])
    }
}

/// The corner handle of a layer under `point`.
fn layer_corner_grip(rect: AnnotationRect, point: [f32; 2], tolerance: f32) -> Option<LayerGrip> {
    Corner::hit(rect, point, tolerance).map(LayerGrip::Corner)
}

/// A layer resized from `corner` around its opposite corner, keeping its aspect
/// ratio.
///
/// The shorter side never drops below [`MIN_LAYER_SIDE`] and the longer side
/// never grows past [`MAX_IMAGE_DIM`]. The layer already smaller than the
/// minimum may keep its size but not shrink further.
fn resized_layer_rect(
    original: AnnotationRect,
    corner: Corner,
    target: [f32; 2],
) -> AnnotationRect {
    let fixed = corner.opposite().point(original);
    let width = original.width().max(f32::EPSILON);
    let height = original.height().max(f32::EPSILON);
    let (x_direction, y_direction) = match corner {
        Corner::TopLeft => (-1.0, -1.0),
        Corner::TopRight => (1.0, -1.0),
        Corner::BottomLeft => (-1.0, 1.0),
        Corner::BottomRight => (1.0, 1.0),
    };
    // Project onto the handle's outward direction: dragging past the opposite
    // corner yields a negative projection and must stay at the minimum instead
    // of growing the layer again.
    let scale_x = ((target[0] - fixed[0]) * x_direction).max(0.0) / width;
    let scale_y = ((target[1] - fixed[1]) * y_direction).max(0.0) / height;
    let mut scale = if (scale_x - 1.0).abs() >= (scale_y - 1.0).abs() {
        scale_x
    } else {
        scale_y
    };

    let shorter = width.min(height);
    let min_scale = if shorter > 0.0 {
        (MIN_LAYER_SIDE / shorter).min(1.0)
    } else {
        1.0
    };
    let max_scale = (MAX_IMAGE_DIM as f32 / width).min(MAX_IMAGE_DIM as f32 / height);
    scale = scale.clamp(min_scale, max_scale);

    let new_width = width * scale;
    let new_height = height * scale;
    let min = [
        if x_direction > 0.0 {
            fixed[0]
        } else {
            fixed[0] - new_width
        },
        if y_direction > 0.0 {
            fixed[1]
        } else {
            fixed[1] - new_height
        },
    ];
    AnnotationRect {
        min,
        max: [min[0] + new_width, min[1] + new_height],
    }
}

#[cfg(test)]
#[path = "layer_edit_tests.rs"]
mod tests;
