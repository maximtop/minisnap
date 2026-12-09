use egui::Pos2;
use image::{Rgba, RgbaImage};
use minisnap_core::document::{Annotation, EditCommand};

use crate::editor_state::{
    ActiveDraft, ArrowDraft, CropDraft, EditorState, STATUS_SUCCESS_DURATION, TextDraft,
    TextPlacement, ToolKind, UploadStatus,
};

use super::super::EditorAction;
use super::super::canvas::ZOOM_STEP;
use super::super::fonts::configure_egui_fonts;
use super::super::resize::{resize_height_input_id, resize_width_input_id};
use super::super::test_helpers::{
    add_test_arrow, add_test_text, click_canvas_at, command_modifiers, draw_editor_frame,
    editor_context, key_event, pointer_button, replace_resize_field, run_editor, run_frame,
    run_frame_with_modifiers, settled_canvas_transform, start_canvas_drag, swatch_ink, test_arrow,
    test_state, test_text,
};
use super::super::text_edit::inline_text_id;
use super::super::toolbar::TOOL_BINDINGS;
use crate::editor_state::SelectedItem;

fn key_release(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: false,
        repeat: false,
        modifiers,
    }
}

#[test]
fn test_draw_editor_ui_handles_zoom_undo_and_redo_shortcuts() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(120, 90);

    state.reset_zoom();
    let shift_command = egui::Modifiers {
        shift: true,
        ..command_modifiers()
    };
    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::Plus, shift_command)],
    );
    assert!(
        state.zoom > 1.0,
        "shift-command-equals (command-plus) must zoom in"
    );

    state.reset_zoom();
    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::Equals, command_modifiers())],
    );
    assert!(state.zoom > 1.0, "command-equals must zoom in");

    state.set_zoom(ZOOM_STEP);
    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::Minus, command_modifiers())],
    );
    assert!(
        (state.zoom - 1.0).abs() < 1e-6,
        "command-minus must zoom back out"
    );

    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::Num0, command_modifiers())],
    );
    assert_eq!(state.zoom, 1.0, "command-zero must reset the zoom");

    state
        .document
        .apply(EditCommand::AddAnnotation(Annotation::Text {
            position: [4.0, 4.0],
            content: "note".to_string(),
            color: [33, 33, 33, 255],
            font_size: 18.0,
            rotation_radians: 0.0,
        }))
        .expect("the annotation is added");

    let revision = state.texture_key().revision;
    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::Z, command_modifiers())],
    );
    assert!(state.document.annotations.is_empty(), "command-z must undo");
    assert_eq!(
        state.texture_key().revision,
        revision,
        "undoing an annotation must not upload the unchanged pixels"
    );

    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::Z, shift_command)],
    );
    assert_eq!(
        state.document.annotations.len(),
        1,
        "shift-command-z must redo"
    );
    assert_eq!(
        state.texture_key().revision,
        revision,
        "redoing an annotation must not upload the unchanged pixels"
    );
}

#[test]
fn test_draw_editor_ui_renders_resize_popover_and_handles_crop_keys() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(100, 80);

    state.select_tool(ToolKind::Crop);
    state.active_draft = Some(ActiveDraft::Crop {
        draft: CropDraft {
            anchor: [0.0, 0.0],
            current: [40.0, 30.0],
        },
        drag: None,
    });
    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::Enter, egui::Modifiers::default())],
    );
    assert!(state.active_draft.is_none(), "enter applies the crop");
    assert_eq!((state.document.width(), state.document.height()), (40, 30));
    assert_eq!(state.texture_key().revision, 1);

    state.active_draft = Some(ActiveDraft::Arrow(ArrowDraft {
        start: [1.0, 1.0],
        end: [9.0, 9.0],
    }));
    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::Escape, egui::Modifiers::default())],
    );
    assert!(state.active_draft.is_none(), "escape cancels the draft");

    state.open_resize_popover();
    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::Escape, egui::Modifiers::default())],
    );
    assert!(
        state.resize_popover.is_none(),
        "escape closes the resize popover"
    );
}

#[test]
fn test_escape_during_an_arrow_drag_cancels_the_draft() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Arrow);

    let end = start_canvas_drag(&ctx, &mut state, egui::vec2(60.0, 20.0));
    assert!(
        matches!(state.active_draft, Some(ActiveDraft::Arrow(_))),
        "the drag must start an arrow draft"
    );

    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::Escape, egui::Modifiers::default())],
    );
    assert!(
        state.active_draft.is_none(),
        "Escape during the drag must cancel the arrow draft"
    );
    assert!(
        state.document.annotations.is_empty(),
        "a cancelled arrow must not reach the document"
    );

    run_frame(&ctx, &mut state, vec![pointer_button(end, false)]);
    assert!(
        state.document.annotations.is_empty(),
        "releasing after Escape must add nothing"
    );
}

#[test]
fn test_escape_during_a_highlight_drag_cancels_the_draft() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Highlight);

    let end = start_canvas_drag(&ctx, &mut state, egui::vec2(60.0, 20.0));
    assert!(
        matches!(state.active_draft, Some(ActiveDraft::Highlight(_))),
        "the drag must start a highlight draft"
    );

    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::Escape, egui::Modifiers::default())],
    );
    assert!(
        state.active_draft.is_none(),
        "Escape during the drag must cancel the highlight draft"
    );
    assert!(
        state.document.annotations.is_empty(),
        "a cancelled highlight must not reach the document"
    );

    run_frame(&ctx, &mut state, vec![pointer_button(end, false)]);
    assert!(
        state.document.annotations.is_empty(),
        "releasing after Escape must add nothing"
    );
}

#[test]
fn test_resize_inputs_suppress_shortcuts_but_escape_still_closes() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(200, 150);
    state.open_resize_popover();

    run_frame(&ctx, &mut state, Vec::new());
    ctx.memory_mut(|memory| memory.request_focus(resize_width_input_id()));

    assert_eq!(
        run_frame(
            &ctx,
            &mut state,
            vec![key_event(egui::Key::S, command_modifiers())]
        ),
        EditorAction::None,
        "save must not fire while a resize input has focus"
    );
    assert_eq!(
        run_frame(&ctx, &mut state, vec![egui::Event::Copy]),
        EditorAction::None,
        "copy must not fire while a resize input has focus"
    );
    assert_eq!(
        run_frame(
            &ctx,
            &mut state,
            vec![key_event(egui::Key::Z, command_modifiers())]
        ),
        EditorAction::None
    );
    assert_eq!(state.texture_key().revision, 0);

    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::Escape, egui::Modifiers::default())],
    );
    assert!(
        state.resize_popover.is_none(),
        "escape still closes the popover while its input has focus"
    );
}

#[test]
fn test_unmodified_keys_select_tools_and_show_their_options() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(120, 90);

    let bindings = [
        (egui::Key::V, ToolKind::Select),
        (egui::Key::A, ToolKind::Arrow),
        (egui::Key::R, ToolKind::Rectangle),
        (egui::Key::O, ToolKind::Ellipse),
        (egui::Key::H, ToolKind::Highlight),
        (egui::Key::T, ToolKind::Text),
        (egui::Key::X, ToolKind::Callout),
        (egui::Key::B, ToolKind::Blur),
        (egui::Key::C, ToolKind::Crop),
        (egui::Key::S, ToolKind::Resize),
    ];

    for (key, tool) in bindings {
        crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        });
        crate::test_support::press_key(&ctx, key, |ctx| draw_editor_frame(ctx, &mut state));
        assert_eq!(
            state.active_tool, tool,
            "pressing {key:?} must select {tool:?}"
        );

        if tool == ToolKind::Highlight {
            let texts = crate::test_support::frame_texts(&ctx, Vec::new(), |ctx| {
                let _ = draw_editor_frame(ctx, &mut state);
            });
            assert!(
                texts.iter().any(|text| text == "Width"),
                "H must show the Highlight Width control: {texts:?}"
            );
            assert!(
                texts.iter().any(|text| text == "24"),
                "H must show the Highlight Width readout: {texts:?}"
            );
        }
    }

    crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert!(
        crate::test_support::widget_rect("resize_panel").is_some(),
        "S must open the Resize panel on the following frame"
    );

    // A focused non-text control must not block the letter, but keeps the
    // command shortcuts off. A fresh context keeps the earlier H release-free
    // press from turning this one into a repeat.
    let focus_ctx = egui::Context::default();
    configure_egui_fonts(&focus_ctx);
    crate::icons::install(&focus_ctx).expect("the embedded icon masks install");
    let mut focus_state = test_state(120, 90);
    crate::test_support::run_frame(&focus_ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut focus_state);
    });
    let arrow_id =
        crate::test_support::widget_id("tool_arrow").expect("the Arrow button records its id");
    focus_ctx.memory_mut(|memory| memory.request_focus(arrow_id));
    crate::test_support::run_frame(&focus_ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut focus_state);
    });

    crate::test_support::press_key(&focus_ctx, egui::Key::H, |ctx| {
        draw_editor_frame(ctx, &mut focus_state)
    });
    assert_eq!(
        focus_state.active_tool,
        ToolKind::Highlight,
        "a focused non-text control must not block the tool letter"
    );
    assert_eq!(
        run_frame(
            &focus_ctx,
            &mut focus_state,
            vec![key_event(egui::Key::S, command_modifiers())]
        ),
        EditorAction::None,
        "command-s stays suppressed while a non-text control holds focus"
    );
}

#[test]
fn test_modified_tool_keys_leave_the_tool_unchanged() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(120, 90);

    // Prove first that a bare letter does switch the tool, so the variants
    // below really test the modifier check.
    crate::test_support::run_frame(
        &ctx,
        vec![
            key_event(egui::Key::H, egui::Modifiers::default()),
            key_release(egui::Key::H, egui::Modifiers::default()),
        ],
        |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        },
    );
    assert_eq!(
        state.active_tool,
        ToolKind::Highlight,
        "a bare letter selects its tool"
    );
    state.select_tool(ToolKind::Arrow);

    let modified = [
        egui::Modifiers {
            shift: true,
            ..Default::default()
        },
        egui::Modifiers {
            alt: true,
            ..Default::default()
        },
        egui::Modifiers {
            ctrl: true,
            ..Default::default()
        },
        command_modifiers(),
    ];
    let tool_keys = [
        egui::Key::A,
        egui::Key::H,
        egui::Key::T,
        egui::Key::C,
        egui::Key::R,
    ];

    for modifiers in modified {
        for key in tool_keys {
            let target = TOOL_BINDINGS
                .iter()
                .find(|binding| binding.2 == key)
                .map(|binding| binding.0)
                .expect("every tool key has a binding");
            let starting = if target == ToolKind::Arrow {
                ToolKind::Highlight
            } else {
                ToolKind::Arrow
            };
            state.select_tool(starting);
            let before = state.active_tool;
            run_frame_with_modifiers(
                &ctx,
                &mut state,
                vec![key_event(key, modifiers), key_release(key, modifiers)],
                modifiers,
            );
            assert_eq!(
                state.active_tool, before,
                "pressing {key:?} with {modifiers:?} must not switch tools"
            );
        }
    }

    assert_eq!(
        run_frame_with_modifiers(
            &ctx,
            &mut state,
            vec![
                key_event(egui::Key::C, command_modifiers()),
                key_release(egui::Key::C, command_modifiers()),
            ],
            command_modifiers(),
        ),
        EditorAction::Copy,
        "command-c still copies with no field focused"
    );
    assert_eq!(
        run_frame(&ctx, &mut state, vec![egui::Event::Copy]),
        EditorAction::Copy,
        "the translated Copy event still copies with no field focused"
    );
}

/// Start a text draft by clicking the centre of the canvas with the Text tool.
fn start_text_draft(ctx: &egui::Context, state: &mut EditorState) {
    crate::test_support::run_frame(ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, state);
    });
    let canvas = crate::test_support::widget_rect("canvas").expect("the canvas is recorded");
    let position = canvas.center();
    crate::test_support::run_frame(ctx, vec![egui::Event::PointerMoved(position)], |ctx| {
        let _ = draw_editor_frame(ctx, state);
    });
    crate::test_support::run_frame(ctx, vec![pointer_button(position, true)], |ctx| {
        let _ = draw_editor_frame(ctx, state);
    });
    crate::test_support::run_frame(ctx, vec![pointer_button(position, false)], |ctx| {
        let _ = draw_editor_frame(ctx, state);
    });
}

#[test]
fn test_tool_letters_are_typed_into_focused_editor_fields() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(200, 150);

    // Prove first that a bare letter does switch the tool, so the typing
    // checks below really test the text-field guard.
    crate::test_support::press_key(&ctx, egui::Key::H, |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert_eq!(
        state.active_tool,
        ToolKind::Highlight,
        "a bare letter selects its tool"
    );
    state.select_tool(ToolKind::Text);

    start_text_draft(&ctx, &mut state);
    assert!(
        matches!(state.active_draft, Some(ActiveDraft::Text(_))),
        "clicking the canvas with the Text tool starts a draft"
    );

    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    crate::test_support::run_frame(
        &ctx,
        vec![
            key_event(egui::Key::A, egui::Modifiers::default()),
            egui::Event::Text("a".to_string()),
        ],
        |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        },
    );
    match &state.active_draft {
        Some(ActiveDraft::Text(draft)) => {
            assert_eq!(
                draft.content, "a",
                "the tool letter must be typed into the label"
            );
        }
        other => panic!("expected a text draft, got {other:?}"),
    }
    assert_eq!(
        state.active_tool,
        ToolKind::Text,
        "typing must keep the Text tool selected"
    );

    crate::test_support::press_key(&ctx, egui::Key::Enter, |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert!(
        state.active_draft.is_none(),
        "bare Enter must commit the label through focus loss"
    );
    assert_eq!(
        state.document.annotations.len(),
        1,
        "bare Enter commits one label"
    );
    match &state.document.annotations[0] {
        Annotation::Text { content, .. } => assert_eq!(content, "a"),
        other => panic!("expected a text annotation, got {other:?}"),
    }

    // Command-Enter commits a fresh label.
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Text);
    start_text_draft(&ctx, &mut state);
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    crate::test_support::run_frame(&ctx, vec![egui::Event::Text("b".to_string())], |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    run_frame_with_modifiers(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::Enter, command_modifiers())],
        command_modifiers(),
    );
    assert!(
        state.active_draft.is_none(),
        "command-enter must commit the label"
    );
    assert_eq!(state.document.annotations.len(), 1);

    // An outside click commits a fresh label.
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Text);
    start_text_draft(&ctx, &mut state);
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    crate::test_support::run_frame(&ctx, vec![egui::Event::Text("c".to_string())], |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    let outside = egui::pos2(700.0, 500.0);
    crate::test_support::run_frame(
        &ctx,
        vec![
            egui::Event::PointerMoved(outside),
            pointer_button(outside, true),
        ],
        |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        },
    );
    crate::test_support::run_frame(&ctx, vec![pointer_button(outside, false)], |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert!(
        state.active_draft.is_none(),
        "an outside click must commit the label"
    );
    assert_eq!(state.document.annotations.len(), 1);

    // Escape cancels a fresh label.
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Text);
    start_text_draft(&ctx, &mut state);
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    crate::test_support::run_frame(&ctx, vec![egui::Event::Text("d".to_string())], |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    crate::test_support::press_key(&ctx, egui::Key::Escape, |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert!(state.active_draft.is_none(), "escape must cancel the label");
    assert!(
        state.document.annotations.is_empty(),
        "a cancelled label adds no annotation"
    );

    // The two resize fields type the tool letters instead of switching tools.
    for (name, id) in [
        ("width", resize_width_input_id()),
        ("height", resize_height_input_id()),
    ] {
        let ctx = egui::Context::default();
        configure_egui_fonts(&ctx);
        crate::icons::install(&ctx).expect("the embedded icon masks install");
        let mut state = test_state(400, 200);
        state.select_tool(ToolKind::Highlight);
        state.open_resize_popover();
        for _ in 0..2 {
            crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
                let _ = draw_editor_frame(ctx, &mut state);
            });
        }
        ctx.memory_mut(|memory| memory.request_focus(id));
        crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        });
        crate::test_support::run_frame(
            &ctx,
            vec![
                key_event(egui::Key::A, command_modifiers()),
                key_release(egui::Key::A, command_modifiers()),
            ],
            |ctx| {
                let _ = draw_editor_frame(ctx, &mut state);
            },
        );
        crate::test_support::run_frame(
            &ctx,
            vec![
                key_event(egui::Key::A, egui::Modifiers::default()),
                egui::Event::Text("a".to_string()),
                key_release(egui::Key::A, egui::Modifiers::default()),
            ],
            |ctx| {
                let _ = draw_editor_frame(ctx, &mut state);
            },
        );
        let draft = state
            .resize_popover
            .as_ref()
            .expect("the Resize panel stays open");
        let content = if name == "width" {
            &draft.width_input
        } else {
            &draft.height_input
        };
        assert_eq!(
            content, "a",
            "the {name} field must contain the typed letter"
        );
        assert_eq!(
            state.active_tool,
            ToolKind::Resize,
            "typing must keep the Resize tool selected"
        );
    }
}

/// A press that commits a text field in the same frame must not also select a
/// tool from the letter that was typed into it.
#[test]
fn test_a_tool_letter_in_a_committing_text_frame_keeps_the_tool_selected() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Text);

    start_text_draft(&ctx, &mut state);
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });

    crate::test_support::run_frame(
        &ctx,
        vec![
            key_event(egui::Key::A, egui::Modifiers::default()),
            egui::Event::Text("a".to_string()),
            key_release(egui::Key::A, egui::Modifiers::default()),
            key_event(egui::Key::Enter, egui::Modifiers::default()),
            key_release(egui::Key::Enter, egui::Modifiers::default()),
        ],
        |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        },
    );

    assert!(
        state.active_draft.is_none(),
        "Enter must commit the label that took the letter"
    );
    assert_eq!(
        state.active_tool,
        ToolKind::Text,
        "the typed letter must not select the Arrow tool"
    );
    match state.document.annotations.as_slice() {
        [Annotation::Text { content, .. }] => assert_eq!(
            content, "a",
            "the committed label must contain the typed letter"
        ),
        other => panic!("expected one text annotation, got {other:?}"),
    }
}

#[test]
fn test_enter_then_a_tool_letter_commits_the_label_and_selects_the_tool() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Text);

    start_text_draft(&ctx, &mut state);
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    crate::test_support::run_frame(&ctx, vec![egui::Event::Text("a".to_string())], |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });

    crate::test_support::run_frame(
        &ctx,
        vec![
            key_event(egui::Key::Enter, egui::Modifiers::default()),
            key_release(egui::Key::Enter, egui::Modifiers::default()),
            key_event(egui::Key::H, egui::Modifiers::default()),
            key_release(egui::Key::H, egui::Modifiers::default()),
        ],
        |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        },
    );

    assert!(state.active_draft.is_none(), "Enter must commit the label");
    assert_eq!(
        state.active_tool,
        ToolKind::Highlight,
        "the letter after Enter must select its tool"
    );
    match state.document.annotations.as_slice() {
        [Annotation::Text { content, .. }] => assert_eq!(content, "a"),
        other => panic!("expected one committed text annotation, got {other:?}"),
    }
}

#[test]
fn test_command_enter_commit_lets_the_next_frame_select_a_tool() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Text);

    start_text_draft(&ctx, &mut state);
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    crate::test_support::run_frame(&ctx, vec![egui::Event::Text("a".to_string())], |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });

    run_frame_with_modifiers(
        &ctx,
        &mut state,
        vec![
            key_event(egui::Key::Enter, command_modifiers()),
            key_release(egui::Key::Enter, command_modifiers()),
        ],
        command_modifiers(),
    );
    assert!(
        state.active_draft.is_none(),
        "command-Enter must commit the label"
    );
    assert_eq!(
        state.document.annotations.len(),
        1,
        "command-Enter must commit one label"
    );

    crate::test_support::run_frame(
        &ctx,
        vec![
            key_event(egui::Key::H, egui::Modifiers::default()),
            key_release(egui::Key::H, egui::Modifiers::default()),
        ],
        |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        },
    );

    assert_eq!(
        state.active_tool,
        ToolKind::Highlight,
        "the removed label must not keep owning the next frame's letter"
    );
}

#[test]
fn test_a_then_escape_cancels_the_label_and_keeps_the_tool() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Text);

    start_text_draft(&ctx, &mut state);
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });

    crate::test_support::run_frame(
        &ctx,
        vec![
            key_event(egui::Key::A, egui::Modifiers::default()),
            egui::Event::Text("a".to_string()),
            key_release(egui::Key::A, egui::Modifiers::default()),
            key_event(egui::Key::Escape, egui::Modifiers::default()),
            key_release(egui::Key::Escape, egui::Modifiers::default()),
        ],
        |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        },
    );

    assert!(state.active_draft.is_none(), "Escape must cancel the label");
    assert!(
        state.document.annotations.is_empty(),
        "a cancelled label adds no annotation"
    );
    assert_eq!(
        state.active_tool,
        ToolKind::Text,
        "the letter before Escape belonged to the field"
    );
}

#[test]
fn test_enter_then_a_tool_letter_in_a_resize_field_selects_the_tool() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(400, 200);
    state.select_tool(ToolKind::Arrow);
    state.open_resize_popover();
    for _ in 0..2 {
        crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        });
    }
    replace_resize_field(&ctx, resize_width_input_id(), "300", |ctx| {
        draw_editor_frame(ctx, &mut state)
    });
    assert_eq!(
        state
            .resize_popover
            .as_ref()
            .map(|draft| draft.width_input.as_str()),
        Some("300"),
        "the width field must take the typed value"
    );

    crate::test_support::run_frame(
        &ctx,
        vec![
            key_event(egui::Key::Enter, egui::Modifiers::default()),
            key_release(egui::Key::Enter, egui::Modifiers::default()),
            key_event(egui::Key::H, egui::Modifiers::default()),
            key_release(egui::Key::H, egui::Modifiers::default()),
        ],
        |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        },
    );

    assert_eq!(
        state.active_tool,
        ToolKind::Highlight,
        "the letter after a plain Enter must select its tool"
    );
    assert!(
        state.resize_popover.is_none(),
        "selecting a tool must close the resize popover"
    );
    assert_eq!(
        (state.document.width(), state.document.height()),
        (400, 200),
        "Enter in a resize field must not apply the typed width"
    );
}

#[test]
fn test_command_enter_in_a_resize_field_keeps_the_letter_with_the_field() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(400, 200);
    state.select_tool(ToolKind::Arrow);
    state.open_resize_popover();
    for _ in 0..2 {
        crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        });
    }
    replace_resize_field(&ctx, resize_width_input_id(), "300", |ctx| {
        draw_editor_frame(ctx, &mut state)
    });

    crate::test_support::run_frame(
        &ctx,
        vec![
            key_event(egui::Key::Enter, command_modifiers()),
            key_release(egui::Key::Enter, command_modifiers()),
            key_event(egui::Key::H, egui::Modifiers::default()),
            key_release(egui::Key::H, egui::Modifiers::default()),
        ],
        |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        },
    );

    assert_eq!(
        state.active_tool,
        ToolKind::Resize,
        "command-Enter must keep the resize field owning the letter"
    );
    assert!(
        state.resize_popover.is_some(),
        "command-Enter must keep the resize popover open"
    );
    assert_eq!(
        state
            .resize_popover
            .as_ref()
            .map(|draft| draft.width_input.as_str()),
        Some("300"),
        "command-Enter must keep the typed width in the field"
    );
    assert_eq!(
        (state.document.width(), state.document.height()),
        (400, 200),
        "command-Enter must not apply the typed width"
    );
}

#[test]
fn test_two_tool_letters_in_one_frame_end_on_the_second() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(120, 90);

    crate::test_support::run_frame(
        &ctx,
        vec![
            key_event(egui::Key::H, egui::Modifiers::default()),
            key_event(egui::Key::C, egui::Modifiers::default()),
        ],
        |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        },
    );

    assert_eq!(
        state.active_tool,
        ToolKind::Crop,
        "the last eligible letter of a frame must win"
    );
}

#[test]
fn test_command_enter_commits_an_active_text_draft() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Text);
    state.active_draft = Some(ActiveDraft::Text(TextDraft {
        placement: TextPlacement::Label {
            position: [20.0, 20.0],
            rotation_radians: 0.0,
        },
        content: "pinned".to_string(),
        editing: None,
        field_needs_reset: true,
    }));

    run_frame(&ctx, &mut state, Vec::new());
    run_frame_with_modifiers(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::Enter, command_modifiers())],
        command_modifiers(),
    );

    assert!(
        state.active_draft.is_none(),
        "command-enter must commit the text draft"
    );
    assert_eq!(state.document.annotations.len(), 1);
    match &state.document.annotations[0] {
        Annotation::Text { content, .. } => assert_eq!(content, "pinned"),
        other => panic!("expected a text annotation, got {other:?}"),
    }
}

#[test]
fn test_command_c_with_a_status_url_selection_copies_the_text() {
    let ctx = editor_context();
    let url = "https://example.com/a.png";
    let now = std::time::Instant::now();
    let mut state = test_state(120, 90);
    state.apply_upload_status(UploadStatus::Copied {
        url: url.to_string(),
        expires_at: now + STATUS_SUCCESS_DURATION,
    });
    for _ in 0..3 {
        run_editor(&ctx, &mut state, Vec::new());
    }

    let url_rect =
        crate::test_support::widget_rect("status_url").expect("the status URL is painted");
    let start = egui::pos2(
        url_rect.left() + url_rect.width() * 0.3,
        url_rect.center().y,
    );
    let end = egui::pos2(
        url_rect.left() + url_rect.width() * 0.7,
        url_rect.center().y,
    );

    run_editor(&ctx, &mut state, vec![egui::Event::PointerMoved(start)]);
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
        egui::text_selection::LabelSelectionState::load(&ctx).has_selection(),
        "the drag must select the URL text"
    );

    let (action, output) =
        crate::test_support::run_frame_with_platform_output(&ctx, vec![egui::Event::Copy], |ctx| {
            draw_editor_frame(ctx, &mut state)
        });
    assert_eq!(
        action,
        EditorAction::None,
        "command-c over a label selection must not copy the image"
    );

    let copied: Vec<&str> = output
        .commands
        .iter()
        .filter_map(|command| match command {
            egui::OutputCommand::CopyText(text) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(!copied.is_empty(), "egui must copy the selected text");
    for text in copied {
        assert!(!text.is_empty(), "the copied text must not be empty");
        assert!(url.contains(text), "`{text}` must be a slice of the URL");
        assert_ne!(text, url, "the drag must select a slice, not the whole URL");
    }
}

#[test]
fn test_backspace_and_delete_remove_selection() {
    for key in [egui::Key::Backspace, egui::Key::Delete] {
        let ctx = editor_context();
        let mut state = test_state(200, 150);
        add_test_arrow(
            &mut state,
            test_arrow([20.0, 40.0], [120.0, 40.0], swatch_ink("Red"), 4.0),
        );
        let transform = settled_canvas_transform(&ctx, &mut state);
        let midpoint = Pos2::from(transform.image_to_screen([70.0, 40.0]));
        click_canvas_at(&ctx, &mut state, midpoint);
        assert_eq!(state.selection, Some(SelectedItem::Annotation(0)));

        run_frame(
            &ctx,
            &mut state,
            vec![key_event(key, egui::Modifiers::default())],
        );

        assert!(state.document.annotations.is_empty(), "{key:?} deletes");
        assert_eq!(state.selection, None);
        assert!(state.undo());
        assert_eq!(state.document.annotations.len(), 1, "{key:?} is undoable");
    }
}

#[test]
fn test_growing_text_commit_keeps_save_shortcut_in_the_same_frame() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state.active_color = [0, 0, 0, 255];
    state.active_draft = Some(ActiveDraft::Text(TextDraft {
        placement: TextPlacement::Label {
            position: [190.0, 20.0],
            rotation_radians: 0.0,
        },
        content: "HHHHHHHH".to_string(),
        editing: None,
        field_needs_reset: true,
    }));
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    run_frame(&ctx, &mut state, Vec::new());
    let width = state.document.width();

    let action = run_frame(
        &ctx,
        &mut state,
        vec![
            key_event(egui::Key::Enter, egui::Modifiers::default()),
            key_event(egui::Key::S, command_modifiers()),
        ],
    );

    assert_eq!(
        action,
        EditorAction::Save,
        "a growing Enter commit must not drop Save from the same batch"
    );
    assert!(state.document.width() > width, "the commit grows the image");
}

#[test]
fn test_growing_text_commit_does_not_copy_the_image() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state.active_color = [0, 0, 0, 255];
    state.active_draft = Some(ActiveDraft::Text(TextDraft {
        placement: TextPlacement::Label {
            position: [190.0, 20.0],
            rotation_radians: 0.0,
        },
        content: "HHHHHHHH".to_string(),
        editing: None,
        field_needs_reset: true,
    }));
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    run_frame(&ctx, &mut state, Vec::new());

    let action = run_frame(
        &ctx,
        &mut state,
        vec![
            key_event(egui::Key::C, command_modifiers()),
            key_event(egui::Key::Enter, egui::Modifiers::default()),
        ],
    );

    assert_ne!(
        action,
        EditorAction::Copy,
        "Command-C before Enter must not copy the whole image after the commit"
    );
}

#[test]
fn test_unfocused_delete_removes_selected_text() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(200, 150);
    let original = test_text([40.0, 50.0], "remove", 0.0);
    add_test_text(&mut state, original.clone());
    state.selection = Some(SelectedItem::Annotation(0));
    run_frame(&ctx, &mut state, Vec::new());

    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::Delete, egui::Modifiers::default())],
    );

    assert!(state.document.annotations.is_empty());
    assert_eq!(state.selection, None);
    assert!(state.undo());
    assert_eq!(state.document.annotations, vec![original]);
}

#[test]
fn test_l_toggles_the_layers_panel_for_multiple_layers() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state
        .paste_clipboard_image(RgbaImage::from_pixel(20, 10, Rgba([1, 2, 3, 255])))
        .expect("the layer is pasted");
    assert!(state.layers_panel_open, "the paste opens the panel");

    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::L, egui::Modifiers::default())],
    );
    assert!(!state.layers_panel_open, "L collapses the panel");
    run_frame(
        &ctx,
        &mut state,
        vec![key_release(egui::Key::L, egui::Modifiers::default())],
    );
    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::L, egui::Modifiers::default())],
    );
    assert!(state.layers_panel_open, "L opens it again");
    run_frame(
        &ctx,
        &mut state,
        vec![egui::Event::Key {
            key: egui::Key::L,
            physical_key: None,
            pressed: true,
            repeat: true,
            modifiers: egui::Modifiers::default(),
        }],
    );
    assert!(
        state.layers_panel_open,
        "a held L does not toggle the panel again"
    );

    let mut single = test_state(200, 150);
    let _ = crate::test_support::press_key(&ctx, egui::Key::L, |ctx| {
        draw_editor_frame(ctx, &mut single)
    });
    assert!(
        !single.layers_panel_open,
        "one layer has no panel to toggle"
    );
}

#[test]
fn test_command_v_requests_a_paste_outside_text_inputs() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);

    let action = run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::V, command_modifiers())],
    );

    assert_eq!(action, EditorAction::PasteFromClipboard);
}

#[test]
fn test_command_v_pastes_text_inside_text_and_resize_fields() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state.active_tool = ToolKind::Text;
    state.active_draft = Some(ActiveDraft::Text(TextDraft {
        placement: TextPlacement::Label {
            position: [20.0, 20.0],
            rotation_radians: 0.0,
        },
        content: String::new(),
        editing: None,
        field_needs_reset: true,
    }));
    run_frame(&ctx, &mut state, Vec::new());
    let _ = crate::test_support::press_key(&ctx, egui::Key::V, |ctx| {
        draw_editor_frame(ctx, &mut state)
    });
    assert!(
        ctx.memory(|memory| memory.has_focus(inline_text_id())),
        "the inline text field owns the keyboard"
    );
    let action = run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::V, command_modifiers())],
    );
    assert_ne!(
        action,
        EditorAction::PasteFromClipboard,
        "a text field keeps Command-V for pasting text"
    );

    let resize_ctx = editor_context();
    let mut resize = test_state(200, 150);
    resize.open_resize_popover();
    run_frame(&resize_ctx, &mut resize, Vec::new());
    resize_ctx.memory_mut(|memory| memory.request_focus(resize_width_input_id()));
    run_editor(&resize_ctx, &mut resize, Vec::new());
    assert!(
        resize_ctx.wants_keyboard_input(),
        "the resize field owns the keyboard"
    );
    let action = run_frame(
        &resize_ctx,
        &mut resize,
        vec![key_event(egui::Key::V, command_modifiers())],
    );
    assert_ne!(
        action,
        EditorAction::PasteFromClipboard,
        "a resize field keeps Command-V for pasting text"
    );
}

#[test]
fn test_command_v_requests_a_paste_with_a_toolbar_button_focused() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    run_frame(&ctx, &mut state, Vec::new());
    let id = crate::test_support::widget_id("tool_select").expect("the Select tool is recorded");
    ctx.memory_mut(|memory| memory.request_focus(id));
    assert!(
        !crate::editor_ui::editor_text_field_has_focus(&ctx),
        "a toolbar button is not an editor text field"
    );

    let action = run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::V, command_modifiers())],
    );

    assert_eq!(
        action,
        EditorAction::PasteFromClipboard,
        "a focused toolbar button must not block the canvas paste"
    );
}
