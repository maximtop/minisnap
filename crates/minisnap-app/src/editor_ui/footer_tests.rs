#[cfg(feature = "gdrive")]
use minisnap_core::config::ThemeSetting;
use minisnap_core::config::UploadDestination;
use minisnap_core::document::{EditCommand, ResizeSpec};

#[cfg(feature = "gdrive")]
use crate::editor_state::{ActiveDraft, CropDraft, ToolKind};
use crate::editor_state::{EditorState, UploadId, ViewportTransform};

use super::super::canvas::ZOOM_STEP;
use super::super::fonts::configure_egui_fonts;
use super::super::test_helpers::{draw_editor_frame, editor_context, test_state};
#[cfg(feature = "gdrive")]
use super::super::test_helpers::{key_event, pointer_button, rect_shapes};
use super::super::{EditorAction, draw_editor_ui};
#[cfg(feature = "gdrive")]
use super::upload_destination_menu_id;
use crate::document_texture::EditorTextures;

#[cfg(feature = "gdrive")]
fn destination_key(destination: UploadDestination) -> &'static str {
    match destination {
        UploadDestination::Sftp => "destination_sftp",
        UploadDestination::GDrive => "destination_gdrive",
    }
}

#[test]
fn test_upload_button_dispatches_its_displayed_destination() {
    #[cfg(feature = "gdrive")]
    let cases = [
        (
            UploadDestination::Sftp,
            EditorAction::Upload(UploadDestination::Sftp),
            "Upload to SFTP",
        ),
        (
            UploadDestination::GDrive,
            EditorAction::Upload(UploadDestination::GDrive),
            "Upload to Google Drive",
        ),
    ];
    #[cfg(not(feature = "gdrive"))]
    let cases = [
        (
            UploadDestination::Sftp,
            EditorAction::Upload(UploadDestination::Sftp),
            "Upload to SFTP",
        ),
        (
            UploadDestination::GDrive,
            EditorAction::Upload(UploadDestination::GDrive),
            "Upload to SFTP",
        ),
    ];
    for (destination, expected, label) in cases {
        let ctx = egui::Context::default();
        configure_egui_fonts(&ctx);
        crate::icons::install(&ctx).expect("the embedded icon masks install");
        let mut state = test_state(120, 90);

        let action = crate::test_support::click_widget(&ctx, "upload", |ctx| {
            draw_editor_ui(
                ctx,
                &mut state,
                &EditorTextures::placeholder(egui::TextureId::Managed(0)),
                2.0,
                destination,
            )
        });
        assert_eq!(action, expected);

        let texts = crate::test_support::frame_texts(&ctx, Vec::new(), |ctx| {
            let _ = draw_editor_ui(
                ctx,
                &mut state,
                &EditorTextures::placeholder(egui::TextureId::Managed(0)),
                2.0,
                destination,
            );
        });
        assert!(
            texts.iter().any(|text| text == label),
            "the upload button must name its destination: {texts:?}"
        );
    }
}

fn draw_destination(
    ctx: &egui::Context,
    state: &mut EditorState,
    destination: UploadDestination,
) -> EditorAction {
    draw_editor_ui(
        ctx,
        state,
        &EditorTextures::placeholder(egui::TextureId::Managed(0)),
        2.0,
        destination,
    )
}

#[cfg(feature = "gdrive")]
#[test]
fn test_upload_menu_selects_a_destination_and_keeps_public_link_per_editor() {
    let menu_id = upload_destination_menu_id();
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(120, 90);

    let action = crate::test_support::click_widget(&ctx, "upload_menu", |ctx| {
        draw_destination(ctx, &mut state, UploadDestination::Sftp)
    });
    assert_eq!(
        action,
        EditorAction::None,
        "opening the menu requests no work"
    );
    assert!(
        ctx.memory(|memory| memory.is_popup_open(menu_id)),
        "clicking the chevron must open the destination menu"
    );

    let texts = crate::test_support::frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_destination(ctx, &mut state, UploadDestination::Sftp);
    });
    for label in ["SFTP", "Google Drive", "Public link"] {
        assert!(
            texts.iter().any(|text| text == label),
            "the menu must list `{label}`: {texts:?}"
        );
    }

    for expected in [true, false] {
        let action = crate::test_support::click_widget(&ctx, "gdrive_public_link", |ctx| {
            draw_destination(ctx, &mut state, UploadDestination::Sftp)
        });
        assert_eq!(action, EditorAction::None, "Public link makes no request");
        assert_eq!(state.gdrive_public_link, expected);
        assert!(
            ctx.memory(|memory| memory.is_popup_open(menu_id)),
            "toggling Public link must keep the menu open"
        );
    }

    for destination in [UploadDestination::GDrive, UploadDestination::Sftp] {
        if !ctx.memory(|memory| memory.is_popup_open(menu_id)) {
            crate::test_support::click_widget(&ctx, "upload_menu", |ctx| {
                draw_destination(ctx, &mut state, UploadDestination::Sftp)
            });
        }
        crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
            let _ = draw_destination(ctx, &mut state, UploadDestination::Sftp);
        });
        let action = crate::test_support::click_widget(&ctx, destination_key(destination), |ctx| {
            draw_destination(ctx, &mut state, UploadDestination::Sftp)
        });
        assert_eq!(
            action,
            EditorAction::SelectUploadDestination(destination),
            "the row must return only its selection"
        );
        assert!(
            !ctx.memory(|memory| memory.is_popup_open(menu_id)),
            "choosing a destination must close the menu"
        );
    }

    state.select_tool(ToolKind::Crop);
    let draft = CropDraft {
        anchor: [10.0, 20.0],
        current: [70.0, 60.0],
    };
    state.active_draft = Some(ActiveDraft::Crop { draft, drag: None });
    crate::test_support::click_widget(&ctx, "upload_menu", |ctx| {
        draw_destination(ctx, &mut state, UploadDestination::Sftp)
    });
    crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_destination(ctx, &mut state, UploadDestination::Sftp);
    });
    crate::test_support::run_frame(
        &ctx,
        vec![key_event(egui::Key::Escape, egui::Modifiers::default())],
        |ctx| {
            let _ = draw_destination(ctx, &mut state, UploadDestination::Sftp);
        },
    );
    assert!(
        !ctx.memory(|memory| memory.is_popup_open(menu_id)),
        "escape must close the destination menu"
    );
    match state.active_draft {
        Some(ActiveDraft::Crop { draft: after, .. }) => assert_eq!(after, draft),
        ref other => panic!("escape must leave the crop draft alone, got {other:?}"),
    }

    crate::test_support::click_widget(&ctx, "upload_menu", |ctx| {
        draw_destination(ctx, &mut state, UploadDestination::Sftp)
    });
    crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_destination(ctx, &mut state, UploadDestination::Sftp);
    });
    let outside = egui::pos2(450.0, 300.0);
    crate::test_support::run_frame(
        &ctx,
        vec![
            egui::Event::PointerMoved(outside),
            pointer_button(outside, true),
        ],
        |ctx| {
            let _ = draw_destination(ctx, &mut state, UploadDestination::Sftp);
        },
    );
    crate::test_support::run_frame(&ctx, vec![pointer_button(outside, false)], |ctx| {
        let _ = draw_destination(ctx, &mut state, UploadDestination::Sftp);
    });
    assert!(
        !ctx.memory(|memory| memory.is_popup_open(menu_id)),
        "a click outside the menu and chevron must close it"
    );
    state.active_draft = None;

    let tooltip_ctx = egui::Context::default();
    configure_egui_fonts(&tooltip_ctx);
    crate::icons::install(&tooltip_ctx).expect("the embedded icon masks install");
    tooltip_ctx.style_mut(|style| {
        style.interaction.tooltip_delay = 0.0;
        style.interaction.show_tooltips_only_when_still = false;
    });
    let mut tooltip_state = test_state(120, 90);
    crate::test_support::run_frame(&tooltip_ctx, Vec::new(), |ctx| {
        let _ = draw_destination(ctx, &mut tooltip_state, UploadDestination::Sftp);
    });
    let chevron = crate::test_support::widget_rect("upload_menu")
        .expect("the chevron is recorded")
        .center();
    crate::test_support::run_frame(
        &tooltip_ctx,
        vec![egui::Event::PointerMoved(chevron)],
        |ctx| {
            let _ = draw_destination(ctx, &mut tooltip_state, UploadDestination::Sftp);
        },
    );
    let texts = crate::test_support::frame_texts(&tooltip_ctx, Vec::new(), |ctx| {
        let _ = draw_destination(ctx, &mut tooltip_state, UploadDestination::Sftp);
    });
    assert!(
        texts.iter().any(|text| text == "Upload destination"),
        "a closed menu must show the chevron tooltip: {texts:?}"
    );

    tooltip_ctx.memory_mut(|memory| memory.open_popup(menu_id));
    crate::test_support::run_frame(
        &tooltip_ctx,
        vec![egui::Event::PointerMoved(chevron)],
        |ctx| {
            let _ = draw_destination(ctx, &mut tooltip_state, UploadDestination::Sftp);
        },
    );
    let texts = crate::test_support::frame_texts(&tooltip_ctx, Vec::new(), |ctx| {
        let _ = draw_destination(ctx, &mut tooltip_state, UploadDestination::Sftp);
    });
    assert!(
        !texts.iter().any(|text| text == "Upload destination"),
        "an open menu must not show the chevron tooltip: {texts:?}"
    );

    for width in [900.0_f32, crate::window_host::MIN_WINDOW_WIDTH] {
        let width_ctx = egui::Context::default();
        configure_egui_fonts(&width_ctx);
        crate::icons::install(&width_ctx).expect("the embedded icon masks install");
        let mut width_state = test_state(120, 90);
        let mut draw = |ctx: &egui::Context| {
            let _ = draw_destination(ctx, &mut width_state, UploadDestination::Sftp);
        };
        let screen = [width, crate::test_support::HEADLESS_SCREEN[1]];
        crate::test_support::run_frame_with_screen(&width_ctx, screen, Vec::new(), &mut draw);
        crate::test_support::run_frame_with_screen(&width_ctx, screen, Vec::new(), &mut draw);
        let center = crate::test_support::widget_rect("upload_menu")
            .expect("the chevron is recorded")
            .center();
        crate::test_support::run_frame_with_screen(
            &width_ctx,
            screen,
            vec![
                egui::Event::PointerMoved(center),
                pointer_button(center, true),
            ],
            &mut draw,
        );
        crate::test_support::run_frame_with_screen(
            &width_ctx,
            screen,
            vec![pointer_button(center, false)],
            &mut draw,
        );
        crate::test_support::run_frame_with_screen(&width_ctx, screen, Vec::new(), &mut draw);
        let panel = crate::test_support::widget_rect("upload_menu_panel")
            .expect("the open menu frame is recorded");
        let chevron =
            crate::test_support::widget_rect("upload_menu").expect("the chevron is recorded");
        assert!(
            (panel.right() - chevron.right()).abs() <= 1.0,
            "at width {width} the menu panel {panel:?} must end at the chevron {chevron:?}"
        );
    }

    for setting in [ThemeSetting::Light, ThemeSetting::Dark] {
        let theme_ctx = egui::Context::default();
        configure_egui_fonts(&theme_ctx);
        crate::icons::install(&theme_ctx).expect("the embedded icon masks install");
        crate::theme::apply(&theme_ctx, setting);
        theme_ctx.style_mut(|style| style.animation_time = 0.0);
        let mut theme_state = test_state(120, 90);
        let mut draw = |ctx: &egui::Context| {
            let _ = draw_destination(ctx, &mut theme_state, UploadDestination::Sftp);
        };
        crate::test_support::click_widget(&theme_ctx, "upload_menu", &mut draw);
        crate::test_support::run_frame(&theme_ctx, Vec::new(), &mut draw);
        let id = crate::test_support::widget_id("destination_sftp")
            .expect("the SFTP row records its id");
        theme_ctx.memory_mut(|memory| memory.request_focus(id));
        crate::test_support::run_frame(&theme_ctx, Vec::new(), &mut draw);
        let shapes = crate::test_support::frame_shapes(&theme_ctx, Vec::new(), &mut draw);
        let row =
            crate::test_support::widget_rect("destination_sftp").expect("the SFTP row is recorded");
        let panel = crate::test_support::widget_rect("upload_menu_panel")
            .expect("the open menu frame is recorded");
        let accent = crate::theme::tokens(&theme_ctx).accent;
        let ring = rect_shapes(&shapes)
            .into_iter()
            .find(|shape| {
                shape.stroke.color == accent
                    && shape.rect == row.expand(crate::theme::FOCUS_RING_GAP)
            })
            .unwrap_or_else(|| panic!("the focused row must paint its accent ring"));
        assert!(
            panel.contains_rect(ring.visual_bounding_rect()),
            "the focus ring {:?} must fit inside the menu panel {panel:?}",
            ring.visual_bounding_rect()
        );
    }

    ctx.memory_mut(|memory| memory.close_popup());
    state.begin_upload(UploadId(1));
    crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_destination(ctx, &mut state, UploadDestination::Sftp);
    });
    assert_eq!(
        crate::test_support::widget_enabled("upload"),
        Some(false),
        "the upload half must be disabled while uploading"
    );
    assert_eq!(
        crate::test_support::widget_enabled("upload_menu"),
        Some(false),
        "the chevron must be disabled while uploading"
    );
    let texts = crate::test_support::frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_destination(ctx, &mut state, UploadDestination::Sftp);
    });
    assert!(
        texts.iter().any(|text| text == "Upload to SFTP"),
        "the destination label must stay visible while uploading: {texts:?}"
    );

    ctx.memory_mut(|memory| memory.open_popup(menu_id));
    crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_destination(ctx, &mut state, UploadDestination::Sftp);
    });
    assert_eq!(
        crate::test_support::widget_enabled("destination_gdrive"),
        Some(false),
        "menu rows must be disabled while uploading"
    );
    let action = crate::test_support::click_widget(&ctx, "destination_gdrive", |ctx| {
        draw_destination(ctx, &mut state, UploadDestination::Sftp)
    });
    assert_eq!(
        action,
        EditorAction::None,
        "a disabled menu row must not select a destination"
    );
    let action = crate::test_support::click_widget(&ctx, "upload", |ctx| {
        draw_destination(ctx, &mut state, UploadDestination::Sftp)
    });
    assert_eq!(
        action,
        EditorAction::None,
        "a disabled upload half must not start an upload"
    );
}

#[cfg(feature = "gdrive")]
#[test]
fn test_upload_menu_closes_on_a_press_outside_while_a_text_draft_starts() {
    let menu_id = upload_destination_menu_id();
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(120, 90);
    state.select_tool(ToolKind::Text);

    crate::test_support::click_widget(&ctx, "upload_menu", |ctx| {
        draw_destination(ctx, &mut state, UploadDestination::Sftp)
    });
    assert!(
        ctx.memory(|memory| memory.is_popup_open(menu_id)),
        "the chevron must open the destination menu"
    );
    crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_destination(ctx, &mut state, UploadDestination::Sftp);
    });

    let canvas = crate::test_support::widget_rect("canvas").expect("the canvas is recorded");
    let start = canvas.center();
    let end = start + egui::vec2(20.0, 0.0);
    crate::test_support::run_frame(
        &ctx,
        vec![
            egui::Event::PointerMoved(start),
            pointer_button(start, true),
        ],
        |ctx| {
            let _ = draw_destination(ctx, &mut state, UploadDestination::Sftp);
        },
    );
    crate::test_support::run_frame(&ctx, vec![egui::Event::PointerMoved(end)], |ctx| {
        let _ = draw_destination(ctx, &mut state, UploadDestination::Sftp);
    });
    crate::test_support::run_frame(&ctx, vec![pointer_button(end, false)], |ctx| {
        let _ = draw_destination(ctx, &mut state, UploadDestination::Sftp);
    });

    assert!(
        !ctx.memory(|memory| memory.is_popup_open(menu_id)),
        "a press outside the menu must close it even when it turns into a drag"
    );
    assert!(
        matches!(state.active_draft, Some(ActiveDraft::Text(_))),
        "the drag must still start a label with the Text tool"
    );

    crate::test_support::run_frame(&ctx, vec![egui::Event::Text("x".to_string())], |ctx| {
        let _ = draw_destination(ctx, &mut state, UploadDestination::Sftp);
    });
    match &state.active_draft {
        Some(ActiveDraft::Text(draft)) => assert_eq!(draft.content, "x"),
        other => panic!("expected a text draft, got {other:?}"),
    }

    crate::test_support::press_key(&ctx, egui::Key::Escape, |ctx| {
        let _ = draw_destination(ctx, &mut state, UploadDestination::Sftp);
    });
    assert!(
        state.active_draft.is_none(),
        "escape must discard the label once the menu is already closed"
    );
}

#[cfg(not(feature = "gdrive"))]
#[test]
fn test_editor_without_gdrive_shows_a_plain_upload_button() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(120, 80);

    let texts = crate::test_support::frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_destination(ctx, &mut state, UploadDestination::Sftp);
    });
    assert!(
        texts.iter().any(|text| text == "Upload to SFTP"),
        "the plain button must label the only destination: {texts:?}"
    );
    assert!(
        crate::test_support::widget_rect("upload_menu").is_none(),
        "without the feature the Upload control has no chevron"
    );
    assert!(
        crate::test_support::widget_rect("destination_sftp").is_none(),
        "without the feature there is no destination menu"
    );

    let action = crate::test_support::click_widget(&ctx, "upload", |ctx| {
        draw_destination(ctx, &mut state, UploadDestination::Sftp)
    });
    assert_eq!(action, EditorAction::Upload(UploadDestination::Sftp));

    state.apply_upload_status(crate::editor_state::UploadStatus::Uploading { id: UploadId(1) });
    crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_destination(ctx, &mut state, UploadDestination::Sftp);
    });
    assert_eq!(
        crate::test_support::widget_enabled("upload"),
        Some(false),
        "the plain button must be disabled while uploading"
    );
}

#[test]
fn test_fit_button_uses_the_canvas_size_not_the_full_window() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(400, 300);

    // A warm-up frame settles the font metrics used by the bars and the canvas.
    crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_ui(
            ctx,
            &mut state,
            &EditorTextures::placeholder(egui::TextureId::Managed(0)),
            2.0,
            UploadDestination::Sftp,
        );
    });
    let action = crate::test_support::click_widget(&ctx, "fit", |ctx| {
        draw_editor_ui(
            ctx,
            &mut state,
            &EditorTextures::placeholder(egui::TextureId::Managed(0)),
            2.0,
            UploadDestination::Sftp,
        )
    });
    assert_eq!(action, EditorAction::None);

    let canvas =
        crate::test_support::widget_rect("canvas").expect("the canvas rectangle is recorded");
    assert!(
        canvas.height() < 700.0,
        "the canvas must exclude the toolbar and action bar"
    );
    let expected = ViewportTransform::fit_zoom([400, 300], [canvas.width(), canvas.height()], 2.0);
    assert!(
        (state.zoom - expected).abs() < 1e-6,
        "Fit must use the canvas size: zoom {} expected {expected}",
        state.zoom
    );
    assert_eq!(state.pan, [0.0, 0.0]);
}

/// Every footer control recorded at any window width, in drawing order.
const FOOTER_MEMBERS: [&str; 8] = [
    "zoom_out",
    "zoom_reset",
    "zoom_in",
    "fit",
    "image_size",
    "save",
    "copy",
    "upload",
];

/// The footer controls plus the Drive-only Upload menu when the feature is on.
fn footer_members() -> Vec<&'static str> {
    #[cfg(feature = "gdrive")]
    {
        let mut members = FOOTER_MEMBERS.to_vec();
        members.push("upload_menu");
        members
    }
    #[cfg(not(feature = "gdrive"))]
    {
        FOOTER_MEMBERS.to_vec()
    }
}

/// Recorded footer rectangles after two settled frames at one screen width.
fn footer_rects_at(
    width: f32,
    destination: UploadDestination,
) -> std::collections::HashMap<&'static str, egui::Rect> {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(400, 300);
    let screen = [width, crate::test_support::HEADLESS_SCREEN[1]];
    let mut draw = |ctx: &egui::Context| {
        let _ = draw_destination(ctx, &mut state, destination);
    };

    crate::test_support::run_frame_with_screen(&ctx, screen, Vec::new(), &mut draw);
    crate::test_support::run_frame_with_screen(&ctx, screen, Vec::new(), &mut draw);

    footer_members()
        .into_iter()
        .map(|key| {
            let rect = crate::test_support::widget_rect(key).unwrap_or_else(|| {
                panic!("the `{key}` footer member is recorded at width {width}")
            });
            (key, rect)
        })
        .collect()
}

/// Assert that a run of recorded footer controls shares one row and keeps its
/// drawing order from left to right.
fn assert_one_footer_row(
    rects: &std::collections::HashMap<&'static str, egui::Rect>,
    keys: &[&str],
    width: f32,
) {
    let center_y = rects[keys[0]].center().y;
    for key in keys.iter().copied() {
        let rect = rects[key];
        assert!(
            (rect.center().y - center_y).abs() < 0.5,
            "at width {width} the `{key}` control {rect:?} must share the row centre {center_y}"
        );
    }
    for pair in keys.windows(2) {
        assert!(
            rects[pair[0]].right() <= rects[pair[1]].left() + 0.5,
            "at width {width} `{}` {:?} must come before `{}` {:?}",
            pair[0],
            rects[pair[0]],
            pair[1],
            rects[pair[1]]
        );
    }
}

/// Assert that all recorded footer controls stay inside the window.
fn assert_footer_inside_window(
    rects: &std::collections::HashMap<&'static str, egui::Rect>,
    width: f32,
) {
    for (key, rect) in rects {
        assert!(
            rect.left() >= 0.0
                && rect.right() <= width + 0.5
                && rect.top() >= 0.0
                && rect.bottom() <= crate::test_support::HEADLESS_SCREEN[1] + 0.5,
            "at width {width} the `{key}` footer control {rect:?} must stay inside the window"
        );
    }
}

/// Assert that the two halves of the upload split stay adjacent.
fn assert_split_adjacent(
    rects: &std::collections::HashMap<&'static str, egui::Rect>,
    width: f32,
    split: bool,
) {
    if !split {
        return;
    }
    assert!(
        (rects["upload"].right() - rects["upload_menu"].left()).abs() <= 1.5,
        "at width {width} the upload split halves {:?} and {:?} must stay adjacent",
        rects["upload"],
        rects["upload_menu"]
    );
}

#[test]
fn test_footer_orders_actions_and_zoom_controls_around_image_dimensions() {
    for width in [900.0_f32, crate::window_host::MIN_WINDOW_WIDTH] {
        let rects = footer_rects_at(width, UploadDestination::Sftp);
        assert_footer_inside_window(&rects, width);
        assert_one_footer_row(&rects, &footer_members(), width);
        assert_split_adjacent(&rects, width, cfg!(feature = "gdrive"));
        let last_upload_member = if cfg!(feature = "gdrive") {
            "upload_menu"
        } else {
            "upload"
        };
        assert!(
            (rects[last_upload_member].right() - (width - crate::theme::SPACE_MD)).abs() <= 1.0,
            "at width {width} the last upload control must end at the right padding"
        );
    }

    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(400, 300);

    let texts = crate::test_support::frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert!(
        texts.iter().any(|text| text == "400 × 300 px"),
        "the footer must read the initial image dimensions: {texts:?}"
    );

    crate::test_support::click_widget(&ctx, "zoom_in", |ctx| draw_editor_frame(ctx, &mut state));
    assert!(
        (state.zoom - ZOOM_STEP).abs() < 1e-6,
        "Zoom in must scale by {ZOOM_STEP}, got {}",
        state.zoom
    );
    let texts = crate::test_support::frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert!(
        texts.iter().any(|text| text == "400 × 300 px"),
        "the image dimensions must not depend on the zoom: {texts:?}"
    );

    crate::test_support::click_widget(&ctx, "zoom_out", |ctx| draw_editor_frame(ctx, &mut state));
    assert!(
        (state.zoom - 1.0).abs() < 1e-6,
        "Zoom out must invert the zoom step, got {}",
        state.zoom
    );

    state.set_zoom(ZOOM_STEP * ZOOM_STEP);
    crate::test_support::click_widget(&ctx, "zoom_reset", |ctx| draw_editor_frame(ctx, &mut state));
    assert_eq!(state.zoom, 1.0, "the percentage button must reset to 100%");

    crate::test_support::click_widget(&ctx, "fit", |ctx| draw_editor_frame(ctx, &mut state));
    let canvas = crate::test_support::widget_rect("canvas").expect("the canvas is recorded");
    let expected = ViewportTransform::fit_zoom([400, 300], [canvas.width(), canvas.height()], 2.0);
    assert!(
        (state.zoom - expected).abs() < 1e-6,
        "Fit must use the canvas size: zoom {} expected {expected}",
        state.zoom
    );
    assert_eq!(state.pan, [0.0, 0.0]);

    let action =
        crate::test_support::click_widget(&ctx, "save", |ctx| draw_editor_frame(ctx, &mut state));
    assert_eq!(action, EditorAction::Save);
    let action =
        crate::test_support::click_widget(&ctx, "copy", |ctx| draw_editor_frame(ctx, &mut state));
    assert_eq!(action, EditorAction::Copy);

    state
        .document
        .apply(EditCommand::Resize(ResizeSpec {
            width: 200,
            height: 150,
        }))
        .expect("the resize is applied");
    let texts = crate::test_support::frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert!(
        texts.iter().any(|text| text == "200 × 150 px"),
        "the footer must reflect the edited image dimensions: {texts:?}"
    );
}

#[test]
fn test_zoom_readout_shows_a_zoom_below_ten_percent() {
    let ctx = editor_context();
    let mut state = test_state(400, 300);
    state.zoom = 0.04;

    let texts = crate::test_support::frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert!(
        texts.iter().any(|text| text == "4%"),
        "the zoom readout must show a sub-10% zoom: {texts:?}"
    );
}
