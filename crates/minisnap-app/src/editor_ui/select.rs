//! `Select` tool handling on the editor canvas: annotation and layer drags, and
//! the cursor over their bodies and handles.

use egui::Pos2;

use crate::editor_state::{
    ActiveDraft, EditorState, LayerGrip, SelectTarget, SelectedItem, ViewportTransform,
};

use super::canvas::{image_rect_of, selection_tolerance};
use super::input::{corner_cursor, finish_annotation_release, selection_grip_cursor};
use super::pointer::{release_after_press, travelled_past_click_distance};

/// Start an annotation or layer drag when the `Select` tool is pressed.
pub(super) fn handle_select_press(
    ctx: &egui::Context,
    state: &mut EditorState,
    transform: &ViewportTransform,
    pointer: Pos2,
    escape: bool,
) {
    let image_point = transform.screen_to_image([pointer.x, pointer.y]);
    if matches!(state.active_draft, Some(ActiveDraft::Text(_))) {
        state.commit_text();
    }

    let target = state.select_for_select_tool(
        image_point,
        selection_tolerance(transform),
        transform.points_per_pixel(),
        image_rect_of(transform).contains(pointer),
    );
    match target {
        Some(SelectTarget::Annotation(index, grip)) => {
            state.selection = Some(SelectedItem::Annotation(index));
            state.begin_annotation_drag(grip, image_point);
            state.gestures.set_annotation_press([pointer.x, pointer.y]);
            state.gestures.clear_layer_press();
            state.gestures.clear_shape_press();
            state.cancel_layer_edit();
            if let Some((release, modifiers)) = release_after_press(ctx) {
                finish_annotation_release(ctx, state, transform, release, escape, modifiers.shift);
            }
        }
        Some(SelectTarget::Layer(id, grip)) => {
            state.selection = Some(SelectedItem::Layer(id));
            state.begin_layer_drag(id, grip, image_point);
            state.gestures.set_layer_press([pointer.x, pointer.y]);
            state.gestures.clear_annotation_press();
            state.gestures.clear_shape_press();
            if let Some((release, _modifiers)) = release_after_press(ctx) {
                finish_layer_release(ctx, state, transform, release, escape);
            }
        }
        None => {
            state.clear_selection();
            state.cancel_layer_edit();
            state.gestures.clear_layer_press();
            state.gestures.clear_annotation_press();
            state.gestures.clear_shape_press();
        }
    }
}

/// Preview an armed layer drag once the press travelled past a click.
///
/// A stationary hold or a plain selection click leaves the composite alone.
pub(super) fn advance_layer_drag(
    ctx: &egui::Context,
    state: &mut EditorState,
    transform: &ViewportTransform,
) {
    if !matches!(state.active_draft, Some(ActiveDraft::LayerDrag { .. }))
        || !ctx.input(|input| input.pointer.primary_down())
    {
        return;
    }
    let Some(pointer) = ctx.input(|input| input.pointer.latest_pos()) else {
        return;
    };
    if !state.is_layer_drag_travelled()
        && state.gestures.layer_press().is_some_and(|press| {
            travelled_past_click_distance(ctx, Pos2::from(press.screen), pointer)
        })
    {
        state.mark_layer_drag_travelled();
    }
    if state.is_layer_drag_travelled() {
        let image_point = transform.screen_to_image([pointer.x, pointer.y]);
        state.update_layer_drag(image_point);
    }
}

/// Follow the pointer for a travelled layer drag that egui reports as dragging.
pub(super) fn drag_layer(state: &mut EditorState, transform: &ViewportTransform, pointer: Pos2) {
    let image_point = transform.screen_to_image([pointer.x, pointer.y]);
    state.update_layer_drag(image_point);
}

/// Commit or cancel a layer drag on a primary release event.
pub(super) fn finish_layer_release(
    ctx: &egui::Context,
    state: &mut EditorState,
    transform: &ViewportTransform,
    pointer: Pos2,
    escape: bool,
) -> bool {
    if !matches!(state.active_draft, Some(ActiveDraft::LayerDrag { .. })) {
        return false;
    }

    if escape {
        state.gestures.clear_layer_press();
        state.cancel_layer_edit();
        state.gestures.suppress_gesture_until_release();
        return true;
    }

    let travelled = state
        .gestures
        .layer_press()
        .is_some_and(|press| travelled_past_click_distance(ctx, Pos2::from(press.screen), pointer));
    if ctx.input(|input| input.pointer.is_decidedly_dragging()) || travelled {
        let image_point = transform.screen_to_image([pointer.x, pointer.y]);
        state.update_layer_drag(image_point);
        if let Err(err) = state.finish_layer_drag() {
            state.set_status(err.to_string(), true);
        }
    } else {
        state.cancel_layer_edit();
    }
    state.gestures.clear_layer_press();
    true
}

/// Point the cursor at a live layer drag, and report whether one owns it.
pub(super) fn layer_drag_cursor(ctx: &egui::Context, state: &EditorState) -> bool {
    let Some(ActiveDraft::LayerDrag { grip, .. }) = &state.active_draft else {
        return false;
    };
    ctx.set_cursor_icon(match grip {
        LayerGrip::Body => egui::CursorIcon::Move,
        LayerGrip::Corner(corner) => corner_cursor(*corner),
    });
    true
}

/// Point the cursor at an annotation or layer under the `Select` tool.
pub(super) fn select_tool_cursor(
    ui: &egui::Ui,
    response: &egui::Response,
    state: &EditorState,
    transform: &ViewportTransform,
    pointer: Pos2,
) {
    let image_point = transform.screen_to_image([pointer.x, pointer.y]);
    let Some(target) = state.select_for_select_tool(
        image_point,
        selection_tolerance(transform),
        transform.points_per_pixel(),
        image_rect_of(transform).contains(pointer),
    ) else {
        return;
    };
    let icon = match target {
        SelectTarget::Annotation(_, grip) => selection_grip_cursor(grip, response),
        SelectTarget::Layer(_, LayerGrip::Body) => egui::CursorIcon::Move,
        SelectTarget::Layer(_, LayerGrip::Corner(corner)) => corner_cursor(corner),
    };
    ui.ctx().set_cursor_icon(icon);
}

#[cfg(test)]
#[path = "select_tests.rs"]
mod tests;
