use super::super::test_helpers::{
    close_point, draft_rect, editor, editor_with_annotations, text_annotation,
};
use super::super::tools::DEFAULT_STROKE_WIDTH;
use super::super::{DEFAULT_BLUR_STRENGTH, ViewportTransform};
use super::*;
use crate::editor_state::SelectedItem;

#[test]
fn test_canvas_gestures_default_starts_idle() {
    let state = editor(1, 1);
    let gestures = &state.gestures;
    assert!(!gestures.gesture_suppressed());
    assert_eq!(gestures.dismissed_click, None);
    assert!(!gestures.size_slider_stale());
    assert!(gestures.shape_press().is_none());
    assert!(gestures.annotation_press().is_none());
    assert_eq!(gestures.inline_drag(), None);
    assert!(!gestures.inline_press_active());
}

#[test]
fn test_suppression_refresh_clears_only_on_release() {
    let mut gestures = CanvasGestures::default();
    gestures.suppress_gesture_until_release();
    gestures.refresh_gesture_suppression(true);
    assert!(gestures.gesture_suppressed());
    gestures.refresh_gesture_suppression(false);
    assert!(!gestures.gesture_suppressed());

    gestures.suppress_gesture_until_release();
    gestures.clear_gesture_suppression();
    assert!(!gestures.gesture_suppressed());
}

#[test]
fn test_dismissed_click_consumes_double_then_recognizes_triple() {
    let mut gestures = CanvasGestures::default();
    gestures.mark_click_dismissed();
    assert_eq!(gestures.dismissed_click, Some(DismissedClick::Pressing));
    assert!(!gestures.double_click_follows_dismissal());

    gestures.advance_dismissed_click();
    assert_eq!(
        gestures.dismissed_click,
        Some(DismissedClick::IgnoreDoubleClick)
    );
    assert!(gestures.double_click_follows_dismissal());
    assert_eq!(
        gestures.dismissed_click,
        Some(DismissedClick::NextTripleIsDouble)
    );
    assert!(!gestures.double_click_follows_dismissal());

    gestures.advance_dismissed_click();
    assert_eq!(
        gestures.dismissed_click,
        Some(DismissedClick::TripleIsDouble)
    );
    assert!(!gestures.dismissed_triple_click(|| false, || panic!("no primary release")));
    assert_eq!(
        gestures.dismissed_click,
        Some(DismissedClick::TripleIsDouble)
    );
    assert!(gestures.dismissed_triple_click(|| true, || true));
    assert_eq!(gestures.dismissed_click, None);
}

#[test]
fn test_dismissed_click_expires_on_unmatched_input() {
    let mut gestures = CanvasGestures::default();
    gestures.advance_dismissed_click();
    assert!(!gestures.double_click_follows_dismissal());
    assert!(!gestures.dismissed_triple_click(
        || panic!("no dismissal phase"),
        || panic!("no dismissal phase"),
    ));
    assert_eq!(gestures.dismissed_click, None);

    gestures.mark_click_dismissed();
    gestures.advance_dismissed_click();
    assert!(!gestures.dismissed_triple_click(|| true, || false));
    assert_eq!(
        gestures.dismissed_click,
        Some(DismissedClick::IgnoreDoubleClick)
    );
    gestures.advance_dismissed_click();
    assert_eq!(gestures.dismissed_click, None);

    for extra_press in [false, true] {
        gestures.mark_click_dismissed();
        gestures.advance_dismissed_click();
        assert!(gestures.double_click_follows_dismissal());
        gestures.advance_dismissed_click();
        if extra_press {
            gestures.advance_dismissed_click();
        } else {
            assert!(!gestures.dismissed_triple_click(|| true, || false));
        }
        assert_eq!(gestures.dismissed_click, None);
    }
}

#[test]
fn test_shape_press_stores_replacement_and_clears() {
    let mut gestures = CanvasGestures::default();
    let original = ShapePress {
        screen: [5.0, 10.0],
        image: [20.0, 40.0],
        tool: ToolKind::Rectangle,
        time: 1.25,
        started: false,
        modifiers: DrawModifiers {
            command: true,
            option: true,
        },
    };
    gestures.set_shape_press(original);
    let mut press = gestures.shape_press().expect("the shape press is stored");
    assert!(!press.started);
    press.started = true;
    gestures.set_shape_press(press);

    let updated = gestures.shape_press().expect("the shape press is replaced");
    assert!(updated.started);
    assert_eq!(updated.screen, original.screen);
    assert_eq!(updated.image, original.image);
    assert_eq!(updated.tool, original.tool);
    assert_eq!(updated.time, original.time);
    assert_eq!(updated.modifiers, original.modifiers);
    gestures.clear_shape_press();
    assert!(gestures.shape_press().is_none());
}

#[test]
fn test_annotation_travel_latches_once_per_press() {
    let mut gestures = CanvasGestures::default();
    assert!(!gestures.mark_annotation_travelled(true));
    gestures.set_annotation_press([3.0, 4.0]);
    assert!(!gestures.mark_annotation_travelled(false));
    let press = gestures
        .annotation_press()
        .expect("the annotation press is armed");
    assert_eq!(press.screen, [3.0, 4.0]);
    assert!(!press.travelled);

    assert!(gestures.mark_annotation_travelled(true));
    assert!(!gestures.mark_annotation_travelled(true));
    assert!(!gestures.mark_annotation_travelled(false));
    assert!(
        gestures
            .annotation_press()
            .is_some_and(|press| press.travelled)
    );

    gestures.set_annotation_press([7.0, 8.0]);
    let press = gestures.annotation_press().expect("a new press is armed");
    assert_eq!(press.screen, [7.0, 8.0]);
    assert!(!press.travelled);
    assert!(gestures.mark_annotation_travelled(true));
    gestures.clear_annotation_press();
    assert!(gestures.annotation_press().is_none());
    assert!(!gestures.mark_annotation_travelled(true));
}

#[test]
fn test_inline_press_clear_preserves_drag_anchor() {
    let mut gestures = CanvasGestures::default();
    let drag = InlinePointerDrag { anchor: 3 };
    gestures.set_inline_drag(drag);
    gestures.mark_inline_press();
    assert!(gestures.inline_press_active());
    gestures.clear_inline_press();
    assert!(!gestures.inline_press_active());
    assert_eq!(gestures.inline_drag(), Some(drag));

    gestures.mark_inline_press();
    gestures.clear_inline_drag();
    assert_eq!(gestures.inline_drag(), None);
    assert!(gestures.inline_press_active());
    gestures.clear_inline_press();
    assert!(!gestures.inline_press_active());
}

#[test]
fn test_interrupt_clears_pointer_state_and_preserves_dismissal() {
    let mut state = editor(1, 1);
    state.gestures.suppress_gesture_until_release();
    state.gestures.mark_click_dismissed();
    state.gestures.advance_dismissed_click();
    state.gestures.mark_size_slider_stale();
    state.gestures.set_shape_press(ShapePress::default());
    state.gestures.set_annotation_press([3.0, 4.0]);
    state
        .gestures
        .set_inline_drag(InlinePointerDrag { anchor: 3 });
    state.gestures.mark_inline_press();

    for _ in 0..2 {
        state.interrupt_window_canvas_gesture();
        let gestures = &state.gestures;
        assert!(!gestures.gesture_suppressed());
        assert_eq!(
            gestures.dismissed_click,
            Some(DismissedClick::IgnoreDoubleClick)
        );
        assert!(gestures.size_slider_stale());
        assert!(gestures.shape_press().is_none());
        assert!(gestures.annotation_press().is_none());
        assert_eq!(gestures.inline_drag(), None);
        assert!(!gestures.inline_press_active());
    }
    state.gestures.clear_stale_size_slider();
    assert!(!state.gestures.size_slider_stale());
    state.interrupt_window_canvas_gesture();
    assert!(state.gestures.size_slider_stale());
}

#[test]
fn test_snap_highlight_point_locks_axis_when_shift_held() {
    assert_eq!(
        EditorState::snap_highlight_point([10.0, 10.0], [30.0, 14.0], true),
        [30.0, 10.0]
    );
    assert_eq!(
        EditorState::snap_highlight_point([10.0, 10.0], [12.0, 40.0], true),
        [10.0, 40.0]
    );
    assert_eq!(
        EditorState::snap_highlight_point([10.0, 10.0], [30.0, 14.0], false),
        [30.0, 14.0]
    );
}

#[test]
fn test_click_without_movement_adds_no_arrow() {
    let mut state = editor(200, 150);
    state.active_draft = Some(ActiveDraft::Arrow(ArrowDraft {
        start: [50.0, 50.0],
        end: [50.0, 50.0],
    }));
    assert!(!state.commit_shape_draft());
    assert!(state.active_draft.is_none(), "the draft is dropped");
    assert!(state.document.annotations.is_empty());
    assert!(!state.document.can_undo(), "a click adds no undo step");

    state.active_draft = Some(ActiveDraft::Arrow(ArrowDraft {
        start: [50.0, 50.0],
        end: [50.5, 50.0],
    }));
    assert!(
        !state.commit_shape_draft(),
        "an arrow shorter than the minimum is dropped"
    );
    assert!(state.document.annotations.is_empty());
    assert!(!state.document.can_undo());
}

#[test]
fn test_empty_existing_text_commit_removes_only_edited_label() {
    let first = text_annotation([10.0, 10.0], "keep", 0.0);
    let second = text_annotation([40.0, 60.0], "remove", 0.0);
    let mut state = editor_with_annotations(vec![first.clone(), second.clone()]);
    assert!(state.begin_text_edit(1));
    if let Some(ActiveDraft::Text(draft)) = state.active_draft.as_mut() {
        draft.content = "   ".to_string();
    }

    assert!(
        state.commit_text(),
        "empty content on an existing label removes it"
    );
    assert_eq!(state.document.annotations, vec![first.clone()]);
    assert_eq!(state.selection, None);
    assert!(state.document.can_undo());
    assert!(state.undo());
    assert_eq!(state.document.annotations, vec![first, second]);
    assert!(!state.document.can_undo(), "one removal is one undo step");
}

#[test]
fn test_commit_text_replaces_line_breaks_with_spaces() {
    let mut state = editor(120, 80);
    state.select_tool(ToolKind::Text);
    state.active_draft = Some(ActiveDraft::Text(TextDraft {
        placement: TextPlacement::Label {
            position: [10.0, 10.0],
            rotation_radians: 0.0,
        },
        content: "two\nlines".to_string(),
        editing: None,
        field_needs_reset: true,
    }));
    assert!(state.commit_text());
    match &state.document.annotations[0] {
        Annotation::Text { content, .. } => assert_eq!(content, "two lines"),
        other => panic!("expected text, got {other:?}"),
    }

    let original = text_annotation([20.0, 30.0], "before", 0.0);
    let mut edited = editor_with_annotations(vec![original]);
    assert!(edited.begin_text_edit(0));
    if let Some(ActiveDraft::Text(draft)) = edited.active_draft.as_mut() {
        draft.content = "one\r\ntwo\rthree".to_string();
    }
    assert!(edited.commit_text());
    match &edited.document.annotations[0] {
        Annotation::Text { content, .. } => assert_eq!(content, "one two three"),
        other => panic!("expected text, got {other:?}"),
    }
}

#[test]
fn test_editing_rotated_text_keeps_its_angle() {
    let original = text_annotation([20.0, 30.0], "before", 0.6);
    let mut state = editor_with_annotations(vec![original]);
    assert!(state.begin_text_edit(0));
    if let Some(ActiveDraft::Text(draft)) = state.active_draft.as_mut() {
        draft.content = "after".to_string();
    }
    assert!(state.commit_text());
    match &state.document.annotations[0] {
        Annotation::Text {
            content,
            rotation_radians,
            ..
        } => {
            assert_eq!(content, "after");
            assert_eq!(*rotation_radians, 0.6);
        }
        other => panic!("expected text, got {other:?}"),
    }
}

#[test]
fn test_commit_annotation_grows_asymmetrically_at_fractional_zoom_on_retina() {
    let mut state = editor(100, 80);
    state.set_window_scale_factor(2.0);
    state.set_zoom(0.75);
    state.pan = [13.0, -7.0];

    let canvas_origin = [10.0, 20.0];
    let canvas_size = [900.0, 600.0];
    let old = [state.document.width(), state.document.height()];
    let before = ViewportTransform::new(canvas_origin, canvas_size, old, 0.75, state.pan, 2.0);

    assert!(state.commit_annotation(Annotation::Arrow {
        start: [-20.4, -10.6],
        end: [40.0, 30.0],
        color: [255, 0, 0, 255],
        stroke_width: 4.0,
    }));

    let new = [state.document.width(), state.document.height()];
    assert!(new[0] > old[0] && new[1] > old[1], "the canvas must grow");
    let offset = [new[0] - old[0], new[1] - old[1]];
    assert_eq!(state.zoom, 0.75, "growth must keep the zoom");
    assert_eq!(
        state.texture_key().revision,
        1,
        "growth must rebuild the texture"
    );

    let after = ViewportTransform::new(canvas_origin, canvas_size, new, 0.75, state.pan, 2.0);
    for point in [[0.0, 0.0], [12.5, 9.25], [70.0, 60.0]] {
        close_point(
            before.image_to_screen(point),
            after.image_to_screen([point[0] + offset[0] as f32, point[1] + offset[1] as f32]),
            "the old pixels must stay at the same screen point",
        );
    }
}

#[test]
fn test_commit_annotation_grows_right_only_with_a_zero_offset() {
    let mut state = editor(100, 80);
    state.set_window_scale_factor(2.0);
    state.set_zoom(0.6);
    state.pan = [-9.0, 4.0];

    let canvas_origin = [0.0, 0.0];
    let canvas_size = [900.0, 600.0];
    let before = ViewportTransform::new(canvas_origin, canvas_size, [100, 80], 0.6, state.pan, 2.0);

    assert!(state.commit_annotation(Annotation::Arrow {
        start: [40.0, 40.0],
        end: [140.0, 40.0],
        color: [255, 0, 0, 255],
        stroke_width: 4.0,
    }));

    assert_eq!((state.document.width(), state.document.height()), (142, 80));
    assert_eq!(state.texture_key().revision, 1);

    let after = ViewportTransform::new(canvas_origin, canvas_size, [142, 80], 0.6, state.pan, 2.0);
    for point in [[0.0, 0.0], [25.5, 12.75], [99.0, 79.0]] {
        close_point(
            before.image_to_screen(point),
            after.image_to_screen(point),
            "right-only growth has no coordinate offset for old pixels",
        );
    }
}

#[test]
fn test_commit_annotation_inside_the_image_leaves_the_texture_alone() {
    let mut state = editor(100, 80);

    assert!(state.commit_annotation(Annotation::Arrow {
        start: [10.0, 10.0],
        end: [40.0, 30.0],
        color: [255, 0, 0, 255],
        stroke_width: 4.0,
    }));

    assert_eq!((state.document.width(), state.document.height()), (100, 80));
    assert_eq!(state.texture_key().revision, 0);
}

#[test]
fn test_box_draw_commits_by_tool_and_modifier() {
    let mut state = editor(120, 90);
    state.active_tool = ToolKind::Rectangle;
    state.active_draft = Some(ActiveDraft::BoxDraw(BoxDraft {
        tool: ToolKind::Rectangle,
        press: [10.0, 10.0],
        rect: draft_rect([10.0, 10.0], [60.0, 40.0]),
        modifiers: DrawModifiers {
            command: true,
            ..Default::default()
        },
    }));
    assert!(state.commit_shape_draft());
    match &state.document.annotations[0] {
        Annotation::Rectangle {
            filled,
            stroke_width,
            ..
        } => {
            assert!(*filled, "⌘ fills the rectangle");
            assert_eq!(*stroke_width, DEFAULT_STROKE_WIDTH);
        }
        other => panic!("expected a rectangle, got {other:?}"),
    }

    let mut spotlight = editor(120, 90);
    spotlight.active_tool = ToolKind::Rectangle;
    spotlight.active_draft = Some(ActiveDraft::BoxDraw(BoxDraft {
        tool: ToolKind::Rectangle,
        press: [10.0, 10.0],
        rect: draft_rect([10.0, 10.0], [60.0, 40.0]),
        modifiers: DrawModifiers {
            command: true,
            option: true,
        },
    }));
    assert!(spotlight.commit_shape_draft());
    assert!(matches!(
        spotlight.document.annotations[0],
        Annotation::Spotlight { .. }
    ));

    let mut ellipse = editor(120, 90);
    ellipse.active_tool = ToolKind::Ellipse;
    ellipse.active_draft = Some(ActiveDraft::BoxDraw(BoxDraft {
        tool: ToolKind::Ellipse,
        press: [10.0, 10.0],
        rect: draft_rect([10.0, 10.0], [60.0, 40.0]),
        modifiers: DrawModifiers::default(),
    }));
    assert!(ellipse.commit_shape_draft());
    match &ellipse.document.annotations[0] {
        Annotation::Ellipse { filled, .. } => assert!(!*filled),
        other => panic!("expected an ellipse, got {other:?}"),
    }

    let mut blur = editor(120, 90);
    blur.active_tool = ToolKind::Blur;
    blur.active_draft = Some(ActiveDraft::BoxDraw(BoxDraft {
        tool: ToolKind::Blur,
        press: [10.0, 10.0],
        rect: draft_rect([10.0, 10.0], [60.0, 40.0]),
        modifiers: DrawModifiers::default(),
    }));
    assert!(blur.commit_shape_draft());
    match &blur.document.annotations[0] {
        Annotation::Blur { strength, .. } => assert_eq!(*strength, DEFAULT_BLUR_STRENGTH),
        other => panic!("expected a blur, got {other:?}"),
    }
}

#[test]
fn test_zero_area_box_draw_is_ignored() {
    let mut state = editor(120, 90);
    state.active_tool = ToolKind::Rectangle;
    state.active_draft = Some(ActiveDraft::BoxDraw(BoxDraft {
        tool: ToolKind::Rectangle,
        press: [10.0, 10.0],
        rect: draft_rect([10.0, 10.0], [10.0, 10.0]),
        modifiers: DrawModifiers::default(),
    }));
    assert!(!state.commit_shape_draft());
    assert!(state.document.annotations.is_empty());
}

#[test]
fn test_callout_text_commit_adds_updates_and_removes_one_annotation() {
    let mut state = editor(200, 160);
    state.callout_font_size = 32.0;
    state.select_tool(ToolKind::Callout);
    state.active_draft = Some(ActiveDraft::Text(TextDraft {
        placement: TextPlacement::Callout {
            anchor: [80.0, 80.0],
            head: [140.0, 40.0],
        },
        content: "first".to_string(),
        editing: None,
        field_needs_reset: true,
    }));
    assert!(state.commit_text());
    match &state.document.annotations[0] {
        Annotation::Callout {
            anchor,
            head,
            content,
            font_size,
            ..
        } => {
            assert_eq!(*anchor, [80.0, 80.0]);
            assert_eq!(*head, [140.0, 40.0]);
            assert_eq!(content, "first");
            assert_eq!(
                *font_size, 32.0,
                "a new callout takes the callout font default"
            );
        }
        other => panic!("expected a callout, got {other:?}"),
    }

    state.selection = Some(SelectedItem::Annotation(0));
    assert!(state.begin_text_edit(0));
    if let Some(ActiveDraft::Text(draft)) = state.active_draft.as_mut() {
        draft.content = "first".to_string();
    }
    assert!(!state.commit_text(), "unchanged text adds no history");

    assert!(state.begin_text_edit(0));
    if let Some(ActiveDraft::Text(draft)) = state.active_draft.as_mut() {
        draft.content = "second".to_string();
    }
    assert!(state.commit_text());
    match &state.document.annotations[0] {
        Annotation::Callout {
            content,
            anchor,
            head,
            ..
        } => {
            assert_eq!(content, "second");
            assert_eq!(*anchor, [80.0, 80.0]);
            assert_eq!(*head, [140.0, 40.0]);
        }
        other => panic!("expected a callout, got {other:?}"),
    }

    assert!(state.begin_text_edit(0));
    if let Some(ActiveDraft::Text(draft)) = state.active_draft.as_mut() {
        draft.content = "   ".to_string();
    }
    assert!(state.commit_text());
    assert!(
        state.document.annotations.is_empty(),
        "empty text removes the callout"
    );
    assert!(state.undo());
    assert_eq!(
        state.document.annotations.len(),
        1,
        "the removal undoes in one step"
    );
}

#[test]
fn test_effect_drawn_outside_the_image_is_not_committed() {
    let mut state = editor(120, 90);
    state.active_tool = ToolKind::Rectangle;
    state.active_draft = Some(ActiveDraft::BoxDraw(BoxDraft {
        tool: ToolKind::Rectangle,
        press: [-50.0, -40.0],
        rect: draft_rect([-50.0, -40.0], [-10.0, -10.0]),
        modifiers: DrawModifiers {
            option: true,
            ..Default::default()
        },
    }));
    assert!(
        !state.commit_shape_draft(),
        "a spotlight wholly in the margin is not a document edit"
    );
    assert!(state.document.annotations.is_empty());
}
