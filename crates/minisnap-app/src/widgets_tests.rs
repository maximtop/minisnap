#[cfg(feature = "gdrive")]
use std::cell::Cell;

use super::*;
use crate::icons::{Icon, install};
use crate::test_support::frame_shapes;
use crate::test_support::{
    click_widget, find_text_shape, frame_texts, frame_viewport_commands, record_widget, run_frame,
    text_vertex_colors, widget_rect,
};
#[cfg(feature = "gdrive")]
use egui::Rect;
use egui::Shape;

fn pointer_button(position: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos: position,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::default(),
    }
}

fn wants_start_drag(commands: &[egui::ViewportCommand]) -> bool {
    commands
        .iter()
        .any(|command| matches!(command, egui::ViewportCommand::StartDrag))
}

#[test]
fn test_top_bar_background_drag_requests_window_drag() {
    let ctx = egui::Context::default();
    let mut draw = |ctx: &egui::Context| {
        top_bar(ctx, "test_bar", |ui| {
            let _ = ui.button("One");
        });
    };

    // The bar must be laid out once before a press can hit it.
    frame_viewport_commands(&ctx, Vec::new(), &mut draw);

    let empty_background = egui::pos2(400.0, 20.0);
    let commands = frame_viewport_commands(
        &ctx,
        vec![
            egui::Event::PointerMoved(empty_background),
            pointer_button(empty_background, true),
        ],
        &mut draw,
    );
    assert!(
        !wants_start_drag(&commands),
        "a press alone must not start the window drag: {commands:?}"
    );

    let moved_past_the_threshold = empty_background + egui::vec2(40.0, 20.0);
    let commands = frame_viewport_commands(
        &ctx,
        vec![egui::Event::PointerMoved(moved_past_the_threshold)],
        &mut draw,
    );
    assert!(
        wants_start_drag(&commands),
        "dragging the bar background must ask the window to start dragging: {commands:?}"
    );
}

#[test]
fn test_top_bar_button_click_reaches_the_button_without_window_drag() {
    let ctx = egui::Context::default();
    let mut clicked = false;
    let mut draw = |ctx: &egui::Context| {
        top_bar(ctx, "test_bar", |ui| {
            let response = ui.button("One");
            record_widget("bar_button", &response);
            clicked = response.clicked();
        });
    };

    frame_viewport_commands(&ctx, Vec::new(), &mut draw);
    let center = widget_rect("bar_button")
        .expect("the bar button is recorded")
        .center();

    let commands = frame_viewport_commands(
        &ctx,
        vec![
            egui::Event::PointerMoved(center),
            pointer_button(center, true),
        ],
        &mut draw,
    );
    assert!(
        !wants_start_drag(&commands),
        "pressing the button must not start the window drag: {commands:?}"
    );

    let commands = frame_viewport_commands(&ctx, vec![pointer_button(center, false)], &mut draw);
    assert!(
        !wants_start_drag(&commands),
        "releasing the button must not start the window drag: {commands:?}"
    );
    assert!(clicked, "the click must reach the button in the bar");
}

#[test]
fn test_top_bar_content_starts_after_the_traffic_lights() {
    let ctx = egui::Context::default();
    let mut draw = |ctx: &egui::Context| {
        top_bar(ctx, "test_bar", |ui| {
            let response = ui.label("First");
            record_widget("bar_first", &response);
        });
    };

    frame_viewport_commands(&ctx, Vec::new(), &mut draw);

    let first = widget_rect("bar_first").expect("the first bar widget is recorded");
    assert!(
        first.left() >= theme::TRAFFIC_LIGHTS_INSET,
        "bar content must start after the traffic lights at {}: {first:?}",
        theme::TRAFFIC_LIGHTS_INSET
    );
}

#[test]
fn test_top_bar_drag_that_starts_on_a_button_does_not_drag_the_window() {
    let ctx = egui::Context::default();
    let mut draw = |ctx: &egui::Context| {
        top_bar(ctx, "test_bar", |ui| {
            let response = ui.button("One");
            record_widget("bar_button", &response);
        });
    };

    frame_viewport_commands(&ctx, Vec::new(), &mut draw);
    let button = widget_rect("bar_button").expect("the bar button is recorded");
    let press = egui::pos2(button.left() + 1.0, button.center().y);
    let moved = press + egui::vec2(40.0, 0.0);
    assert!(
        moved.x > button.right() && moved.y < theme::BAR_HEIGHT,
        "the move must end outside the button but still over the bar: {button:?} -> {moved:?}"
    );

    let commands = frame_viewport_commands(
        &ctx,
        vec![
            egui::Event::PointerMoved(press),
            pointer_button(press, true),
        ],
        &mut draw,
    );
    assert!(
        !wants_start_drag(&commands),
        "pressing the button must not drag the window: {commands:?}"
    );

    for step in [moved, moved + egui::vec2(20.0, 0.0)] {
        let commands =
            frame_viewport_commands(&ctx, vec![egui::Event::PointerMoved(step)], &mut draw);
        assert!(
            !wants_start_drag(&commands),
            "a drag that starts on the button must not move the window: {commands:?}"
        );
    }
}

#[test]
fn test_top_bar_press_and_move_in_one_frame_on_the_background_drags_the_window() {
    let ctx = egui::Context::default();
    let mut draw = |ctx: &egui::Context| {
        top_bar(ctx, "test_bar", |ui| {
            let response = ui.button("One");
            record_widget("bar_button", &response);
        });
    };

    frame_viewport_commands(&ctx, Vec::new(), &mut draw);

    let background = egui::pos2(400.0, 20.0);
    let moved = background + egui::vec2(40.0, 20.0);
    let commands = frame_viewport_commands(
        &ctx,
        vec![
            egui::Event::PointerMoved(background),
            pointer_button(background, true),
            egui::Event::PointerMoved(moved),
        ],
        &mut draw,
    );
    assert!(
        wants_start_drag(&commands),
        "a press and move in one frame on the bar background must move the window: {commands:?}"
    );
}

#[test]
fn test_top_bar_press_and_move_in_one_frame_on_a_button_stays_in_the_window() {
    let ctx = egui::Context::default();
    let mut draw = |ctx: &egui::Context| {
        top_bar(ctx, "test_bar", |ui| {
            let response = ui.button("One");
            record_widget("bar_button", &response);
        });
    };

    frame_viewport_commands(&ctx, Vec::new(), &mut draw);

    let button = widget_rect("bar_button").expect("the bar button is recorded");
    let press = button.center();
    let moved = press + egui::vec2(40.0, 0.0);
    let commands = frame_viewport_commands(
        &ctx,
        vec![
            egui::Event::PointerMoved(press),
            pointer_button(press, true),
            egui::Event::PointerMoved(moved),
        ],
        &mut draw,
    );
    assert!(
        !wants_start_drag(&commands),
        "a press and move in one frame on a button must not move the window: {commands:?}"
    );
}

#[test]
fn test_top_bar_press_on_a_foreground_area_stays_in_the_window() {
    let ctx = egui::Context::default();
    let mut draw = |ctx: &egui::Context| {
        top_bar(ctx, "test_bar", |ui| {
            let response = ui.button("One");
            record_widget("bar_button", &response);
        });
        egui::Area::new(egui::Id::new("foreground_area"))
            .order(egui::Order::Foreground)
            .fixed_pos(egui::pos2(360.0, 5.0))
            .show(ctx, |ui| {
                let response = ui.button("Foreground");
                record_widget("foreground_button", &response);
            });
    };

    frame_viewport_commands(&ctx, Vec::new(), &mut draw);
    let press = widget_rect("foreground_button")
        .expect("the foreground button is recorded")
        .center();
    assert!(
        press.y < theme::BAR_HEIGHT,
        "the foreground button must overlap the bar: {press:?}"
    );
    let moved = press + egui::vec2(40.0, 0.0);
    let commands = frame_viewport_commands(
        &ctx,
        vec![
            egui::Event::PointerMoved(press),
            pointer_button(press, true),
            egui::Event::PointerMoved(moved),
        ],
        &mut draw,
    );
    assert!(
        !wants_start_drag(&commands),
        "a press on a foreground area must not move the window: {commands:?}"
    );
}

#[test]
fn test_top_bar_drag_that_starts_between_two_controls_drags_the_window() {
    let ctx = egui::Context::default();
    let mut draw = |ctx: &egui::Context| {
        top_bar(ctx, "test_bar", |ui| {
            let first = ui.button("One");
            record_widget("bar_first_button", &first);
            let second = ui.button("Two");
            record_widget("bar_second_button", &second);
        });
    };

    frame_viewport_commands(&ctx, Vec::new(), &mut draw);
    let first = widget_rect("bar_first_button").expect("the first bar button is recorded");
    let second = widget_rect("bar_second_button").expect("the second bar button is recorded");
    let gap = egui::pos2((first.right() + second.left()) / 2.0, first.center().y);
    assert!(
        gap.x > first.right() && gap.x < second.left() && gap.y < theme::BAR_HEIGHT,
        "the press must land in the gap between the buttons, inside the bar: {gap:?}"
    );

    let commands = frame_viewport_commands(
        &ctx,
        vec![egui::Event::PointerMoved(gap), pointer_button(gap, true)],
        &mut draw,
    );
    assert!(
        !wants_start_drag(&commands),
        "a press in the gap alone must not start the window drag: {commands:?}"
    );

    let moved = gap + egui::vec2(40.0, 0.0);
    let commands = frame_viewport_commands(&ctx, vec![egui::Event::PointerMoved(moved)], &mut draw);
    assert!(
        wants_start_drag(&commands),
        "dragging from the gap between two controls must move the window: {commands:?}"
    );
}

#[test]
fn test_top_bar_wrapped_rows_start_at_the_bar_padding() {
    const LABELS: [&str; 24] = [
        "W01", "W02", "W03", "W04", "W05", "W06", "W07", "W08", "W09", "W10", "W11", "W12", "W13",
        "W14", "W15", "W16", "W17", "W18", "W19", "W20", "W21", "W22", "W23", "W24",
    ];

    let ctx = egui::Context::default();
    let mut draw = |ctx: &egui::Context| {
        top_bar(ctx, "test_bar", |ui| {
            for label in LABELS {
                let response = ui.button(label);
                record_widget(label, &response);
            }
        });
    };

    frame_viewport_commands(&ctx, Vec::new(), &mut draw);
    frame_viewport_commands(&ctx, Vec::new(), &mut draw);

    let rects: Vec<egui::Rect> = LABELS
        .iter()
        .map(|label| {
            widget_rect(label).unwrap_or_else(|| panic!("the `{label}` button is recorded"))
        })
        .collect();

    let first_top = rects[0].top();
    let mut first_row = rects
        .iter()
        .copied()
        .filter(|rect| (rect.top() - first_top).abs() < 0.5);
    let second_row: Vec<egui::Rect> = rects
        .iter()
        .copied()
        .filter(|rect| (rect.top() - first_top).abs() >= 0.5)
        .collect();

    let first = first_row.next().expect("the first row has a widget");
    assert!(
        first.left() >= theme::TRAFFIC_LIGHTS_INSET,
        "the first row must start after the traffic lights at {}: {first:?}",
        theme::TRAFFIC_LIGHTS_INSET
    );

    let second = second_row
        .iter()
        .copied()
        .min_by(|left, right| left.left().total_cmp(&right.left()))
        .expect("the buttons must wrap onto a second row");
    assert!(
        (second.left() - theme::SPACE_MD).abs() < 0.5,
        "the second row must start at the bar padding {}: {second:?}",
        theme::SPACE_MD
    );
}

#[test]
fn test_icon_button_reports_a_click() {
    let ctx = egui::Context::default();
    install(&ctx).expect("the embedded icon masks install");
    let mut clicked = false;
    let mut draw = |ctx: &egui::Context| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let response = icon_button(ui, Icon::Undo, "Undo  ⌘Z", false);
            record_widget("icon_button", &response);
            clicked = response.clicked();
        });
    };

    click_widget(&ctx, "icon_button", &mut draw);

    assert!(clicked, "a click on the icon button must report a click");
}

#[test]
fn test_icon_button_shows_its_tooltip_on_hover() {
    let ctx = egui::Context::default();
    install(&ctx).expect("the embedded icon masks install");
    ctx.style_mut(|style| {
        style.interaction.tooltip_delay = 0.0;
        style.interaction.show_tooltips_only_when_still = false;
    });
    let mut draw = |ctx: &egui::Context| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let response = icon_button(ui, Icon::Undo, "Undo  ⌘Z", false);
            record_widget("icon_button", &response);
        });
    };

    run_frame(&ctx, Vec::new(), &mut draw);
    let center = widget_rect("icon_button")
        .expect("the icon button is recorded")
        .center();
    run_frame(&ctx, vec![egui::Event::PointerMoved(center)], &mut draw);

    let texts = frame_texts(&ctx, Vec::new(), &mut draw);

    assert!(
        texts.iter().any(|text| text == "Undo  ⌘Z"),
        "hovering the icon button must show its tooltip: {texts:?}"
    );
}

#[test]
fn test_button_reports_a_click_for_every_kind() {
    for kind in [ButtonKind::Default, ButtonKind::Primary] {
        let ctx = egui::Context::default();
        let mut clicked = false;
        let mut draw = |ctx: &egui::Context| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let response = button(ui, kind, "Save");
                record_widget("button", &response);
                clicked = response.clicked();
            });
        };

        click_widget(&ctx, "button", &mut draw);

        assert!(clicked, "a click on a {kind:?} button must report a click");
    }
}

#[test]
fn test_button_inside_a_disabled_ui_ignores_clicks() {
    let ctx = egui::Context::default();
    let mut clicked = false;
    let mut draw = |ctx: &egui::Context| {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_enabled_ui(false, |ui| {
                let response = button(ui, ButtonKind::Default, "Save");
                record_widget("button", &response);
                clicked = response.clicked();
            });
        });
    };

    click_widget(&ctx, "button", &mut draw);

    assert!(!clicked, "a button in a disabled UI must ignore clicks");
}

#[test]
fn test_swatch_reports_a_click() {
    let ctx = egui::Context::default();
    let mut clicked = false;
    let mut draw = |ctx: &egui::Context| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let response = swatch(ui, egui::Color32::from_rgb(229, 57, 53), false, "Red");
            record_widget("swatch", &response);
            clicked = response.clicked();
        });
    };

    click_widget(&ctx, "swatch", &mut draw);

    assert!(clicked, "a click on the swatch circle must report a click");
}

#[test]
fn test_status_pill_draws_its_text_as_one_run() {
    for (kind, text) in [
        (PillKind::Neutral, "Not connected"),
        (PillKind::Success, "Connected"),
        (PillKind::Danger, "Upload failed"),
        (PillKind::Busy, "Testing connection..."),
    ] {
        let ctx = egui::Context::default();
        let texts = frame_texts(&ctx, Vec::new(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = status_pill(ui, kind, text);
            });
        });

        assert!(
            texts.iter().any(|drawn| drawn == text),
            "the {kind:?} pill must draw `{text}` as one run: {texts:?}"
        );
    }
}

#[test]
fn test_segment_reports_a_click_and_draws_its_label() {
    let ctx = egui::Context::default();
    let mut clicked = false;
    let mut draw = |ctx: &egui::Context| {
        egui::CentralPanel::default().show(ctx, |ui| {
            segmented_group(ui, |ui| {
                let response = segment(ui, true, "System");
                record_widget("segment", &response);
                clicked = response.clicked();
            });
        });
    };

    click_widget(&ctx, "segment", &mut draw);
    assert!(clicked, "a click on a segment must report a click");

    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            segmented_group(ui, |ui| {
                let _ = segment(ui, true, "System");
            });
        });
    });
    assert!(
        texts.iter().any(|text| text == "System"),
        "the segment must draw its label: {texts:?}"
    );
}

#[cfg(feature = "gdrive")]
fn mesh_rects(shape: &Shape, rects: &mut Vec<Rect>) {
    match shape {
        Shape::Mesh(mesh) => {
            if let Some(first) = mesh.vertices.first() {
                let mut rect = Rect::from_min_max(first.pos, first.pos);
                for vertex in &mesh.vertices {
                    rect.extend_with(vertex.pos);
                }
                rects.push(rect);
            }
        }
        Shape::Vec(shapes) => {
            for shape in shapes {
                mesh_rects(shape, rects);
            }
        }
        _ => {}
    }
}

#[test]
fn test_icon_text_button_primary_fill_centres_content_without_a_shortcut() {
    let ctx = egui::Context::default();
    install(&ctx).expect("the embedded icon masks install");
    let mut draw = |ctx: &egui::Context| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let response = icon_text_button(
                ui,
                ButtonKind::Primary,
                Icon::Upload,
                "Upload to SFTP",
                "",
                168.0,
            );
            record_widget("primary_upload", &response);
        });
    };

    let shapes = frame_shapes(&ctx, Vec::new(), &mut draw);
    let button = widget_rect("primary_upload").expect("the button is recorded");
    let accent = theme::tokens(&ctx).accent_solid;

    fn filled(shapes: &[Shape], center: egui::Pos2, fill: egui::Color32) -> bool {
        shapes.iter().any(|shape| match shape {
            Shape::Rect(rect) => rect.rect.contains(center) && rect.fill == fill,
            Shape::Vec(inner) => filled(inner, center, fill),
            _ => false,
        })
    }
    assert!(
        filled(&shapes, button.center(), accent),
        "the plain Upload button must use the primary accent fill"
    );

    fn mesh_rect(shapes: &[Shape], area: egui::Rect) -> Option<egui::Rect> {
        fn bounds(mesh: &egui::epaint::Mesh) -> Option<egui::Rect> {
            let first = mesh.vertices.first()?;
            let mut rect = egui::Rect::from_min_max(first.pos, first.pos);
            for vertex in &mesh.vertices {
                rect.extend_with(vertex.pos);
            }
            Some(rect)
        }
        shapes.iter().find_map(|shape| match shape {
            Shape::Mesh(mesh) => bounds(mesh).filter(|rect| area.contains_rect(*rect)),
            Shape::Vec(inner) => mesh_rect(inner, area),
            _ => None,
        })
    }
    fn text_rect(shapes: &[Shape], text: &str) -> Option<egui::Rect> {
        shapes.iter().find_map(|shape| match shape {
            Shape::Text(shape) if shape.galley.text() == text => {
                Some(egui::Rect::from_min_size(shape.pos, shape.galley.size()))
            }
            Shape::Vec(inner) => text_rect(inner, text),
            _ => None,
        })
    }

    let icon = mesh_rect(&shapes, button).expect("the icon is painted inside the button");
    let label = text_rect(&shapes, "Upload to SFTP").expect("the label is painted");
    let content_center = (icon.left() + label.right()) / 2.0;
    assert!(
        (content_center - button.center().x).abs() <= 1.0,
        "an icon and label without a shortcut must be centred: \
         button {:?}, content {:?}..{:?}",
        button,
        icon.left(),
        label.right()
    );
}

#[cfg(feature = "gdrive")]
#[test]
fn test_split_button_keeps_activation_and_menu_hits_separate() {
    let ctx = egui::Context::default();
    install(&ctx).expect("the embedded icon masks install");
    let enabled = Cell::new(true);
    let activated = Cell::new(false);
    let menu_activated = Cell::new(false);
    let mut draw = |ctx: &egui::Context| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let (upload, upload_menu) = split_button(
                ui,
                "Upload to SFTP",
                195.0,
                enabled.get(),
                Icon::Upload,
                "upload",
            );
            record_widget("upload", &upload);
            record_widget("upload_menu", &upload_menu);
            activated.set(upload.clicked());
            menu_activated.set(upload_menu.clicked());
        });
    };

    click_widget(&ctx, "upload", &mut draw);
    assert!(activated.get(), "a click on the main half must activate it");
    assert!(
        !menu_activated.get(),
        "a click on the main half must not open the menu"
    );

    click_widget(&ctx, "upload_menu", &mut draw);
    assert!(
        !activated.get(),
        "a click on the menu half must not activate the upload"
    );
    assert!(
        menu_activated.get(),
        "a click on the menu half must activate it"
    );

    enabled.set(false);
    activated.set(false);
    menu_activated.set(false);
    click_widget(&ctx, "upload", &mut draw);
    assert!(
        !activated.get(),
        "a disabled split button must ignore a click on its main half"
    );
    click_widget(&ctx, "upload_menu", &mut draw);
    assert!(
        !menu_activated.get(),
        "a disabled split button must ignore a click on its menu half"
    );
}

#[cfg(feature = "gdrive")]
#[test]
fn test_checked_menu_row_reports_activation_and_displays_its_checked_state() {
    let ctx = egui::Context::default();
    install(&ctx).expect("the embedded icon masks install");
    let checked = Cell::new(false);
    let activations = Cell::new(0_u32);
    let mut draw = |ctx: &egui::Context| {
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                let response = checked_menu_row(ui, "SFTP", checked.get());
                record_widget("destination_sftp", &response);
                if response.clicked() {
                    activations.set(activations.get() + 1);
                    checked.set(!checked.get());
                }
            });
        });
    };

    click_widget(&ctx, "destination_sftp", &mut draw);
    assert_eq!(activations.get(), 1, "one click must report one activation");
    assert!(checked.get(), "the first click must check the row");

    click_widget(&ctx, "destination_sftp", &mut draw);
    assert_eq!(
        activations.get(),
        2,
        "a second click must report one activation"
    );
    assert!(!checked.get(), "the second click must uncheck the row");

    checked.set(true);
    let shapes = frame_shapes(&ctx, Vec::new(), &mut draw);
    let row = widget_rect("destination_sftp").expect("the row is recorded");
    let mut rects = Vec::new();
    for shape in &shapes {
        mesh_rects(shape, &mut rects);
    }
    let slot_left = row.left() + MENU_ROW_PADDING;
    let slot = Rect::from_min_size(
        egui::pos2(slot_left, row.center().y - MENU_ROW_CHECK_SLOT / 2.0),
        egui::vec2(MENU_ROW_CHECK_SLOT, MENU_ROW_CHECK_SLOT),
    );
    assert_eq!(rects.len(), 1, "a checked row paints one check icon");
    assert!(
        slot.contains_rect(rects[0]),
        "the check must stay in its reserved slot {slot:?}, got {:?}",
        rects[0]
    );

    checked.set(false);
    let shapes = frame_shapes(&ctx, Vec::new(), &mut draw);
    let mut rects = Vec::new();
    for shape in &shapes {
        mesh_rects(shape, &mut rects);
    }
    assert!(
        rects.is_empty(),
        "an unchecked row paints no check icon: {rects:?}"
    );
}

#[test]
fn test_shared_chip_preserves_token_geometry_and_caller_spacing() {
    let ctx = egui::Context::default();
    let label = "{date}";

    let mut draw = |ctx: &egui::Context| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let token = token_chip(ui, label, "Insert the date");
            record_widget("token_chip", &token);
        });
    };
    run_frame(&ctx, Vec::new(), &mut draw);

    let token = widget_rect("token_chip").expect("the token chip is recorded");
    let text_width = ctx.fonts(|fonts| {
        fonts
            .layout_no_wrap(
                label.to_owned(),
                egui::FontId::monospace(CHIP_FONT_SIZE),
                egui::Color32::WHITE,
            )
            .size()
            .x
    });
    let expected = egui::vec2(text_width + 2.0 * CHIP_SIDE_PADDING, CHIP_HEIGHT);
    assert!(
        (token.width() - expected.x).abs() <= 0.5 && (token.height() - expected.y).abs() <= 0.5,
        "the token chip {token:?} must match its design size {expected:?}"
    );

    const CALLER_GAP: f32 = 6.0;
    let mut draw = |ctx: &egui::Context| {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = CALLER_GAP;
                let first = chip(ui, "50%");
                record_widget("first_chip", &first);
                let second = chip(ui, "75%");
                record_widget("second_chip", &second);
            });
        });
    };
    run_frame(&ctx, Vec::new(), &mut draw);

    let first = widget_rect("first_chip").expect("the first chip is recorded");
    let second = widget_rect("second_chip").expect("the second chip is recorded");
    let gap = second.left() - first.right();
    assert!(
        (gap - CALLER_GAP).abs() <= 0.5,
        "two shared chips must keep the caller's {CALLER_GAP} pt gap, got {gap}"
    );

    let mut draw = |ctx: &egui::Context| {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = CALLER_GAP;
                let first = token_chip(ui, "{date}", "Insert the date");
                record_widget("first_token", &first);
                let second = token_chip(ui, "{time}", "Insert the time");
                record_widget("second_token", &second);
            });
        });
    };
    run_frame(&ctx, Vec::new(), &mut draw);

    let first = widget_rect("first_token").expect("the first token chip is recorded");
    let second = widget_rect("second_token").expect("the second token chip is recorded");
    let gap = second.left() - first.right();
    assert!(
        (gap - CHIP_GAP).abs() <= 0.5,
        "the token chip must keep its own {CHIP_GAP} pt gap, got {gap}"
    );
}

#[test]
fn test_top_bar_with_one_row_of_controls_is_bar_height_tall() {
    let ctx = egui::Context::default();
    let mut draw = |ctx: &egui::Context| {
        top_bar(ctx, "test_bar", |ui| {
            let _ = ui.button("One");
        });
    };

    frame_viewport_commands(&ctx, Vec::new(), &mut draw);
    frame_viewport_commands(&ctx, Vec::new(), &mut draw);

    let panel = egui::containers::panel::PanelState::load(&ctx, egui::Id::new("test_bar"))
        .expect("the bar panel is laid out");
    assert!(
        (panel.rect.height() - theme::BAR_HEIGHT).abs() < f32::EPSILON,
        "one row of controls must fill a {} pt bar, got {:?}",
        theme::BAR_HEIGHT,
        panel.rect
    );
}

#[test]
fn test_disabled_buttons_take_only_the_ui_fade() {
    let ctx = egui::Context::default();
    install(&ctx).expect("the icon masks install");

    let shapes = frame_shapes(&ctx, Vec::new(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_enabled_ui(false, |ui| {
                let response =
                    icon_text_button(ui, ButtonKind::Default, Icon::Save, "Save", "", 120.0);
                record_widget("icon_text", &response);
                let response = button_sized(ui, ButtonKind::Default, "Save", 120.0);
                record_widget("plain", &response);
            });
        });
    });

    let painted = |key: &str| {
        let rect = widget_rect(key).expect("the button is recorded");
        let fill = shapes
            .iter()
            .find_map(|shape| match shape {
                Shape::Rect(shape) if shape.rect == rect => Some(shape.fill),
                _ => None,
            })
            .expect("the button paints its fill");
        let label = find_text_shape(&shapes, |text| {
            rect.contains(text.pos) && text.galley.text() == "Save"
        })
        .map(text_vertex_colors)
        .and_then(|colors| colors.first().copied())
        .expect("the button paints its label");
        (fill, label)
    };

    assert_eq!(
        painted("icon_text"),
        painted("plain"),
        "a shared button must leave the disabled fade to its UI"
    );
}
