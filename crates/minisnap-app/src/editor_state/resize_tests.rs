use super::super::test_helpers::editor;
use super::*;

#[test]
fn test_resize_draft_locks_aspect_ratio_applies_presets_and_validates_bounds() {
    let mut state = editor(400, 200);

    state.open_resize_popover();
    let draft = state.resize_popover.as_ref().expect("the popover is open");
    assert!(draft.lock_aspect);
    assert_eq!(draft.width_input, "400");
    assert_eq!(draft.height_input, "200");
    assert_eq!((draft.orig_width, draft.orig_height), (400, 200));

    state.update_resize_width("200".to_string());
    let draft = state.resize_popover.as_ref().expect("the popover is open");
    assert_eq!(draft.width_input, "200");
    assert_eq!(draft.height_input, "100");

    state.update_resize_height("50".to_string());
    let draft = state.resize_popover.as_ref().expect("the popover is open");
    assert_eq!(draft.width_input, "100");
    assert_eq!(draft.height_input, "50");

    state.apply_resize_preset(1, 2);
    let draft = state.resize_popover.as_ref().expect("the popover is open");
    assert_eq!(
        (draft.width_input.as_str(), draft.height_input.as_str()),
        ("200", "100")
    );

    state.apply_resize_preset(3, 4);
    let draft = state.resize_popover.as_ref().expect("the popover is open");
    assert_eq!(
        (draft.width_input.as_str(), draft.height_input.as_str()),
        ("300", "150")
    );

    state.apply_resize().expect("a valid resize succeeds");
    assert_eq!(
        (state.document.width(), state.document.height()),
        (300, 150)
    );
    assert_eq!(state.texture_key().revision, 1);
    assert!(state.resize_popover.is_none());

    state.open_resize_popover();
    state.update_resize_width("0".to_string());
    let draft = state.resize_popover.as_ref().expect("the popover is open");
    assert_eq!(
        (draft.width_input.as_str(), draft.height_input.as_str()),
        ("1", "1"),
        "a zero width clamps to the smallest image dimension"
    );
    state.resize_popover = None;

    state.open_resize_popover();
    state.update_resize_width("20000".to_string());
    let draft = state.resize_popover.as_ref().expect("the popover is open");
    assert_eq!(
        (draft.width_input.as_str(), draft.height_input.as_str()),
        ("16384", "8192"),
        "an oversized width clamps to the largest image dimension"
    );
    state.resize_popover = None;

    state.open_resize_popover();
    if let Some(draft) = state.resize_popover.as_mut() {
        draft.lock_aspect = false;
        draft.width_input = "20000".to_string();
        draft.height_input = "100".to_string();
    }
    assert!(
        state.apply_resize().is_err(),
        "out-of-bounds typed values are still rejected"
    );
    assert_eq!(
        (state.document.width(), state.document.height()),
        (300, 150)
    );
}

#[test]
fn test_resize_draft_keeps_the_clamped_axis_value() {
    let mut tall = editor(1000, 3000);
    tall.open_resize_popover();
    tall.update_resize_width("6000".to_string());
    let draft = tall.resize_popover.as_ref().expect("the popover is open");
    assert_eq!(draft.width_input, "5461");
    assert_eq!(draft.height_input, "16384");

    let mut wide = editor(3000, 1000);
    wide.open_resize_popover();
    wide.update_resize_height("6000".to_string());
    let draft = wide.resize_popover.as_ref().expect("the popover is open");
    assert_eq!(draft.height_input, "5461");
    assert_eq!(draft.width_input, "16384");
}

#[test]
fn test_resize_reselection_resets_fields_and_preserves_the_return_tool() {
    let mut state = editor(400, 200);
    state.select_tool(ToolKind::Highlight);

    state.select_tool(ToolKind::Resize);
    assert_eq!(state.active_tool, ToolKind::Resize);
    {
        let draft = state.resize_popover.as_ref().expect("the popover is open");
        assert_eq!(draft.previous_tool, ToolKind::Highlight);
        assert!(draft.lock_aspect);
        assert_eq!(
            (draft.width_input.as_str(), draft.height_input.as_str()),
            ("400", "200")
        );
    }

    if let Some(draft) = state.resize_popover.as_mut() {
        draft.lock_aspect = false;
        draft.width_input = "123".to_string();
    }
    state.select_tool(ToolKind::Resize);
    {
        let draft = state
            .resize_popover
            .as_ref()
            .expect("the popover stays open");
        assert_eq!(
            draft.previous_tool,
            ToolKind::Highlight,
            "a reselection keeps the original return tool"
        );
        assert!(draft.lock_aspect, "a reselection locks the aspect again");
        assert_eq!(
            (draft.width_input.as_str(), draft.height_input.as_str()),
            ("400", "200"),
            "a reselection restarts from the document dimensions"
        );
    }

    state.apply_resize_preset(1, 2);
    state.apply_resize().expect("a valid resize succeeds");
    assert_eq!(
        (state.document.width(), state.document.height()),
        (200, 100)
    );
    assert_eq!(state.texture_key().revision, 1);
    assert_eq!(
        state.active_tool,
        ToolKind::Highlight,
        "a successful Apply returns to the previous tool"
    );
    assert!(state.undo(), "the resize is one undoable edit");
    assert_eq!(
        (state.document.width(), state.document.height()),
        (400, 200)
    );

    let mut crop_state = editor(400, 200);
    crop_state.select_tool(ToolKind::Crop);
    crop_state.select_tool(ToolKind::Resize);
    crop_state.close_resize_popover();
    assert_eq!(
        crop_state.active_tool,
        ToolKind::Crop,
        "Cancel returns to the tool that opened the popover"
    );
    assert!(crop_state.resize_popover.is_none());

    let mut text_state = editor(400, 200);
    text_state.select_tool(ToolKind::Highlight);
    text_state.select_tool(ToolKind::Resize);
    text_state.select_tool(ToolKind::Text);
    assert_eq!(text_state.active_tool, ToolKind::Text);
    assert!(text_state.resize_popover.is_none());
}
