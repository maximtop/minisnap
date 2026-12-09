use egui::Pos2;
use minisnap_core::document::{Annotation, CropRect, EditCommand};

use crate::editor_state::{ActiveDraft, ToolKind};

use super::super::crop::active_crop_rect;
use super::super::test_helpers::{
    add_test_arrow, add_test_text, assert_points_close_with_context, click_canvas_at,
    click_size_slider_at, command_modifiers, crop_gesture, crop_setup, editor_context, key_event,
    pointer_button, run_editor, run_frame, run_frame_at_time, run_frame_with_modifiers,
    settled_canvas_transform, start_canvas_drag, swatch_ink, test_arrow, test_state, test_text,
    text_centre,
};
use super::super::text_edit::inline_text_id;
use crate::editor_state::SelectedItem;

#[test]
fn test_escape_while_the_primary_is_held_does_not_revive_the_shape_draft() {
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

        run_frame(
            &ctx,
            &mut state,
            vec![key_event(egui::Key::Escape, egui::Modifiers::default())],
        );
        assert!(
            state.active_draft.is_none(),
            "Escape must cancel the {tool:?} draft while the primary is held"
        );

        let moved = drawn + egui::vec2(40.0, 20.0);
        run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(moved)]);
        assert!(
            state.active_draft.is_none(),
            "a move while the primary is held must not revive the {tool:?} draft"
        );

        run_frame(&ctx, &mut state, vec![pointer_button(moved, false)]);
        assert!(
            state.active_draft.is_none(),
            "the primary release must not commit the cancelled {tool:?} draft"
        );
        assert!(
            state.document.annotations.is_empty(),
            "the cancelled {tool:?} draft must add nothing"
        );

        run_frame(&ctx, &mut state, vec![pointer_button(moved, true)]);
        let fresh = moved + egui::vec2(60.0, 20.0);
        run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(fresh)]);
        assert!(
            matches!(
                state.active_draft,
                Some(ActiveDraft::Arrow(_)) | Some(ActiveDraft::Highlight(_))
            ),
            "a fresh press must start a new {tool:?} draft"
        );
    }
}

#[test]
fn test_focus_loss_interrupt_drops_an_arrow_drag_and_a_new_press_starts_fresh() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Arrow);

    let end = start_canvas_drag(&ctx, &mut state, egui::vec2(60.0, 20.0));
    assert!(
        matches!(state.active_draft, Some(ActiveDraft::Arrow(_))),
        "the drag must start an arrow draft"
    );
    state.gestures.suppress_gesture_until_release();
    assert!(
        state.gestures.gesture_suppressed(),
        "the test starts from a suppressed gesture"
    );

    state.interrupt_window_canvas_gesture();
    assert!(
        state.active_draft.is_none(),
        "the interrupt drops the arrow draft"
    );
    assert!(
        !state.gestures.gesture_suppressed(),
        "the interrupt clears the suppression"
    );
    assert!(
        state.document.annotations.is_empty(),
        "the interrupted arrow never reaches the document"
    );

    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(end)]);
    run_frame(&ctx, &mut state, vec![pointer_button(end, true)]);
    let fresh = end + egui::vec2(30.0, 40.0);
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(fresh)]);
    assert!(
        matches!(state.active_draft, Some(ActiveDraft::Arrow(_))),
        "a press after the interrupt must start a fresh arrow drag"
    );
}

#[test]
fn test_focus_loss_interrupt_ends_a_highlight_drag() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Highlight);

    start_canvas_drag(&ctx, &mut state, egui::vec2(60.0, 20.0));
    assert!(
        matches!(state.active_draft, Some(ActiveDraft::Highlight(_))),
        "the drag must start a highlight draft"
    );

    state.interrupt_window_canvas_gesture();
    assert!(
        state.active_draft.is_none(),
        "the interrupt drops the highlight draft"
    );
    assert!(
        state.document.annotations.is_empty(),
        "the interrupted highlight never reaches the document"
    );
}

#[test]
fn test_focus_loss_interrupt_ends_a_crop_drag_and_keeps_the_selection() {
    let (ctx, mut state, transform, _) = crop_setup(
        CropRect {
            x: 40,
            y: 30,
            width: 80,
            height: 60,
        },
        1.0,
    );
    let press = Pos2::from(transform.image_to_screen([115.0, 85.0]));
    let outside = Pos2::from(transform.image_to_screen([150.0, 110.0]));

    run_editor(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(press),
            pointer_button(press, true),
        ],
    );
    run_editor(&ctx, &mut state, vec![egui::Event::PointerMoved(outside)]);
    assert!(
        crop_gesture(&state).is_some(),
        "the drag must be in flight before the interrupt"
    );
    let selection = active_crop_rect(&state);

    state.interrupt_window_canvas_gesture();
    assert!(
        matches!(
            state.active_draft,
            Some(ActiveDraft::Crop { drag: None, .. })
        ),
        "the interrupt ends the crop drag"
    );
    assert_eq!(
        active_crop_rect(&state),
        selection,
        "the interrupt keeps the crop selection"
    );
}

#[test]
fn test_focus_loss_interrupt_reverts_an_annotation_move() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    add_test_arrow(
        &mut state,
        test_arrow([20.0, 40.0], [120.0, 40.0], swatch_ink("Red"), 4.0),
    );
    let original = state.document.annotations[0].clone();
    let transform = settled_canvas_transform(&ctx, &mut state);
    let start = Pos2::from(transform.image_to_screen([70.0, 40.0]));
    let target = start + egui::vec2(40.0, 20.0);

    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(start)]);
    run_frame(&ctx, &mut state, vec![pointer_button(start, true)]);
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(target)]);
    assert!(
        matches!(state.active_draft, Some(ActiveDraft::AnnotationDrag { .. })),
        "the press and move must arm an annotation move"
    );

    state.interrupt_window_canvas_gesture();
    assert!(
        state.active_draft.is_none(),
        "the interrupt reverts the move preview"
    );
    assert_eq!(
        state.document.annotations[0], original,
        "the committed annotation does not move"
    );
    assert_eq!(
        state.selection,
        Some(SelectedItem::Annotation(0)),
        "the interrupt keeps the annotation selected"
    );
}

#[test]
fn test_clearing_gesture_suppression_lets_the_next_press_through() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Arrow);
    run_frame(&ctx, &mut state, Vec::new());
    let canvas = crate::test_support::widget_rect("canvas").expect("the canvas is recorded");
    let start = canvas.center();

    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(start)]);
    state.gestures.suppress_gesture_until_release();
    assert!(
        state.gestures.gesture_suppressed(),
        "the test starts from a suppressed gesture"
    );

    run_frame(&ctx, &mut state, vec![pointer_button(start, true)]);
    let suppressed_move = start + egui::vec2(40.0, 20.0);
    run_frame(
        &ctx,
        &mut state,
        vec![egui::Event::PointerMoved(suppressed_move)],
    );
    assert!(
        state.active_draft.is_none(),
        "a suppressed press must start no draft"
    );

    state.interrupt_window_canvas_gesture();
    assert!(
        !state.gestures.gesture_suppressed(),
        "the interrupt clears the suppression"
    );

    run_frame(
        &ctx,
        &mut state,
        vec![egui::Event::PointerMoved(suppressed_move)],
    );
    run_frame(
        &ctx,
        &mut state,
        vec![pointer_button(suppressed_move, true)],
    );
    let fresh_move = suppressed_move + egui::vec2(40.0, 20.0);
    run_frame(
        &ctx,
        &mut state,
        vec![egui::Event::PointerMoved(fresh_move)],
    );
    assert!(
        matches!(state.active_draft, Some(ActiveDraft::Arrow(_))),
        "the next press after clearing the suppression must start a drag"
    );
}

#[test]
fn test_stale_canvas_press_does_not_start_a_text_draft() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Text);
    add_test_arrow(
        &mut state,
        test_arrow([20.0, 40.0], [120.0, 40.0], swatch_ink("Red"), 4.0),
    );
    let transform = settled_canvas_transform(&ctx, &mut state);
    let press = Pos2::from(transform.image_to_screen([70.0, 40.0]));

    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(press)]);
    run_frame(&ctx, &mut state, vec![pointer_button(press, true)]);
    assert!(
        matches!(state.active_draft, Some(ActiveDraft::AnnotationDrag { .. })),
        "the press on the arrow must arm an annotation drag, not a text draft"
    );

    // The interrupt drops the draft, but without the host's pointer reset egui
    // still holds the canvas as its click target.
    state.interrupt_window_canvas_gesture();
    run_frame(&ctx, &mut state, Vec::new());
    assert!(
        state.active_draft.is_none(),
        "the stale canvas click must not open a text draft without a press"
    );

    let save = crate::test_support::widget_rect("save")
        .expect("the save button is recorded")
        .center();
    run_frame(
        &ctx,
        &mut state,
        vec![egui::Event::PointerMoved(save), pointer_button(save, true)],
    );

    assert!(
        state.active_draft.is_none(),
        "a press on a control must not start a text draft through the stale canvas click"
    );
}

#[test]
fn test_resize_dismissal_click_does_not_complete_a_double_click() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    let annotation = test_text([120.0, 20.0], "label", 0.0);
    add_test_text(&mut state, annotation.clone());
    state.select_tool(ToolKind::Resize);
    let transform = settled_canvas_transform(&ctx, &mut state);
    let target = Pos2::from(transform.image_to_screen(text_centre(&annotation)));
    let canvas = crate::test_support::widget_rect("canvas").expect("the canvas is recorded");
    let blank = egui::pos2(canvas.left() + 40.0, canvas.bottom() - 40.0);

    click_canvas_at(&ctx, &mut state, blank);
    assert!(
        state.resize_popover.is_none(),
        "the blank canvas click must close the popover"
    );

    click_canvas_at(&ctx, &mut state, target);

    assert!(
        !matches!(state.active_draft, Some(ActiveDraft::Text(_))),
        "the dismissal click must not complete a double click that edits the label"
    );
    assert_eq!(
        state.selection,
        Some(SelectedItem::Annotation(0)),
        "the label must be selected as a single click would"
    );
}

#[test]
fn test_resize_dismissal_then_quick_double_click_edits_the_label() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    let annotation = test_text([120.0, 20.0], "label", 0.0);
    add_test_text(&mut state, annotation.clone());
    state.select_tool(ToolKind::Resize);
    let transform = settled_canvas_transform(&ctx, &mut state);
    let target = Pos2::from(transform.image_to_screen(text_centre(&annotation)));
    let canvas = crate::test_support::widget_rect("canvas").expect("the canvas is recorded");
    let blank = egui::pos2(canvas.left() + 40.0, canvas.bottom() - 40.0);

    run_frame_at_time(
        &ctx,
        &mut state,
        0.90,
        vec![egui::Event::PointerMoved(blank)],
    );
    run_frame_at_time(&ctx, &mut state, 0.99, vec![pointer_button(blank, true)]);
    run_frame_at_time(&ctx, &mut state, 1.00, vec![pointer_button(blank, false)]);
    assert!(
        state.resize_popover.is_none(),
        "the blank canvas click must close the popover"
    );

    run_frame_at_time(
        &ctx,
        &mut state,
        1.17,
        vec![egui::Event::PointerMoved(target)],
    );
    run_frame_at_time(&ctx, &mut state, 1.175, vec![pointer_button(target, true)]);
    run_frame_at_time(&ctx, &mut state, 1.18, vec![pointer_button(target, false)]);
    run_frame_at_time(&ctx, &mut state, 1.35, vec![pointer_button(target, true)]);
    run_frame_at_time(&ctx, &mut state, 1.36, vec![pointer_button(target, false)]);

    assert!(
        matches!(state.active_draft, Some(ActiveDraft::Text(_))),
        "a quick pair of label clicks after a dismissal must open the editor"
    );
}

#[test]
fn test_resize_dismissal_then_slow_click_does_not_block_a_later_double_click() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    let annotation = test_text([120.0, 20.0], "label", 0.0);
    add_test_text(&mut state, annotation.clone());
    state.select_tool(ToolKind::Resize);
    let transform = settled_canvas_transform(&ctx, &mut state);
    let target = Pos2::from(transform.image_to_screen(text_centre(&annotation)));
    let canvas = crate::test_support::widget_rect("canvas").expect("the canvas is recorded");
    let blank = egui::pos2(canvas.left() + 40.0, canvas.bottom() - 40.0);

    run_frame_at_time(
        &ctx,
        &mut state,
        0.90,
        vec![egui::Event::PointerMoved(blank)],
    );
    run_frame_at_time(&ctx, &mut state, 0.99, vec![pointer_button(blank, true)]);
    run_frame_at_time(&ctx, &mut state, 1.00, vec![pointer_button(blank, false)]);
    assert!(
        state.resize_popover.is_none(),
        "the blank canvas click must close the popover"
    );

    run_frame_at_time(
        &ctx,
        &mut state,
        1.69,
        vec![egui::Event::PointerMoved(target)],
    );
    run_frame_at_time(&ctx, &mut state, 1.695, vec![pointer_button(target, true)]);
    run_frame_at_time(&ctx, &mut state, 1.70, vec![pointer_button(target, false)]);
    assert!(
        !matches!(state.active_draft, Some(ActiveDraft::Text(_))),
        "a slow click must not open the editor"
    );
    assert_eq!(state.selection, Some(SelectedItem::Annotation(0)));

    run_frame_at_time(
        &ctx,
        &mut state,
        2.79,
        vec![egui::Event::PointerMoved(target)],
    );
    run_frame_at_time(&ctx, &mut state, 2.795, vec![pointer_button(target, true)]);
    run_frame_at_time(&ctx, &mut state, 2.80, vec![pointer_button(target, false)]);
    run_frame_at_time(&ctx, &mut state, 2.95, vec![pointer_button(target, true)]);
    run_frame_at_time(&ctx, &mut state, 2.96, vec![pointer_button(target, false)]);

    assert!(
        matches!(state.active_draft, Some(ActiveDraft::Text(_))),
        "a later normal double click must still open the editor"
    );
}

#[test]
fn test_interrupt_marks_the_size_slider_stale_until_the_next_press() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    add_test_arrow(
        &mut state,
        test_arrow([20.0, 40.0], [120.0, 40.0], swatch_ink("Red"), 4.0),
    );
    state.selection = Some(SelectedItem::Annotation(0));
    run_frame(&ctx, &mut state, Vec::new());
    let slider = crate::test_support::widget_rect("size_slider").expect("the slider is recorded");
    let press = egui::pos2(slider.right(), slider.center().y);

    run_frame(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(press),
            pointer_button(press, true),
        ],
    );
    assert!(
        matches!(state.active_draft, Some(ActiveDraft::SizeEdit { .. })),
        "the slider press must arm a size preview"
    );

    state.interrupt_window_canvas_gesture();
    assert!(
        state.active_draft.is_none(),
        "the interrupt drops the size preview"
    );

    run_frame(&ctx, &mut state, Vec::new());
    assert!(
        state.active_draft.is_none(),
        "a stale slider must not arm the preview again without a press"
    );
    match &state.document.annotations[0] {
        Annotation::Arrow { stroke_width, .. } => assert_eq!(*stroke_width, 4.0),
        other => panic!("expected an arrow, got {other:?}"),
    }

    run_frame(&ctx, &mut state, vec![pointer_button(press, false)]);
    assert!(
        state.active_draft.is_none(),
        "a release after the interrupt must not commit the stale size"
    );
    match &state.document.annotations[0] {
        Annotation::Arrow { stroke_width, .. } => assert_eq!(*stroke_width, 4.0),
        other => panic!("expected an arrow, got {other:?}"),
    }

    click_size_slider_at(&ctx, &mut state, slider.left());
    match &state.document.annotations[0] {
        Annotation::Arrow { stroke_width, .. } => assert_eq!(*stroke_width, 1.0),
        other => panic!("expected an arrow, got {other:?}"),
    }
    assert_eq!(
        state.stroke_width, 1.0,
        "a fresh press on the slider must apply a new width"
    );
}

#[test]
fn test_a_second_right_press_keeps_the_left_shape_start() {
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

        let start_image = transform.screen_to_image([start.x, start.y]);
        let mut right = drawn + egui::vec2(25.0, 15.0);
        for _ in 0..2 {
            run_frame(
                &ctx,
                &mut state,
                vec![
                    egui::Event::PointerMoved(right),
                    crate::test_support::pointer_button(
                        right,
                        egui::PointerButton::Secondary,
                        true,
                    ),
                ],
            );
            let moved = right + egui::vec2(20.0, 10.0);
            run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(moved)]);
            let draft_start = match &state.active_draft {
                Some(ActiveDraft::Arrow(draft)) => draft.start,
                Some(ActiveDraft::Highlight(draft)) => *draft
                    .points
                    .first()
                    .expect("the highlight draft keeps its start"),
                other => panic!("{tool:?} must keep its shape draft, got {other:?}"),
            };
            assert_points_close_with_context(
                Pos2::from(draft_start),
                Pos2::from(start_image),
                &format!("{tool:?} must keep the left press as its start: "),
            );
            run_frame(
                &ctx,
                &mut state,
                vec![crate::test_support::pointer_button(
                    moved,
                    egui::PointerButton::Secondary,
                    false,
                )],
            );
            right = moved;
        }

        let release = right + egui::vec2(20.0, 10.0);
        run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(release)]);
        run_frame(&ctx, &mut state, vec![pointer_button(release, false)]);
        assert_eq!(
            state.document.annotations.len(),
            1,
            "{tool:?} must commit one shape"
        );
        let released = match &state.document.annotations[0] {
            Annotation::Arrow { start, .. } => *start,
            Annotation::Highlight { points, .. } => *points
                .first()
                .expect("the committed highlight keeps its start"),
            other => panic!("expected a {tool:?} annotation, got {other:?}"),
        };
        assert_points_close_with_context(
            Pos2::from(released),
            Pos2::from(start_image),
            &format!("{tool:?} must commit with the left press as its start: "),
        );
    }
}

#[test]
fn test_a_secondary_drag_after_escape_cannot_start_a_shape() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Arrow);
    let transform = settled_canvas_transform(&ctx, &mut state);
    let start = Pos2::from(transform.image_to_screen([100.0, 75.0]));
    let drawn = start + egui::vec2(60.0, 20.0);

    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(start)]);
    run_frame(&ctx, &mut state, vec![pointer_button(start, true)]);
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(drawn)]);
    assert!(matches!(state.active_draft, Some(ActiveDraft::Arrow(_))));

    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::Escape, egui::Modifiers::default())],
    );
    assert!(
        state.active_draft.is_none(),
        "Escape must cancel the shape draft"
    );

    let right = drawn + egui::vec2(20.0, 10.0);
    run_frame(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(right),
            crate::test_support::pointer_button(right, egui::PointerButton::Secondary, true),
        ],
    );
    let moved = right + egui::vec2(30.0, 20.0);
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(moved)]);
    assert!(
        state.active_draft.is_none(),
        "a right drag after Escape must not revive a shape"
    );
    run_frame(
        &ctx,
        &mut state,
        vec![crate::test_support::pointer_button(
            moved,
            egui::PointerButton::Secondary,
            false,
        )],
    );
    let after = moved + egui::vec2(10.0, 5.0);
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(after)]);
    run_frame(&ctx, &mut state, vec![pointer_button(after, false)]);
    assert!(
        state.document.annotations.is_empty(),
        "the cancelled shape must add nothing"
    );
}

#[test]
fn test_a_secondary_drag_after_an_interrupt_cannot_start_a_shape() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Arrow);
    let transform = settled_canvas_transform(&ctx, &mut state);
    let start = Pos2::from(transform.image_to_screen([100.0, 75.0]));
    let drawn = start + egui::vec2(60.0, 20.0);

    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(start)]);
    run_frame(&ctx, &mut state, vec![pointer_button(start, true)]);
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(drawn)]);
    assert!(matches!(state.active_draft, Some(ActiveDraft::Arrow(_))));

    state.interrupt_window_canvas_gesture();
    // The window host also clears egui's drag owner with the reset frame.
    ctx.stop_dragging();
    assert!(
        state.active_draft.is_none(),
        "the interrupt must cancel the shape draft"
    );

    let right = drawn + egui::vec2(20.0, 10.0);
    run_frame(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(right),
            crate::test_support::pointer_button(right, egui::PointerButton::Secondary, true),
        ],
    );
    let moved = right + egui::vec2(30.0, 20.0);
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(moved)]);
    assert!(
        state.active_draft.is_none(),
        "a right drag after an interrupt must not start a shape"
    );
    run_frame(
        &ctx,
        &mut state,
        vec![crate::test_support::pointer_button(
            moved,
            egui::PointerButton::Secondary,
            false,
        )],
    );
    let after = moved + egui::vec2(10.0, 5.0);
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(after)]);
    run_frame(&ctx, &mut state, vec![pointer_button(after, false)]);
    assert!(
        state.document.annotations.is_empty(),
        "the interrupted shape must add nothing"
    );
}

#[test]
fn test_a_tool_switch_does_not_revive_a_held_shape() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Arrow);
    let transform = settled_canvas_transform(&ctx, &mut state);
    let start = Pos2::from(transform.image_to_screen([100.0, 75.0]));
    let drawn = start + egui::vec2(60.0, 20.0);

    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(start)]);
    run_frame(&ctx, &mut state, vec![pointer_button(start, true)]);
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(drawn)]);
    assert!(matches!(state.active_draft, Some(ActiveDraft::Arrow(_))));

    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::T, egui::Modifiers::default())],
    );
    assert_eq!(state.active_tool, ToolKind::Text);
    assert!(
        state.active_draft.is_none(),
        "the tool switch cancels the held draft"
    );

    let moved = drawn + egui::vec2(30.0, 20.0);
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(moved)]);
    assert!(
        state.active_draft.is_none(),
        "the old press must not restart under the new tool"
    );
    run_frame(&ctx, &mut state, vec![pointer_button(moved, false)]);
    assert!(
        state.document.annotations.is_empty(),
        "the cancelled arrow must add nothing"
    );
}

#[test]
fn test_undo_does_not_revive_a_held_shape() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Arrow);
    state
        .document
        .apply(EditCommand::AddAnnotation(test_arrow(
            [10.0, 10.0],
            [40.0, 10.0],
            swatch_ink("Red"),
            4.0,
        )))
        .expect("the first arrow is added");
    assert!(state.document.can_undo(), "the first arrow is undoable");

    let transform = settled_canvas_transform(&ctx, &mut state);
    let start = Pos2::from(transform.image_to_screen([100.0, 75.0]));
    let drawn = start + egui::vec2(60.0, 20.0);
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(start)]);
    run_frame(&ctx, &mut state, vec![pointer_button(start, true)]);
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(drawn)]);
    assert!(matches!(state.active_draft, Some(ActiveDraft::Arrow(_))));

    run_frame_with_modifiers(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::Z, command_modifiers())],
        command_modifiers(),
    );
    assert!(
        state.document.annotations.is_empty(),
        "undo removes the committed arrow"
    );
    assert!(state.active_draft.is_none(), "undo cancels the held draft");

    let moved = drawn + egui::vec2(30.0, 20.0);
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(moved)]);
    assert!(
        state.active_draft.is_none(),
        "the press must not revive the shape after undo"
    );
    run_frame(&ctx, &mut state, vec![pointer_button(moved, false)]);
    assert!(
        state.document.annotations.is_empty(),
        "the cancelled arrow must add nothing"
    );
    assert!(
        state.document.can_redo(),
        "the cancelled arrow must not clear redo"
    );
}

#[test]
fn test_space_takes_over_a_pending_shape_press() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Arrow);
    let transform = settled_canvas_transform(&ctx, &mut state);
    let start = Pos2::from(transform.image_to_screen([100.0, 75.0]));

    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(start)]);
    run_frame(&ctx, &mut state, vec![pointer_button(start, true)]);
    let nudge = start + egui::vec2(3.0, 0.0);
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(nudge)]);
    assert!(
        state.active_draft.is_none(),
        "the press starts no draft below the threshold"
    );

    let first = nudge + egui::vec2(30.0, 0.0);
    run_frame(
        &ctx,
        &mut state,
        vec![
            key_event(egui::Key::Space, egui::Modifiers::default()),
            egui::Event::PointerMoved(first),
        ],
    );
    let second = first + egui::vec2(30.0, 0.0);
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(second)]);
    assert_ne!(state.pan, [0.0, 0.0], "Space must pan the canvas");

    run_frame(&ctx, &mut state, vec![pointer_button(second, false)]);
    assert!(
        state.document.annotations.is_empty(),
        "a Space pan must not commit a pending shape"
    );
}

#[test]
fn test_a_long_held_press_starts_a_short_arrow() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Arrow);
    let transform = settled_canvas_transform(&ctx, &mut state);
    let start = Pos2::from(transform.image_to_screen([100.0, 75.0]));
    let short = start + egui::vec2(3.0, 0.0);

    run_frame_at_time(
        &ctx,
        &mut state,
        1.00,
        vec![egui::Event::PointerMoved(start)],
    );
    run_frame_at_time(&ctx, &mut state, 1.01, vec![pointer_button(start, true)]);
    run_frame_at_time(
        &ctx,
        &mut state,
        2.00,
        vec![egui::Event::PointerMoved(short)],
    );
    assert!(
        matches!(state.active_draft, Some(ActiveDraft::Arrow(_))),
        "a long hold starts the shape below the click distance"
    );

    run_frame_at_time(&ctx, &mut state, 2.01, vec![pointer_button(short, false)]);
    assert_eq!(
        state.document.annotations.len(),
        1,
        "the short arrow must reach the document"
    );
}

#[test]
fn test_a_pending_stroke_over_a_label_survives_the_chord() {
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
    assert!(
        state.active_draft.is_none(),
        "the press below the threshold owns a pending stroke only"
    );

    // The first move past the threshold and the chord share one frame.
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
        "the pending stroke must commit instead of opening the label editor"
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
        "the pending stroke must reach the document"
    );
    assert!(
        !ctx.memory(|memory| memory.has_focus(inline_text_id())),
        "the release must not focus the label editor"
    );
}
