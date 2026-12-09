use std::sync::Arc;

use egui::Pos2;
use image::{Rgba, RgbaImage};
use minisnap_core::config::UploadDestination;
use minisnap_core::document::{Annotation, AnnotationRect, CropRect, EditCommand};

use crate::editor_state::{
    ActiveDraft, BoxDraft, CropDraft, DEFAULT_BLUR_STRENGTH, EditorState, ToolKind, UploadStatus,
    ViewportTransform,
};

use super::super::fonts::configure_egui_fonts;
use super::super::test_helpers::{
    add_test_arrow, add_test_text, assert_points_close_with_context, click_canvas_at,
    command_modifiers, draw_editor_frame, editor_context, image_screen_rect, key_event,
    pointer_button, run_editor, run_editor_cursor, run_frame, run_frame_at_time,
    run_frame_with_modifiers, settled_canvas_transform, start_canvas_drag, swatch_ink, test_arrow,
    test_state, test_text, text_centre,
};
use super::super::text_edit::inline_text_id;
use crate::editor_state::SelectedItem;

#[test]
fn test_canvas_click_commits_active_text_draft_instead_of_replacing_it() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Text);

    let text_position = egui::pos2(300.0, 300.0);
    run_frame(
        &ctx,
        &mut state,
        vec![egui::Event::PointerMoved(text_position)],
    );
    run_frame(&ctx, &mut state, vec![pointer_button(text_position, true)]);
    run_frame(&ctx, &mut state, vec![pointer_button(text_position, false)]);
    assert!(
        matches!(state.active_draft, Some(ActiveDraft::Text(_))),
        "clicking with the text tool starts a text draft"
    );

    run_frame(
        &ctx,
        &mut state,
        vec![egui::Event::Text("hello".to_string())],
    );

    let outside = egui::pos2(700.0, 500.0);
    run_frame(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(outside),
            pointer_button(outside, true),
        ],
    );
    run_frame(&ctx, &mut state, vec![pointer_button(outside, false)]);

    assert!(
        state.active_draft.is_none(),
        "clicking outside the inline editor must commit, not replace, the draft"
    );
    assert_eq!(state.document.annotations.len(), 1);
    match &state.document.annotations[0] {
        Annotation::Text { content, .. } => assert_eq!(content, "hello"),
        other => panic!("expected a text annotation, got {other:?}"),
    }
}

#[test]
fn test_releasing_an_arrow_drag_commits_the_annotation() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Arrow);

    let end = start_canvas_drag(&ctx, &mut state, egui::vec2(60.0, 20.0));
    let further = end + egui::vec2(40.0, 0.0);
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(further)]);
    run_frame(&ctx, &mut state, vec![pointer_button(further, false)]);

    assert!(
        state.active_draft.is_none(),
        "the committed draft is cleared"
    );
    assert_eq!(state.document.annotations.len(), 1);
    match &state.document.annotations[0] {
        Annotation::Arrow { .. } => {}
        other => panic!("expected an arrow annotation, got {other:?}"),
    }
}

#[test]
fn test_shift_highlight_drag_snaps_from_anchor_and_keeps_two_points() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Highlight);

    let anchor_screen = egui::pos2(300.0, 300.0);
    run_frame(
        &ctx,
        &mut state,
        vec![egui::Event::PointerMoved(anchor_screen)],
    );
    run_frame(&ctx, &mut state, vec![pointer_button(anchor_screen, true)]);

    let shift = egui::Modifiers {
        shift: true,
        ..Default::default()
    };

    run_frame_with_modifiers(
        &ctx,
        &mut state,
        vec![egui::Event::PointerMoved(egui::pos2(520.0, 340.0))],
        shift,
    );

    let anchor = match state.active_draft.as_ref() {
        Some(ActiveDraft::Highlight(draft)) => draft
            .points
            .first()
            .copied()
            .expect("the drag seeds the anchor"),
        other => panic!("expected a highlight draft, got {other:?}"),
    };

    run_frame_with_modifiers(
        &ctx,
        &mut state,
        vec![egui::Event::PointerMoved(egui::pos2(560.0, 380.0))],
        shift,
    );
    match state.active_draft.as_ref() {
        Some(ActiveDraft::Highlight(draft)) => {
            assert_eq!(
                draft.points.len(),
                2,
                "a shift drag keeps the anchor and one snapped point"
            );
            assert_eq!(draft.points[0], anchor);
            assert!(
                draft.points[1][0] > anchor[0],
                "the snapped point follows the horizontal drag"
            );
            assert_eq!(
                draft.points[1][1], anchor[1],
                "the snapped point must stay on the anchor row"
            );
        }
        other => panic!("expected a highlight draft, got {other:?}"),
    }

    run_frame_with_modifiers(
        &ctx,
        &mut state,
        vec![egui::Event::PointerMoved(egui::pos2(620.0, 360.0))],
        shift,
    );
    match state.active_draft.as_ref() {
        Some(ActiveDraft::Highlight(draft)) => {
            assert_eq!(
                draft.points.len(),
                2,
                "perpendicular jitter must update the snapped point in place"
            );
            assert!(
                draft.points[1][0] > anchor[0],
                "the dominant horizontal drag keeps the snapped point ahead of the anchor"
            );
            assert_eq!(
                draft.points[1][1], anchor[1],
                "the snapped point must stay on the anchor row after jitter"
            );
        }
        other => panic!("expected a highlight draft, got {other:?}"),
    }
}

#[test]
fn test_arrow_drag_starting_outside_the_image_grows_the_document() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Arrow);

    run_editor(&ctx, &mut state, Vec::new());
    let canvas =
        crate::test_support::widget_rect("canvas").expect("the canvas rectangle is recorded");
    let start = egui::pos2(canvas.left() + 100.0, canvas.center().y);

    run_editor(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(start),
            pointer_button(start, true),
        ],
    );

    let outside = start + egui::vec2(30.0, 0.0);
    run_editor(&ctx, &mut state, vec![egui::Event::PointerMoved(outside)]);
    assert!(
        matches!(state.active_draft, Some(ActiveDraft::Arrow(_))),
        "the drag must start an arrow draft outside the image"
    );

    let further_outside = outside + egui::vec2(40.0, 0.0);
    run_editor(
        &ctx,
        &mut state,
        vec![egui::Event::PointerMoved(further_outside)],
    );
    let clips = crate::test_support::frame_vector_clip_rects(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    let canvas =
        crate::test_support::widget_rect("canvas").expect("the canvas rectangle is recorded");
    assert!(
        clips.iter().any(|clip| {
            (clip.min - canvas.min).length() < 0.5 && (clip.max - canvas.max).length() < 0.5
        }),
        "the draft must be clipped to the whole canvas, not the image: {clips:?}"
    );

    let inside = canvas.center();
    run_editor(&ctx, &mut state, vec![egui::Event::PointerMoved(inside)]);
    run_editor(&ctx, &mut state, vec![pointer_button(inside, false)]);

    assert!(state.active_draft.is_none(), "the arrow is committed");
    assert_eq!(state.document.annotations.len(), 1);
    assert!(matches!(
        state.document.annotations[0],
        Annotation::Arrow { .. }
    ));
    assert!(
        state.document.width() > 200,
        "the canvas must grow to the left of the start point"
    );
    assert_eq!(state.texture_key().revision, 1);
}

fn wants_start_drag(commands: &[egui::ViewportCommand]) -> bool {
    commands
        .iter()
        .any(|command| matches!(command, egui::ViewportCommand::StartDrag))
}

/// Press the primary button on `start`, move to `target` with it held, then
/// release, and check that no frame asks the window to start dragging.
fn drag_without_window_drag(
    ctx: &egui::Context,
    state: &mut EditorState,
    label: &str,
    start: egui::Pos2,
    target: egui::Pos2,
) {
    let commands = crate::test_support::frame_viewport_commands(
        ctx,
        vec![
            egui::Event::PointerMoved(start),
            pointer_button(start, true),
        ],
        |ctx| {
            let _ = draw_editor_frame(ctx, state);
        },
    );
    assert!(
        !wants_start_drag(&commands),
        "pressing {label} must not start a window drag: {commands:?}"
    );

    let commands = crate::test_support::frame_viewport_commands(
        ctx,
        vec![egui::Event::PointerMoved(target)],
        |ctx| {
            let _ = draw_editor_frame(ctx, state);
        },
    );
    assert!(
        !wants_start_drag(&commands),
        "dragging {label} must not start a window drag: {commands:?}"
    );

    let commands = crate::test_support::frame_viewport_commands(
        ctx,
        vec![pointer_button(target, false)],
        |ctx| {
            let _ = draw_editor_frame(ctx, state);
        },
    );
    assert!(
        !wants_start_drag(&commands),
        "releasing {label} must not start a window drag: {commands:?}"
    );
}

#[test]
fn test_editor_controls_do_not_start_a_window_drag() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(120, 90);
    let draw = |ctx: &egui::Context, state: &mut EditorState| {
        let _ = draw_editor_frame(ctx, state);
    };

    crate::test_support::click_widget(&ctx, "tool_highlight", |ctx| draw(ctx, &mut state));
    assert_eq!(
        state.active_tool,
        ToolKind::Highlight,
        "the Highlight click must reach the tool"
    );
    crate::test_support::frame_viewport_commands(&ctx, Vec::new(), |ctx| draw(ctx, &mut state));

    let swatch =
        crate::test_support::widget_rect("swatch_blue").expect("the Blue swatch is recorded");
    drag_without_window_drag(
        &ctx,
        &mut state,
        "the Blue swatch",
        swatch.center(),
        swatch.center() + egui::vec2(40.0, 0.0),
    );

    let slider = crate::test_support::widget_rect("size_slider")
        .expect("the highlight size slider is recorded");
    let start = slider.center();
    let target = egui::pos2(slider.right() - 1.0, start.y);
    let commands = crate::test_support::frame_viewport_commands(
        &ctx,
        vec![
            egui::Event::PointerMoved(start),
            pointer_button(start, true),
        ],
        |ctx| draw(ctx, &mut state),
    );
    assert!(
        !wants_start_drag(&commands),
        "pressing the size slider must not start a window drag: {commands:?}"
    );
    let width_after_press = state.highlight_width;
    let commands = crate::test_support::frame_viewport_commands(
        &ctx,
        vec![egui::Event::PointerMoved(target)],
        |ctx| draw(ctx, &mut state),
    );
    assert!(
        !wants_start_drag(&commands),
        "dragging the size slider must not start a window drag: {commands:?}"
    );
    assert!(
        state.highlight_width > width_after_press,
        "the slider drag must increase the width from {}, got {}",
        width_after_press,
        state.highlight_width
    );
    let commands = crate::test_support::frame_viewport_commands(
        &ctx,
        vec![pointer_button(target, false)],
        |ctx| draw(ctx, &mut state),
    );
    assert!(
        !wants_start_drag(&commands),
        "releasing the size slider must not start a window drag: {commands:?}"
    );

    let arrow =
        crate::test_support::widget_rect("tool_arrow").expect("the Arrow button is recorded");
    drag_without_window_drag(
        &ctx,
        &mut state,
        "the Arrow tool",
        arrow.center(),
        arrow.center() + egui::vec2(40.0, 0.0),
    );
    assert_eq!(
        state.active_tool,
        ToolKind::Highlight,
        "dragging an inactive tool must not switch tools"
    );

    let group_gap = {
        let tools_right = crate::test_support::widget_rect("tool_resize")
            .expect("the Resize button is recorded")
            .right();
        let inks_left = crate::test_support::widget_rect("swatch_red")
            .expect("the Red swatch is recorded")
            .left();
        egui::pos2((tools_right + inks_left) / 2.0, start.y)
    };
    let commands = crate::test_support::frame_viewport_commands(
        &ctx,
        vec![
            egui::Event::PointerMoved(group_gap),
            pointer_button(group_gap, true),
        ],
        |ctx| draw(ctx, &mut state),
    );
    assert!(
        !wants_start_drag(&commands),
        "a press in the gap alone must not start a window drag: {commands:?}"
    );
    let commands = crate::test_support::frame_viewport_commands(
        &ctx,
        vec![egui::Event::PointerMoved(group_gap + egui::vec2(40.0, 0.0))],
        |ctx| draw(ctx, &mut state),
    );
    assert!(
        wants_start_drag(&commands),
        "dragging from the gap between groups must move the window: {commands:?}"
    );
    crate::test_support::frame_viewport_commands(
        &ctx,
        vec![pointer_button(group_gap + egui::vec2(40.0, 0.0), false)],
        |ctx| draw(ctx, &mut state),
    );

    state.select_tool(ToolKind::Arrow);
    crate::test_support::frame_viewport_commands(&ctx, Vec::new(), |ctx| draw(ctx, &mut state));
    let size_label =
        crate::test_support::widget_rect("size_label").expect("the size label is recorded");
    let press = size_label.center();
    let commands = crate::test_support::frame_viewport_commands(
        &ctx,
        vec![
            egui::Event::PointerMoved(press),
            pointer_button(press, true),
        ],
        |ctx| draw(ctx, &mut state),
    );
    assert!(
        !wants_start_drag(&commands),
        "pressing the size label must not start a window drag: {commands:?}"
    );
    let commands = crate::test_support::frame_viewport_commands(
        &ctx,
        vec![egui::Event::PointerMoved(press + egui::vec2(40.0, 0.0))],
        |ctx| draw(ctx, &mut state),
    );
    assert!(
        wants_start_drag(&commands),
        "dragging from the size label must move the window: {commands:?}"
    );
    crate::test_support::frame_viewport_commands(
        &ctx,
        vec![pointer_button(press + egui::vec2(40.0, 0.0), false)],
        |ctx| draw(ctx, &mut state),
    );

    crate::test_support::frame_viewport_commands(&ctx, Vec::new(), |ctx| draw(ctx, &mut state));
    let dimensions = crate::test_support::widget_rect("image_size")
        .expect("the image dimensions label is recorded");
    let press = dimensions.center();
    let commands = crate::test_support::frame_viewport_commands(
        &ctx,
        vec![
            egui::Event::PointerMoved(press),
            pointer_button(press, true),
        ],
        |ctx| draw(ctx, &mut state),
    );
    assert!(
        !wants_start_drag(&commands),
        "pressing the image dimensions label must not start a window drag: {commands:?}"
    );
    let commands = crate::test_support::frame_viewport_commands(
        &ctx,
        vec![egui::Event::PointerMoved(press + egui::vec2(40.0, 0.0))],
        |ctx| draw(ctx, &mut state),
    );
    assert!(
        !wants_start_drag(&commands),
        "dragging from the image dimensions label must not move the window: {commands:?}"
    );
}

#[test]
fn test_a_drag_from_the_status_panel_does_not_reach_the_canvas() {
    let ctx = editor_context();
    let mut state = test_state(400, 300);
    state.apply_upload_status(UploadStatus::Problem {
        message: "Upload failed".to_string(),
        retry: Some(UploadDestination::Sftp),
    });

    run_editor(&ctx, &mut state, Vec::new());
    run_editor(&ctx, &mut state, Vec::new());

    let status =
        crate::test_support::widget_rect("canvas_status").expect("the status frame is recorded");
    let start = egui::pos2(status.left() + 2.0, status.center().y);
    let end = start + egui::vec2(30.0, 30.0);
    run_editor(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(start),
            pointer_button(start, true),
        ],
    );
    run_editor(&ctx, &mut state, vec![egui::Event::PointerMoved(end)]);
    run_editor(&ctx, &mut state, vec![pointer_button(end, false)]);

    assert!(
        state.document.annotations.is_empty(),
        "a drag that starts on the status must not draw an annotation"
    );
    assert!(
        state.active_draft.is_none(),
        "a drag that starts on the status must not start a draft"
    );
}

#[test]
fn test_arrow_click_selects_in_each_drawing_tool() {
    for tool in [ToolKind::Arrow, ToolKind::Highlight, ToolKind::Text] {
        let ctx = editor_context();
        let mut state = test_state(200, 150);
        state.select_tool(tool);
        add_test_arrow(
            &mut state,
            test_arrow([20.0, 40.0], [120.0, 40.0], swatch_ink("Red"), 4.0),
        );
        let transform = settled_canvas_transform(&ctx, &mut state);
        let midpoint = Pos2::from(transform.image_to_screen([70.0, 40.0]));

        click_canvas_at(&ctx, &mut state, midpoint);

        assert_eq!(
            state.selection,
            Some(SelectedItem::Annotation(0)),
            "{tool:?} must select the arrow"
        );
        assert_eq!(state.active_tool, tool, "the click must keep the tool");
        assert!(
            state.active_draft.is_none(),
            "{tool:?} must not start a draft"
        );
        assert_eq!(state.document.annotations.len(), 1);
    }
}

#[test]
fn test_click_with_subthreshold_motion_preserves_geometry_and_history() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    add_test_arrow(
        &mut state,
        test_arrow([20.0, 40.0], [120.0, 40.0], swatch_ink("Red"), 4.0),
    );
    let original = state.document.annotations[0].clone();
    let transform = settled_canvas_transform(&ctx, &mut state);
    let start = Pos2::from(transform.image_to_screen([70.0, 40.0]));
    let end = start + egui::vec2(2.0, 0.0);

    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(start)]);
    run_frame(&ctx, &mut state, vec![pointer_button(start, true)]);
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(end)]);
    run_frame(&ctx, &mut state, vec![pointer_button(end, false)]);

    assert_eq!(state.selection, Some(SelectedItem::Annotation(0)));
    assert!(state.active_draft.is_none());
    assert_eq!(state.document.annotations[0], original);
    assert!(
        !state.document.can_undo(),
        "a subthreshold drag adds no step"
    );
}

#[test]
fn test_empty_press_keeps_each_drawing_tool_behavior() {
    let cases = [ToolKind::Arrow, ToolKind::Highlight, ToolKind::Text];
    for tool in cases {
        let ctx = editor_context();
        let mut state = test_state(200, 150);
        state.select_tool(tool);
        add_test_arrow(
            &mut state,
            test_arrow([10.0, 10.0], [40.0, 10.0], swatch_ink("Red"), 4.0),
        );
        state.selection = Some(SelectedItem::Annotation(0));
        let transform = settled_canvas_transform(&ctx, &mut state);
        let empty = Pos2::from(transform.image_to_screen([160.0, 120.0]));

        run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(empty)]);
        run_frame(&ctx, &mut state, vec![pointer_button(empty, true)]);
        if tool == ToolKind::Text {
            run_frame(&ctx, &mut state, vec![pointer_button(empty, false)]);
            assert!(
                matches!(state.active_draft, Some(ActiveDraft::Text(_))),
                "an empty press with Text starts a label"
            );
            assert_eq!(state.selection, None);
            assert_eq!(state.document.annotations.len(), 1);
            continue;
        }

        let target = empty + egui::vec2(80.0, 40.0);
        run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(target)]);
        // The drag starts on the target frame and only then tracks the pointer.
        let finish = target + egui::vec2(40.0, 20.0);
        run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(finish)]);
        run_frame(&ctx, &mut state, vec![pointer_button(finish, false)]);
        assert_eq!(state.selection, None, "{tool:?} clears on an empty press");
        assert_eq!(
            state.document.annotations.len(),
            2,
            "{tool:?} still draws from an empty press"
        );
        match (tool, &state.document.annotations[1]) {
            (ToolKind::Arrow, Annotation::Arrow { .. })
            | (ToolKind::Highlight, Annotation::Highlight { .. }) => {}
            (_, other) => panic!("expected a {tool:?} annotation, got {other:?}"),
        }
    }
}

#[test]
fn test_arrow_drag_escape_ignores_release() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    add_test_arrow(
        &mut state,
        test_arrow([20.0, 40.0], [120.0, 40.0], swatch_ink("Red"), 4.0),
    );
    let original = state.document.annotations[0].clone();
    let transform = settled_canvas_transform(&ctx, &mut state);
    let start = Pos2::from(transform.image_to_screen([70.0, 40.0]));
    let target = start + egui::vec2(60.0, 30.0);

    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(start)]);
    run_frame(&ctx, &mut state, vec![pointer_button(start, true)]);
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(target)]);
    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::Escape, egui::Modifiers::default())],
    );
    run_frame(&ctx, &mut state, vec![pointer_button(target, false)]);
    run_frame(&ctx, &mut state, Vec::new());

    assert_eq!(state.selection, None);
    assert!(state.active_draft.is_none());
    assert_eq!(state.document.annotations, vec![original]);
    assert!(!state.document.can_undo(), "Escape adds no history");
}

#[test]
fn test_arrow_drag_release_outside_canvas_commits() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    add_test_arrow(
        &mut state,
        test_arrow([20.0, 40.0], [120.0, 40.0], swatch_ink("Red"), 4.0),
    );
    let transform = settled_canvas_transform(&ctx, &mut state);
    let canvas = crate::test_support::widget_rect("canvas").expect("the canvas is recorded");
    let start = Pos2::from(transform.image_to_screen([70.0, 40.0]));
    let release = Pos2::new(canvas.center().x, canvas.top() - 10.0);

    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(start)]);
    run_frame(&ctx, &mut state, vec![pointer_button(start, true)]);
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(release)]);
    run_frame(&ctx, &mut state, vec![pointer_button(release, false)]);

    let anchor = transform.screen_to_image([start.x, start.y]);
    let end = transform.screen_to_image([release.x, release.y]);
    let delta = [end[0] - anchor[0], end[1] - anchor[1]];
    let expected = test_arrow(
        [20.0 + delta[0], 40.0 + delta[1]],
        [120.0 + delta[0], 40.0 + delta[1]],
        swatch_ink("Red"),
        4.0,
    );
    assert_eq!(state.selection, Some(SelectedItem::Annotation(0)));
    assert_eq!(
        state.document.annotations,
        vec![expected],
        "the release outside the canvas must move the arrow to the sampled point"
    );
    assert!(state.document.can_undo());
}

#[test]
fn test_pointer_handle_rotates_a_label_at_the_top_edge() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(200, 150);
    let annotation = test_text([20.0, 0.0], "turn", 0.0);
    add_test_text(&mut state, annotation.clone());
    state.selection = Some(SelectedItem::Annotation(0));
    let transform = settled_canvas_transform(&ctx, &mut state);
    let centre = text_centre(&annotation);
    let handle = EditorState::text_rotation_handle(&annotation, transform.points_per_pixel())
        .expect("the label exposes a rotation handle");
    let start = Pos2::from(transform.image_to_screen(handle));
    let target = Pos2::from(transform.image_to_screen([centre[0] + 60.0, centre[1]]));
    assert!(
        !image_screen_rect(&transform).contains(start),
        "the rotation handle must sit outside the image"
    );

    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(start)]);
    run_frame(&ctx, &mut state, vec![pointer_button(start, true)]);
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(target)]);
    run_frame(&ctx, &mut state, vec![pointer_button(target, false)]);

    assert_eq!(
        state.selection,
        Some(SelectedItem::Annotation(0)),
        "the handle press keeps the label"
    );
    match &state.document.annotations[0] {
        Annotation::Text {
            rotation_radians, ..
        } => assert!(
            (rotation_radians - std::f32::consts::FRAC_PI_2).abs() < 1e-4,
            "the pointer drag must commit the computed angle: {rotation_radians}"
        ),
        other => panic!("expected text, got {other:?}"),
    }
}

#[test]
fn test_crop_double_click_does_not_start_text_edit() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Crop);
    state.active_draft = Some(ActiveDraft::Crop {
        draft: CropDraft {
            anchor: [10.0, 10.0],
            current: [50.0, 50.0],
        },
        drag: None,
    });
    let annotation = test_text([120.0, 20.0], "label", 0.0);
    add_test_text(&mut state, annotation.clone());
    let centre = text_centre(&annotation);
    let transform = settled_canvas_transform(&ctx, &mut state);
    let target = Pos2::from(transform.image_to_screen(centre));

    click_canvas_at(&ctx, &mut state, target);
    click_canvas_at(&ctx, &mut state, target);

    assert!(
        matches!(state.active_draft, Some(ActiveDraft::Crop { .. })),
        "Crop keeps its routing on a double click"
    );
    assert!(
        !matches!(state.active_draft, Some(ActiveDraft::Text(_))),
        "a double click in Crop must not open the text editor"
    );
}

#[test]
fn test_resize_double_click_does_not_start_text_edit() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Resize);
    let annotation = test_text([120.0, 20.0], "label", 0.0);
    add_test_text(&mut state, annotation.clone());
    let centre = text_centre(&annotation);
    let transform = settled_canvas_transform(&ctx, &mut state);
    let target = Pos2::from(transform.image_to_screen(centre));

    click_canvas_at(&ctx, &mut state, target);
    click_canvas_at(&ctx, &mut state, target);

    assert!(
        state.resize_popover.is_none(),
        "a double click must close the popover"
    );
    assert_eq!(state.active_tool, ToolKind::Arrow);
    assert!(
        !matches!(state.active_draft, Some(ActiveDraft::Text(_))),
        "a double click with Resize open must not start the text editor"
    );
    assert_eq!(state.document.annotations.len(), 1);
    assert_eq!(state.selection, Some(SelectedItem::Annotation(0)));
}

#[test]
fn test_text_tool_drag_on_arrow_moves_it_instead_of_opening_a_field() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Text);
    add_test_arrow(
        &mut state,
        test_arrow([20.0, 40.0], [120.0, 40.0], swatch_ink("Red"), 4.0),
    );
    let transform = settled_canvas_transform(&ctx, &mut state);
    let start = Pos2::from(transform.image_to_screen([70.0, 40.0]));
    let target = start + egui::vec2(40.0, 20.0);

    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(start)]);
    run_frame(&ctx, &mut state, vec![pointer_button(start, true)]);
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(target)]);
    run_frame(&ctx, &mut state, vec![pointer_button(target, false)]);
    run_frame(&ctx, &mut state, Vec::new());

    assert_eq!(state.selection, Some(SelectedItem::Annotation(0)));
    assert!(
        state.active_draft.is_none(),
        "a drag on an arrow must not open a text field"
    );
    assert_eq!(state.document.annotations.len(), 1);
    assert!(state.document.can_undo(), "the drag commits the move");
    let anchor = transform.screen_to_image([start.x, start.y]);
    let end = transform.screen_to_image([target.x, target.y]);
    let delta = [end[0] - anchor[0], end[1] - anchor[1]];
    assert_eq!(
        state.document.annotations[0],
        test_arrow(
            [20.0 + delta[0], 40.0 + delta[1]],
            [120.0 + delta[0], 40.0 + delta[1]],
            swatch_ink("Red"),
            4.0
        )
    );
}

#[test]
fn test_one_frame_tap_selects_the_arrow_without_arming_a_drag() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    add_test_arrow(
        &mut state,
        test_arrow([20.0, 40.0], [120.0, 40.0], swatch_ink("Red"), 4.0),
    );
    let original = state.document.annotations[0].clone();
    let transform = settled_canvas_transform(&ctx, &mut state);
    let point = Pos2::from(transform.image_to_screen([70.0, 40.0]));

    run_frame(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(point),
            pointer_button(point, true),
            pointer_button(point, false),
        ],
    );

    assert_eq!(
        state.selection,
        Some(SelectedItem::Annotation(0)),
        "a tap must select"
    );
    assert!(
        state.active_draft.is_none(),
        "a tap must not leave a drag armed"
    );
    assert_eq!(state.document.annotations[0], original);
    assert!(!state.document.can_undo(), "a tap changes nothing");
}

#[test]
fn test_one_frame_move_resolves_the_hit_at_the_press_position() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    add_test_arrow(
        &mut state,
        test_arrow([20.0, 40.0], [120.0, 40.0], swatch_ink("Red"), 4.0),
    );
    add_test_arrow(
        &mut state,
        test_arrow([120.0, 110.0], [180.0, 110.0], swatch_ink("Red"), 4.0),
    );
    let transform = settled_canvas_transform(&ctx, &mut state);
    let press = Pos2::from(transform.image_to_screen([70.0, 40.0]));
    let moved = Pos2::from(transform.image_to_screen([150.0, 110.0]));

    run_frame(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(press),
            pointer_button(press, true),
            egui::Event::PointerMoved(moved),
            pointer_button(moved, false),
        ],
    );

    assert_eq!(
        state.selection,
        Some(SelectedItem::Annotation(0)),
        "the press position, not the moved position, must pick the arrow"
    );
    assert!(state.active_draft.is_none());
}

#[test]
fn test_fast_drag_release_in_one_frame_commits_at_the_release() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    add_test_arrow(
        &mut state,
        test_arrow([20.0, 40.0], [120.0, 40.0], swatch_ink("Red"), 4.0),
    );
    let transform = settled_canvas_transform(&ctx, &mut state);
    let start = Pos2::from(transform.image_to_screen([70.0, 40.0]));
    let target = start + egui::vec2(60.0, 30.0);

    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(start)]);
    run_frame(&ctx, &mut state, vec![pointer_button(start, true)]);
    run_frame(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(target),
            pointer_button(target, false),
        ],
    );
    run_frame(&ctx, &mut state, Vec::new());

    assert!(
        state.active_draft.is_none(),
        "the release must end the armed drag"
    );
    assert!(state.document.can_undo(), "the fast drag must commit");
    let anchor = transform.screen_to_image([start.x, start.y]);
    let end = transform.screen_to_image([target.x, target.y]);
    let delta = [end[0] - anchor[0], end[1] - anchor[1]];
    assert_eq!(
        state.document.annotations[0],
        test_arrow(
            [20.0 + delta[0], 40.0 + delta[1]],
            [120.0 + delta[0], 40.0 + delta[1]],
            swatch_ink("Red"),
            4.0
        )
    );
}

#[test]
fn test_secondary_release_during_a_shape_drag_keeps_the_draft_and_commits_on_primary_release() {
    for tool in [ToolKind::Arrow, ToolKind::Highlight] {
        let ctx = editor_context();
        let mut state = test_state(200, 150);
        state.select_tool(tool);
        let transform = settled_canvas_transform(&ctx, &mut state);
        let start = Pos2::from(transform.image_to_screen([100.0, 75.0]));
        let drawn = start + egui::vec2(60.0, 20.0);

        run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(start)]);
        run_frame(&ctx, &mut state, vec![pointer_button(start, true)]);
        run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(drawn)]);
        assert!(
            matches!(
                state.active_draft,
                Some(ActiveDraft::Arrow(_)) | Some(ActiveDraft::Highlight(_))
            ),
            "{tool:?} must start a shape draft"
        );

        let right_clicked = drawn + egui::vec2(10.0, 0.0);
        run_frame(
            &ctx,
            &mut state,
            vec![
                egui::Event::PointerMoved(right_clicked),
                crate::test_support::pointer_button(
                    right_clicked,
                    egui::PointerButton::Secondary,
                    true,
                ),
                crate::test_support::pointer_button(
                    right_clicked,
                    egui::PointerButton::Secondary,
                    false,
                ),
            ],
        );

        let followed = right_clicked + egui::vec2(30.0, 10.0);
        run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(followed)]);
        let expected = transform.screen_to_image([followed.x, followed.y]);
        let end = match &state.active_draft {
            Some(ActiveDraft::Arrow(draft)) => draft.end,
            Some(ActiveDraft::Highlight(draft)) => *draft
                .points
                .last()
                .expect("the highlight keeps its end point"),
            other => {
                panic!("{tool:?} must keep its draft after the secondary release, got {other:?}")
            }
        };
        assert_points_close_with_context(
            Pos2::from(end),
            Pos2::from(expected),
            &format!("{tool:?} must keep following the pointer after the secondary release: "),
        );

        run_frame(&ctx, &mut state, vec![pointer_button(followed, false)]);
        assert!(
            state.active_draft.is_none(),
            "{tool:?} must end its draft on the primary release"
        );
        assert_eq!(
            state.document.annotations.len(),
            1,
            "{tool:?} must commit one annotation"
        );
        assert!(state.document.can_undo(), "{tool:?} must add an undo step");
    }
}

#[test]
fn test_secondary_release_during_an_annotation_move_keeps_the_preview_on_the_pointer() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    add_test_arrow(
        &mut state,
        test_arrow([20.0, 40.0], [120.0, 40.0], swatch_ink("Red"), 4.0),
    );
    let transform = settled_canvas_transform(&ctx, &mut state);
    let start = Pos2::from(transform.image_to_screen([70.0, 40.0]));
    let first = start + egui::vec2(30.0, 10.0);

    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(start)]);
    run_frame(&ctx, &mut state, vec![pointer_button(start, true)]);
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(first)]);
    assert!(
        matches!(state.active_draft, Some(ActiveDraft::AnnotationDrag { .. })),
        "the press and move must arm an annotation move"
    );

    run_frame(
        &ctx,
        &mut state,
        vec![
            crate::test_support::pointer_button(first, egui::PointerButton::Secondary, true),
            crate::test_support::pointer_button(first, egui::PointerButton::Secondary, false),
        ],
    );

    let second = first + egui::vec2(40.0, 20.0);
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(second)]);

    let anchor = transform.screen_to_image([start.x, start.y]);
    let moved = transform.screen_to_image([second.x, second.y]);
    let delta = [moved[0] - anchor[0], moved[1] - anchor[1]];
    let expected = test_arrow(
        [20.0 + delta[0], 40.0 + delta[1]],
        [120.0 + delta[0], 40.0 + delta[1]],
        swatch_ink("Red"),
        4.0,
    );
    match &state.active_draft {
        Some(ActiveDraft::AnnotationDrag { preview, .. }) => assert_eq!(
            *preview, expected,
            "the preview must follow the pointer after the secondary release"
        ),
        other => panic!("expected an annotation drag, got {other:?}"),
    }

    run_frame(&ctx, &mut state, vec![pointer_button(second, false)]);
    assert!(
        state.active_draft.is_none(),
        "the primary release must end the move"
    );
    assert!(state.document.can_undo(), "the move must add an undo step");
    assert_eq!(
        state.document.annotations[0], expected,
        "the commit must keep the moved annotation"
    );
}

#[test]
fn test_release_and_press_in_one_frame_commits_the_annotation_move() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    add_test_arrow(
        &mut state,
        test_arrow([20.0, 40.0], [120.0, 40.0], swatch_ink("Red"), 4.0),
    );
    let transform = settled_canvas_transform(&ctx, &mut state);
    let start = Pos2::from(transform.image_to_screen([70.0, 40.0]));
    let far = start + egui::vec2(30.0, 10.0);

    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(start)]);
    run_frame(&ctx, &mut state, vec![pointer_button(start, true)]);
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(far)]);
    assert!(
        matches!(state.active_draft, Some(ActiveDraft::AnnotationDrag { .. })),
        "the press and move must arm an annotation move"
    );

    run_frame(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(far),
            pointer_button(far, false),
            pointer_button(far, true),
        ],
    );

    assert!(
        matches!(state.active_draft, Some(ActiveDraft::AnnotationDrag { .. })),
        "the press after the release must arm the next drag instead of being dropped"
    );
    assert!(
        state.document.can_undo(),
        "the moved annotation must add an undo step"
    );
    let anchor = transform.screen_to_image([start.x, start.y]);
    let moved = transform.screen_to_image([far.x, far.y]);
    let delta = [moved[0] - anchor[0], moved[1] - anchor[1]];
    assert_eq!(
        state.document.annotations[0],
        test_arrow(
            [20.0 + delta[0], 40.0 + delta[1]],
            [120.0 + delta[0], 40.0 + delta[1]],
            swatch_ink("Red"),
            4.0
        ),
        "the commit must keep the moved annotation"
    );

    let second = far + egui::vec2(40.0, 20.0);
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(second)]);
    run_frame(&ctx, &mut state, vec![pointer_button(second, false)]);

    assert!(
        state.active_draft.is_none(),
        "the second release must end the second drag"
    );
    let final_point = transform.screen_to_image([second.x, second.y]);
    let final_delta = [final_point[0] - anchor[0], final_point[1] - anchor[1]];
    assert_eq!(
        state.document.annotations[0],
        test_arrow(
            [20.0 + final_delta[0], 40.0 + final_delta[1]],
            [120.0 + final_delta[0], 40.0 + final_delta[1]],
            swatch_ink("Red"),
            4.0
        ),
        "the second drag must move the same arrow instead of drawing a new one"
    );
    assert_eq!(state.document.annotations.len(), 1);
}

#[test]
fn test_a_body_drag_keeps_its_move_cursor_after_a_secondary_release() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    add_test_arrow(
        &mut state,
        test_arrow([20.0, 40.0], [120.0, 40.0], swatch_ink("Red"), 4.0),
    );
    let transform = settled_canvas_transform(&ctx, &mut state);
    let start = Pos2::from(transform.image_to_screen([70.0, 40.0]));

    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(start)]);
    run_frame(&ctx, &mut state, vec![pointer_button(start, true)]);
    let far = start + egui::vec2(0.0, 80.0);
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(far)]);
    assert!(matches!(
        state.active_draft,
        Some(ActiveDraft::AnnotationDrag { .. })
    ));

    run_frame(
        &ctx,
        &mut state,
        vec![
            crate::test_support::pointer_button(far, egui::PointerButton::Secondary, true),
            crate::test_support::pointer_button(far, egui::PointerButton::Secondary, false),
        ],
    );
    let after = far + egui::vec2(10.0, 0.0);
    let cursor = run_editor_cursor(&ctx, &mut state, vec![egui::Event::PointerMoved(after)]);
    assert_eq!(
        cursor,
        egui::CursorIcon::Move,
        "the body drag must keep the move cursor away from the committed body"
    );
}

#[test]
fn test_a_right_click_before_the_shape_threshold_keeps_the_stroke() {
    for tool in [ToolKind::Arrow, ToolKind::Highlight] {
        let ctx = editor_context();
        let mut state = test_state(200, 150);
        state.select_tool(tool);
        let transform = settled_canvas_transform(&ctx, &mut state);
        let start = Pos2::from(transform.image_to_screen([60.0, 60.0]));
        let release = start + egui::vec2(60.0, 30.0);

        run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(start)]);
        run_frame(&ctx, &mut state, vec![pointer_button(start, true)]);

        // The right click clears egui's pending drag before the threshold.
        let right = start + egui::vec2(2.0, 1.0);
        run_frame(
            &ctx,
            &mut state,
            vec![
                egui::Event::PointerMoved(right),
                crate::test_support::pointer_button(right, egui::PointerButton::Secondary, true),
                crate::test_support::pointer_button(right, egui::PointerButton::Secondary, false),
            ],
        );
        assert!(
            state.active_draft.is_none(),
            "{tool:?} must not start a draft below the click distance"
        );

        run_frame(
            &ctx,
            &mut state,
            vec![
                egui::Event::PointerMoved(release),
                pointer_button(release, false),
            ],
        );

        assert_eq!(
            state.document.annotations.len(),
            1,
            "{tool:?} must commit the stroke that travelled past a click"
        );
        let (committed_start, committed_end) = match &state.document.annotations[0] {
            Annotation::Arrow { start, end, .. } => (*start, *end),
            Annotation::Highlight { points, .. } => {
                let Some(first) = points.first().copied() else {
                    panic!("{tool:?} highlight must keep its first point");
                };
                let Some(last) = points.last().copied() else {
                    panic!("{tool:?} highlight must keep its last point");
                };
                (first, last)
            }
            other => panic!("expected a {tool:?} annotation, got {other:?}"),
        };
        let start_image = transform.screen_to_image([start.x, start.y]);
        let end_image = transform.screen_to_image([release.x, release.y]);
        assert_points_close_with_context(
            Pos2::from(committed_start),
            Pos2::from(start_image),
            &format!("{tool:?} must start at the left press: "),
        );
        assert_points_close_with_context(
            Pos2::from(committed_end),
            Pos2::from(end_image),
            &format!("{tool:?} must end at the release: "),
        );
    }
}

#[test]
fn test_a_right_click_near_a_label_still_commits_the_shape() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Arrow);
    let label = test_text([120.0, 40.0], "label", 0.0);
    add_test_text(&mut state, label.clone());
    let transform = settled_canvas_transform(&ctx, &mut state);
    let start = Pos2::from(transform.image_to_screen([40.0, 120.0]));
    let near_label = Pos2::from(transform.image_to_screen(text_centre(&label)));

    run_frame_at_time(
        &ctx,
        &mut state,
        0.10,
        vec![egui::Event::PointerMoved(start)],
    );
    run_frame_at_time(&ctx, &mut state, 0.11, vec![pointer_button(start, true)]);
    let mid = start + egui::vec2(30.0, -40.0);
    run_frame_at_time(&ctx, &mut state, 0.12, vec![egui::Event::PointerMoved(mid)]);
    assert!(
        matches!(state.active_draft, Some(ActiveDraft::Arrow(_))),
        "the stroke must be live before the right click"
    );

    run_frame_at_time(
        &ctx,
        &mut state,
        0.13,
        vec![
            egui::Event::PointerMoved(near_label),
            crate::test_support::pointer_button(near_label, egui::PointerButton::Secondary, true),
            crate::test_support::pointer_button(near_label, egui::PointerButton::Secondary, false),
            pointer_button(near_label, false),
        ],
    );

    assert!(
        !matches!(state.active_draft, Some(ActiveDraft::Text(_))),
        "the release must commit the stroke instead of opening the label editor"
    );
    assert_eq!(
        state.document.annotations.len(),
        2,
        "the label and the committed arrow must both remain"
    );
    assert!(
        state
            .document
            .annotations
            .iter()
            .any(|annotation| matches!(annotation, Annotation::Arrow { .. })),
        "the stroke must reach the document"
    );
    assert!(
        !ctx.memory(|memory| memory.has_focus(inline_text_id())),
        "the release must not focus the label editor"
    );
}

#[test]
fn test_a_real_double_click_on_a_label_still_edits_with_drawing_tools() {
    for tool in [ToolKind::Arrow, ToolKind::Highlight] {
        let ctx = editor_context();
        let mut state = test_state(200, 150);
        state.select_tool(tool);
        let label = test_text([40.0, 50.0], "label", 0.0);
        add_test_text(&mut state, label.clone());
        let transform = settled_canvas_transform(&ctx, &mut state);
        let target = Pos2::from(transform.image_to_screen(text_centre(&label)));

        click_canvas_at(&ctx, &mut state, target);
        click_canvas_at(&ctx, &mut state, target);

        assert_eq!(
            state.selection,
            Some(SelectedItem::Annotation(0)),
            "{tool:?} must select the label"
        );
        assert!(
            matches!(state.active_draft, Some(ActiveDraft::Text(_))),
            "{tool:?} must open the label editor on a real double-click"
        );
        assert!(
            ctx.memory(|memory| memory.has_focus(inline_text_id())),
            "{tool:?} must focus the label editor"
        );
    }
}

#[test]
fn test_a_drag_back_near_its_start_still_commits_after_a_secondary_release() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    add_test_arrow(
        &mut state,
        test_arrow([20.0, 40.0], [120.0, 40.0], swatch_ink("Red"), 4.0),
    );
    let transform = settled_canvas_transform(&ctx, &mut state);
    let start = Pos2::from(transform.image_to_screen([70.0, 40.0]));
    let far = start + egui::vec2(40.0, 20.0);
    let near = start + egui::vec2(2.0, 1.0);

    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(start)]);
    run_frame(&ctx, &mut state, vec![pointer_button(start, true)]);
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(far)]);
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(near)]);
    run_frame(
        &ctx,
        &mut state,
        vec![
            crate::test_support::pointer_button(near, egui::PointerButton::Secondary, true),
            crate::test_support::pointer_button(near, egui::PointerButton::Secondary, false),
        ],
    );

    let anchor = transform.screen_to_image([start.x, start.y]);
    let moved = transform.screen_to_image([near.x, near.y]);
    let delta = [moved[0] - anchor[0], moved[1] - anchor[1]];
    let expected = test_arrow(
        [20.0 + delta[0], 40.0 + delta[1]],
        [120.0 + delta[0], 40.0 + delta[1]],
        swatch_ink("Red"),
        4.0,
    );
    match &state.active_draft {
        Some(ActiveDraft::AnnotationDrag { preview, .. }) => assert_eq!(
            *preview, expected,
            "the preview must follow the pointer back near the start"
        ),
        other => panic!("expected an annotation drag, got {other:?}"),
    }

    run_frame(&ctx, &mut state, vec![pointer_button(near, false)]);
    assert_eq!(
        state.document.annotations[0], expected,
        "the travel before the return must still commit the move"
    );
    assert!(state.document.can_undo(), "the move must add an undo step");
}

#[test]
fn test_two_primary_releases_in_one_frame_commit_at_the_first() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    add_test_arrow(
        &mut state,
        test_arrow([20.0, 40.0], [120.0, 40.0], swatch_ink("Red"), 4.0),
    );
    let transform = settled_canvas_transform(&ctx, &mut state);
    let start = Pos2::from(transform.image_to_screen([70.0, 40.0]));
    let first = start + egui::vec2(20.0, 10.0);
    let second = start + egui::vec2(60.0, 30.0);

    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(start)]);
    run_frame(&ctx, &mut state, vec![pointer_button(start, true)]);
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(first)]);
    assert!(matches!(
        state.active_draft,
        Some(ActiveDraft::AnnotationDrag { .. })
    ));

    run_frame(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(second),
            pointer_button(first, false),
            pointer_button(second, true),
            pointer_button(second, false),
        ],
    );

    let anchor = transform.screen_to_image([start.x, start.y]);
    let moved = transform.screen_to_image([first.x, first.y]);
    let delta = [moved[0] - anchor[0], moved[1] - anchor[1]];
    assert_eq!(
        state.document.annotations[0],
        test_arrow(
            [20.0 + delta[0], 40.0 + delta[1]],
            [120.0 + delta[0], 40.0 + delta[1]],
            swatch_ink("Red"),
            4.0
        ),
        "the first release must end the move, not the second"
    );
    assert_eq!(state.document.annotations.len(), 1);
    assert!(state.document.can_undo());
}

#[test]
fn test_zoom_during_a_held_annotation_press_does_not_move_it() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    add_test_arrow(
        &mut state,
        test_arrow([20.0, 40.0], [120.0, 40.0], swatch_ink("Red"), 4.0),
    );
    let original = state.document.annotations[0].clone();
    let transform = settled_canvas_transform(&ctx, &mut state);
    // An off-centre press makes the live-transform re-projection move far.
    let press = Pos2::from(transform.image_to_screen([30.0, 40.0]));

    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(press)]);
    run_frame(&ctx, &mut state, vec![pointer_button(press, true)]);
    assert!(matches!(
        state.active_draft,
        Some(ActiveDraft::AnnotationDrag { .. })
    ));

    let zoom_before = state.zoom;
    for _ in 0..3 {
        run_frame(
            &ctx,
            &mut state,
            vec![egui::Event::PointerMoved(press), egui::Event::Zoom(1.2)],
        );
    }
    assert!(
        state.zoom > zoom_before,
        "a pinch over the canvas must zoom the image"
    );

    run_frame(&ctx, &mut state, vec![pointer_button(press, false)]);
    assert_eq!(
        state.document.annotations[0], original,
        "a stationary press must stay a click after a zoom"
    );
    assert!(
        !state.document.can_undo(),
        "the zoom must not add an undo step"
    );
    assert!(state.active_draft.is_none());
}

#[test]
fn test_the_grip_cursor_stays_grabbing_after_a_secondary_release() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    add_test_arrow(
        &mut state,
        test_arrow([20.0, 40.0], [120.0, 40.0], swatch_ink("Red"), 4.0),
    );
    let transform = settled_canvas_transform(&ctx, &mut state);
    let grip = Pos2::from(transform.image_to_screen([120.0, 40.0]));

    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(grip)]);
    run_frame(&ctx, &mut state, vec![pointer_button(grip, true)]);
    let moved = grip + egui::vec2(20.0, 10.0);
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(moved)]);
    assert!(matches!(
        state.active_draft,
        Some(ActiveDraft::AnnotationDrag { .. })
    ));

    run_frame(
        &ctx,
        &mut state,
        vec![
            crate::test_support::pointer_button(moved, egui::PointerButton::Secondary, true),
            crate::test_support::pointer_button(moved, egui::PointerButton::Secondary, false),
        ],
    );
    let after = moved + egui::vec2(10.0, 5.0);
    let cursor = run_editor_cursor(&ctx, &mut state, vec![egui::Event::PointerMoved(after)]);
    assert_eq!(
        cursor,
        egui::CursorIcon::Grabbing,
        "the grip cursor must stay Grabbing while the drag continues"
    );
}

#[test]
fn test_cropped_away_arrow_is_not_selected_from_the_grey_margin() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    add_test_arrow(
        &mut state,
        test_arrow([10.0, 40.0], [60.0, 40.0], swatch_ink("Red"), 4.0),
    );
    state
        .document
        .apply(EditCommand::Crop(CropRect {
            x: 50,
            y: 50,
            width: 100,
            height: 100,
        }))
        .expect("the crop succeeds");
    let transform = settled_canvas_transform(&ctx, &mut state);
    let margin = Pos2::from(transform.image_to_screen([-30.0, -10.0]));

    click_canvas_at(&ctx, &mut state, margin);

    assert_eq!(
        state.selection, None,
        "an arrow outside the image must not be selected from the margin"
    );
}

#[test]
fn test_press_on_an_overlay_over_an_arrow_neither_selects_nor_deselects() {
    let ctx = editor_context();
    let mut state = test_state(2000, 1500);
    state.set_status("Upload failed", true);
    for _ in 0..4 {
        run_frame(&ctx, &mut state, Vec::new());
    }
    run_frame(&ctx, &mut state, Vec::new());
    let canvas = crate::test_support::widget_rect("canvas").expect("the canvas is recorded");
    let pill =
        crate::test_support::widget_rect("canvas_status").expect("the status pill is recorded");
    let transform = ViewportTransform::new(
        [canvas.min.x, canvas.min.y],
        [canvas.width(), canvas.height()],
        [state.document.width(), state.document.height()],
        state.zoom,
        state.pan,
        2.0,
    );
    let center = pill.center();
    let under_pill = transform.screen_to_image([center.x, center.y]);
    add_test_arrow(
        &mut state,
        test_arrow(
            [under_pill[0] - 40.0, under_pill[1]],
            [under_pill[0] + 40.0, under_pill[1]],
            swatch_ink("Red"),
            4.0,
        ),
    );

    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(center)]);
    run_frame(&ctx, &mut state, vec![pointer_button(center, true)]);
    run_frame(&ctx, &mut state, vec![pointer_button(center, false)]);
    assert_eq!(
        state.selection, None,
        "a press on the status pill must not select the arrow under it"
    );

    // Move the arrow off the pill and keep it selected: the overlay press must
    // not clear the selection either.
    state.selection = Some(SelectedItem::Annotation(0));
    state.document.annotations[0] = test_arrow(
        [under_pill[0] - 40.0, under_pill[1] + 200.0],
        [under_pill[0] + 40.0, under_pill[1] + 200.0],
        swatch_ink("Red"),
        4.0,
    );
    run_frame(&ctx, &mut state, vec![pointer_button(center, true)]);
    run_frame(&ctx, &mut state, vec![pointer_button(center, false)]);
    assert_eq!(
        state.selection,
        Some(SelectedItem::Annotation(0)),
        "a press on the status pill must not clear the selection"
    );
}

#[test]
fn test_quick_drag_from_outside_uses_the_press_origin() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Arrow);

    run_editor(&ctx, &mut state, Vec::new());
    let canvas =
        crate::test_support::widget_rect("canvas").expect("the canvas rectangle is recorded");
    let start = egui::pos2(canvas.left() + 100.0, canvas.center().y);
    run_editor(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(start),
            pointer_button(start, true),
        ],
    );

    let inside = canvas.center();
    run_editor(&ctx, &mut state, vec![egui::Event::PointerMoved(inside)]);
    run_editor(&ctx, &mut state, vec![pointer_button(inside, false)]);

    assert_eq!(state.document.annotations.len(), 1);
    assert!(
        state.document.width() > 200,
        "the quick drag must start at the outside press origin"
    );
}

#[test]
fn test_release_with_a_move_commits_the_release_point() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Arrow);

    let end = start_canvas_drag(&ctx, &mut state, egui::vec2(30.0, 10.0));
    let release = end + egui::vec2(80.0, 0.0);
    run_editor(
        &ctx,
        &mut state,
        vec![
            pointer_button(release, false),
            egui::Event::PointerMoved(end),
        ],
    );

    assert_eq!(state.document.annotations.len(), 1);
    match &state.document.annotations[0] {
        Annotation::Arrow { end, .. } => {
            assert!(
                end[0] > 110.0,
                "the release point must be committed, got {end:?}"
            );
        }
        other => panic!("expected an arrow annotation, got {other:?}"),
    }
    assert!(
        state.document.width() > 200,
        "the release past the edge must grow the canvas"
    );
}

#[test]
fn test_highlight_threshold_sample_outside_the_image_grows() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Highlight);

    run_editor(&ctx, &mut state, Vec::new());
    let canvas =
        crate::test_support::widget_rect("canvas").expect("the canvas rectangle is recorded");
    let start = canvas.center();
    run_editor(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(start),
            pointer_button(start, true),
        ],
    );

    let outside = start + egui::vec2(80.0, 0.0);
    run_editor(&ctx, &mut state, vec![egui::Event::PointerMoved(outside)]);
    let inside = start + egui::vec2(0.0, 30.0);
    run_editor(&ctx, &mut state, vec![egui::Event::PointerMoved(inside)]);
    run_editor(&ctx, &mut state, vec![pointer_button(inside, false)]);

    assert_eq!(state.document.annotations.len(), 1);
    assert!(
        state.document.width() > 200,
        "the threshold-crossing sample outside the image must grow the canvas"
    );
}

fn drag_tool_with_press_modifiers(
    ctx: &egui::Context,
    state: &mut EditorState,
    delta: egui::Vec2,
    press: egui::Modifiers,
    move_shift: bool,
) {
    run_frame(ctx, state, Vec::new());
    let canvas = crate::test_support::widget_rect("canvas").expect("the canvas is recorded");
    let start = canvas.center();
    let end = start + delta;
    let press_event = egui::Event::PointerButton {
        pos: start,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: press,
    };
    run_frame_with_modifiers(
        ctx,
        state,
        vec![egui::Event::PointerMoved(start), press_event],
        press,
    );
    let move_modifiers = egui::Modifiers {
        shift: move_shift,
        ..Default::default()
    };
    run_frame_with_modifiers(
        ctx,
        state,
        vec![egui::Event::PointerMoved(end)],
        move_modifiers,
    );
    let release = egui::Event::PointerButton {
        pos: end,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: move_modifiers,
    };
    run_frame_with_modifiers(ctx, state, vec![release], move_modifiers);
}

#[test]
fn test_shape_commit_reads_shift_from_the_release_event() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Rectangle);
    run_frame(&ctx, &mut state, Vec::new());
    let canvas = crate::test_support::widget_rect("canvas").expect("the canvas is recorded");
    let start = canvas.center();
    let end = start + egui::vec2(80.0, 20.0);
    let press = egui::Event::PointerButton {
        pos: start,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::default(),
    };
    run_frame(
        &ctx,
        &mut state,
        vec![egui::Event::PointerMoved(start), press],
    );

    let shift = egui::Modifiers {
        shift: true,
        ..Default::default()
    };
    run_frame_with_modifiers(
        &ctx,
        &mut state,
        vec![egui::Event::PointerMoved(end)],
        shift,
    );
    // The release event still carries Shift, while this frame's snapshot does
    // not: the committed shape must follow the event.
    let release = egui::Event::PointerButton {
        pos: end,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: shift,
    };
    run_frame(&ctx, &mut state, vec![release]);

    match &state.document.annotations[0] {
        Annotation::Rectangle { rect, .. } => assert!(
            (rect.width() - rect.height()).abs() < 0.01,
            "the release event's Shift must keep the square, got {rect:?}"
        ),
        other => panic!("expected a rectangle, got {other:?}"),
    }
}

#[test]
fn test_command_rectangle_drag_commits_a_filled_rectangle() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Rectangle);
    drag_tool_with_press_modifiers(
        &ctx,
        &mut state,
        egui::vec2(60.0, 30.0),
        command_modifiers(),
        false,
    );

    match &state.document.annotations[0] {
        Annotation::Rectangle { filled, .. } => {
            assert!(*filled, "⌘ at the press fills the drawn rectangle");
        }
        other => panic!("expected a rectangle, got {other:?}"),
    }
}

#[test]
fn test_option_rectangle_drag_commits_a_spotlight() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Rectangle);
    drag_tool_with_press_modifiers(
        &ctx,
        &mut state,
        egui::vec2(60.0, 30.0),
        egui::Modifiers {
            alt: true,
            ..Default::default()
        },
        false,
    );

    assert!(matches!(
        state.document.annotations[0],
        Annotation::Spotlight { .. }
    ));
}

#[test]
fn test_shift_rectangle_and_ellipse_drags_draw_a_square_and_circle() {
    let ctx = editor_context();
    let mut rectangle = test_state(200, 150);
    rectangle.select_tool(ToolKind::Rectangle);
    drag_tool_with_press_modifiers(
        &ctx,
        &mut rectangle,
        egui::vec2(80.0, 20.0),
        egui::Modifiers::default(),
        true,
    );
    match &rectangle.document.annotations[0] {
        Annotation::Rectangle { rect, .. } => assert!(
            (rect.width() - rect.height()).abs() < 0.01,
            "shift draws a square, got {rect:?}"
        ),
        other => panic!("expected a rectangle, got {other:?}"),
    }

    let mut ellipse = test_state(200, 150);
    ellipse.select_tool(ToolKind::Ellipse);
    drag_tool_with_press_modifiers(
        &ctx,
        &mut ellipse,
        egui::vec2(80.0, 20.0),
        egui::Modifiers::default(),
        true,
    );
    match &ellipse.document.annotations[0] {
        Annotation::Ellipse { rect, .. } => assert!(
            (rect.width() - rect.height()).abs() < 0.01,
            "shift draws a circle, got {rect:?}"
        ),
        other => panic!("expected an ellipse, got {other:?}"),
    }
}

#[test]
fn test_blur_drag_commits_one_strength_step_and_bakes_on_release() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Blur);
    let before = state.texture_key().revision;

    let end = start_canvas_drag(&ctx, &mut state, egui::vec2(60.0, 30.0));
    assert_eq!(
        state.texture_key().revision,
        before,
        "moving a new blur keeps the texture"
    );
    assert!(matches!(
        state.active_draft,
        Some(ActiveDraft::BoxDraw(BoxDraft {
            tool: ToolKind::Blur,
            ..
        }))
    ));
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(end)]);
    run_frame(&ctx, &mut state, vec![pointer_button(end, false)]);

    assert_eq!(
        state.texture_key().revision,
        before + 1,
        "the committed blur rebuilds the texture once"
    );
    match &state.document.annotations[0] {
        Annotation::Blur { strength, .. } => assert_eq!(*strength, DEFAULT_BLUR_STRENGTH),
        other => panic!("expected a blur, got {other:?}"),
    }
}

#[test]
fn test_callout_release_opens_inline_text_and_commits_one_annotation() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Callout);

    let end = start_canvas_drag(&ctx, &mut state, egui::vec2(60.0, -30.0));
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(end)]);
    run_frame(&ctx, &mut state, vec![pointer_button(end, false)]);

    match &state.active_draft {
        Some(ActiveDraft::Text(draft)) => {
            assert!(
                draft.callout().is_some(),
                "the release opens a callout text draft"
            );
        }
        other => panic!("expected a callout text draft, got {other:?}"),
    }

    run_frame(
        &ctx,
        &mut state,
        vec![egui::Event::Text("note".to_string())],
    );
    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::Enter, egui::Modifiers::default())],
    );

    assert_eq!(state.document.annotations.len(), 1);
    match &state.document.annotations[0] {
        Annotation::Callout { content, .. } => assert_eq!(content, "note"),
        other => panic!("expected a callout, got {other:?}"),
    }
}

#[test]
fn test_rectangle_draft_follows_the_pointer_across_frames() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Rectangle);
    let end = start_canvas_drag(&ctx, &mut state, egui::vec2(40.0, 20.0));
    let first = match &state.active_draft {
        Some(ActiveDraft::BoxDraw(draft)) => draft.rect,
        other => panic!("expected a rectangle draft, got {other:?}"),
    };

    let further = end + egui::vec2(60.0, 40.0);
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(further)]);
    let second = match &state.active_draft {
        Some(ActiveDraft::BoxDraw(draft)) => draft.rect,
        other => panic!("expected a rectangle draft, got {other:?}"),
    };
    assert!(
        second.width() > first.width() && second.height() > first.height(),
        "the draft must keep following the pointer, first {first:?}, second {second:?}"
    );
}

#[test]
fn test_shape_modifiers_come_from_the_press_event() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Rectangle);
    run_frame(&ctx, &mut state, Vec::new());
    let canvas = crate::test_support::widget_rect("canvas").expect("the canvas is recorded");
    let start = canvas.center();
    let end = start + egui::vec2(60.0, 30.0);

    run_frame_with_modifiers(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(start),
            pointer_button(start, true),
        ],
        command_modifiers(),
    );
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(end)]);
    run_frame(&ctx, &mut state, vec![pointer_button(end, false)]);

    match &state.document.annotations[0] {
        Annotation::Rectangle { filled, .. } => {
            assert!(
                !*filled,
                "the frame modifier alone must not fill the shape without the press event"
            );
        }
        other => panic!("expected a rectangle, got {other:?}"),
    }
}

#[test]
fn test_one_frame_rectangle_drag_commits_with_the_press_modifiers() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Rectangle);
    run_frame(&ctx, &mut state, Vec::new());
    let canvas = crate::test_support::widget_rect("canvas").expect("the canvas is recorded");
    let start = canvas.center();
    let end = start + egui::vec2(60.0, 30.0);
    let press = egui::Event::PointerButton {
        pos: start,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: command_modifiers(),
    };

    run_frame_with_modifiers(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(start),
            press,
            egui::Event::PointerMoved(end),
            pointer_button(end, false),
        ],
        command_modifiers(),
    );

    assert_eq!(state.document.annotations.len(), 1);
    match &state.document.annotations[0] {
        Annotation::Rectangle { filled, .. } => {
            assert!(*filled, "the press-event ⌘ fills the one-frame rectangle");
        }
        other => panic!("expected a rectangle, got {other:?}"),
    }
}

#[test]
fn test_holding_still_on_a_blur_does_not_arm_the_omission() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    let rect = AnnotationRect::from_corners([20.0, 20.0], [180.0, 130.0])
        .expect("the test corners are finite");
    assert!(state.commit_annotation(Annotation::Blur {
        rect,
        strength: DEFAULT_BLUR_STRENGTH,
    }));
    run_frame_at_time(&ctx, &mut state, 0.0, Vec::new());
    let canvas = crate::test_support::widget_rect("canvas").expect("the canvas is recorded");
    let start = canvas.center();
    let press = egui::Event::PointerButton {
        pos: start,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::default(),
    };
    run_frame_at_time(
        &ctx,
        &mut state,
        0.0,
        vec![egui::Event::PointerMoved(start), press],
    );
    assert!(
        matches!(state.active_draft, Some(ActiveDraft::AnnotationDrag { .. })),
        "the press arms a selection drag"
    );
    assert_eq!(state.texture_key().omitted_effect, None);

    run_frame_at_time(&ctx, &mut state, 1.0, Vec::new());
    assert_eq!(
        state.texture_key().omitted_effect,
        None,
        "egui's hold timer is not pointer travel"
    );
    run_frame_at_time(&ctx, &mut state, 1.4, Vec::new());
    assert_eq!(state.texture_key().omitted_effect, None);
}

#[test]
fn test_select_tool_click_selects_top_visible_layer_and_delete_removes_it() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    let rect = AnnotationRect::from_corners([50.0, 50.0], [100.0, 100.0])
        .expect("the test rect is finite");
    state
        .document
        .apply(EditCommand::AddLayer {
            pixels: Arc::new(RgbaImage::from_pixel(50, 50, Rgba([10, 20, 30, 255]))),
            rect,
            name: "Image 2".to_string(),
        })
        .expect("the second layer is added");
    let id = state
        .document
        .layers()
        .last()
        .expect("the added layer is last")
        .id;
    state.select_tool(ToolKind::Select);

    let transform = settled_canvas_transform(&ctx, &mut state);
    let target = Pos2::from(transform.image_to_screen([75.0, 75.0]));
    click_canvas_at(&ctx, &mut state, target);

    assert_eq!(
        state.selection,
        Some(SelectedItem::Layer(id)),
        "a click on the top visible layer selects it"
    );
    assert!(
        state.delete_selection().expect("the layer is deletable"),
        "Delete removes the selected layer"
    );
    assert_eq!(state.document.layers().len(), 1);
    assert_eq!(state.selection, None);
}

#[test]
fn test_select_tool_commits_a_layer_drag_that_finishes_in_one_frame() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    let rect = AnnotationRect::from_corners([50.0, 50.0], [100.0, 100.0])
        .expect("the test rect is finite");
    state
        .document
        .apply(EditCommand::AddLayer {
            pixels: Arc::new(RgbaImage::from_pixel(50, 50, Rgba([1, 2, 3, 255]))),
            rect,
            name: "Image 2".to_string(),
        })
        .expect("the second layer is added");
    let id = state.document.layers().last().expect("the layer").id;
    state.select_tool(ToolKind::Select);

    let transform = settled_canvas_transform(&ctx, &mut state);
    let start = Pos2::from(transform.image_to_screen([75.0, 75.0]));
    let end = Pos2::from(transform.image_to_screen([100.0, 100.0]));
    run_frame(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(start),
            pointer_button(start, true),
            egui::Event::PointerMoved(end),
            pointer_button(end, false),
        ],
    );

    let moved = state
        .document
        .layer_by_id(id)
        .expect("the layer stays")
        .rect;
    assert!(
        moved.min[0] > 50.0 && moved.min[1] > 50.0,
        "a drag that starts and finishes in one frame commits"
    );
}

#[test]
fn test_select_hover_shows_the_resize_cursor_on_a_handle_past_the_image_edge() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    let rect = AnnotationRect::from_corners([150.0, 100.0], [200.0, 150.0])
        .expect("the test rect is finite");
    state
        .document
        .apply(EditCommand::AddLayer {
            pixels: Arc::new(RgbaImage::from_pixel(50, 50, Rgba([1, 2, 3, 255]))),
            rect,
            name: "Image 2".to_string(),
        })
        .expect("the second layer is added");
    let id = state.document.layers().last().expect("the layer").id;
    state.select_layer(id);

    let transform = settled_canvas_transform(&ctx, &mut state);
    let handle = image_screen_rect(&transform).right_bottom() + egui::vec2(2.0, 2.0);
    let cursor = run_editor_cursor(&ctx, &mut state, vec![egui::Event::PointerMoved(handle)]);

    assert_eq!(
        cursor,
        egui::CursorIcon::ResizeNwSe,
        "a corner handle past the image edge shows its resize cursor"
    );
}

#[test]
fn test_select_tool_ignores_an_annotation_body_clipped_outside_the_image() {
    let ctx = editor_context();
    let mut state = test_state(40, 30);
    state.document.annotations.push(Annotation::Arrow {
        start: [60.0, 40.0],
        end: [140.0, 40.0],
        color: [255, 0, 0, 255],
        stroke_width: 6.0,
    });
    state.select_tool(ToolKind::Select);

    let transform = settled_canvas_transform(&ctx, &mut state);
    let outside = Pos2::from(transform.image_to_screen([100.0, 40.0]));
    click_canvas_at(&ctx, &mut state, outside);
    assert_eq!(
        state.selection, None,
        "an annotation body clipped outside the image has no visible ink"
    );

    state.document.annotations[0] = Annotation::Arrow {
        start: [10.0, 10.0],
        end: [30.0, 10.0],
        color: [255, 0, 0, 255],
        stroke_width: 6.0,
    };
    let transform = settled_canvas_transform(&ctx, &mut state);
    let inside = Pos2::from(transform.image_to_screen([20.0, 10.0]));
    click_canvas_at(&ctx, &mut state, inside);
    assert!(
        matches!(state.selection, Some(SelectedItem::Annotation(0))),
        "a visible annotation body is still selectable"
    );
}
