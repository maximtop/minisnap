use minisnap_core::document::{
    Annotation, AnnotationRect, DocumentError, EditCommand, effect_ordinal,
};
use minisnap_core::render::{
    arrow_is_drawable, hit_test_annotations, measure_text_box, rotate_about,
};

use super::draft::{
    ActiveDraft, Corner, Grip, TextDraft, TextEdit, TextPlacement, annotation_rect,
    box_corner_grip, point_distance, snap_to_45, square_target,
};
use super::tools::TEXT_ROTATION_SNAP_DEGREES;
use super::{EditorState, SelectedItem, TEXT_ROTATION_HANDLE_OFFSET_POINTS};

impl EditorState {
    /// Image-space position of a text label's rotation handle.
    ///
    /// The handle sits above the unrotated top edge centre and turns with the
    /// label around the box centre.
    pub fn text_rotation_handle(
        annotation: &Annotation,
        points_per_pixel: f32,
    ) -> Option<[f32; 2]> {
        let Annotation::Text {
            position,
            content,
            font_size,
            rotation_radians,
            ..
        } = annotation
        else {
            return None;
        };
        let text_box = measure_text_box(content, *font_size)?;
        let centre = text_box.pivot_at(*position);
        let offset = TEXT_ROTATION_HANDLE_OFFSET_POINTS / points_per_pixel.max(f32::EPSILON);
        let local = [position[0] + text_box.size[0] / 2.0, position[1] - offset];
        Some(rotate_about(local, centre, *rotation_radians))
    }

    /// One of an arrow's endpoint circles under `point`; the nearest wins.
    fn endpoint_grip(annotation: &Annotation, point: [f32; 2], tolerance: f32) -> Option<Grip> {
        let Annotation::Arrow { start, end, .. } = annotation else {
            return None;
        };
        let start_distance = point_distance(point, *start);
        let end_distance = point_distance(point, *end);
        let start_hit = start_distance <= tolerance;
        let end_hit = end_distance <= tolerance;
        if !start_hit && !end_hit {
            return None;
        }

        Some(
            if start_hit && (!end_hit || start_distance <= end_distance) {
                Grip::ArrowStart
            } else {
                Grip::ArrowEnd
            },
        )
    }

    /// Selectable annotation under `point`, with the part of it to drag.
    pub(crate) fn target_at(
        &self,
        point: [f32; 2],
        tolerance: f32,
        points_per_pixel: f32,
    ) -> Option<(usize, Grip)> {
        if let Some(index) = self.selected_annotation_index()
            && let Some(annotation) = self.displayed_annotation(index)
            && let Some(grip) = Self::endpoint_grip(annotation, point, tolerance)
                .or_else(|| {
                    let handle = Self::text_rotation_handle(annotation, points_per_pixel)?;
                    (point_distance(point, handle) <= tolerance).then_some(Grip::TextRotate)
                })
                .or_else(|| box_corner_grip(annotation, point, tolerance))
                .or_else(|| callout_head_grip(annotation, point, tolerance))
        {
            return Some((index, grip));
        }

        let index = hit_test_annotations(&self.document.annotations, point, tolerance)?;
        let annotation = if self.selected_annotation_index() == Some(index) {
            self.displayed_annotation(index)?
        } else {
            self.document.annotations.get(index)?
        };
        // An unselected label exposes only its body; its rotation handle
        // belongs to the selected annotation checked above.
        let grip = match annotation {
            Annotation::Text { .. }
            | Annotation::Callout { .. }
            | Annotation::Rectangle { .. }
            | Annotation::Ellipse { .. }
            | Annotation::Blur { .. }
            | Annotation::Spotlight { .. } => Grip::Body,
            Annotation::Arrow { .. } | Annotation::Highlight { .. } => {
                Self::endpoint_grip(annotation, point, tolerance).unwrap_or(Grip::Body)
            }
        };
        Some((index, grip))
    }

    /// Select the annotation under `point`, or clear the selection on a miss.
    pub fn select_at(
        &mut self,
        point: [f32; 2],
        tolerance: f32,
        points_per_pixel: f32,
    ) -> Option<Grip> {
        match self.target_at(point, tolerance, points_per_pixel) {
            Some((index, grip)) => {
                self.selection = Some(SelectedItem::Annotation(index));
                Some(grip)
            }
            None => {
                self.clear_selection();
                None
            }
        }
    }

    /// Arm a drag of the selected annotation from `anchor`.
    pub fn begin_annotation_drag(&mut self, grip: Grip, anchor: [f32; 2]) {
        let Some(index) = self.selected_annotation_index() else {
            return;
        };
        let Some(original) = self.document.annotations.get(index).cloned() else {
            return;
        };
        self.active_draft = Some(ActiveDraft::AnnotationDrag {
            index,
            preview: original.clone(),
            original,
            grip,
            anchor,
            travelled: false,
        });
    }

    /// Keep the armed annotation drag a move once the pointer crossed the
    /// click distance. Only then may a pixel effect leave the raster.
    pub fn mark_annotation_drag_travelled(&mut self) {
        if let Some(ActiveDraft::AnnotationDrag { travelled, .. }) = self.active_draft.as_mut() {
            *travelled = true;
        }
    }

    /// Start editing an existing text label in place.
    ///
    /// Returns whether `index` is a committed text label. Any armed annotation
    /// drag is dropped; the original is kept for style, angle and comparison.
    pub fn begin_text_edit(&mut self, index: usize) -> bool {
        let Some(annotation) = self.document.annotations.get(index).cloned() else {
            return false;
        };
        let (placement, content, color, font_size) = match annotation {
            Annotation::Text {
                position,
                content,
                color,
                font_size,
                rotation_radians,
            } => (
                TextPlacement::Label {
                    position,
                    rotation_radians,
                },
                content,
                color,
                font_size,
            ),
            Annotation::Callout {
                anchor,
                head,
                content,
                color,
                font_size,
            } => (
                TextPlacement::Callout { anchor, head },
                content,
                color,
                font_size,
            ),
            Annotation::Arrow { .. }
            | Annotation::Highlight { .. }
            | Annotation::Rectangle { .. }
            | Annotation::Ellipse { .. }
            | Annotation::Blur { .. }
            | Annotation::Spotlight { .. } => return false,
        };
        self.cancel_annotation_edit();
        self.selection = Some(SelectedItem::Annotation(index));
        self.active_draft = Some(ActiveDraft::Text(TextDraft {
            placement,
            content: content.clone(),
            editing: Some(TextEdit {
                index,
                placement,
                content,
                color,
                font_size,
            }),
            field_needs_reset: true,
        }));
        true
    }

    /// Move the armed preview so a gripped endpoint, the rotation handle, or
    /// the whole body follows `point`. Every update starts from the committed
    /// annotation, so the preview never accumulates pointer deltas.
    pub fn update_annotation_drag(&mut self, point: [f32; 2], shift_held: bool) {
        let Some(ActiveDraft::AnnotationDrag {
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

        match &*original {
            Annotation::Arrow {
                start,
                end,
                color,
                stroke_width,
            } => {
                let moved_start = match grip {
                    Grip::ArrowEnd => *start,
                    Grip::Body | Grip::ArrowStart => [start[0] + delta[0], start[1] + delta[1]],
                    Grip::TextRotate | Grip::Corner(_) | Grip::CalloutHead => return,
                };
                let moved_end = match grip {
                    Grip::ArrowStart => *end,
                    Grip::Body | Grip::ArrowEnd => [end[0] + delta[0], end[1] + delta[1]],
                    Grip::TextRotate | Grip::Corner(_) | Grip::CalloutHead => return,
                };
                *preview = Annotation::Arrow {
                    start: moved_start,
                    end: moved_end,
                    color: *color,
                    stroke_width: *stroke_width,
                };
            }
            Annotation::Text {
                position,
                content,
                color,
                font_size,
                rotation_radians,
            } => {
                match grip {
                    Grip::Body => {
                        *preview = Annotation::Text {
                            position: [position[0] + delta[0], position[1] + delta[1]],
                            content: content.clone(),
                            color: *color,
                            font_size: *font_size,
                            rotation_radians: *rotation_radians,
                        };
                    }
                    Grip::TextRotate => {
                        let Some(text_box) = measure_text_box(content, *font_size) else {
                            return;
                        };
                        let centre = text_box.pivot_at(*position);
                        // A pointer exactly at the pivot gives no direction.
                        if point_distance(point, centre) <= f32::EPSILON {
                            return;
                        }
                        let anchor_angle = (anchor[1] - centre[1]).atan2(anchor[0] - centre[0]);
                        let point_angle = (point[1] - centre[1]).atan2(point[0] - centre[0]);
                        let difference = point_angle - anchor_angle;
                        let shortest = difference.sin().atan2(difference.cos());
                        let mut rotation = rotation_radians + shortest;
                        if shift_held {
                            let snap = TEXT_ROTATION_SNAP_DEGREES.to_radians();
                            rotation = (rotation / snap).round() * snap;
                        }
                        *preview = Annotation::Text {
                            position: *position,
                            content: content.clone(),
                            color: *color,
                            font_size: *font_size,
                            rotation_radians: rotation,
                        };
                    }
                    Grip::ArrowStart | Grip::ArrowEnd | Grip::Corner(_) | Grip::CalloutHead => {}
                }
            }
            Annotation::Rectangle { .. }
            | Annotation::Ellipse { .. }
            | Annotation::Blur { .. }
            | Annotation::Spotlight { .. } => {
                let Some(source) = annotation_rect(original) else {
                    return;
                };
                let rect = match grip {
                    Grip::Body => {
                        let mut rect = source;
                        rect.shift(delta);
                        rect
                    }
                    Grip::Corner(corner) => {
                        let corner = *corner;
                        let grabbed = corner.point(source);
                        let grab = [anchor[0] - grabbed[0], anchor[1] - grabbed[1]];
                        let Some(rect) = resize_box_rect(
                            source,
                            corner,
                            [point[0] - grab[0], point[1] - grab[1]],
                            shift_held,
                        ) else {
                            return;
                        };
                        rect
                    }
                    Grip::ArrowStart | Grip::ArrowEnd | Grip::TextRotate | Grip::CalloutHead => {
                        return;
                    }
                };
                *preview = with_rect(original, rect);
            }
            Annotation::Callout {
                anchor: callout_anchor,
                head,
                content,
                color,
                font_size,
            } => match grip {
                Grip::Body => {
                    *preview = Annotation::Callout {
                        anchor: [callout_anchor[0] + delta[0], callout_anchor[1] + delta[1]],
                        head: [head[0] + delta[0], head[1] + delta[1]],
                        content: content.clone(),
                        color: *color,
                        font_size: *font_size,
                    };
                }
                Grip::CalloutHead => {
                    let moved = if shift_held {
                        snap_to_45(*callout_anchor, point)
                    } else {
                        point
                    };
                    *preview = Annotation::Callout {
                        anchor: *callout_anchor,
                        head: moved,
                        content: content.clone(),
                        color: *color,
                        font_size: *font_size,
                    };
                }
                Grip::ArrowStart | Grip::ArrowEnd | Grip::TextRotate | Grip::Corner(_) => {}
            },
            Annotation::Highlight { .. } => {}
        }
    }

    /// Turn the armed annotation drag or size preview into one update.
    ///
    /// Returns whether a command was applied. A preview identical to the
    /// committed annotation adds no history entry.
    pub fn finish_annotation_edit(&mut self) -> Result<bool, DocumentError> {
        let (index, committed, is_size) = match self.active_draft.take() {
            Some(ActiveDraft::AnnotationDrag {
                index,
                original,
                preview,
                ..
            }) => {
                // Dropping one end onto the other makes the arrow invisible and
                // unselectable, so the drag restores the committed arrow.
                if let Annotation::Arrow { start, end, .. } = preview
                    && !arrow_is_drawable(start, end)
                {
                    return Ok(false);
                }
                (index, (preview != original).then_some(preview), false)
            }
            Some(ActiveDraft::SizeEdit {
                index,
                original,
                preview,
            }) => (index, (preview != original).then_some(preview), true),
            other => {
                self.active_draft = other;
                return Ok(false);
            }
        };

        let Some(annotation) = committed else {
            return Ok(false);
        };
        if annotation.is_pixel_effect()
            && let Some(rect) = annotation_rect(&annotation)
            && !self.rect_intersects_image(rect)
        {
            // A move or resize that leaves no pixel in the image would dim
            // everything and lose its margin body hit, so it restores the
            // committed effect without a history entry.
            return Ok(false);
        }
        let previous_revision = self.texture_revision;
        self.apply_annotation_edit(EditCommand::UpdateAnnotation { index, annotation })?;
        let pending = self
            .document
            .annotations
            .get(index)
            .filter(|annotation| annotation.is_pixel_effect())
            .and_then(|_| effect_ordinal(&self.document.annotations, index));
        if let Some(ordinal) = pending {
            self.set_pending_effect(Some(ordinal), previous_revision);
        }

        if is_size {
            match self.document.annotations.get(index) {
                Some(Annotation::Arrow { stroke_width, .. }) => {
                    self.stroke_width = *stroke_width;
                    self.explicit_tool_choices.stroke_width = true;
                }
                Some(Annotation::Rectangle { stroke_width, .. }) => {
                    self.rectangle_stroke_width = *stroke_width;
                    self.explicit_tool_choices.rectangle_stroke_width = true;
                }
                Some(Annotation::Ellipse { stroke_width, .. }) => {
                    self.ellipse_stroke_width = *stroke_width;
                    self.explicit_tool_choices.ellipse_stroke_width = true;
                }
                Some(Annotation::Text { font_size, .. }) => {
                    self.font_size = *font_size;
                    self.explicit_tool_choices.font_size = true;
                }
                Some(Annotation::Callout { font_size, .. }) => {
                    self.callout_font_size = *font_size;
                    self.explicit_tool_choices.callout_font_size = true;
                }
                Some(Annotation::Blur { strength, .. }) => {
                    self.blur_strength = *strength;
                    self.explicit_tool_choices.blur_strength = true;
                }
                Some(Annotation::Highlight { .. } | Annotation::Spotlight { .. }) | None => {}
            }
        }
        Ok(true)
    }

    /// Drop an armed annotation drag or size preview without committing it.
    pub fn cancel_annotation_edit(&mut self) {
        if matches!(
            self.active_draft,
            Some(ActiveDraft::AnnotationDrag { .. } | ActiveDraft::SizeEdit { .. })
        ) {
            self.active_draft = None;
        }
    }

    /// Whether a canvas gesture is in flight and does not survive a release.
    ///
    /// True for exactly the drafts [`Self::interrupt_canvas_gesture`] changes:
    /// an arrow, highlight, box, or callout draw, a crop drag, an annotation
    /// drag, or a size preview. A text draft and a crop selection with no drag
    /// survive a release.
    pub fn has_live_canvas_gesture(&self) -> bool {
        match &self.active_draft {
            Some(draft) if draft.is_shape_draft() => true,
            Some(ActiveDraft::Text(_)) => false,
            Some(ActiveDraft::Crop { drag, .. }) => drag.is_some(),
            Some(
                ActiveDraft::AnnotationDrag { .. }
                | ActiveDraft::SizeEdit { .. }
                | ActiveDraft::LayerDrag { .. },
            ) => true,
            Some(_) | None => false,
        }
    }

    /// Whether a lost release would leave a live draft or a pending shape press.
    pub(crate) fn holds_live_canvas_gesture(&self) -> bool {
        self.has_live_canvas_gesture() || self.gestures.shape_press().is_some()
    }

    /// Whether the live gesture ends only on a primary release.
    ///
    /// A live crop drag can also end on a release of another button.
    pub(crate) fn primary_release_ends_canvas_gesture(&self) -> bool {
        match &self.active_draft {
            Some(ActiveDraft::Crop { drag: Some(_), .. }) => false,
            Some(draft) if draft.is_shape_draft() => true,
            Some(
                ActiveDraft::AnnotationDrag { .. }
                | ActiveDraft::SizeEdit { .. }
                | ActiveDraft::LayerDrag { .. },
            ) => true,
            _ => self.gestures.shape_press().is_some(),
        }
    }

    /// End the window's canvas gesture when its pointer release is lost.
    ///
    /// Save also calls this before the native panel takes the pointer release.
    /// Clear the gesture's pointer state so the next press can start fresh.
    /// Mark the size slider stale until it sees a fresh press. Preserve the
    /// overlay dismissal phase.
    pub(crate) fn interrupt_window_canvas_gesture(&mut self) {
        self.interrupt_canvas_gesture();
        self.gestures.interrupt();
    }

    /// End a canvas gesture whose pointer release was lost.
    ///
    /// Drops an arrow, highlight, box, or callout draw, ends a crop drag but
    /// keeps its selection, and reverts an annotation move, rotate, or size
    /// preview. A text draft and an open resize popover stay.
    pub fn interrupt_canvas_gesture(&mut self) {
        self.cancel_pointer_gestures();
        self.cancel_annotation_edit();
    }

    /// Cancel any annotation preview and drop the selection.
    pub fn clear_selection(&mut self) {
        self.cancel_annotation_edit();
        self.selection = None;
    }

    /// Remove the selected annotation or image layer as one undoable command.
    pub fn delete_selection(&mut self) -> Result<bool, DocumentError> {
        let Some(selection) = self.selection else {
            return Ok(false);
        };
        let index = match selection {
            SelectedItem::Annotation(index) => index,
            SelectedItem::Layer(id) => {
                self.remove_layer(id)?;
                return Ok(true);
            }
        };
        let removed_effect = self
            .document
            .annotations
            .get(index)
            .is_some_and(Annotation::is_pixel_effect);
        self.cancel_annotation_edit();
        self.apply_annotation_edit(EditCommand::RemoveAnnotation { index })?;
        if removed_effect {
            // The ordinals after the removed effect shift, so the pending
            // outline can no longer name the effect being edited.
            self.clear_pending_effect();
        }
        self.selection = None;
        Ok(true)
    }

    /// The preview of `index` if one exists, otherwise the committed item.
    ///
    /// The label open in the inline editor is hidden; its draft is the only
    /// source of the content being edited.
    pub fn displayed_annotation(&self, index: usize) -> Option<&Annotation> {
        match &self.active_draft {
            Some(ActiveDraft::AnnotationDrag {
                index: draft_index,
                preview,
                ..
            })
            | Some(ActiveDraft::SizeEdit {
                index: draft_index,
                preview,
                ..
            }) if *draft_index == index => Some(preview),
            Some(ActiveDraft::Text(TextDraft {
                editing:
                    Some(TextEdit {
                        index: draft_index, ..
                    }),
                ..
            })) if *draft_index == index => None,
            _ => self.document.annotations.get(index),
        }
    }

    /// Annotation whose style the toolbar shows, including a label being edited.
    pub fn selected_annotation(&self) -> Option<&Annotation> {
        match &self.active_draft {
            Some(ActiveDraft::Text(TextDraft {
                editing: Some(edit),
                ..
            })) if self.selected_annotation_index() == Some(edit.index) => {
                self.document.annotations.get(edit.index)
            }
            _ => self
                .selected_annotation_index()
                .and_then(|index| self.displayed_annotation(index)),
        }
    }

    /// Whether a box covers any pixel of the image.
    ///
    /// A blur or spotlight outside every pixel would change the whole image or
    /// nothing, and the canvas margin gives it no hit area to select it again.
    pub(super) fn rect_intersects_image(&self, rect: AnnotationRect) -> bool {
        // Match the effects' half-open pixel-centre rule: a box that covers no
        // pixel centre would either change nothing or dim the whole image.
        let width = self.document.width() as f32;
        let height = self.document.height() as f32;
        let x0 = ((rect.min[0] - 0.5).ceil()).clamp(0.0, width);
        let x1 = ((rect.max[0] - 0.5).ceil()).clamp(0.0, width);
        let y0 = ((rect.min[1] - 0.5).ceil()).clamp(0.0, height);
        let y1 = ((rect.max[1] - 0.5).ceil()).clamp(0.0, height);
        x1 > x0 && y1 > y0
    }
}

/// Replace a box annotation's rectangle, keeping every other field.
fn with_rect(annotation: &Annotation, rect: AnnotationRect) -> Annotation {
    match annotation {
        Annotation::Rectangle {
            color,
            stroke_width,
            filled,
            ..
        } => Annotation::Rectangle {
            rect,
            color: *color,
            stroke_width: *stroke_width,
            filled: *filled,
        },
        Annotation::Ellipse {
            color,
            stroke_width,
            filled,
            ..
        } => Annotation::Ellipse {
            rect,
            color: *color,
            stroke_width: *stroke_width,
            filled: *filled,
        },
        Annotation::Blur { strength, .. } => Annotation::Blur {
            rect,
            strength: *strength,
        },
        Annotation::Spotlight { .. } => Annotation::Spotlight { rect },
        other => other.clone(),
    }
}

/// The arrowhead handle of a selected text-with-arrow under `point`.
fn callout_head_grip(annotation: &Annotation, point: [f32; 2], tolerance: f32) -> Option<Grip> {
    let Annotation::Callout { head, .. } = annotation else {
        return None;
    };
    (point_distance(point, *head) <= tolerance).then_some(Grip::CalloutHead)
}

/// A box resized by one corner, with the opposite corner fixed.
///
/// Shift turns the box into a square or circle: the larger absolute side wins
/// and each drag direction keeps its sign, so the corner may cross the fixed one.
fn resize_box_rect(
    original: AnnotationRect,
    corner: Corner,
    target: [f32; 2],
    shift_held: bool,
) -> Option<AnnotationRect> {
    let fixed = corner.opposite().point(original);
    AnnotationRect::from_corners(fixed, square_target(fixed, target, shift_held))
}

#[cfg(test)]
#[path = "annotation_edit_tests.rs"]
mod tests;
