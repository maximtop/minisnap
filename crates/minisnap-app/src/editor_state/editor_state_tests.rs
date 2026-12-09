use super::test_helpers::{
    arrow_with_width, editor, editor_with_annotations, test_image, text_annotation,
};
use super::*;
use minisnap_core::config::AppConfig;
use minisnap_core::document::{Annotation, EditCommand};

fn open_editor_from_config(label: &str, contents: &str) -> EditorState {
    let directory = std::env::temp_dir().join(format!(
        "minisnap-editor-defaults-{}-{label}",
        std::process::id()
    ));
    std::fs::create_dir_all(&directory).expect("the temp directory is created");
    let path = directory.join("config.toml");
    std::fs::write(&path, contents).expect("the config is written");
    let config = AppConfig::load(&path).expect("the editor config loads");
    std::fs::remove_dir_all(&directory).expect("the temp directory is removed");
    EditorState::new(ImageDocument::new(test_image(80, 60)), config.tool_defaults)
}

#[test]
fn test_new_editor_uses_all_remembered_tool_defaults() {
    let state = open_editor_from_config(
        "remembered",
        "[tool_defaults]\nstroke_width = 80\nrectangle_stroke_width = 6.5\n\
         ellipse_stroke_width = 9\nhighlight_width = 31\nfont_size = 33\n\
         callout_font_size = 34\nblur_strength = 35\nactive_color = [0, 12, 128, 255]\n",
    );
    assert_eq!(state.active_tool, ToolKind::Arrow);
    assert_eq!(state.active_color, [0, 12, 128, 255]);
    assert_eq!(
        [
            state.stroke_width,
            state.rectangle_stroke_width,
            state.ellipse_stroke_width,
            state.highlight_width,
            state.font_size,
            state.callout_font_size,
            state.blur_strength,
        ],
        [80.0, 6.5, 9.0, 31.0, 33.0, 34.0, 35.0],
    );
}

#[test]
fn test_legacy_and_invalid_tool_defaults_use_existing_editor_defaults() {
    let fresh = editor(80, 60);
    let legacy = open_editor_from_config("legacy", "filename_template = \"shot-%R\"\n");
    assert_eq!(legacy.tool_defaults(), fresh.tool_defaults());

    let mut partial = open_editor_from_config(
        "invalid",
        "[tool_defaults]\nstroke_width = 0\nrectangle_stroke_width = -8\n\
         ellipse_stroke_width = nan\nhighlight_width = inf\nfont_size = \"large\"\n\
         blur_strength = 16\n",
    );
    assert_eq!(partial.blur_strength, 16.0);
    partial.blur_strength = fresh.blur_strength;
    assert_eq!(partial.tool_defaults(), fresh.tool_defaults());
}

#[test]
fn test_tool_defaults_keep_latest_changes_from_two_editors() {
    let mut shared = ToolDefaults::default();
    let mut first = EditorState::new(ImageDocument::new(test_image(80, 60)), shared);
    let mut second = EditorState::new(ImageDocument::new(test_image(80, 60)), shared);
    let initial_arrow = second.stroke_width;
    let initial_font = first.font_size;
    first.preview_stroke(12.0);
    shared.apply_changes(first.take_tool_default_changes());
    assert_eq!(second.stroke_width, initial_arrow);

    second.select_tool(ToolKind::Text);
    second.preview_font_size(37.0);
    shared.apply_changes(second.take_tool_default_changes());
    let new_editor = EditorState::new(ImageDocument::new(test_image(80, 60)), shared);
    assert_eq!(
        (new_editor.stroke_width, new_editor.font_size),
        (12.0, 37.0)
    );
    assert_eq!(new_editor.active_tool, ToolKind::Arrow);
    assert_eq!(first.font_size, initial_font);

    second.select_tool(ToolKind::Arrow);
    second.preview_stroke(19.0);
    shared.apply_changes(second.take_tool_default_changes());
    shared.apply_changes(first.take_tool_default_changes());
    assert_eq!(first.stroke_width, 12.0);
    let latest = EditorState::new(ImageDocument::new(test_image(80, 60)), shared);
    assert_eq!((latest.stroke_width, latest.font_size), (19.0, 37.0));
}

#[test]
fn test_tool_defaults_keep_an_explicit_size_equal_to_the_local_default() {
    let mut shared = ToolDefaults::default();
    let mut first =
        editor_with_annotations(vec![arrow_with_width([10.0, 10.0], [70.0, 10.0], 6.0)]);
    let mut second = editor(80, 60);
    let chosen = first.stroke_width;
    second.preview_stroke(chosen + 4.0);
    shared.apply_changes(second.take_tool_default_changes());

    assert!(first.select_at([40.0, 10.0], 4.0, 1.0).is_some());
    assert_eq!(first.take_tool_default_changes(), ToolDefaults::default());
    first.preview_stroke(chosen);
    assert!(
        first
            .finish_annotation_edit()
            .expect("the size edit commits")
    );
    shared.apply_changes(first.take_tool_default_changes());

    let next = EditorState::new(ImageDocument::new(test_image(80, 60)), shared);
    assert_eq!(next.stroke_width, chosen);

    second.preview_stroke(chosen + 6.0);
    shared.apply_changes(second.take_tool_default_changes());
    first.preview_stroke(chosen + 10.0);
    first.cancel_annotation_edit();
    let after_cancel = first.take_tool_default_changes();
    assert_eq!(after_cancel, ToolDefaults::default());
    shared.apply_changes(after_cancel);
    let next = EditorState::new(ImageDocument::new(test_image(80, 60)), shared);
    assert_eq!(next.stroke_width, second.stroke_width);
}

#[test]
fn test_last_image_empty_skips_opening() {
    let mut last_image = LastImage::default();
    assert!(!last_image.is_available());
    last_image.reopen(|_| panic!("an empty slot must not open a window"));
}

#[test]
fn test_last_image_reopens_latest_close_and_empties_slot() {
    let mut last_image = LastImage::default();
    last_image.remember(editor(80, 60).into_reopen_document());
    let annotation = text_annotation([20.0, 30.0], "latest", 0.0);
    last_image.remember(editor_with_annotations(vec![annotation.clone()]).into_reopen_document());
    assert!(last_image.is_available());

    let mut reopened = None;
    last_image.reopen(|document| {
        reopened = Some(EditorState::new(document, ToolDefaults::default()));
        None
    });

    let reopened = reopened.expect("the latest document was opened");
    assert_eq!(*reopened.document.layers()[0].pixels, test_image(200, 150));
    assert_eq!(reopened.document.annotations, vec![annotation]);
    assert!(!last_image.is_available());
}

#[test]
fn test_last_image_failed_open_preserves_document_for_retry() {
    let annotation = text_annotation([20.0, 30.0], "retry", 0.0);
    let mut last_image = LastImage::default();
    last_image.remember(editor_with_annotations(vec![annotation.clone()]).into_reopen_document());

    last_image.reopen(Some);
    assert!(last_image.is_available());

    last_image.reopen(|document| {
        assert_eq!(*document.layers()[0].pixels, test_image(200, 150));
        assert_eq!(document.annotations, vec![annotation]);
        None
    });
    assert!(!last_image.is_available());
}

#[test]
fn test_undo_redo_and_save_document_to_path_formats() {
    let mut state = editor(64, 48);
    state
        .document
        .apply(EditCommand::AddAnnotation(Annotation::Text {
            position: [4.0, 4.0],
            content: "hi".to_string(),
            color: [33, 33, 33, 255],
            font_size: 16.0,
            rotation_radians: 0.0,
        }))
        .expect("the text annotation is added");
    assert!(state.undo());
    assert!(state.document.annotations.is_empty());
    assert!(state.redo());
    assert_eq!(state.document.annotations.len(), 1);
    assert!(!state.redo(), "an extra redo reports nothing");

    assert_eq!(
        export_format_for_path(std::path::Path::new("shot.jpg")),
        ExportFormat::Jpeg { quality: 90 }
    );
    assert_eq!(
        export_format_for_path(std::path::Path::new("shot.JPEG")),
        ExportFormat::Jpeg { quality: 90 }
    );
    assert_eq!(
        export_format_for_path(std::path::Path::new("shot.png")),
        ExportFormat::Png
    );
    assert_eq!(
        export_format_for_path(std::path::Path::new("shot")),
        ExportFormat::Png
    );

    let directory =
        std::env::temp_dir().join(format!("minisnap-editor-state-{}", std::process::id()));
    std::fs::create_dir_all(&directory).expect("the temp directory is created");

    let png_path = directory.join("shot.png");
    save_document_to_path(&state.document, &png_path).expect("png saving succeeds");
    let png = image::open(&png_path)
        .expect("the png is decodable")
        .to_rgba8();
    assert_eq!(png.dimensions(), (64, 48));

    let jpeg_path = directory.join("shot.jpeg");
    save_document_to_path(&state.document, &jpeg_path).expect("jpeg saving succeeds");
    let jpeg_bytes = std::fs::read(&jpeg_path).expect("the jpeg is readable");
    assert!(jpeg_bytes.starts_with(&[0xFF, 0xD8]));

    let unsupported = directory.join("missing").join("shot.png");
    assert!(save_document_to_path(&state.document, &unsupported).is_err());

    std::fs::remove_dir_all(&directory).expect("the temp directory is removed");
}

#[test]
fn test_selecting_a_tool_commits_pending_text_draft() {
    let mut state = editor(120, 80);
    state.select_tool(ToolKind::Text);
    state.active_draft = Some(ActiveDraft::Text(TextDraft {
        placement: TextPlacement::Label {
            position: [4.0, 6.0],
            rotation_radians: 0.0,
        },
        content: "kept".to_string(),
        editing: None,
        field_needs_reset: true,
    }));

    state.select_tool(ToolKind::Arrow);

    assert_eq!(state.active_tool, ToolKind::Arrow);
    assert!(state.active_draft.is_none());
    assert_eq!(state.document.annotations.len(), 1);
    match &state.document.annotations[0] {
        Annotation::Text {
            content, position, ..
        } => {
            assert_eq!(content, "kept");
            assert_eq!(*position, [4.0, 6.0]);
        }
        other => panic!("expected a text annotation, got {other:?}"),
    }
}

#[test]
fn test_closing_editor_commits_new_text_without_history() {
    let mut state = editor(200, 150);
    state.select_tool(ToolKind::Text);
    state.active_draft = Some(ActiveDraft::Text(TextDraft {
        placement: TextPlacement::Label {
            position: [20.0, 30.0],
            rotation_radians: 0.0,
        },
        content: "new label".to_string(),
        editing: None,
        field_needs_reset: true,
    }));

    let document = state.into_reopen_document();

    assert!(matches!(
        document.annotations.as_slice(),
        [Annotation::Text { content, .. }] if content == "new label"
    ));
    assert!(!document.can_undo());
}

#[test]
fn test_closing_editor_commits_revised_text_with_original_style() {
    let position = [20.0, 30.0];
    let mut state = editor_with_annotations(vec![text_annotation(position, "old text", 0.6)]);
    assert!(state.begin_text_edit(0));
    let Some(ActiveDraft::Text(draft)) = state.active_draft.as_mut() else {
        panic!("the edited label must have a draft");
    };
    draft.content = "revised text".to_string();

    let document = state.into_reopen_document();

    assert_eq!(
        document.annotations,
        vec![text_annotation(position, "revised text", 0.6)]
    );
    assert!(!document.can_undo());
}

#[test]
fn test_closing_editor_removes_cleared_label_without_history() {
    let kept = text_annotation([20.0, 30.0], "keep me", 0.0);
    let cleared = text_annotation([40.0, 60.0], "remove me", 0.0);
    let mut state = editor_with_annotations(vec![kept.clone(), cleared]);
    assert!(state.begin_text_edit(1));
    let Some(ActiveDraft::Text(draft)) = state.active_draft.as_mut() else {
        panic!("the edited label must have a draft");
    };
    draft.content.clear();

    let document = state.into_reopen_document();

    assert_eq!(document.annotations, vec![kept]);
    assert!(!document.can_undo());
}

#[test]
fn test_tool_switch_commits_an_outside_text_and_grows_the_canvas() {
    let mut state = editor(100, 80);
    state.select_tool(ToolKind::Text);
    state.active_draft = Some(ActiveDraft::Text(TextDraft {
        placement: TextPlacement::Label {
            position: [95.0, 75.0],
            rotation_radians: 0.0,
        },
        content: "note".to_string(),
        editing: None,
        field_needs_reset: true,
    }));

    state.select_tool(ToolKind::Arrow);

    assert!(
        state.document.width() > 100 || state.document.height() > 80,
        "the committed label must grow the canvas"
    );
    assert_eq!(state.document.annotations.len(), 1);
    assert!(matches!(
        state.document.annotations[0],
        Annotation::Text { .. }
    ));
    assert_eq!(state.texture_key().revision, 1);
}

#[test]
fn test_editor_instances_are_unique_and_accept_only_their_paste() {
    let first = editor(40, 30);
    let second = editor(40, 30);

    assert_ne!(first.instance_id(), second.instance_id());
    assert!(first.accepts_paste(first.instance_id()));
    assert!(!first.accepts_paste(second.instance_id()));
    assert!(!second.accepts_paste(first.instance_id()));
}
