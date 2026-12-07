use super::*;

use egui::Shape;
use minisnap_core::config::ThemeSetting;

use crate::editor_state::ToolKind;

use super::super::EditorAction;
use super::super::fonts::configure_egui_fonts;
use super::super::test_helpers::{
    draw_editor_frame, editor_context, flatten_shapes, pointer_button, rect_shapes,
    replace_resize_field, run_frame, start_canvas_drag, test_state,
};

/// Click a recorded widget at a caller-chosen screen size.
fn click_key_with_screen(
    ctx: &egui::Context,
    screen: [f32; 2],
    key: &str,
    mut draw: impl FnMut(&egui::Context) -> EditorAction,
) {
    crate::test_support::run_frame_with_screen(ctx, screen, Vec::new(), &mut draw);

    let center = crate::test_support::widget_rect(key)
        .unwrap_or_else(|| panic!("no widget named `{key}` was drawn"))
        .center();

    crate::test_support::run_frame_with_screen(
        ctx,
        screen,
        vec![
            egui::Event::PointerMoved(center),
            pointer_button(center, true),
        ],
        &mut draw,
    );
    crate::test_support::run_frame_with_screen(
        ctx,
        screen,
        vec![pointer_button(center, false)],
        &mut draw,
    );
}

#[test]
fn test_resize_width_click_near_first_glyph_bottom_places_caret_at_first_digit() {
    use crate::test_support::{
        find_text_shape, frame_shapes, pointer_button, run_frame, widget_rect,
    };

    const GLYPH_BOTTOM_INSET: f32 = 1.0;

    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(400, 200);
    state.open_resize_popover();
    run_frame(&ctx, Vec::new(), |ctx| draw_editor_frame(ctx, &mut state));
    let shapes = frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    let field = widget_rect("resize_width").expect("the Width input is recorded");
    let text = find_text_shape(&shapes, |shape| {
        shape.galley.text() == "400" && field.contains(shape.pos)
    })
    .expect("the Width value is painted");
    let glyph = &text.galley.rows[0].glyphs[0];
    let point = egui::pos2(
        text.pos.x + glyph.logical_rect().center().x,
        text.pos.y + text.galley.size().y - GLYPH_BOTTOM_INSET,
    );
    run_frame(
        &ctx,
        vec![
            egui::Event::PointerMoved(point),
            pointer_button(point, egui::PointerButton::Primary, true),
        ],
        |ctx| draw_editor_frame(ctx, &mut state),
    );
    run_frame(
        &ctx,
        vec![pointer_button(point, egui::PointerButton::Primary, false)],
        |ctx| draw_editor_frame(ctx, &mut state),
    );

    let caret = egui::TextEdit::load_state(&ctx, resize_width_input_id())
        .expect("the Width input keeps its state")
        .cursor
        .char_range()
        .expect("the click places the caret");
    assert!(
        caret.primary.index == caret.secondary.index && caret.primary.index <= 1,
        "the click must place the caret at the first digit, got {caret:?}"
    );
}

#[test]
fn test_resize_popover_tracks_its_button_and_applies_its_fields() {
    for width in [crate::window_host::MIN_WINDOW_WIDTH, 900.0] {
        let ctx = egui::Context::default();
        configure_egui_fonts(&ctx);
        crate::icons::install(&ctx).expect("the embedded icon masks install");
        let mut state = test_state(400, 200);
        let screen = [width, crate::test_support::HEADLESS_SCREEN[1]];

        click_key_with_screen(&ctx, screen, "tool_highlight", |ctx| {
            draw_editor_frame(ctx, &mut state)
        });
        click_key_with_screen(&ctx, screen, "tool_resize", |ctx| {
            draw_editor_frame(ctx, &mut state)
        });
        for _ in 0..2 {
            crate::test_support::run_frame_with_screen(&ctx, screen, Vec::new(), |ctx| {
                let _ = draw_editor_frame(ctx, &mut state);
            });
        }

        let panel = crate::test_support::widget_rect("resize_panel")
            .expect("the popover frame is recorded");
        let button =
            crate::test_support::widget_rect("tool_resize").expect("the Resize button is recorded");
        let canvas =
            crate::test_support::widget_rect("canvas").expect("the canvas rectangle is recorded");
        let expected_left = button.left().min(screen[0] - RESIZE_POPOVER_WIDTH);
        assert!(
            (panel.left() - expected_left).abs() <= 1.0,
            "at width {width} the popover {panel:?} must start under its button {button:?} \
             or at the window edge"
        );
        assert!(
            (panel.top() - (canvas.top() + 8.0)).abs() <= 1.0,
            "at width {width} the popover {panel:?} must sit 8 points below the toolbar bottom"
        );

        let width_field =
            crate::test_support::widget_rect("resize_width").expect("the Width input is recorded");
        let lock =
            crate::test_support::widget_rect("resize_lock").expect("the Lock button is recorded");
        let height_field = crate::test_support::widget_rect("resize_height")
            .expect("the Height input is recorded");
        let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        });
        let mut flat = Vec::new();
        flatten_shapes(&shapes, &mut flat);
        for (field, value) in [(width_field, "400"), (height_field, "200")] {
            assert_eq!(field.height(), crate::theme::CONTROL_HEIGHT);
            let text = flat
                .iter()
                .find_map(|shape| match shape {
                    Shape::Text(text)
                        if text.galley.text() == value && field.contains(text.pos) =>
                    {
                        Some(text)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("the `{value}` field text must be painted"));
            let left_inset = text.pos.x - field.left();
            assert!(
                (left_inset - 4.0).abs() <= 0.5,
                "the `{value}` text must keep the 4 pt X margin, got {left_inset} in {field:?}"
            );
            let text_center = text.pos.y + text.galley.size().y / 2.0;
            assert!(
                (text_center - field.center().y).abs() <= 0.5,
                "the `{value}` text must centre vertically in {field:?}"
            );
        }
        assert!(
            width_field.right() <= lock.left(),
            "the Width input {width_field:?} must come before the lock {lock:?}"
        );
        assert!(
            lock.right() <= height_field.left(),
            "the lock {lock:?} must come before the Height input {height_field:?}"
        );
        assert!(
            (lock.center().y - width_field.center().y).abs() <= 1.0,
            "the lock {lock:?} must align with the Width input {width_field:?}"
        );
        assert!(
            (lock.center().y - height_field.center().y).abs() <= 1.0,
            "the lock {lock:?} must align with the Height input {height_field:?}"
        );
        assert!(
            (width_field.width() - height_field.width()).abs() <= 0.5,
            "the Width {width_field:?} and Height {height_field:?} inputs must share their width"
        );
        let fifty =
            crate::test_support::widget_rect("resize_50").expect("the 50% preset is recorded");
        let apply =
            crate::test_support::widget_rect("resize_apply").expect("the Apply button is recorded");
        assert!(
            (fifty.left() - width_field.left()).abs() <= 0.5,
            "at width {width} the 50% preset {fifty:?} must start at the field edge {width_field:?}"
        );
        assert!(
            (apply.right() - height_field.right()).abs() <= 0.5,
            "at width {width} Apply {apply:?} must end at the field edge {height_field:?}"
        );
        let footer =
            crate::test_support::widget_rect("resize_footer").expect("the footer row is recorded");
        assert!(
            (footer.top() - height_field.bottom() - RESIZE_ROW_GAP).abs() <= 0.5,
            "at width {width} the footer {footer:?} must sit {RESIZE_ROW_GAP} below the row {height_field:?}"
        );
    }

    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(400, 200);

    crate::test_support::click_widget(&ctx, "tool_highlight", |ctx| {
        draw_editor_frame(ctx, &mut state)
    });
    crate::test_support::click_widget(&ctx, "tool_resize", |ctx| {
        draw_editor_frame(ctx, &mut state)
    });
    for _ in 0..2 {
        crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        });
    }

    crate::test_support::click_widget(&ctx, "resize_50", |ctx| draw_editor_frame(ctx, &mut state));
    {
        let draft = state.resize_popover.as_ref().expect("the popover is open");
        assert_eq!(
            (draft.width_input.as_str(), draft.height_input.as_str()),
            ("200", "100")
        );
    }

    crate::test_support::click_widget(&ctx, "resize_75", |ctx| draw_editor_frame(ctx, &mut state));
    {
        let draft = state.resize_popover.as_ref().expect("the popover is open");
        assert_eq!(
            (draft.width_input.as_str(), draft.height_input.as_str()),
            ("300", "150")
        );
    }

    crate::test_support::click_widget(&ctx, "resize_lock", |ctx| {
        draw_editor_frame(ctx, &mut state)
    });
    assert!(
        !state
            .resize_popover
            .as_ref()
            .expect("the popover is open")
            .lock_aspect
    );

    replace_resize_field(&ctx, resize_width_input_id(), "240", |ctx| {
        draw_editor_frame(ctx, &mut state)
    });
    {
        let draft = state.resize_popover.as_ref().expect("the popover is open");
        assert_eq!(draft.width_input, "240");
        assert_eq!(
            draft.height_input, "150",
            "an unlocked field keeps its value"
        );
    }

    let action = crate::test_support::click_widget(&ctx, "resize_apply", |ctx| {
        draw_editor_frame(ctx, &mut state)
    });
    assert_eq!(action, EditorAction::None, "Apply asks for no other work");
    assert_eq!(
        (state.document.width(), state.document.height()),
        (240, 150)
    );
    assert_eq!(state.active_tool, ToolKind::Highlight);
    assert!(state.resize_popover.is_none());

    crate::test_support::click_widget(&ctx, "tool_resize", |ctx| {
        draw_editor_frame(ctx, &mut state)
    });
    crate::test_support::click_widget(&ctx, "resize_lock", |ctx| {
        draw_editor_frame(ctx, &mut state)
    });
    replace_resize_field(&ctx, resize_width_input_id(), "abc", |ctx| {
        draw_editor_frame(ctx, &mut state)
    });
    let action = crate::test_support::click_widget(&ctx, "resize_apply", |ctx| {
        draw_editor_frame(ctx, &mut state)
    });
    assert_eq!(action, EditorAction::None);
    assert_eq!(
        (state.document.width(), state.document.height()),
        (240, 150),
        "an invalid width leaves the image alone"
    );
    assert_eq!(state.active_tool, ToolKind::Resize);
    assert!(
        state.resize_popover.is_some(),
        "a failed Apply keeps the popover"
    );

    let texts = crate::test_support::frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert!(
        texts
            .iter()
            .any(|text| text == "width must be a whole number"),
        "the failure must reach the canvas status: {texts:?}"
    );
    assert!(
        crate::test_support::widget_rect("canvas_status").is_some(),
        "the failure must be shown in the canvas status element"
    );
}

#[test]
fn test_resize_popover_closes_only_on_its_supported_actions() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(400, 200);
    state.select_tool(ToolKind::Highlight);

    crate::test_support::click_widget(&ctx, "tool_resize", |ctx| {
        draw_editor_frame(ctx, &mut state)
    });
    for _ in 0..2 {
        crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        });
    }

    assert!(
        !ctx.memory(|memory| memory.has_focus(resize_width_input_id())),
        "opening the popover must not take focus from the window"
    );
    assert!(
        !ctx.memory(|memory| memory.has_focus(resize_height_input_id())),
        "opening the popover must not focus the Height input"
    );

    if let Some(draft) = state.resize_popover.as_mut() {
        draft.width_input = "999".to_string();
        draft.lock_aspect = false;
    }
    let canvas =
        crate::test_support::widget_rect("canvas").expect("the canvas rectangle is recorded");
    let outside = egui::pos2(canvas.center().x, canvas.bottom() - 40.0);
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
        state.resize_popover.is_none(),
        "a click outside the popover must close it"
    );
    assert_eq!(state.active_tool, ToolKind::Highlight);
    assert_eq!(state.texture_key().revision, 0);

    crate::test_support::click_widget(&ctx, "tool_resize", |ctx| {
        draw_editor_frame(ctx, &mut state)
    });
    {
        let draft = state.resize_popover.as_ref().expect("the popover is open");
        assert_eq!(
            (draft.width_input.as_str(), draft.height_input.as_str()),
            ("400", "200"),
            "reopening Resize restarts the fields"
        );
        assert!(draft.lock_aspect);
        assert_eq!(draft.previous_tool, ToolKind::Highlight);
    }
    assert_eq!(state.texture_key().revision, 0);

    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(400, 200);
    state.select_tool(ToolKind::Highlight);
    crate::test_support::click_widget(&ctx, "tool_resize", |ctx| {
        draw_editor_frame(ctx, &mut state)
    });
    crate::test_support::click_widget(&ctx, "resize_cancel", |ctx| {
        draw_editor_frame(ctx, &mut state)
    });
    assert!(state.resize_popover.is_none(), "Cancel closes the popover");
    assert_eq!(state.active_tool, ToolKind::Highlight);
    assert_eq!(state.texture_key().revision, 0);

    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(400, 200);
    state.select_tool(ToolKind::Highlight);
    crate::test_support::click_widget(&ctx, "tool_resize", |ctx| {
        draw_editor_frame(ctx, &mut state)
    });
    crate::test_support::press_key(&ctx, egui::Key::Escape, |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert!(state.resize_popover.is_none(), "Escape closes the popover");
    assert_eq!(state.active_tool, ToolKind::Highlight);
    assert_eq!(state.texture_key().revision, 0);

    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(400, 200);
    state.select_tool(ToolKind::Highlight);
    crate::test_support::click_widget(&ctx, "tool_resize", |ctx| {
        draw_editor_frame(ctx, &mut state)
    });
    crate::test_support::click_widget(&ctx, "tool_text", |ctx| draw_editor_frame(ctx, &mut state));
    assert_eq!(state.active_tool, ToolKind::Text);
    assert!(
        state.resize_popover.is_none(),
        "choosing another tool closes the popover"
    );
    assert_eq!(state.texture_key().revision, 0);
}

#[test]
fn test_resize_outside_press_on_canvas_closes_and_discards() {
    let ctx = editor_context();
    let mut state = test_state(400, 200);
    state.select_tool(ToolKind::Arrow);
    state.open_resize_popover();
    for _ in 0..2 {
        run_frame(&ctx, &mut state, Vec::new());
    }
    if let Some(draft) = state.resize_popover.as_mut() {
        draft.width_input = "999".to_string();
        draft.lock_aspect = false;
    }

    let canvas =
        crate::test_support::widget_rect("canvas").expect("the canvas rectangle is recorded");
    let outside = egui::pos2(canvas.left() + 40.0, canvas.bottom() - 40.0);
    let moved = outside + egui::vec2(80.0, -20.0);
    run_frame(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(outside),
            pointer_button(outside, true),
        ],
    );
    assert!(
        state.resize_popover.is_none(),
        "the outside press must close the popover"
    );
    assert_eq!(state.active_tool, ToolKind::Arrow);

    for _ in 0..3 {
        run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(moved)]);
        assert!(
            state.active_draft.is_none(),
            "a drag that starts on the dismissing press must not start a tool gesture"
        );
        assert!(
            state.document.annotations.is_empty(),
            "a drag that starts on the dismissing press must not draw"
        );
    }

    run_frame(&ctx, &mut state, vec![pointer_button(moved, false)]);
    assert!(
        state.active_draft.is_none(),
        "the release must not start a tool gesture"
    );
    assert!(state.document.annotations.is_empty());
    assert_eq!(
        (state.document.width(), state.document.height()),
        (400, 200)
    );
    assert_eq!(state.texture_key().revision, 0);

    crate::test_support::click_widget(&ctx, "tool_resize", |ctx| {
        draw_editor_frame(ctx, &mut state)
    });
    let draft = state.resize_popover.as_ref().expect("the popover is open");
    assert_eq!(
        (draft.width_input.as_str(), draft.height_input.as_str()),
        ("400", "200"),
        "the typed size must be discarded with the popover"
    );
    assert!(draft.lock_aspect);
    state.close_resize_popover();

    let end = start_canvas_drag(&ctx, &mut state, egui::vec2(60.0, 20.0));
    run_frame(&ctx, &mut state, vec![pointer_button(end, false)]);
    assert_eq!(
        state.document.annotations.len(),
        1,
        "a separate drag after the dismissal must still draw"
    );
}

#[test]
fn test_resize_outside_press_on_a_bar_closes_the_popover() {
    for key in ["image_size", "redo"] {
        let ctx = editor_context();
        let mut state = test_state(400, 200);
        state.select_tool(ToolKind::Highlight);
        state.open_resize_popover();
        for _ in 0..2 {
            run_frame(&ctx, &mut state, Vec::new());
        }

        let center = crate::test_support::widget_rect(key)
            .unwrap_or_else(|| panic!("`{key}` must be recorded"))
            .center();
        run_frame(
            &ctx,
            &mut state,
            vec![
                egui::Event::PointerMoved(center),
                pointer_button(center, true),
            ],
        );
        run_frame(&ctx, &mut state, vec![pointer_button(center, false)]);

        assert!(
            state.resize_popover.is_none(),
            "a press on `{key}` must close the popover"
        );
        assert_eq!(state.active_tool, ToolKind::Highlight);
    }
}

#[test]
fn test_resize_button_click_closes_without_reopening() {
    let ctx = editor_context();
    let mut state = test_state(400, 200);
    state.select_tool(ToolKind::Highlight);
    state.open_resize_popover();
    for _ in 0..2 {
        run_frame(&ctx, &mut state, Vec::new());
    }
    if let Some(draft) = state.resize_popover.as_mut() {
        draft.width_input = "999".to_string();
        draft.lock_aspect = false;
    }

    crate::test_support::click_widget(&ctx, "tool_resize", |ctx| {
        draw_editor_frame(ctx, &mut state)
    });
    assert!(
        state.resize_popover.is_none(),
        "the Resize button must close an open popover"
    );
    assert_eq!(state.active_tool, ToolKind::Highlight);

    crate::test_support::click_widget(&ctx, "tool_resize", |ctx| {
        draw_editor_frame(ctx, &mut state)
    });
    let draft = state
        .resize_popover
        .as_ref()
        .expect("the second click opens the popover");
    assert_eq!(
        (draft.width_input.as_str(), draft.height_input.as_str()),
        ("400", "200"),
        "the closed popover must discard the typed size"
    );
    assert!(draft.lock_aspect);
}

#[test]
fn test_resize_inside_press_keeps_the_popover_open() {
    let ctx = editor_context();
    let mut state = test_state(400, 200);
    state.select_tool(ToolKind::Highlight);
    state.open_resize_popover();
    for _ in 0..2 {
        run_frame(&ctx, &mut state, Vec::new());
    }

    crate::test_support::click_widget(&ctx, "resize_lock", |ctx| {
        draw_editor_frame(ctx, &mut state)
    });
    assert!(
        state.resize_popover.is_some(),
        "a press on the lock must keep the popover open"
    );

    crate::test_support::click_widget(&ctx, "resize_50", |ctx| draw_editor_frame(ctx, &mut state));
    assert!(
        state.resize_popover.is_some(),
        "a press on a preset must keep the popover open"
    );
    let draft = state.resize_popover.as_ref().expect("the popover is open");
    assert_eq!(
        (draft.width_input.as_str(), draft.height_input.as_str()),
        ("200", "100")
    );
}

#[test]
fn test_resize_focus_rings_fit_the_painted_popup() {
    for setting in [ThemeSetting::Light, ThemeSetting::Dark] {
        let ctx = egui::Context::default();
        configure_egui_fonts(&ctx);
        crate::icons::install(&ctx).expect("the embedded icon masks install");
        crate::theme::apply(&ctx, setting);
        ctx.style_mut(|style| style.animation_time = 0.0);

        let mut state = test_state(400, 200);
        state.select_tool(ToolKind::Highlight);
        state.open_resize_popover();

        for _ in 0..2 {
            crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
                let _ = draw_editor_frame(ctx, &mut state);
            });
        }
        let panel = crate::test_support::widget_rect("resize_panel")
            .expect("the popover frame is recorded");

        for key in ["resize_width", "resize_height", "resize_cancel"] {
            let id = match key {
                "resize_width" => resize_width_input_id(),
                "resize_height" => resize_height_input_id(),
                _ => crate::test_support::widget_id(key)
                    .unwrap_or_else(|| panic!("`{key}` must record its id")),
            };
            ctx.memory_mut(|memory| memory.request_focus(id));
            crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
                let _ = draw_editor_frame(ctx, &mut state);
            });

            let rect = crate::test_support::widget_rect(key)
                .unwrap_or_else(|| panic!("`{key}` must be recorded"));
            let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
                let _ = draw_editor_frame(ctx, &mut state);
            });
            let accent = crate::theme::tokens(&ctx).accent;
            let ring = rect_shapes(&shapes)
                .into_iter()
                .find(|shape| {
                    shape.stroke.color == accent
                        && shape.rect == rect.expand(crate::theme::FOCUS_RING_GAP)
                })
                .unwrap_or_else(|| panic!("the focused `{key}` must paint its accent ring"));
            assert!(
                panel.contains_rect(ring.visual_bounding_rect()),
                "the `{key}` focus ring {:?} must fit inside the popover {panel:?}",
                ring.visual_bounding_rect()
            );
        }
    }
}
