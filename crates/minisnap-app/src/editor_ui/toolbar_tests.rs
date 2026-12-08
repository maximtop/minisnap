use super::*;

use egui::Shape;
use minisnap_core::config::UploadDestination;
use minisnap_core::document::{Annotation, EditCommand, ResizeSpec};

use crate::editor_state::{ActiveDraft, CropDraft, EditorState, ToolKind, UploadStatus};

use super::super::draw_editor_ui;
use super::super::fonts::configure_egui_fonts;
#[cfg(feature = "gdrive")]
use super::super::footer::upload_destination_menu_id;
use super::super::test_helpers::{
    add_test_arrow, add_test_text, click_size_slider_at, draw_editor_frame, editor_context,
    flatten_shapes, key_event, pointer_button, run_editor, run_frame, swatch_ink, test_arrow,
    test_state, test_text,
};
use super::super::text_edit::inline_text_id;
use crate::document_texture::EditorTextures;
use crate::editor_state::SelectedItem;

/// Every toolbar member recorded while Arrow is selected, in drawing order.
const TOOLBAR_MEMBERS: [&str; 21] = [
    "tool_select",
    "tool_arrow",
    "tool_rectangle",
    "tool_ellipse",
    "tool_highlight",
    "tool_text",
    "tool_callout",
    "tool_blur",
    "tool_crop",
    "tool_resize",
    "swatch_red",
    "swatch_yellow",
    "swatch_green",
    "swatch_blue",
    "swatch_black",
    "swatch_white",
    "size_label",
    "size_slider",
    "size_value",
    "undo",
    "redo",
];

#[test]
fn test_toolbar_undo_and_redo_stay_inside_the_window_at_every_width() {
    let mut widths: Vec<f32> = (0..=52)
        .map(|step| crate::window_host::MIN_WINDOW_WIDTH + 10.0 * step as f32)
        .filter(|width| *width <= 1000.0)
        .collect();
    widths.push(crate::window_host::MIN_WINDOW_WIDTH + 1.0);
    widths.sort_by(f32::total_cmp);
    widths.dedup();

    for width in widths {
        let ctx = egui::Context::default();
        configure_egui_fonts(&ctx);
        crate::icons::install(&ctx).expect("the embedded icon masks install");
        let mut state = test_state(100, 100);
        let screen = [width, crate::test_support::HEADLESS_SCREEN[1]];
        let mut draw = |ctx: &egui::Context| {
            let _ = draw_editor_ui(
                ctx,
                &mut state,
                &EditorTextures::placeholder(egui::TextureId::Managed(0)),
                2.0,
                UploadDestination::Sftp,
            );
        };

        crate::test_support::run_frame_with_screen(&ctx, screen, Vec::new(), &mut draw);
        crate::test_support::run_frame_with_screen(&ctx, screen, Vec::new(), &mut draw);

        let members: Vec<(&str, egui::Rect)> = TOOLBAR_MEMBERS
            .iter()
            .map(|key| {
                let rect = crate::test_support::widget_rect(key)
                    .unwrap_or_else(|| panic!("the `{key}` member is recorded at width {width}"));
                (*key, rect)
            })
            .collect();

        for (key, rect) in &members {
            assert!(
                rect.left() >= 0.0 && rect.right() <= width,
                "at width {width} the `{key}` member {rect:?} must stay inside 0..={width}"
            );
        }

        let first_tool = members[0].1;
        assert!(
            (first_tool.left() - crate::theme::TRAFFIC_LIGHTS_INSET).abs() <= 1.0,
            "at width {width} the first tool {first_tool:?} must start at the traffic lights inset"
        );

        let centre_y = members[0].1.center().y;
        for (key, rect) in &members {
            assert!(
                (rect.center().y - centre_y).abs() <= 1.0,
                "at width {width} the `{key}` member {rect:?} must share the toolbar row centre"
            );
        }
        for pair in members.windows(2) {
            assert!(
                pair[0].1.right() <= pair[1].1.left() + 0.5,
                "at width {width} `{}` {:?} must come before `{}` {:?}",
                pair[0].0,
                pair[0].1,
                pair[1].0,
                pair[1].1
            );
        }

        let redo = members.last().expect("the Redo button is a member").1;
        assert!(
            (redo.right() - (width - crate::theme::SPACE_MD)).abs() <= 1.0,
            "at width {width} the trailing Redo {redo:?} must leave {} points of padding at the right edge",
            crate::theme::SPACE_MD
        );
    }
}

#[test]
fn test_toolbar_buttons_select_the_tool_and_show_its_options() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(120, 90);

    let tools = [
        (ToolKind::Select, "tool_select", "Select · V", None, false),
        (
            ToolKind::Arrow,
            "tool_arrow",
            "Arrow · A",
            Some(("Stroke", "4.0")),
            true,
        ),
        (
            ToolKind::Rectangle,
            "tool_rectangle",
            "Rectangle · R\n⇧ Square\n⌘ Filled\n⌥ Spotlight",
            Some(("Stroke", "4.0")),
            true,
        ),
        (
            ToolKind::Ellipse,
            "tool_ellipse",
            "Ellipse · O\n⇧ Circle\n⌘ Filled",
            Some(("Stroke", "4.0")),
            true,
        ),
        (
            ToolKind::Highlight,
            "tool_highlight",
            "Highlight · H",
            Some(("Width", "24")),
            true,
        ),
        (
            ToolKind::Text,
            "tool_text",
            "Text · T",
            Some(("Font", "24")),
            true,
        ),
        (
            ToolKind::Callout,
            "tool_callout",
            "Text with arrow · X\n⇧ Snap to 45°\n⌘ Start at arrowhead",
            Some(("Font", "24")),
            true,
        ),
        (
            ToolKind::Blur,
            "tool_blur",
            "Blur · B\n⇧ Square",
            Some(("Strength", "24")),
            false,
        ),
        (ToolKind::Crop, "tool_crop", "Crop · C", None, false),
        (ToolKind::Resize, "tool_resize", "Resize · S", None, false),
    ];

    for (tool, key, _, options, swatches) in tools {
        crate::test_support::click_widget(&ctx, key, |ctx| draw_editor_frame(ctx, &mut state));
        assert_eq!(
            state.active_tool, tool,
            "clicking `{key}` must select {tool:?}"
        );

        crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        });
        let texts = crate::test_support::frame_texts(&ctx, Vec::new(), |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        });

        match options {
            Some((label, readout)) => {
                assert!(
                    crate::test_support::widget_rect("size_slider").is_some(),
                    "{tool:?} must show its size slider"
                );
                if swatches {
                    assert!(
                        crate::test_support::widget_rect("swatch_red").is_some(),
                        "{tool:?} must show the ink swatches"
                    );
                } else {
                    assert!(
                        crate::test_support::widget_rect("swatch_red").is_none(),
                        "{tool:?} must hide the ink swatches"
                    );
                }
                assert!(
                    texts.iter().any(|text| text == label),
                    "{tool:?} must label the size control `{label}`: {texts:?}"
                );
                assert!(
                    texts.iter().any(|text| text == readout),
                    "{tool:?} must read `{readout}`: {texts:?}"
                );
            }
            None => {
                assert!(
                    crate::test_support::widget_rect("size_slider").is_none(),
                    "{tool:?} must hide the size slider"
                );
                for swatch in [
                    "swatch_red",
                    "swatch_yellow",
                    "swatch_green",
                    "swatch_blue",
                    "swatch_black",
                    "swatch_white",
                ] {
                    assert!(
                        crate::test_support::widget_rect(swatch).is_none(),
                        "{tool:?} must hide the `{swatch}` swatch"
                    );
                }
            }
        }
    }

    let tooltip_ctx = egui::Context::default();
    configure_egui_fonts(&tooltip_ctx);
    crate::icons::install(&tooltip_ctx).expect("the embedded icon masks install");
    tooltip_ctx.style_mut(|style| {
        style.interaction.tooltip_delay = 0.0;
        style.interaction.show_tooltips_only_when_still = false;
    });
    let mut tooltip_state = test_state(120, 90);
    crate::test_support::run_frame(&tooltip_ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut tooltip_state);
    });
    for (_, key, tooltip, _, _) in tools {
        let center = crate::test_support::widget_rect(key)
            .unwrap_or_else(|| panic!("the `{key}` button is recorded"))
            .center();
        crate::test_support::run_frame(
            &tooltip_ctx,
            vec![egui::Event::PointerMoved(egui::pos2(700.0, 300.0))],
            |ctx| {
                let _ = draw_editor_frame(ctx, &mut tooltip_state);
            },
        );
        crate::test_support::run_frame(
            &tooltip_ctx,
            vec![egui::Event::PointerMoved(center)],
            |ctx| {
                let _ = draw_editor_frame(ctx, &mut tooltip_state);
            },
        );
        let texts = crate::test_support::frame_texts(&tooltip_ctx, Vec::new(), |ctx| {
            let _ = draw_editor_frame(ctx, &mut tooltip_state);
        });
        assert!(
            texts.iter().any(|text| text == tooltip),
            "hovering `{key}` must show the tooltip `{tooltip}`: {texts:?}"
        );
    }

    crate::test_support::click_widget(&ctx, "tool_crop", |ctx| draw_editor_frame(ctx, &mut state));
    let texts = crate::test_support::frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert!(
        texts
            .iter()
            .any(|text| text == "Drag to select the area to keep"),
        "Crop must show its hint in the size slot: {texts:?}"
    );

    crate::test_support::click_widget(&ctx, "tool_arrow", |ctx| draw_editor_frame(ctx, &mut state));
    crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    crate::test_support::click_widget(&ctx, "swatch_blue", |ctx| {
        draw_editor_frame(ctx, &mut state)
    });
    assert_eq!(
        state.active_color,
        swatch_ink("Blue"),
        "clicking the blue swatch must select the shipped blue"
    );
}

/// Press, drag and release the size slider at one x position of its slot.
fn drag_size_slider_to(ctx: &egui::Context, state: &mut EditorState, x: f32) {
    crate::test_support::run_frame(ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, state);
    });
    let rect = crate::test_support::widget_rect("size_slider")
        .expect("the size slider is recorded while it is shown");
    let start = rect.center();
    let target = egui::pos2(x, rect.center().y);

    crate::test_support::run_frame(
        ctx,
        vec![
            egui::Event::PointerMoved(start),
            pointer_button(start, true),
        ],
        |ctx| {
            let _ = draw_editor_frame(ctx, state);
        },
    );
    crate::test_support::run_frame(ctx, vec![egui::Event::PointerMoved(target)], |ctx| {
        let _ = draw_editor_frame(ctx, state);
    });
    crate::test_support::run_frame(ctx, vec![pointer_button(target, false)], |ctx| {
        let _ = draw_editor_frame(ctx, state);
    });
}

/// Readout text drawn by the size output slot.
fn size_readout(ctx: &egui::Context, state: &mut EditorState) -> String {
    let texts = crate::test_support::frame_texts(ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, state);
    });
    texts
        .iter()
        .find(|text| {
            text.chars()
                .all(|character| character.is_ascii_digit() || character == '.')
        })
        .cloned()
        .unwrap_or_else(|| panic!("the size readout is drawn: {texts:?}"))
}

#[test]
fn test_toolbar_choices_seed_the_next_editor() {
    let ctx = editor_context();
    let mut state = test_state(120, 90);
    let before = state.stroke_width;
    run_frame(&ctx, &mut state, Vec::new());
    let slider = crate::test_support::widget_rect("size_slider").expect("the slider is recorded");
    click_size_slider_at(&ctx, &mut state, slider.right());
    crate::test_support::click_widget(&ctx, "swatch_blue", |ctx| {
        draw_editor_frame(ctx, &mut state)
    });

    assert!(state.stroke_width > before);
    let next = EditorState::new(
        test_state(120, 90).document,
        state.take_tool_default_changes(),
    );
    assert_eq!(next.stroke_width, state.stroke_width);
    assert_eq!(next.active_color, swatch_ink("Blue"));
}

#[test]
fn test_swatch_click_keeps_latest_color_when_the_local_color_matches() {
    for selected in [false, true] {
        let ctx = editor_context();
        let mut first = test_state(120, 90);
        let mut second = test_state(120, 90);
        let chosen = first.active_color;
        if selected {
            let width = first.stroke_width;
            add_test_arrow(
                &mut first,
                test_arrow([10.0, 10.0], [80.0, 10.0], chosen, width),
            );
            first.selection = Some(SelectedItem::Annotation(0));
        }

        second
            .set_color(swatch_ink("Blue"))
            .expect("the other editor chooses blue");
        let mut shared = second.take_tool_default_changes();
        crate::test_support::click_widget(&ctx, "swatch_red", |ctx| {
            draw_editor_frame(ctx, &mut first)
        });
        shared.apply_changes(first.take_tool_default_changes());

        let next = EditorState::new(second.document, shared);
        assert_eq!(
            next.active_color, chosen,
            "the latest swatch click wins with selected={selected}"
        );
        assert_eq!(first.take_tool_default_changes().active_color, None);
    }
}

#[test]
fn test_size_slider_changes_only_the_selected_tool_setting() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(120, 90);

    crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    let slider = crate::test_support::widget_rect("size_slider").expect("the slider is recorded");

    drag_size_slider_to(&ctx, &mut state, slider.left());
    assert!(
        (state.stroke_width - 1.0).abs() < 1e-6,
        "the arrow slider must reach its minimum, got {}",
        state.stroke_width
    );
    assert_eq!(size_readout(&ctx, &mut state), "1.0");

    drag_size_slider_to(&ctx, &mut state, slider.right());
    assert!(
        (state.stroke_width - 32.0).abs() < 1e-6,
        "the arrow slider must reach its maximum, got {}",
        state.stroke_width
    );
    assert_eq!(size_readout(&ctx, &mut state), "32.0");

    crate::test_support::click_widget(&ctx, "tool_highlight", |ctx| {
        draw_editor_frame(ctx, &mut state)
    });
    assert!(
        (state.highlight_width - 24.0).abs() < 1e-6,
        "the highlight width must keep its own value, got {}",
        state.highlight_width
    );
    assert_eq!(size_readout(&ctx, &mut state), "24");

    let slider = crate::test_support::widget_rect("size_slider").expect("the slider is recorded");
    drag_size_slider_to(&ctx, &mut state, slider.left());
    assert!((state.highlight_width - 4.0).abs() < 1e-6);
    assert_eq!(size_readout(&ctx, &mut state), "4");

    drag_size_slider_to(&ctx, &mut state, slider.right());
    assert!((state.highlight_width - 64.0).abs() < 1e-6);
    assert_eq!(size_readout(&ctx, &mut state), "64");

    crate::test_support::click_widget(&ctx, "tool_text", |ctx| draw_editor_frame(ctx, &mut state));
    let slider = crate::test_support::widget_rect("size_slider").expect("the slider is recorded");
    assert_eq!(size_readout(&ctx, &mut state), "24");
    drag_size_slider_to(&ctx, &mut state, slider.left());
    assert!((state.font_size - 8.0).abs() < 1e-6);
    assert_eq!(size_readout(&ctx, &mut state), "8");
    drag_size_slider_to(&ctx, &mut state, slider.right());
    assert!((state.font_size - 96.0).abs() < 1e-6);
    assert_eq!(size_readout(&ctx, &mut state), "96");

    crate::test_support::click_widget(&ctx, "tool_arrow", |ctx| draw_editor_frame(ctx, &mut state));
    assert!(
        (state.stroke_width - 32.0).abs() < 1e-6,
        "switching back must keep the arrow width, got {}",
        state.stroke_width
    );
    assert_eq!(size_readout(&ctx, &mut state), "32.0");

    let id = crate::test_support::widget_id("size_slider").expect("the slider records its id");
    ctx.memory_mut(|memory| memory.request_focus(id));
    crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });

    crate::test_support::run_frame(
        &ctx,
        vec![key_event(egui::Key::ArrowLeft, egui::Modifiers::default())],
        |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        },
    );
    assert!(
        (state.stroke_width - 31.5).abs() < 1e-6,
        "Left must move the arrow width one half-point step, got {}",
        state.stroke_width
    );
    assert_eq!(size_readout(&ctx, &mut state), "31.5");

    crate::test_support::run_frame(
        &ctx,
        vec![key_event(egui::Key::ArrowRight, egui::Modifiers::default())],
        |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        },
    );
    assert!(
        (state.stroke_width - 32.0).abs() < 1e-6,
        "Right must move the arrow width back one step, got {}",
        state.stroke_width
    );
    assert_eq!(size_readout(&ctx, &mut state), "32.0");
}

/// Recorded editor controls that may legitimately take keyboard focus.
const EDITOR_CONTROL_KEYS: &[&str] = &[
    "tool_select",
    "layers_toggle",
    "layers_close",
    "layers_order_up",
    "layers_order_down",
    "tool_arrow",
    "tool_rectangle",
    "tool_ellipse",
    "tool_highlight",
    "tool_text",
    "tool_callout",
    "tool_blur",
    "tool_crop",
    "tool_resize",
    "swatch_red",
    "swatch_yellow",
    "swatch_green",
    "swatch_blue",
    "swatch_black",
    "swatch_white",
    "size_label",
    "size_slider",
    "size_value",
    "undo",
    "redo",
    "zoom_out",
    "zoom_reset",
    "zoom_in",
    "fit",
    "image_size",
    "save",
    "copy",
    "upload",
    "retry_upload",
    "dismiss_status",
    "crop_cancel",
    "crop_apply",
    "resize_width",
    "resize_height",
    "resize_lock",
    "resize_50",
    "resize_75",
    "resize_cancel",
    "resize_apply",
    "canvas",
];

/// The editor controls plus the Drive-only Upload menu when the feature is on.
fn editor_control_keys() -> Vec<&'static str> {
    #[cfg(feature = "gdrive")]
    {
        let mut keys = EDITOR_CONTROL_KEYS.to_vec();
        keys.extend_from_slice(&[
            "upload_menu",
            "destination_sftp",
            "destination_gdrive",
            "gdrive_public_link",
        ]);
        keys
    }
    #[cfg(not(feature = "gdrive"))]
    {
        EDITOR_CONTROL_KEYS.to_vec()
    }
}

/// Rounds of Tab presses, enough to walk every control of the editor twice.
const TAB_STEP_ROUNDS: usize = 3;

/// Press Tab until `target` takes focus, and check every step against the
/// controls recorded in that frame.
fn assert_tab_reaches_only_controls(ctx: &egui::Context, state: &mut EditorState, target: &str) {
    let mut reached = false;
    let control_keys = editor_control_keys();
    for _ in 0..control_keys.len() * TAB_STEP_ROUNDS {
        run_editor(
            ctx,
            state,
            vec![key_event(egui::Key::Tab, egui::Modifiers::default())],
        );
        let allowed: Vec<egui::Id> = control_keys
            .iter()
            .filter_map(|key| crate::test_support::widget_id(key))
            .collect();
        let target_id = crate::test_support::widget_id(target);
        if let Some(focused) = ctx.memory(|memory| memory.focused()) {
            assert!(
                allowed.contains(&focused),
                "Tab focused {focused:?}, which is not one of the recorded controls"
            );
            if Some(focused) == target_id {
                reached = true;
            }
        }
    }
    assert!(reached, "Tab must reach the `{target}` control");
}

#[test]
fn test_tab_focus_stays_on_editor_controls() {
    let status_ctx = editor_context();
    let mut status_state = test_state(400, 300);
    status_state.apply_upload_status(UploadStatus::Problem {
        message: "Upload failed".to_string(),
        retry: Some(UploadDestination::Sftp),
    });
    run_editor(&status_ctx, &mut status_state, Vec::new());
    run_editor(&status_ctx, &mut status_state, Vec::new());
    assert_tab_reaches_only_controls(&status_ctx, &mut status_state, "retry_upload");

    let crop_ctx = editor_context();
    let mut crop_state = test_state(400, 300);
    crop_state.select_tool(ToolKind::Crop);
    crop_state.active_draft = Some(ActiveDraft::Crop {
        draft: CropDraft {
            anchor: [10.0, 20.0],
            current: [70.0, 60.0],
        },
        drag: None,
    });
    run_editor(&crop_ctx, &mut crop_state, Vec::new());
    run_editor(&crop_ctx, &mut crop_state, Vec::new());
    assert_tab_reaches_only_controls(&crop_ctx, &mut crop_state, "crop_apply");

    let resize_ctx = editor_context();
    let mut resize_state = test_state(400, 200);
    resize_state.select_tool(ToolKind::Highlight);
    resize_state.open_resize_popover();
    run_editor(&resize_ctx, &mut resize_state, Vec::new());
    run_editor(&resize_ctx, &mut resize_state, Vec::new());
    assert_tab_reaches_only_controls(&resize_ctx, &mut resize_state, "resize_apply");

    check_upload_menu_tab_stops();
}

/// Tab through the open Upload destination menu; nothing exists without the feature.
#[cfg(feature = "gdrive")]
fn check_upload_menu_tab_stops() {
    let menu_ctx = editor_context();
    let mut menu_state = test_state(120, 90);
    run_editor(&menu_ctx, &mut menu_state, Vec::new());
    run_editor(&menu_ctx, &mut menu_state, Vec::new());
    menu_ctx.memory_mut(|memory| memory.open_popup(upload_destination_menu_id()));
    run_editor(&menu_ctx, &mut menu_state, Vec::new());
    assert_tab_reaches_only_controls(&menu_ctx, &mut menu_state, "destination_sftp");
}

#[cfg(not(feature = "gdrive"))]
fn check_upload_menu_tab_stops() {}

fn circle_count_at(shapes: &[Shape], center: egui::Pos2) -> usize {
    let mut flattened = Vec::new();
    flatten_shapes(shapes, &mut flattened);
    flattened
        .iter()
        .filter(|shape| match shape {
            Shape::Circle(circle) => (circle.center - center).length() < 0.5,
            _ => false,
        })
        .count()
}

#[test]
fn test_selected_arrow_uses_stroke_in_every_drawing_tool() {
    for tool in [ToolKind::Arrow, ToolKind::Highlight, ToolKind::Text] {
        let ctx = editor_context();
        let mut state = test_state(200, 150);
        state.select_tool(tool);
        add_test_arrow(
            &mut state,
            test_arrow([20.0, 40.0], [120.0, 40.0], swatch_ink("Blue"), 12.0),
        );
        state.selection = Some(SelectedItem::Annotation(0));

        let texts = crate::test_support::frame_texts(&ctx, Vec::new(), |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        });
        assert!(
            texts.iter().any(|text| text == "Stroke"),
            "{tool:?} must show the selected arrow's Stroke control: {texts:?}"
        );
        assert!(
            texts.iter().any(|text| text == "12.0"),
            "{tool:?} must read the selected arrow's width: {texts:?}"
        );

        let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        });
        let blue = crate::test_support::widget_rect("swatch_blue")
            .expect("the Blue swatch is recorded")
            .center();
        let red = crate::test_support::widget_rect("swatch_red")
            .expect("the Red swatch is recorded")
            .center();
        assert!(
            circle_count_at(&shapes, blue) > circle_count_at(&shapes, red),
            "{tool:?} must mark the selected arrow's colour as the shown swatch"
        );
    }
}

#[test]
fn test_selected_slider_release_and_escape_end_the_gesture() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    add_test_arrow(
        &mut state,
        test_arrow([20.0, 40.0], [120.0, 40.0], swatch_ink("Red"), 4.0),
    );
    state.selection = Some(SelectedItem::Annotation(0));

    let slider = {
        run_frame(&ctx, &mut state, Vec::new());
        crate::test_support::widget_rect("size_slider").expect("the slider is recorded")
    };
    drag_size_slider_to(&ctx, &mut state, slider.right());
    match &state.document.annotations[0] {
        Annotation::Arrow { stroke_width, .. } => assert_eq!(*stroke_width, 32.0),
        other => panic!("expected an arrow, got {other:?}"),
    }
    assert_eq!(state.stroke_width, 32.0);
    assert!(state.document.can_undo());

    state.undo();
    assert_eq!(state.selection, None);
    state.selection = Some(SelectedItem::Annotation(0));

    click_size_slider_at(&ctx, &mut state, slider.left());
    match &state.document.annotations[0] {
        Annotation::Arrow { stroke_width, .. } => assert_eq!(*stroke_width, 1.0),
        other => panic!("expected an arrow, got {other:?}"),
    }
    assert_eq!(state.stroke_width, 1.0, "a click commits its value");

    let id = crate::test_support::widget_id("size_slider").expect("the slider records its id");
    ctx.memory_mut(|memory| memory.request_focus(id));
    run_frame(&ctx, &mut state, Vec::new());
    let before = state.stroke_width;
    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::ArrowRight, egui::Modifiers::default())],
    );
    match &state.document.annotations[0] {
        Annotation::Arrow { stroke_width, .. } => {
            assert!((*stroke_width - (before + 0.5)).abs() < 1e-6)
        }
        other => panic!("expected an arrow, got {other:?}"),
    }
    assert!((state.stroke_width - (before + 0.5)).abs() < 1e-6);
    assert_eq!(
        state.selection,
        Some(SelectedItem::Annotation(0)),
        "the keyboard keeps the selection"
    );

    let fresh_ctx = editor_context();
    let mut escaped = test_state(200, 150);
    add_test_arrow(
        &mut escaped,
        test_arrow([20.0, 40.0], [120.0, 40.0], swatch_ink("Red"), 4.0),
    );
    escaped.selection = Some(SelectedItem::Annotation(0));
    run_frame(&fresh_ctx, &mut escaped, Vec::new());
    let slider = crate::test_support::widget_rect("size_slider").expect("the slider is recorded");
    let start = slider.center();
    let target = egui::pos2(slider.right(), slider.center().y);
    run_frame(
        &fresh_ctx,
        &mut escaped,
        vec![
            egui::Event::PointerMoved(start),
            pointer_button(start, true),
        ],
    );
    run_frame(
        &fresh_ctx,
        &mut escaped,
        vec![egui::Event::PointerMoved(target)],
    );
    run_frame(
        &fresh_ctx,
        &mut escaped,
        vec![key_event(egui::Key::Escape, egui::Modifiers::default())],
    );
    run_frame(
        &fresh_ctx,
        &mut escaped,
        vec![pointer_button(target, false)],
    );
    run_frame(&fresh_ctx, &mut escaped, Vec::new());

    assert_eq!(escaped.selection, None);
    assert_eq!(escaped.stroke_width, 4.0, "Escape keeps the default width");
    assert!(!escaped.document.can_undo(), "Escape commits nothing");
    assert_eq!(escaped.take_tool_default_changes().stroke_width, None);
    match &escaped.document.annotations[0] {
        Annotation::Arrow { stroke_width, .. } => assert_eq!(*stroke_width, 4.0),
        other => panic!("expected an arrow, got {other:?}"),
    }

    let first_change_ctx = editor_context();
    let mut unchanged = test_state(200, 150);
    add_test_arrow(
        &mut unchanged,
        test_arrow([20.0, 40.0], [120.0, 40.0], swatch_ink("Red"), 32.0),
    );
    unchanged.selection = Some(SelectedItem::Annotation(0));
    unchanged.stroke_width = 32.0;
    run_frame(&first_change_ctx, &mut unchanged, Vec::new());
    let slider = crate::test_support::widget_rect("size_slider").expect("the slider is recorded");
    let start = egui::pos2(slider.right(), slider.center().y);
    let target = egui::pos2(slider.left(), slider.center().y);
    run_frame(
        &first_change_ctx,
        &mut unchanged,
        vec![
            egui::Event::PointerMoved(start),
            pointer_button(start, true),
        ],
    );
    run_frame(
        &first_change_ctx,
        &mut unchanged,
        vec![key_event(egui::Key::Escape, egui::Modifiers::default())],
    );
    run_frame(
        &first_change_ctx,
        &mut unchanged,
        vec![egui::Event::PointerMoved(target)],
    );
    run_frame(
        &first_change_ctx,
        &mut unchanged,
        vec![pointer_button(target, false)],
    );
    run_frame(&first_change_ctx, &mut unchanged, Vec::new());

    assert_eq!(unchanged.selection, None);
    assert_eq!(
        unchanged.stroke_width, 32.0,
        "a cancelled press must not fall through to the default binding"
    );
    assert!(!unchanged.document.can_undo(), "Escape commits nothing");
    match &unchanged.document.annotations[0] {
        Annotation::Arrow { stroke_width, .. } => assert_eq!(*stroke_width, 32.0),
        other => panic!("expected an arrow, got {other:?}"),
    }
}

#[test]
fn test_editing_text_shows_its_font_and_colour_in_toolbar() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(200, 150);
    let blue = swatch_ink("Blue");
    let annotation = Annotation::Text {
        position: [40.0, 50.0],
        content: "label".to_string(),
        color: blue,
        font_size: 40.0,
        rotation_radians: 0.2,
    };
    add_test_text(&mut state, annotation);
    assert!(state.begin_text_edit(0));
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    run_frame(&ctx, &mut state, Vec::new());

    let texts = crate::test_support::frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert!(texts.iter().any(|text| text == "Font"), "{texts:?}");
    assert!(texts.iter().any(|text| text == "40"), "{texts:?}");

    let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    let blue_swatch =
        crate::test_support::widget_rect("swatch_blue").expect("the Blue swatch is recorded");
    let red_swatch =
        crate::test_support::widget_rect("swatch_red").expect("the Red swatch is recorded");
    assert!(
        circle_count_at(&shapes, blue_swatch.center())
            > circle_count_at(&shapes, red_swatch.center()),
        "the edited label's colour must be the shown swatch"
    );
}

#[test]
fn test_selected_text_font_slider_drag_commits_one_undo_step() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(200, 150);
    let original = test_text([40.0, 50.0], "size", 0.0);
    add_test_text(&mut state, original.clone());
    state.selection = Some(SelectedItem::Annotation(0));
    run_frame(&ctx, &mut state, Vec::new());
    let slider = crate::test_support::widget_rect("size_slider").expect("the slider is recorded");

    drag_size_slider_to(&ctx, &mut state, slider.right());

    match &state.document.annotations[0] {
        Annotation::Text { font_size, .. } => assert_eq!(*font_size, 96.0),
        other => panic!("expected text, got {other:?}"),
    }
    assert_eq!(state.font_size, 96.0, "the commit sets the default");
    assert!(state.document.can_undo());
    assert!(state.undo());
    assert_eq!(state.document.annotations, vec![original]);
    assert!(
        !state.document.can_undo(),
        "one slider drag is one undo step"
    );
}

#[test]
fn test_selected_slider_fast_release_commits_the_stroke() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    add_test_arrow(
        &mut state,
        test_arrow([20.0, 40.0], [120.0, 40.0], swatch_ink("Red"), 4.0),
    );
    state.selection = Some(SelectedItem::Annotation(0));
    run_frame(&ctx, &mut state, Vec::new());
    let slider = crate::test_support::widget_rect("size_slider").expect("the slider is recorded");
    let start = slider.center();
    let target = egui::pos2(slider.right() - 1.0, slider.center().y);

    run_frame(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(start),
            pointer_button(start, true),
        ],
    );
    run_frame(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(target),
            pointer_button(target, false),
        ],
    );

    assert!(
        state.active_draft.is_none(),
        "the release must end the stroke preview"
    );
    match &state.document.annotations[0] {
        Annotation::Arrow { stroke_width, .. } => assert_eq!(
            *stroke_width, 16.5,
            "the release must commit the previewed value"
        ),
        other => panic!("expected an arrow, got {other:?}"),
    }
    assert!(state.document.can_undo());
}

#[test]
fn test_first_slider_touch_keeps_a_resized_width_above_the_range() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    add_test_arrow(
        &mut state,
        test_arrow([20.0, 40.0], [120.0, 40.0], swatch_ink("Red"), 8.0),
    );
    state
        .document
        .apply(EditCommand::Resize(ResizeSpec {
            width: 1000,
            height: 750,
        }))
        .expect("the resize succeeds");
    state.selection = Some(SelectedItem::Annotation(0));
    run_frame(&ctx, &mut state, Vec::new());
    let slider = crate::test_support::widget_rect("size_slider").expect("the slider is recorded");
    let thumb = egui::pos2(slider.right() - 1.0, slider.center().y);

    run_frame(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(thumb),
            pointer_button(thumb, true),
        ],
    );
    run_frame(&ctx, &mut state, vec![pointer_button(thumb, false)]);

    match &state.document.annotations[0] {
        Annotation::Arrow { stroke_width, .. } => assert_eq!(
            *stroke_width, 40.0,
            "the first touch must not clamp the resized width"
        ),
        other => panic!("expected an arrow, got {other:?}"),
    }
    assert!(state.active_draft.is_none());
}

#[test]
fn test_ink_group_inset_keeps_the_selected_ring_off_the_separator() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Arrow);
    run_frame(&ctx, &mut state, Vec::new());

    let separator = crate::test_support::widget_rect("toolbar_separator")
        .expect("the toolbar separator is recorded");
    let red = crate::test_support::widget_rect("swatch_red").expect("the Red swatch is recorded");
    let clearance = red.left() - separator.center().x;
    let expected = crate::widgets::SWATCH_RING_REACH + INK_GROUP_LEADING_INSET - 0.5;
    assert!(
        clearance >= expected,
        "the selected ring must clear the separator: {clearance} < {expected}"
    );
}

#[test]
fn test_toolbar_shows_the_layers_toggle_on_one_row_at_the_minimum_width() {
    let ctx = editor_context();
    let mut state = test_state(300, 200);
    state
        .paste_clipboard_image(image::RgbaImage::from_pixel(
            20,
            10,
            image::Rgba([1, 2, 3, 255]),
        ))
        .expect("the layer is pasted");
    let width = crate::window_host::MIN_WINDOW_WIDTH;
    let mut draw = |ctx: &egui::Context| {
        let _ = draw_editor_frame(ctx, &mut state);
    };
    crate::test_support::run_frame_with_screen(&ctx, [width, 700.0], Vec::new(), &mut draw);
    crate::test_support::run_frame_with_screen(&ctx, [width, 700.0], Vec::new(), &mut draw);

    let select = crate::test_support::widget_rect("tool_select").expect("the Select tool");
    let resize = crate::test_support::widget_rect("tool_resize").expect("the Resize tool");
    let toggle = crate::test_support::widget_rect("layers_toggle").expect("the Layers toggle");
    assert!(
        select.left() >= crate::theme::TRAFFIC_LIGHTS_INSET - 1.0,
        "the Select tool starts at the traffic lights inset"
    );
    assert!(
        (select.center().y - toggle.center().y).abs() <= 1.0,
        "the Layers toggle shares the toolbar row"
    );
    assert!(
        resize.right() <= toggle.left() + 0.5,
        "the Layers toggle sits right of the tools"
    );
    assert!(
        toggle.right() <= width,
        "the Layers toggle stays inside the minimum width"
    );
}
