use egui::Pos2;

use crate::editor_state::{ActiveDraft, EditorState, ShapePress, ViewportTransform};

use super::pointer::travelled_past_click_distance;

/// Whether a primary press has travelled far enough or been held long enough
/// for egui to call it a drag and start its shape.
pub(super) fn press_started_a_shape(ctx: &egui::Context, press: ShapePress, pointer: Pos2) -> bool {
    travelled_past_click_distance(ctx, Pos2::from(press.screen), pointer)
        || held_past_click_duration(ctx, press.time)
}

/// Whether the primary press has been held longer than egui's click duration.
fn held_past_click_duration(ctx: &egui::Context, press_time: f64) -> bool {
    let max_click_duration = ctx.options(|options| options.input_options.max_click_duration);
    ctx.input(|input| input.time - press_time > max_click_duration)
}

/// Whether a shape stroke owns the canvas: a live draft or a pending press.
pub(super) fn shape_stroke_owns_canvas(state: &EditorState) -> bool {
    state
        .active_draft
        .as_ref()
        .is_some_and(ActiveDraft::is_shape_draft)
        || state.gestures.shape_press().is_some()
}

/// Keep the annotation drag a move once the pointer crossed the click distance.
pub(super) fn mark_annotation_travelled(
    ctx: &egui::Context,
    state: &mut EditorState,
    pointer: Pos2,
) {
    let Some(press) = state.gestures.annotation_press() else {
        return;
    };
    let crossed =
        !press.travelled && travelled_past_click_distance(ctx, Pos2::from(press.screen), pointer);
    if state.gestures.mark_annotation_travelled(crossed) {
        state.mark_annotation_drag_travelled();
    }
}

/// Image point of the pointer for an annotation drag.
///
/// The draft anchor was captured with the press-time transform. Applying the
/// screen delta to it keeps a stationary pointer stationary when the view zooms,
/// instead of re-projecting the press with the live transform.
pub(super) fn annotation_drag_point(
    state: &EditorState,
    transform: &ViewportTransform,
    pointer: Pos2,
) -> Option<[f32; 2]> {
    let press = state.gestures.annotation_press()?;
    let Some(ActiveDraft::AnnotationDrag { anchor, .. }) = &state.active_draft else {
        return None;
    };
    let scale = transform.points_per_pixel().max(f32::EPSILON);
    Some([
        anchor[0] + (pointer.x - press.screen[0]) / scale,
        anchor[1] + (pointer.y - press.screen[1]) / scale,
    ])
}

#[cfg(test)]
#[path = "gestures_tests.rs"]
mod tests;
