use egui::Pos2;
use minisnap_core::document::{Annotation, AnnotationRect};

use crate::editor_state::{
    ActiveDraft, ArrowDraft, BoxDraft, CalloutDraft, Corner, DrawModifiers, EditorState, Grip,
    HighlightDraft, LayerGrip, SelectTarget, SelectedItem, ShapePress, TextDraft, TextPlacement,
    ToolKind, ViewportTransform, snap_to_45, square_target,
};

use super::canvas::{image_rect_of, selection_tolerance};
use super::crop::handle_crop_pointer;
use super::gestures::{
    annotation_drag_point, mark_annotation_travelled, press_started_a_shape,
    shape_stroke_owns_canvas,
};
use super::text_edit::{
    handle_inline_pointer, inline_label_hit, inline_text_id, select_inline_word,
};

/// Largest distance in image pixels below which highlight points are merged.
const HIGHLIGHT_POINT_EPSILON: f32 = 0.5;

pub(super) fn handle_pointer(
    ui: &egui::Ui,
    response: &egui::Response,
    state: &mut EditorState,
    transform: &ViewportTransform,
) {
    let ctx = ui.ctx();
    let text_has_focus = ctx.memory(|memory| memory.has_focus(inline_text_id()));
    let space_held = ctx.input(|input| input.key_down(egui::Key::Space));
    let shift_held = ctx.input(|input| input.modifiers.shift);
    let escape = ctx.input(|input| input.key_pressed(egui::Key::Escape));

    if state.gestures.gesture_suppressed() {
        return;
    }

    if ctx.input(|input| input.pointer.primary_pressed()) {
        state.gestures.advance_dismissed_click();
    }
    let dismissed_triple = state.gestures.dismissed_triple_click(
        || release_pointer_pos(ctx).is_some(),
        || response.triple_clicked_by(egui::PointerButton::Primary),
    );

    // A live stroke owns the release it is about to finish. egui counts clicks
    // across buttons, so a right click during the stroke must not turn the
    // primary release into a label edit. A pending press that will start a
    // stroke after this frame counts as well.
    if !shape_stroke_owns_canvas(state)
        && !matches!(state.active_tool, ToolKind::Crop | ToolKind::Resize)
        && (response.double_clicked_by(egui::PointerButton::Primary) || dismissed_triple)
        && !state.gestures.double_click_follows_dismissal()
        && let Some(pointer) = release_pointer_pos(ctx).or_else(|| {
            ctx.input(|input| {
                input
                    .pointer
                    .press_origin()
                    .or_else(|| input.pointer.latest_pos())
            })
        })
    {
        if text_has_focus && select_inline_word(ui, state, transform, pointer) {
            return;
        }
        let image_point = transform.screen_to_image([pointer.x, pointer.y]);
        if let Some((index, _)) = state.target_at(
            image_point,
            selection_tolerance(transform),
            transform.points_per_pixel(),
        ) && matches!(
            state.document.annotations.get(index),
            Some(Annotation::Text { .. } | Annotation::Callout { .. })
        ) {
            state.begin_text_edit(index);
            ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
            return;
        }
    }

    if handle_inline_pointer(ui, state, transform) {
        return;
    }

    if escape {
        state.gestures.clear_shape_press();
        state.gestures.clear_annotation_press();
        state.gestures.clear_layer_press();
    }

    let annotation_drag = matches!(state.active_draft, Some(ActiveDraft::AnnotationDrag { .. }));
    let layer_drag = matches!(state.active_draft, Some(ActiveDraft::LayerDrag { .. }));
    let shape_draft = state
        .active_draft
        .as_ref()
        .is_some_and(ActiveDraft::is_shape_draft);
    let shape_press_before = state.gestures.shape_press();
    let release = if annotation_drag
        || layer_drag
        || shape_draft
        || (!escape && !space_held && shape_press_before.is_some())
    {
        release_pointer_event(ctx)
    } else {
        None
    };
    let mut finished = false;
    if let Some((release, modifiers)) = release {
        if annotation_drag {
            finished =
                finish_annotation_release(ctx, state, transform, release, escape, modifiers.shift);
        } else if layer_drag {
            finished = finish_layer_release(ctx, state, transform, release, escape);
        } else if shape_draft {
            finish_shape_release(state, transform, release, escape, modifiers.shift);
            finished = true;
        } else if !escape
            && !space_held
            && state.active_draft.is_none()
            && let Some(press) = shape_press_before
            && !press.started
            && press.tool == state.active_tool
            && press_started_a_shape(ctx, press, release)
        {
            // A right click before the threshold clears egui's pending drag, so
            // the stroke exists only as the press that owned it.
            start_shape_draft(state, press);
            update_draft_point(
                state,
                transform.screen_to_image([release.x, release.y]),
                modifiers.shift,
            );
            state.commit_shape_draft();
            finished = true;
        }
        state.gestures.clear_shape_press();
        if finished && !primary_press_after_release(ctx) {
            return;
        }
    }

    if space_held && !text_has_focus {
        if response.dragged() {
            let delta = response.drag_delta();
            state.pan_by([delta.x, delta.y]);
        }
        // Space pans, so a crop gesture in flight stops tracking the pointer.
        if let Some(ActiveDraft::Crop { draft, .. }) = state.active_draft {
            state.active_draft = Some(ActiveDraft::Crop { draft, drag: None });
        }
        // Space also takes over a pending shape press. A stroke that was already
        // live keeps master's behavior and still commits on its release.
        if !shape_draft {
            state.gestures.clear_shape_press();
        }
        return;
    }

    if state.active_tool == ToolKind::Crop {
        handle_crop_pointer(ui, response, state, transform);
        return;
    }

    if state.active_tool == ToolKind::Select
        && ctx.input(|input| input.pointer.primary_pressed())
        && let Some(pointer) = press_pointer_pos(ctx)
        && response.rect.contains(pointer)
        && response.hovered()
    {
        handle_select_press(ctx, state, transform, pointer, escape);
        return;
    }

    let selecting_tool = matches!(
        state.active_tool,
        ToolKind::Arrow
            | ToolKind::Rectangle
            | ToolKind::Ellipse
            | ToolKind::Highlight
            | ToolKind::Text
            | ToolKind::Callout
            | ToolKind::Blur
    );
    if selecting_tool
        && ctx.input(|input| input.pointer.primary_pressed())
        && let Some(pointer) = press_pointer_pos(ctx)
        && response.rect.contains(pointer)
        && response.hovered()
    {
        let image_point = transform.screen_to_image([pointer.x, pointer.y]);
        let mut committed_text = false;

        if matches!(state.active_draft, Some(ActiveDraft::Text(_))) {
            state.commit_text();
            committed_text = true;
        }

        // A visible handle may sit in the grey margin above the image.
        let tolerance = selection_tolerance(transform);
        let handle = state
            .target_at(image_point, tolerance, transform.points_per_pixel())
            .filter(|(_, grip)| !matches!(grip, Grip::Body));
        // After a crop, an arrow outside the image is not visible, so a press
        // in the grey margin must not select it.
        let inside_image = image_rect_of(transform).contains(pointer);
        let hit = if inside_image || handle.is_some() {
            state.select_at(image_point, tolerance, transform.points_per_pixel())
        } else {
            state.clear_selection();
            None
        };
        if let Some(grip) = hit {
            state.begin_annotation_drag(grip, image_point);
            state.gestures.set_annotation_press([pointer.x, pointer.y]);
            state.gestures.clear_shape_press();
            // A release after this press in the same frame is a click or a move,
            // whichever the release classifier decides. Only that later release
            // belongs to this drag; the one that ended the previous gesture never does.
            if let Some((release, modifiers)) = release_after_press(ctx) {
                finish_annotation_release(ctx, state, transform, release, escape, modifiers.shift);
            }
            return;
        }
        if committed_text {
            state.gestures.clear_shape_press();
            return;
        }
        match state.active_tool {
            ToolKind::Arrow
            | ToolKind::Rectangle
            | ToolKind::Ellipse
            | ToolKind::Highlight
            | ToolKind::Callout
            | ToolKind::Blur => {
                let press_modifiers = press_modifiers(ctx);
                let modifiers = DrawModifiers {
                    command: press_modifiers.command,
                    option: press_modifiers.alt,
                };
                let press = ShapePress {
                    screen: [pointer.x, pointer.y],
                    image: image_point,
                    tool: state.active_tool,
                    time: ctx.input(|input| input.time),
                    started: false,
                    modifiers,
                };
                state.gestures.set_shape_press(press);
                // A drag whose press, movement, and release all arrive in one
                // frame never sees a frame with the button down, so it commits
                // from the release that follows its own press.
                if !escape
                    && !space_held
                    && let Some((release, modifiers)) = release_after_press(ctx)
                    && press_started_a_shape(ctx, press, release)
                {
                    start_shape_draft(state, press);
                    update_draft_point(
                        state,
                        transform.screen_to_image([release.x, release.y]),
                        modifiers.shift,
                    );
                    state.commit_shape_draft();
                    state.gestures.clear_shape_press();
                    return;
                }
            }
            ToolKind::Text => {
                state.active_draft = Some(ActiveDraft::Text(TextDraft {
                    placement: TextPlacement::Label {
                        position: image_point,
                        rotation_radians: 0.0,
                    },
                    content: String::new(),
                    editing: None,
                    field_needs_reset: true,
                }));
                state.gestures.clear_shape_press();
                return;
            }
            ToolKind::Select | ToolKind::Crop | ToolKind::Resize => {}
        }
    }

    // The primary press owns the shape. egui can start its drag from another
    // button or drop the pending drag after a secondary click, so the draft
    // starts from the press that armed it once it travels or is held long enough.
    // Once its draft is gone, the press ends too; a tool switch cannot revive it.
    if ctx.input(|input| input.pointer.primary_down())
        && let Some(press) = state.gestures.shape_press()
        && let Some(pointer) = ctx.input(|input| input.pointer.latest_pos())
    {
        let image_point = transform.screen_to_image([pointer.x, pointer.y]);
        let shape_draft = state
            .active_draft
            .as_ref()
            .is_some_and(ActiveDraft::is_shape_draft);
        if press.tool != state.active_tool || (press.started && !shape_draft) {
            state.gestures.clear_shape_press();
        } else if shape_draft {
            update_draft_point(state, image_point, shift_held);
            if !press.started {
                let press = ShapePress {
                    started: true,
                    ..press
                };
                state.gestures.set_shape_press(press);
            }
        } else if state.active_draft.is_none() && press_started_a_shape(ctx, press, pointer) {
            start_shape_draft(state, press);
            update_draft_point(state, image_point, shift_held);
            let press = ShapePress {
                started: true,
                ..press
            };
            state.gestures.set_shape_press(press);
        }
    }

    // egui ends its drag on the release of any button, so a secondary release
    // during a stroke leaves `dragged_by(Primary)` false while the primary is
    // still down. The draft keeps following the pointer from its latest position
    // until the primary release ends it. An annotation move follows only once
    // the press travelled past a click, and the bit stays set after the pointer
    // comes back near the start.
    if matches!(state.active_draft, Some(ActiveDraft::AnnotationDrag { .. }))
        && ctx.input(|input| input.pointer.primary_down())
        && let Some(pointer) = ctx.input(|input| input.pointer.latest_pos())
    {
        mark_annotation_travelled(ctx, state, pointer);
    }
    if ctx.input(|input| input.pointer.primary_down())
        && !response.dragged_by(egui::PointerButton::Primary)
        && let Some(pointer) = ctx.input(|input| input.pointer.latest_pos())
        && matches!(state.active_draft, Some(ActiveDraft::AnnotationDrag { .. }))
    {
        let image_point = annotation_drag_point(state, transform, pointer)
            .unwrap_or_else(|| transform.screen_to_image([pointer.x, pointer.y]));
        if ctx.input(|input| input.pointer.is_decidedly_dragging())
            || state
                .gestures
                .annotation_press()
                .is_some_and(|press| press.travelled)
        {
            state.update_annotation_drag(image_point, shift_held);
        }
    }

    // A layer drag previews only once the press travelled past a click, so a
    // stationary hold or a plain selection click leaves the composite alone.
    if matches!(state.active_draft, Some(ActiveDraft::LayerDrag { .. }))
        && ctx.input(|input| input.pointer.primary_down())
        && let Some(pointer) = ctx.input(|input| input.pointer.latest_pos())
    {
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

    let Some(pointer) = response.interact_pointer_pos() else {
        update_selection_cursor(ui, response, state, transform);
        return;
    };

    if response.dragged_by(egui::PointerButton::Primary) && state.is_layer_drag_travelled() {
        let image_point = transform.screen_to_image([pointer.x, pointer.y]);
        state.update_layer_drag(image_point);
        update_selection_cursor(ui, response, state, transform);
        return;
    }

    if response.dragged_by(egui::PointerButton::Primary)
        && matches!(state.active_draft, Some(ActiveDraft::AnnotationDrag { .. }))
    {
        let image_point = annotation_drag_point(state, transform, pointer)
            .unwrap_or_else(|| transform.screen_to_image([pointer.x, pointer.y]));
        state.update_annotation_drag(image_point, shift_held);
        update_selection_cursor(ui, response, state, transform);
        return;
    }

    if !ctx.input(|input| input.pointer.primary_down()) {
        state.gestures.clear_shape_press();
    }
    update_selection_cursor(ui, response, state, transform);
}

/// Start the shape draft owned by a primary press.
fn start_shape_draft(state: &mut EditorState, press: ShapePress) {
    match press.tool {
        ToolKind::Arrow => {
            state.active_draft = Some(ActiveDraft::Arrow(ArrowDraft {
                start: press.image,
                end: press.image,
            }));
        }
        ToolKind::Highlight => {
            state.active_draft = Some(ActiveDraft::Highlight(HighlightDraft {
                points: vec![press.image],
            }));
        }
        ToolKind::Rectangle | ToolKind::Ellipse | ToolKind::Blur => {
            let Some(rect) = AnnotationRect::from_corners(press.image, press.image) else {
                return;
            };
            state.active_draft = Some(ActiveDraft::BoxDraw(BoxDraft {
                tool: press.tool,
                press: press.image,
                rect,
                modifiers: press.modifiers,
            }));
        }
        ToolKind::Callout => {
            state.active_draft = Some(ActiveDraft::CalloutDraw(CalloutDraft {
                anchor: press.image,
                head: press.image,
                press: press.image,
                command: press.modifiers.command,
            }));
        }
        ToolKind::Select | ToolKind::Text | ToolKind::Crop | ToolKind::Resize => {}
    }
}

/// A box from the press point to the pointer, squared onto the larger side
/// while Shift is held.
fn box_rect(press: [f32; 2], point: [f32; 2], shift_held: bool) -> AnnotationRect {
    AnnotationRect::from_corners(press, square_target(press, point, shift_held)).unwrap_or(
        AnnotationRect {
            min: press,
            max: press,
        },
    )
}

fn update_draft_point(state: &mut EditorState, image_point: [f32; 2], shift_held: bool) {
    match state.active_draft.as_mut() {
        Some(ActiveDraft::Arrow(draft)) => draft.end = image_point,
        Some(ActiveDraft::Highlight(draft)) => {
            if draft.points.is_empty() {
                draft.points.push(image_point);
            }
            let anchor = draft.points.first().copied().unwrap_or(image_point);
            let snapped = EditorState::snap_highlight_point(anchor, image_point, shift_held);
            if shift_held {
                draft.points.truncate(1);
                draft.points.push(snapped);
            } else {
                let should_push = draft.points.last().is_none_or(|last| {
                    (last[0] - snapped[0]).abs() + (last[1] - snapped[1]).abs()
                        > HIGHLIGHT_POINT_EPSILON
                });
                if should_push {
                    draft.points.push(snapped);
                }
            }
        }
        Some(ActiveDraft::BoxDraw(draft)) => {
            draft.rect = box_rect(draft.press, image_point, shift_held);
        }
        Some(ActiveDraft::CalloutDraw(draft)) => {
            let point = if shift_held {
                snap_to_45(draft.press, image_point)
            } else {
                image_point
            };
            if draft.command {
                draft.head = draft.press;
                draft.anchor = point;
            } else {
                draft.anchor = draft.press;
                draft.head = point;
            }
        }
        _ => {}
    }
}

/// Point the cursor at the part of an annotation under the pointer.
fn update_selection_cursor(
    ui: &egui::Ui,
    response: &egui::Response,
    state: &EditorState,
    transform: &ViewportTransform,
) {
    let dragging = matches!(
        state.active_draft,
        Some(ActiveDraft::AnnotationDrag { .. } | ActiveDraft::LayerDrag { .. })
    );
    if !dragging && !response.hovered() {
        return;
    }
    let Some(pointer) = ui.ctx().input(|input| input.pointer.latest_pos()) else {
        return;
    };
    // A live drag knows its own grip; the committed item may be far behind the
    // pointer, so a hit test would lose the cursor.
    if let Some(ActiveDraft::LayerDrag { grip, .. }) = &state.active_draft {
        ui.ctx().set_cursor_icon(match grip {
            LayerGrip::Body => egui::CursorIcon::Move,
            LayerGrip::Corner(corner) => corner_cursor(*corner),
        });
        return;
    }
    if let Some(ActiveDraft::AnnotationDrag { grip, .. }) = &state.active_draft {
        ui.ctx().set_cursor_icon(match grip {
            Grip::Body => egui::CursorIcon::Move,
            Grip::ArrowStart | Grip::ArrowEnd | Grip::TextRotate | Grip::CalloutHead => {
                egui::CursorIcon::Grabbing
            }
            Grip::Corner(corner) => corner_cursor(*corner),
        });
        return;
    }
    if state.active_tool == ToolKind::Select {
        if !image_rect_of(transform).contains(pointer) {
            return;
        }
        let image_point = transform.screen_to_image([pointer.x, pointer.y]);
        let Some(target) = state.select_for_select_tool(
            image_point,
            selection_tolerance(transform),
            transform.points_per_pixel(),
        ) else {
            return;
        };
        let icon = match target {
            SelectTarget::Annotation(_, grip) => selection_grip_cursor(grip, response),
            SelectTarget::Layer(_, LayerGrip::Body) => egui::CursorIcon::Move,
            SelectTarget::Layer(_, LayerGrip::Corner(corner)) => corner_cursor(corner),
        };
        ui.ctx().set_cursor_icon(icon);
        return;
    }
    if inline_label_hit(ui, state, transform, pointer).is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
        return;
    }
    // An arrow outside the image is not visible, so it must not change the
    // cursor either.
    if !image_rect_of(transform).contains(pointer) {
        return;
    }
    let image_point = transform.screen_to_image([pointer.x, pointer.y]);
    let Some((_, grip)) = state.target_at(
        image_point,
        selection_tolerance(transform),
        transform.points_per_pixel(),
    ) else {
        return;
    };

    ui.ctx()
        .set_cursor_icon(selection_grip_cursor(grip, response));
}

/// Cursor that matches an annotation grip.
fn selection_grip_cursor(grip: Grip, response: &egui::Response) -> egui::CursorIcon {
    match grip {
        Grip::Body => egui::CursorIcon::Move,
        Grip::ArrowStart | Grip::ArrowEnd | Grip::TextRotate | Grip::CalloutHead => {
            if response.is_pointer_button_down_on() {
                egui::CursorIcon::Grabbing
            } else {
                egui::CursorIcon::Grab
            }
        }
        Grip::Corner(corner) => corner_cursor(corner),
    }
}

/// Start an annotation or layer drag when the `Select` tool is pressed.
fn handle_select_press(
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

    let tolerance = selection_tolerance(transform);
    let inside_image = image_rect_of(transform).contains(pointer);
    let target =
        match state.select_for_select_tool(image_point, tolerance, transform.points_per_pixel()) {
            Some(SelectTarget::Annotation(index, grip)) if inside_image || grip != Grip::Body => {
                Some(SelectTarget::Annotation(index, grip))
            }
            Some(SelectTarget::Annotation(..)) => {
                // A clipped annotation body in the grey margin has no visible ink,
                // so fall through to the layers and then to a cleared selection.
                state
                    .layer_target_at(image_point, tolerance)
                    .map(|(id, grip)| SelectTarget::Layer(id, grip))
            }
            other => other,
        };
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

/// Commit or cancel a layer drag on a primary release event.
fn finish_layer_release(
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

/// Cursor that matches the diagonal a corner handle resizes along.
pub(super) fn corner_cursor(corner: Corner) -> egui::CursorIcon {
    match corner {
        Corner::TopLeft | Corner::BottomRight => egui::CursorIcon::ResizeNwSe,
        Corner::TopRight | Corner::BottomLeft => egui::CursorIcon::ResizeNeSw,
    }
}

/// First primary button release in this frame's input and its modifiers.
///
/// A frame can hold an old release, a new press, and another release. The first
/// release ends the live gesture; later releases belong to the next one.
fn release_pointer_event(ctx: &egui::Context) -> Option<(Pos2, egui::Modifiers)> {
    ctx.input(|input| {
        input.events.iter().find_map(|event| match event {
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers,
            } => Some((*pos, *modifiers)),
            _ => None,
        })
    })
}

/// Position of the first primary button release in this frame's input, if any.
pub(super) fn release_pointer_pos(ctx: &egui::Context) -> Option<Pos2> {
    release_pointer_event(ctx).map(|(pos, _)| pos)
}

/// Position of the primary button press in this frame's input, if any.
pub(super) fn press_pointer_pos(ctx: &egui::Context) -> Option<Pos2> {
    ctx.input(|input| {
        input.events.iter().rev().find_map(|event| match event {
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                ..
            } => Some(*pos),
            _ => None,
        })
    })
}

/// Modifiers carried by the primary button press in this frame's input.
///
/// The press event, not the frame-global modifier snapshot, is what the user
/// held when the gesture started; a modifier released later in the frame must
/// not change the latched fill or spotlight mode.
fn press_modifiers(ctx: &egui::Context) -> egui::Modifiers {
    ctx.input(|input| {
        input
            .events
            .iter()
            .rev()
            .find_map(|event| match event {
                egui::Event::PointerButton {
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers,
                    ..
                } => Some(*modifiers),
                _ => None,
            })
            .unwrap_or_default()
    })
}

/// First primary release after the last primary press, with its modifiers.
///
/// A press can arm a new drag in the same frame that a release arrives; only a
/// release after the press belongs to that drag, never the one that ended the
/// previous gesture.
fn release_after_press(ctx: &egui::Context) -> Option<(Pos2, egui::Modifiers)> {
    ctx.input(|input| {
        let last_press = input.events.iter().rposition(|event| {
            matches!(
                event,
                egui::Event::PointerButton {
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    ..
                }
            )
        })?;
        input.events[last_press + 1..]
            .iter()
            .find_map(|event| match event {
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers,
                } => Some((*pos, *modifiers)),
                _ => None,
            })
    })
}

/// Whether a primary press comes after the first primary release this frame.
///
/// The release ends the old gesture; a press later in the same frame must still
/// reach the normal press handling instead of being dropped with it.
fn primary_press_after_release(ctx: &egui::Context) -> bool {
    ctx.input(|input| {
        let Some(release) = input.events.iter().position(|event| {
            matches!(
                event,
                egui::Event::PointerButton {
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    ..
                }
            )
        }) else {
            return false;
        };
        input.events[release + 1..].iter().any(|event| {
            matches!(
                event,
                egui::Event::PointerButton {
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    ..
                }
            )
        })
    })
}

/// Finish or drop an armed annotation drag on a primary release event.
///
/// Returns whether the release belonged to the annotation drag. A release is a
/// move when egui reports a drag or when the primary press travelled farther
/// than egui's click distance; that travel keeps a fast drag, a batch with a new
/// press, and a drag that comes back near its start from becoming a click.
/// Otherwise the release is a click: it keeps the selection and drops the armed
/// preview. `pointer` is the release position; for a live drag it is the first
/// primary release of the frame.
fn finish_annotation_release(
    ctx: &egui::Context,
    state: &mut EditorState,
    transform: &ViewportTransform,
    pointer: Pos2,
    escape: bool,
    shift_held: bool,
) -> bool {
    if !matches!(state.active_draft, Some(ActiveDraft::AnnotationDrag { .. })) {
        return false;
    }

    if escape {
        state.gestures.clear_annotation_press();
        state.clear_selection();
        state.gestures.suppress_gesture_until_release();
        return true;
    }

    let travelled = state.gestures.annotation_press().is_some_and(|press| {
        press.travelled || travelled_past_click_distance(ctx, Pos2::from(press.screen), pointer)
    });
    if ctx.input(|input| input.pointer.is_decidedly_dragging()) || travelled {
        let image_point = annotation_drag_point(state, transform, pointer)
            .unwrap_or_else(|| transform.screen_to_image([pointer.x, pointer.y]));
        state.update_annotation_drag(image_point, shift_held);
        if let Err(err) = state.finish_annotation_edit() {
            state.set_status(err.to_string(), true);
        }
    } else {
        state.cancel_annotation_edit();
    }
    state.gestures.clear_annotation_press();
    true
}

/// Whether the pointer travelled farther from the press than egui's click
/// distance.
///
/// `is_decidedly_dragging` is false in a frame that holds both the release and a
/// new press, and egui forgets the press origin when a secondary button is
/// released, so the distance from the gesture's own screen press classifies the
/// move. Screen points keep the threshold independent of the zoom.
pub(super) fn travelled_past_click_distance(
    ctx: &egui::Context,
    press: Pos2,
    pointer: Pos2,
) -> bool {
    let max_click_distance = ctx.options(|options| options.input_options.max_click_dist);
    press.distance(pointer) > max_click_distance
}

/// Commit or cancel an arrow or highlight draft on a primary release event.
///
/// egui ends its drag on the release of any button, so a secondary release
/// during a stroke makes the later primary release miss `drag_stopped_by`.
/// The release event itself ends the stroke at `pointer`. An Escape in the
/// release frame cancels instead of committing, because egui aborts its drag on
/// Escape while the button is still down and the stop that follows must not
/// commit what the user cancelled.
fn finish_shape_release(
    state: &mut EditorState,
    transform: &ViewportTransform,
    pointer: Pos2,
    escape: bool,
    shift_held: bool,
) {
    if escape {
        state.cancel_draft();
        return;
    }
    update_draft_point(
        state,
        transform.screen_to_image([pointer.x, pointer.y]),
        shift_held,
    );
    state.commit_shape_draft();
}

#[cfg(test)]
#[path = "input_tests.rs"]
mod tests;
