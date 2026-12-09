use super::super::test_helpers::{
    arrow, arrow_with_width, draft_rect, editor, editor_with_annotations, text_annotation,
};
use super::super::{ArrowDraft, Corner, CropDraft, CropDrag, HighlightDraft, ToolKind};
use super::*;
use crate::editor_state::SelectedItem;

fn arrow_at(state: &EditorState, index: usize) -> (Annotation, [f32; 2], [f32; 2]) {
    let annotation = state
        .document
        .annotations
        .get(index)
        .cloned()
        .expect("the annotation exists");
    match annotation {
        Annotation::Arrow { start, end, .. } => (annotation, start, end),
        other => panic!("expected an arrow, got {other:?}"),
    }
}

#[test]
fn test_select_at_prefers_visible_handles_then_topmost_body() {
    let mut state = editor_with_annotations(vec![
        arrow([10.0, 10.0], [90.0, 10.0]),
        arrow([20.0, 60.0], [80.0, 60.0]),
    ]);

    assert_eq!(state.select_at([150.0, 120.0], 2.0, 1.0), None);
    assert_eq!(state.selection, None, "an empty press clears the selection");

    assert_eq!(state.select_at([50.0, 10.0], 2.0, 1.0), Some(Grip::Body));
    assert_eq!(state.selection, Some(SelectedItem::Annotation(0)));

    assert_eq!(
        state.select_at([10.0, 10.0], 2.0, 1.0),
        Some(Grip::ArrowStart),
        "a press on a visible handle takes the handle before the body"
    );
    assert_eq!(state.selection, Some(SelectedItem::Annotation(0)));

    assert_eq!(
        state.select_at([90.0, 10.0], 2.0, 1.0),
        Some(Grip::ArrowEnd)
    );
    assert_eq!(state.selection, Some(SelectedItem::Annotation(0)));

    assert_eq!(
        state.select_at([50.0, 60.0], 2.0, 1.0),
        Some(Grip::Body),
        "a press on another arrow selects the topmost body"
    );
    assert_eq!(state.selection, Some(SelectedItem::Annotation(1)));

    let mut overlapping = editor_with_annotations(vec![
        arrow([10.0, 10.0], [90.0, 10.0]),
        arrow([20.0, 10.0], [80.0, 10.0]),
    ]);
    assert_eq!(
        overlapping.select_at([10.0, 10.0], 2.0, 1.0),
        Some(Grip::ArrowStart)
    );
    assert_eq!(overlapping.selection, Some(SelectedItem::Annotation(0)));
    assert_eq!(
        overlapping.select_at([50.0, 10.0], 2.0, 1.0),
        Some(Grip::Body),
        "the selected body must not outrank an arrow painted over it"
    );
    assert_eq!(overlapping.selection, Some(SelectedItem::Annotation(1)));

    let mut short = editor_with_annotations(vec![arrow([50.0, 50.0], [50.5, 50.0])]);
    assert_eq!(
        short.select_at([50.25, 50.0], 5.0, 1.0),
        Some(Grip::ArrowStart),
        "equally near endpoints keep the start grip"
    );
    assert_eq!(
        short.select_at([50.4, 50.0], 5.0, 1.0),
        Some(Grip::ArrowEnd),
        "the nearer endpoint wins"
    );
}

#[test]
fn test_each_arrow_grip_commits_one_undo_step() {
    let original = arrow([20.0, 40.0], [80.0, 40.0]);
    let cases = [
        (
            Grip::ArrowStart,
            [20.0, 40.0],
            [[25.0, 45.0], [30.0, 50.0]],
            [30.0, 50.0],
            [80.0, 40.0],
        ),
        (
            Grip::ArrowEnd,
            [80.0, 40.0],
            [[85.0, 45.0], [90.0, 50.0]],
            [20.0, 40.0],
            [90.0, 50.0],
        ),
        (
            Grip::Body,
            [50.0, 40.0],
            [[55.0, 45.0], [60.0, 50.0]],
            [30.0, 50.0],
            [90.0, 50.0],
        ),
    ];

    for (grip, anchor, moves, expected_start, expected_end) in cases {
        let mut state = editor_with_annotations(vec![original.clone()]);
        state.selection = Some(SelectedItem::Annotation(0));
        state.begin_annotation_drag(grip, anchor);
        for point in moves {
            state.update_annotation_drag(point, false);
        }

        assert!(
            state.finish_annotation_edit().expect("the update succeeds"),
            "{grip:?} must commit a changed preview"
        );
        let (annotation, start, end) = arrow_at(&state, 0);
        assert_eq!(annotation, arrow(expected_start, expected_end), "{grip:?}");
        assert_eq!(start, expected_start, "{grip:?} start");
        assert_eq!(end, expected_end, "{grip:?} end");
        assert!(state.document.can_undo(), "{grip:?} adds one step");

        assert!(state.undo(), "{grip:?} undo succeeds");
        assert_eq!(state.document.annotations, vec![original.clone()]);
        assert!(
            !state.document.can_undo(),
            "{grip:?} must add exactly one undo step"
        );
    }
}

#[test]
fn test_cancelled_and_unchanged_drags_preserve_history() {
    let original = arrow([20.0, 40.0], [80.0, 40.0]);

    let mut stationary = editor_with_annotations(vec![original.clone()]);
    stationary.selection = Some(SelectedItem::Annotation(0));
    stationary.begin_annotation_drag(Grip::Body, [50.0, 40.0]);
    assert!(
        !stationary
            .finish_annotation_edit()
            .expect("a stationary drag succeeds")
    );
    assert!(!stationary.document.can_undo());
    assert_eq!(stationary.document.annotations, vec![original.clone()]);

    let mut out_and_back = editor_with_annotations(vec![original.clone()]);
    out_and_back.selection = Some(SelectedItem::Annotation(0));
    out_and_back.begin_annotation_drag(Grip::Body, [50.0, 40.0]);
    out_and_back.update_annotation_drag([70.0, 55.0], false);
    out_and_back.update_annotation_drag([50.0, 40.0], false);
    assert!(
        !out_and_back
            .finish_annotation_edit()
            .expect("the out-and-back drag succeeds")
    );
    assert!(!out_and_back.document.can_undo());
    assert_eq!(out_and_back.document.annotations, vec![original.clone()]);

    let mut cancelled = editor_with_annotations(vec![original.clone()]);
    cancelled.selection = Some(SelectedItem::Annotation(0));
    cancelled.begin_annotation_drag(Grip::ArrowEnd, [80.0, 40.0]);
    cancelled.update_annotation_drag([120.0, 80.0], false);
    cancelled.cancel_annotation_edit();
    assert!(cancelled.active_draft.is_none());
    assert!(!cancelled.document.can_undo());
    assert_eq!(cancelled.document.annotations, vec![original]);
    assert_eq!(
        cancelled.selection,
        Some(SelectedItem::Annotation(0)),
        "cancelling keeps the selection"
    );
}

#[test]
fn test_handle_drag_onto_the_other_end_keeps_the_original() {
    let original = arrow([10.0, 10.0], [90.0, 10.0]);

    for end in [[10.0, 10.0], [10.5, 10.0]] {
        let mut state = editor_with_annotations(vec![original.clone()]);
        state.selection = Some(SelectedItem::Annotation(0));
        state.begin_annotation_drag(Grip::ArrowEnd, [90.0, 10.0]);
        state.update_annotation_drag(end, false);

        assert!(
            !state
                .finish_annotation_edit()
                .expect("the short drag finishes")
        );
        assert!(state.active_draft.is_none(), "the preview is dropped");
        assert_eq!(state.document.annotations, vec![original.clone()]);
        assert!(
            !state.document.can_undo(),
            "the short drag adds no undo step"
        );
        assert_eq!(
            state.selection,
            Some(SelectedItem::Annotation(0)),
            "the arrow stays selected"
        );
    }
}

#[test]
fn test_delete_undo_restores_arrow() {
    let first = arrow([10.0, 10.0], [90.0, 10.0]);
    let second = arrow([20.0, 60.0], [80.0, 60.0]);
    let mut state = editor_with_annotations(vec![first.clone(), second.clone()]);
    state.selection = Some(SelectedItem::Annotation(0));

    assert!(
        state
            .delete_selection()
            .expect("the selected arrow is removed")
    );
    assert_eq!(state.document.annotations, vec![second.clone()]);
    assert_eq!(state.selection, None);
    assert!(state.document.can_undo());

    assert!(state.undo());
    assert_eq!(state.document.annotations, vec![first, second]);
    assert_eq!(state.selection, None);

    let mut empty = editor_with_annotations(vec![arrow([10.0, 10.0], [90.0, 10.0])]);
    assert!(
        !empty
            .delete_selection()
            .expect("deleting without a selection succeeds")
    );
    assert!(!empty.document.can_undo());
}

#[test]
fn test_selection_clears_on_editor_transitions() {
    let mut empty_press = editor_with_annotations(vec![arrow([10.0, 10.0], [90.0, 10.0])]);
    empty_press.selection = Some(SelectedItem::Annotation(0));
    assert_eq!(empty_press.select_at([150.0, 120.0], 2.0, 1.0), None);
    assert_eq!(empty_press.selection, None);

    let mut deleted = editor_with_annotations(vec![arrow([10.0, 10.0], [90.0, 10.0])]);
    deleted.selection = Some(SelectedItem::Annotation(0));
    assert!(
        deleted
            .delete_selection()
            .expect("deleting the selected arrow succeeds")
    );
    assert_eq!(deleted.selection, None);

    let mut tool = editor_with_annotations(vec![arrow([10.0, 10.0], [90.0, 10.0])]);
    tool.selection = Some(SelectedItem::Annotation(0));
    tool.select_tool(ToolKind::Highlight);
    assert_eq!(tool.selection, None);

    let mut resize_tool = editor_with_annotations(vec![arrow([10.0, 10.0], [90.0, 10.0])]);
    resize_tool.selection = Some(SelectedItem::Annotation(0));
    resize_tool.select_tool(ToolKind::Resize);
    assert_eq!(resize_tool.selection, None);

    let mut popover = editor_with_annotations(vec![arrow([10.0, 10.0], [90.0, 10.0])]);
    popover.selection = Some(SelectedItem::Annotation(0));
    popover.open_resize_popover();
    assert_eq!(popover.selection, None);

    let mut history = editor_with_annotations(vec![arrow([10.0, 10.0], [90.0, 10.0])]);
    history
        .document
        .apply(EditCommand::AddAnnotation(arrow(
            [20.0, 20.0],
            [40.0, 40.0],
        )))
        .expect("the second arrow is added");
    history.selection = Some(SelectedItem::Annotation(0));
    assert!(history.undo());
    assert_eq!(history.selection, None, "undo clears the selection");
    assert!(history.redo());
    assert_eq!(history.selection, None, "redo clears the selection");

    let mut crop = editor_with_annotations(vec![arrow([10.0, 10.0], [90.0, 10.0])]);
    crop.selection = Some(SelectedItem::Annotation(0));
    crop.active_draft = Some(ActiveDraft::Crop {
        draft: CropDraft {
            anchor: [0.0, 0.0],
            current: [40.0, 30.0],
        },
        drag: None,
    });
    assert!(crop.confirm_crop().expect("the crop succeeds"));
    assert_eq!(crop.selection, None);

    let mut resize = editor_with_annotations(vec![arrow([10.0, 10.0], [90.0, 10.0])]);
    resize.open_resize_popover();
    resize.selection = Some(SelectedItem::Annotation(0));
    resize.apply_resize().expect("the resize succeeds");
    assert_eq!(resize.selection, None);

    let mut escape = editor_with_annotations(vec![arrow([10.0, 10.0], [90.0, 10.0])]);
    escape.selection = Some(SelectedItem::Annotation(0));
    escape.clear_selection();
    assert_eq!(escape.selection, None);
}

fn text_centre(annotation: &Annotation) -> [f32; 2] {
    let Annotation::Text {
        position,
        content,
        font_size,
        ..
    } = annotation
    else {
        panic!("expected a text annotation");
    };
    let text_box = measure_text_box(content, *font_size).expect("the bundled font loads");
    [
        position[0] + text_box.centre[0],
        position[1] + text_box.centre[1],
    ]
}

#[test]
fn test_text_body_drag_moves_only_position() {
    let original = text_annotation([20.0, 30.0], "drag me", 0.4);
    let mut state = editor_with_annotations(vec![original.clone()]);
    state.selection = Some(SelectedItem::Annotation(0));
    state.begin_annotation_drag(Grip::Body, [30.0, 40.0]);
    state.update_annotation_drag([35.0, 55.0], false);
    state.update_annotation_drag([50.0, 60.0], false);

    assert!(
        state.finish_annotation_edit().expect("the move succeeds"),
        "a moved text label commits"
    );
    assert_eq!(
        state.document.annotations[0],
        text_annotation([40.0, 50.0], "drag me", 0.4),
        "the body drag moves only the position and keeps every other field"
    );
    assert!(state.undo());
    assert_eq!(state.document.annotations, vec![original]);
    assert!(!state.document.can_undo(), "one drag is one undo step");
}

#[test]
fn test_rotation_drag_preserves_press_offset_and_shift_snaps_to_fifteen_degrees() {
    let original = text_annotation([30.0, 50.0], "turn me", 0.0);
    let centre = text_centre(&original);
    let handle = EditorState::text_rotation_handle(&original, 1.0)
        .expect("a text label exposes a rotation handle");
    let mut state = editor_with_annotations(vec![original.clone()]);
    state.selection = Some(SelectedItem::Annotation(0));
    state.begin_annotation_drag(Grip::TextRotate, handle);

    // Every update starts from the original and the press anchor, so moving
    // twice does not accumulate pointer deltas.
    state.update_annotation_drag([centre[0] + 100.0, centre[1]], false);
    state.update_annotation_drag([centre[0] - 100.0, centre[1]], false);
    assert!(
        state
            .finish_annotation_edit()
            .expect("the rotation succeeds"),
        "a turned text label commits"
    );
    match &state.document.annotations[0] {
        Annotation::Text {
            rotation_radians,
            position,
            ..
        } => {
            assert_eq!(*position, [30.0, 50.0], "rotation keeps the position");
            assert!(
                (rotation_radians + std::f32::consts::FRAC_PI_2).abs() < 1e-5,
                "the final pointer angle wins from the press anchor: {rotation_radians}"
            );
        }
        other => panic!("expected text, got {other:?}"),
    }
    assert!(state.undo());
    assert_eq!(state.document.annotations, vec![original.clone()]);
    assert!(
        !state.document.can_undo(),
        "multiple rotation updates make one undo step"
    );

    let mut snapped = editor_with_annotations(vec![original.clone()]);
    snapped.selection = Some(SelectedItem::Annotation(0));
    snapped.begin_annotation_drag(Grip::TextRotate, handle);
    let target = -70.0_f32.to_radians();
    snapped.update_annotation_drag(
        [
            centre[0] + 100.0 * target.cos(),
            centre[1] + 100.0 * target.sin(),
        ],
        true,
    );
    assert!(
        snapped
            .finish_annotation_edit()
            .expect("snapped rotation succeeds"),
        "a snapped rotation commits"
    );
    match &snapped.document.annotations[0] {
        Annotation::Text {
            rotation_radians, ..
        } => {
            let expected = 15.0_f32.to_radians();
            assert!(
                (rotation_radians - expected).abs() < 1e-5,
                "Shift must snap to 15 degrees: {rotation_radians}"
            );
        }
        other => panic!("expected text, got {other:?}"),
    }
    assert!(snapped.undo());
    assert_eq!(snapped.document.annotations, vec![original]);
    assert!(!snapped.document.can_undo(), "the snapped drag is one step");
}

#[test]
fn test_cancelled_rotation_restores_original_without_history() {
    let original = text_annotation([30.0, 50.0], "turn me", 0.2);
    let centre = text_centre(&original);
    let handle = EditorState::text_rotation_handle(&original, 1.0)
        .expect("a text label exposes a rotation handle");
    let mut state = editor_with_annotations(vec![original.clone()]);
    state.selection = Some(SelectedItem::Annotation(0));
    state.begin_annotation_drag(Grip::TextRotate, handle);
    state.update_annotation_drag([centre[0] + 80.0, centre[1] + 80.0], false);
    state.cancel_annotation_edit();

    assert!(state.active_draft.is_none());
    assert_eq!(
        state.selection,
        Some(SelectedItem::Annotation(0)),
        "cancelling keeps the selection"
    );
    assert_eq!(state.document.annotations, vec![original]);
    assert!(
        !state.document.can_undo(),
        "a cancelled rotation adds no history"
    );
}

#[test]
fn test_interrupt_canvas_gesture_keeps_crop_selection_and_text_draft() {
    let mut arrow_state = editor(100, 80);
    arrow_state.active_draft = Some(ActiveDraft::Arrow(ArrowDraft {
        start: [20.0, 20.0],
        end: [30.0, 30.0],
    }));
    arrow_state.interrupt_canvas_gesture();
    assert!(
        arrow_state.active_draft.is_none(),
        "the interrupt drops an arrow draft"
    );

    let mut highlight_state = editor(100, 80);
    highlight_state.active_draft = Some(ActiveDraft::Highlight(HighlightDraft {
        points: vec![[20.0, 20.0], [30.0, 20.0]],
    }));
    highlight_state.interrupt_canvas_gesture();
    assert!(
        highlight_state.active_draft.is_none(),
        "the interrupt drops a highlight draft"
    );

    let mut crop_state = editor(100, 80);
    let selection = CropDraft {
        anchor: [10.0, 10.0],
        current: [50.0, 50.0],
    };
    crop_state.active_draft = Some(ActiveDraft::Crop {
        draft: selection,
        drag: Some(CropDrag::New {
            anchor: [10.0, 10.0],
        }),
    });
    crop_state.interrupt_canvas_gesture();
    assert_eq!(
        crop_state.active_draft,
        Some(ActiveDraft::Crop {
            draft: selection,
            drag: None,
        }),
        "the interrupt ends a crop drag but keeps its selection"
    );

    let mut text_state = editor(100, 80);
    text_state.open_resize_popover();
    text_state.active_draft = Some(ActiveDraft::Text(TextDraft {
        placement: TextPlacement::Label {
            position: [20.0, 30.0],
            rotation_radians: 0.0,
        },
        content: "kept".to_string(),
        editing: None,
        field_needs_reset: true,
    }));
    text_state.interrupt_canvas_gesture();
    match &text_state.active_draft {
        Some(ActiveDraft::Text(draft)) => {
            assert_eq!(draft.content, "kept", "the interrupt keeps the text draft");
        }
        other => panic!("the text draft must stay, got {other:?}"),
    }
    assert!(
        text_state.resize_popover.is_some(),
        "the interrupt keeps an open resize popover"
    );

    let mut drag_state = editor_with_annotations(vec![arrow([20.0, 40.0], [80.0, 40.0])]);
    drag_state.selection = Some(SelectedItem::Annotation(0));
    drag_state.begin_annotation_drag(Grip::Body, [50.0, 40.0]);
    drag_state.update_annotation_drag([70.0, 55.0], false);
    drag_state.interrupt_canvas_gesture();
    assert!(
        drag_state.active_draft.is_none(),
        "the interrupt reverts an annotation move"
    );
    assert_eq!(
        drag_state.selection,
        Some(SelectedItem::Annotation(0)),
        "the interrupt keeps the selection of the reverted annotation"
    );
    assert_eq!(
        drag_state.document.annotations,
        vec![arrow([20.0, 40.0], [80.0, 40.0])],
        "a reverted move leaves the committed annotation alone"
    );

    let mut size_state = editor_with_annotations(vec![arrow([20.0, 40.0], [80.0, 40.0])]);
    size_state.selection = Some(SelectedItem::Annotation(0));
    size_state.active_draft = Some(ActiveDraft::SizeEdit {
        index: 0,
        original: arrow([20.0, 40.0], [80.0, 40.0]),
        preview: arrow_with_width([20.0, 40.0], [80.0, 40.0], 12.0),
    });
    size_state.interrupt_canvas_gesture();
    assert!(
        size_state.active_draft.is_none(),
        "the interrupt reverts a size preview"
    );
    assert_eq!(size_state.selection, Some(SelectedItem::Annotation(0)));
}

#[test]
fn test_has_live_canvas_gesture_matches_the_drafts_the_interrupt_changes() {
    let crop_draft = CropDraft {
        anchor: [10.0, 10.0],
        current: [50.0, 50.0],
    };
    let annotation = arrow([20.0, 40.0], [80.0, 40.0]);
    let cases = [
        (
            "an arrow draft",
            ActiveDraft::Arrow(ArrowDraft {
                start: [20.0, 20.0],
                end: [30.0, 30.0],
            }),
            true,
        ),
        (
            "a highlight draft",
            ActiveDraft::Highlight(HighlightDraft {
                points: vec![[20.0, 20.0], [30.0, 20.0]],
            }),
            true,
        ),
        (
            "a crop drag",
            ActiveDraft::Crop {
                draft: crop_draft,
                drag: Some(CropDrag::New {
                    anchor: [10.0, 10.0],
                }),
            },
            true,
        ),
        (
            "an annotation move",
            ActiveDraft::AnnotationDrag {
                index: 0,
                original: annotation.clone(),
                preview: annotation.clone(),
                grip: Grip::Body,
                anchor: [20.0, 40.0],
                travelled: true,
            },
            true,
        ),
        (
            "a size preview",
            ActiveDraft::SizeEdit {
                index: 0,
                original: annotation.clone(),
                preview: annotation.clone(),
            },
            true,
        ),
        (
            "a text draft",
            ActiveDraft::Text(TextDraft {
                placement: TextPlacement::Label {
                    position: [20.0, 30.0],
                    rotation_radians: 0.0,
                },
                content: "kept".to_string(),
                editing: None,
                field_needs_reset: true,
            }),
            false,
        ),
        (
            "a crop selection with no drag",
            ActiveDraft::Crop {
                draft: crop_draft,
                drag: None,
            },
            false,
        ),
    ];

    for (label, draft, expected) in cases {
        let mut state = editor(100, 80);
        state.active_draft = Some(draft);
        assert_eq!(
            state.has_live_canvas_gesture(),
            expected,
            "{label} must be live only when it does not survive a release"
        );
    }

    let state = editor(100, 80);
    assert!(
        !state.has_live_canvas_gesture(),
        "an editor with no draft has no live gesture"
    );
}

#[test]
fn test_corner_resize_crosses_the_fixed_corner_and_shift_squares() {
    let mut state = editor(120, 90);
    assert!(state.commit_annotation(Annotation::Rectangle {
        rect: draft_rect([10.0, 10.0], [50.0, 30.0]),
        color: [0, 0, 0, 255],
        stroke_width: 4.0,
        filled: false,
    }));
    state.selection = Some(SelectedItem::Annotation(0));
    state.begin_annotation_drag(Grip::Corner(Corner::BottomRight), [50.0, 30.0]);
    state.update_annotation_drag([20.0, 25.0], false);
    assert!(state.finish_annotation_edit().expect("the resize applies"));
    match &state.document.annotations[0] {
        Annotation::Rectangle { rect, .. } => {
            assert_eq!(rect.min, [10.0, 10.0], "the opposite corner stays fixed");
            assert_eq!(
                rect.max,
                [20.0, 25.0],
                "the dragged corner follows the pointer"
            );
        }
        other => panic!("expected a rectangle, got {other:?}"),
    }

    state.begin_annotation_drag(Grip::Corner(Corner::BottomRight), [20.0, 25.0]);
    state.update_annotation_drag([20.0, 25.0], true);
    state
        .finish_annotation_edit()
        .expect("the shift resize applies");
    match &state.document.annotations[0] {
        Annotation::Rectangle { rect, .. } => {
            assert!(
                (rect.width() - rect.height()).abs() < f32::EPSILON,
                "shift makes the rectangle square, got {rect:?}"
            );
        }
        other => panic!("expected a rectangle, got {other:?}"),
    }
}

#[test]
fn test_callout_body_moves_both_points_and_the_head_grip_snaps() {
    let mut state = editor(200, 160);
    assert!(state.commit_annotation(Annotation::Callout {
        anchor: [80.0, 80.0],
        head: [140.0, 60.0],
        content: "note".to_string(),
        color: [0, 0, 0, 255],
        font_size: 20.0,
    }));
    state.selection = Some(SelectedItem::Annotation(0));
    state.begin_annotation_drag(Grip::Body, [100.0, 70.0]);
    state.update_annotation_drag([110.0, 75.0], false);
    state.finish_annotation_edit().expect("the move applies");
    match &state.document.annotations[0] {
        Annotation::Callout { anchor, head, .. } => {
            assert_eq!(*anchor, [90.0, 85.0]);
            assert_eq!(*head, [150.0, 65.0]);
        }
        other => panic!("expected a callout, got {other:?}"),
    }

    state.begin_annotation_drag(Grip::CalloutHead, [150.0, 65.0]);
    state.update_annotation_drag([130.0, 100.0], true);
    state
        .finish_annotation_edit()
        .expect("the head move applies");
    match &state.document.annotations[0] {
        Annotation::Callout { anchor, head, .. } => {
            let delta = [head[0] - anchor[0], head[1] - anchor[1]];
            let angle = delta[1].atan2(delta[0]);
            let step = std::f32::consts::FRAC_PI_4;
            let snapped = (angle / step).round() * step;
            assert!(
                (angle - snapped).abs() < 0.01,
                "shift snaps the head to a 45° step, got delta {delta:?}"
            );
            assert_eq!(*anchor, [90.0, 85.0], "the head grip keeps the text anchor");
        }
        other => panic!("expected a callout, got {other:?}"),
    }
}

#[test]
fn test_many_move_events_make_one_undo_step_and_a_no_op_adds_none() {
    let mut state = editor(160, 120);
    assert!(state.commit_annotation(Annotation::Rectangle {
        rect: draft_rect([20.0, 20.0], [60.0, 50.0]),
        color: [0, 0, 0, 255],
        stroke_width: 4.0,
        filled: true,
    }));
    state.selection = Some(SelectedItem::Annotation(0));
    state.begin_annotation_drag(Grip::Body, [30.0, 30.0]);
    for step in 1..20 {
        state.update_annotation_drag([30.0 + step as f32, 30.0], false);
    }
    assert!(state.finish_annotation_edit().expect("the move applies"));
    assert!(state.undo());
    assert_eq!(
        state.document.annotations.len(),
        1,
        "one undo restores the moved annotation instead of replaying every event"
    );

    state.begin_annotation_drag(Grip::Body, [30.0, 30.0]);
    state.update_annotation_drag([30.0, 30.0], false);
    assert!(!state.finish_annotation_edit().expect("a no-op is valid"));
    assert!(state.undo());
    assert!(
        state.document.annotations.is_empty(),
        "a no-op move added no history step"
    );
}

#[test]
fn test_moving_an_effect_fully_into_the_margin_restores_the_original() {
    let mut state = editor(120, 90);
    let original = draft_rect([10.0, 10.0], [50.0, 40.0]);
    assert!(state.commit_annotation(Annotation::Spotlight { rect: original }));
    state.selection = Some(SelectedItem::Annotation(0));
    state.begin_annotation_drag(Grip::Body, [20.0, 20.0]);
    state.update_annotation_drag([-80.0, -70.0], false);

    assert!(
        !state
            .finish_annotation_edit()
            .expect("the move is valid to evaluate"),
        "a move with no pixel left in the image adds no history entry"
    );
    match &state.document.annotations[0] {
        Annotation::Spotlight { rect } => assert_eq!(*rect, original),
        other => panic!("expected the original spotlight, got {other:?}"),
    }
}
