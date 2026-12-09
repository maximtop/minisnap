use super::super::test_helpers::{draft_rect, editor};
use super::super::{DEFAULT_BLUR_STRENGTH, Grip};
use super::*;
use crate::editor_state::SelectedItem;

#[test]
fn test_deleting_an_effect_undoes_as_an_effect_step() {
    let mut state = editor(120, 90);
    assert!(state.commit_annotation(Annotation::Blur {
        rect: draft_rect([10.0, 10.0], [60.0, 40.0]),
        strength: 8.0,
    }));
    let after_add = state.texture_key().revision;
    state.selection = Some(SelectedItem::Annotation(0));
    assert!(state.delete_selection().expect("the delete applies"));
    assert_eq!(state.texture_key().revision, after_add + 1);
    assert!(state.undo());
    assert_eq!(state.texture_key().revision, after_add + 2);
    assert_eq!(state.document.annotations.len(), 1);
}

#[test]
fn test_blur_strength_edit_refreshes_the_texture_once() {
    let mut state = editor(120, 90);
    assert!(state.commit_annotation(Annotation::Blur {
        rect: draft_rect([10.0, 10.0], [60.0, 40.0]),
        strength: DEFAULT_BLUR_STRENGTH,
    }));
    state.selection = Some(SelectedItem::Annotation(0));
    let before = state.texture_key().revision;

    state.preview_strength(DEFAULT_BLUR_STRENGTH + 4.0);
    assert_eq!(
        state.texture_key().revision,
        before,
        "previewing a strength keeps the committed raster"
    );
    state
        .finish_annotation_edit()
        .expect("the strength applies");
    assert_eq!(state.texture_key().revision, before + 1);

    state.preview_strength(DEFAULT_BLUR_STRENGTH + 4.0);
    assert!(
        !state
            .finish_annotation_edit()
            .expect("an unchanged strength is valid")
    );
    assert_eq!(
        state.texture_key().revision,
        before + 1,
        "an unchanged strength adds no texture refresh"
    );
    assert_eq!(state.blur_strength, DEFAULT_BLUR_STRENGTH + 4.0);
}

#[test]
fn test_stationary_selection_press_keeps_the_effect_in_the_raster() {
    let mut state = editor(120, 90);
    assert!(state.commit_annotation(Annotation::Blur {
        rect: draft_rect([10.0, 10.0], [60.0, 40.0]),
        strength: DEFAULT_BLUR_STRENGTH,
    }));
    state.selection = Some(SelectedItem::Annotation(0));
    state.begin_annotation_drag(Grip::Body, [20.0, 20.0]);

    assert_eq!(
        state.texture_key().omitted_effect,
        None,
        "a press that has not travelled is still a selection click"
    );
    state.mark_annotation_drag_travelled();
    assert_eq!(
        state.texture_key().omitted_effect,
        Some(0),
        "a drag past the click distance hides the effect from the raster"
    );
}

#[test]
fn test_effect_identity_survives_deleting_earlier_vector_ink() {
    let mut state = editor(200, 150);
    assert!(state.commit_annotation(Annotation::Arrow {
        start: [2.0, 2.0],
        end: [12.0, 12.0],
        color: [0, 0, 0, 255],
        stroke_width: 4.0,
    }));
    assert!(state.commit_annotation(Annotation::Blur {
        rect: draft_rect([10.0, 10.0], [60.0, 40.0]),
        strength: DEFAULT_BLUR_STRENGTH,
    }));
    assert!(state.commit_annotation(Annotation::Spotlight {
        rect: draft_rect([70.0, 50.0], [120.0, 90.0]),
    }));

    state.selection = Some(SelectedItem::Annotation(1));
    state.begin_annotation_drag(Grip::Body, [20.0, 20.0]);
    state.mark_annotation_drag_travelled();
    assert_eq!(state.texture_key().omitted_effect, Some(0));
    state.cancel_annotation_edit();

    state.selection = Some(SelectedItem::Annotation(0));
    assert!(state.delete_selection().expect("the arrow is removed"));

    state.selection = Some(SelectedItem::Annotation(1));
    state.begin_annotation_drag(Grip::Body, [80.0, 60.0]);
    state.mark_annotation_drag_travelled();
    assert_eq!(
        state.texture_key().omitted_effect,
        Some(1),
        "deleting ink must not make the second effect reuse the first omission key"
    );
}

#[test]
fn test_deleting_an_effect_clears_the_pending_outline() {
    let mut state = editor(200, 150);
    for rect in [
        draft_rect([10.0, 10.0], [40.0, 40.0]),
        draft_rect([60.0, 60.0], [90.0, 90.0]),
        draft_rect([110.0, 110.0], [140.0, 140.0]),
    ] {
        assert!(state.commit_annotation(Annotation::Spotlight { rect }));
    }

    state.selection = Some(SelectedItem::Annotation(1));
    state.begin_annotation_drag(Grip::Body, [70.0, 70.0]);
    state.mark_annotation_drag_travelled();
    state.update_annotation_drag([72.0, 71.0], false);
    state
        .finish_annotation_edit()
        .expect("the moved spotlight commits");
    assert_eq!(state.pending_effect(), Some(1));

    state.selection = Some(SelectedItem::Annotation(0));
    assert!(
        state
            .delete_selection()
            .expect("the first spotlight is removed")
    );
    assert_eq!(
        state.pending_effect(),
        None,
        "deleting an effect must not leave its pending outline on another one"
    );
}
