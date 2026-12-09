use super::super::test_helpers::{
    arrow, arrow_with_width, draft_rect, editor, editor_with_annotations, text_annotation,
};
use super::super::tools::DEFAULT_STROKE_WIDTH;
use super::*;
use crate::editor_state::SelectedItem;
use minisnap_core::config::ToolDefaults;

#[test]
fn test_selected_colour_commits_one_step_and_sets_default() {
    let original = arrow([10.0, 10.0], [90.0, 10.0]);
    let mut state = editor_with_annotations(vec![original.clone()]);
    state.selection = Some(SelectedItem::Annotation(0));
    let blue = [30, 136, 229, 255];

    state
        .set_color(blue)
        .expect("the selected colour is applied");
    assert_eq!(state.active_color, blue, "the selection sets the default");
    let next = EditorState::new(editor(80, 60).document, state.take_tool_default_changes());
    assert_eq!(next.active_color, blue);
    assert_eq!(
        state.document.annotations[0],
        Annotation::Arrow {
            start: [10.0, 10.0],
            end: [90.0, 10.0],
            color: blue,
            stroke_width: 4.0,
        }
    );
    assert!(state.document.can_undo());

    assert!(state.undo());
    assert_eq!(state.document.annotations, vec![original]);
    assert!(!state.document.can_undo(), "one colour click is one step");
    assert_eq!(state.active_color, blue, "undo keeps the toolbar default");

    let mut unchanged = editor_with_annotations(vec![Annotation::Arrow {
        start: [10.0, 10.0],
        end: [90.0, 10.0],
        color: blue,
        stroke_width: 4.0,
    }]);
    unchanged.selection = Some(SelectedItem::Annotation(0));
    unchanged
        .set_color(blue)
        .expect("an unchanged colour only sets the default");
    assert!(!unchanged.document.can_undo());

    let mut empty = editor_with_annotations(vec![]);
    empty.set_color(blue).expect("no selection is not an error");
    assert_eq!(empty.active_color, blue);
    assert!(!empty.document.can_undo());
}

#[test]
fn test_stroke_previews_commit_once_and_set_default() {
    let original = arrow([10.0, 10.0], [90.0, 10.0]);
    let mut state = editor_with_annotations(vec![original.clone()]);
    state.selection = Some(SelectedItem::Annotation(0));

    state.preview_stroke(12.0);
    assert_eq!(state.take_tool_default_changes(), ToolDefaults::default());
    match state.displayed_annotation(0) {
        Some(Annotation::Arrow { stroke_width, .. }) => assert_eq!(*stroke_width, 12.0),
        other => panic!("expected the preview arrow, got {other:?}"),
    }
    assert_eq!(
        state.document.annotations,
        vec![original.clone()],
        "the preview must not touch the document before release"
    );
    assert!(!state.document.can_undo());

    assert!(
        state
            .finish_annotation_edit()
            .expect("the stroke update succeeds")
    );
    match &state.document.annotations[0] {
        Annotation::Arrow { stroke_width, .. } => assert_eq!(*stroke_width, 12.0),
        other => panic!("expected an arrow, got {other:?}"),
    }
    assert_eq!(state.stroke_width, 12.0, "the commit sets the default");
    let next = EditorState::new(editor(80, 60).document, state.take_tool_default_changes());
    assert_eq!(next.stroke_width, 12.0);
    assert!(state.document.can_undo());

    assert!(state.undo());
    assert_eq!(state.document.annotations, vec![original]);
    assert!(!state.document.can_undo(), "one slider drag is one step");
}

#[test]
fn test_font_preview_commits_typed_text_before_showing_the_size() {
    let mut state = editor_with_annotations(vec![text_annotation([10.0, 10.0], "old", 0.0)]);
    assert!(state.begin_text_edit(0));
    if let Some(ActiveDraft::Text(draft)) = state.active_draft.as_mut() {
        draft.content = "typed".to_string();
    }

    state.preview_font_size(40.0);

    match &state.document.annotations[0] {
        Annotation::Text { content, .. } => assert_eq!(
            content, "typed",
            "a font preview must commit the typed text first"
        ),
        other => panic!("expected text, got {other:?}"),
    }
    assert!(
        state
            .finish_annotation_edit()
            .expect("the font update succeeds")
    );
    match &state.document.annotations[0] {
        Annotation::Text {
            content, font_size, ..
        } => assert_eq!((content.as_str(), *font_size), ("typed", 40.0)),
        other => panic!("expected text, got {other:?}"),
    }
}

#[test]
fn test_cancelled_or_unchanged_stroke_preserves_default_and_history() {
    let original = arrow_with_width([10.0, 10.0], [90.0, 10.0], 6.0);
    let default_width = DEFAULT_STROKE_WIDTH;
    assert_ne!(
        default_width, 6.0,
        "the arrow width must differ from the default to prove the check"
    );

    let mut cancelled = editor_with_annotations(vec![original.clone()]);
    assert!(cancelled.select_at([50.0, 10.0], 4.0, 1.0).is_some());
    assert_eq!(
        cancelled.take_tool_default_changes(),
        ToolDefaults::default()
    );
    cancelled.preview_stroke(12.0);
    cancelled.cancel_annotation_edit();
    assert!(cancelled.active_draft.is_none());
    assert_eq!(cancelled.stroke_width, default_width);
    assert!(!cancelled.document.can_undo());
    assert_eq!(cancelled.document.annotations, vec![original.clone()]);
    let next = EditorState::new(
        editor(80, 60).document,
        cancelled.take_tool_default_changes(),
    );
    assert_eq!(next.stroke_width, default_width);

    let mut unchanged = editor_with_annotations(vec![original.clone()]);
    unchanged.selection = Some(SelectedItem::Annotation(0));
    unchanged.preview_stroke(6.0);
    assert!(
        !unchanged
            .finish_annotation_edit()
            .expect("an unchanged stroke succeeds")
    );
    assert_eq!(unchanged.stroke_width, default_width);
    assert!(!unchanged.document.can_undo());

    let mut empty = editor_with_annotations(vec![]);
    empty.preview_stroke(12.0);
    assert_eq!(empty.stroke_width, 12.0, "no selection edits the default");
    assert!(!empty.document.can_undo());
}

#[test]
fn test_selected_text_colour_updates_ink_and_default() {
    let original = text_annotation([20.0, 30.0], "colour", 0.6);
    let mut state = editor_with_annotations(vec![original.clone()]);
    state.selection = Some(SelectedItem::Annotation(0));
    let blue = [30, 136, 229, 255];

    state
        .set_color(blue)
        .expect("the selected text colour is applied");
    assert_eq!(state.active_color, blue);
    assert_eq!(
        state.document.annotations[0],
        Annotation::Text {
            position: [20.0, 30.0],
            content: "colour".to_string(),
            color: blue,
            font_size: 24.0,
            rotation_radians: 0.6,
        },
        "only the text colour changes"
    );
    assert!(state.document.can_undo());
    assert!(state.undo());
    assert_eq!(state.document.annotations, vec![original]);
    assert!(!state.document.can_undo(), "one colour click is one step");
    assert_eq!(state.active_color, blue, "undo keeps the toolbar default");
}

#[test]
fn test_set_color_commits_open_text_edit_before_restyling() {
    let first = text_annotation([10.0, 10.0], "first", 0.0);
    let second = text_annotation([40.0, 60.0], "second", 0.0);
    let mut state = editor_with_annotations(vec![first.clone(), second]);
    assert!(state.begin_text_edit(1));
    if let Some(ActiveDraft::Text(draft)) = state.active_draft.as_mut() {
        draft.content = "edited".to_string();
    }
    let blue = [30, 136, 229, 255];

    state.set_color(blue).expect("the colour is applied");
    state.commit_text();

    assert_eq!(state.document.annotations[0], first);
    match &state.document.annotations[1] {
        Annotation::Text { content, color, .. } => {
            assert_eq!(content, "edited");
            assert_eq!(*color, blue, "the commit must not revert the new colour");
        }
        other => panic!("expected text, got {other:?}"),
    }
}

#[test]
fn test_rectangle_stroke_default_is_independent_of_the_arrow_default() {
    let mut state = editor(120, 90);
    assert!(state.commit_annotation(Annotation::Rectangle {
        rect: draft_rect([10.0, 10.0], [50.0, 30.0]),
        color: [0, 0, 0, 255],
        stroke_width: 4.0,
        filled: false,
    }));
    state.selection = Some(SelectedItem::Annotation(0));
    state.preview_stroke(12.0);
    state.finish_annotation_edit().expect("the stroke applies");

    assert_eq!(state.rectangle_stroke_width, 12.0);
    assert_eq!(state.stroke_width, DEFAULT_STROKE_WIDTH);
    assert_eq!(state.ellipse_stroke_width, DEFAULT_STROKE_WIDTH);
}
