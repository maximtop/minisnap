use std::cell::RefCell;

use minisnap_core::document::Annotation;

use super::super::surface::create_egui_context;
use super::super::test_helpers::{
    content_name, editor_state, host_key_prompt, onboarding_window_state, prefs_state,
    run_window_frame,
};
use super::*;
use crate::document_texture::EditorTextures;
use crate::editor_state::COLOR_SWATCHES;

#[derive(Default)]
struct FakeWindow {
    calls: RefCell<Vec<&'static str>>,
}

impl WindowPresentation for FakeWindow {
    fn set_minimized(&self, minimized: bool) {
        assert!(!minimized, "present_window must restore minimized windows");
        self.calls.borrow_mut().push("unminimize");
    }

    fn focus_window(&self) {
        self.calls.borrow_mut().push("focus");
    }

    fn request_redraw(&self) {
        self.calls.borrow_mut().push("redraw");
    }
}

fn editor_editing_label(ctx: &egui::Context, text: &str) -> WindowContent {
    let mut state = editor_state(200, 150);
    state.document.annotations.push(Annotation::Text {
        position: [40.0, 50.0],
        content: text.to_string(),
        color: [0, 0, 0, 255],
        font_size: 24.0,
        rotation_radians: 0.0,
    });
    assert!(state.begin_text_edit(0));
    let mut content = WindowContent::Editor(Box::new(state));
    run_window_frame(ctx, &mut content, Vec::new());
    content
}

#[test]
fn test_closing_editor_preserves_queued_text_and_ime_commit() {
    for (composing, expected) in [(false, "labelx"), (true, "label你")] {
        let ctx =
            create_egui_context(ThemeSetting::System).expect("the editor context initializes");
        let mut content = editor_editing_label(&ctx, "label");
        let pending = if composing {
            run_window_frame(
                &ctx,
                &mut content,
                vec![
                    egui::Event::Ime(egui::ImeEvent::Enabled),
                    egui::Event::Ime(egui::ImeEvent::Preedit("ni".to_string())),
                ],
            );
            vec![
                egui::Event::Ime(egui::ImeEvent::Commit("你".to_string())),
                egui::Event::Ime(egui::ImeEvent::Disabled),
                egui::Event::WindowFocused(false),
            ]
        } else {
            vec![egui::Event::Text("x".to_string())]
        };
        let WindowContent::Editor(state) = content else {
            panic!("the window still contains the editor");
        };
        let input = egui::RawInput {
            events: pending,
            focused: !composing,
            ..Default::default()
        };

        let (document, changes, output) =
            editor_document_on_close(*state, &ctx, || Some(input), 2.0, UploadDestination::Sftp);
        assert!(output.is_some(), "the queued input runs a close pass");
        let reopened = EditorState::new(document, changes);
        let [Annotation::Text { content, .. }] = reopened.document.annotations.as_slice() else {
            panic!("the reopened document contains one label");
        };
        assert_eq!(content, expected);
        assert!(!reopened.document.can_undo());
    }
}

#[test]
fn test_closing_editor_with_queued_cut_copies_the_removed_text() {
    let ctx = create_egui_context(ThemeSetting::System).expect("the editor context initializes");
    let WindowContent::Editor(state) = editor_editing_label(&ctx, "labelx") else {
        panic!("the window still contains the editor");
    };
    let input = egui::RawInput {
        events: vec![
            egui::Event::Key {
                key: egui::Key::ArrowLeft,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::SHIFT,
            },
            egui::Event::Cut,
        ],
        ..Default::default()
    };

    let (document, changes, output) =
        editor_document_on_close(*state, &ctx, || Some(input), 2.0, UploadDestination::Sftp);
    let reopened = EditorState::new(document, changes);
    let [Annotation::Text { content, .. }] = reopened.document.annotations.as_slice() else {
        panic!("the reopened document contains one label");
    };
    assert_eq!(content, "label");
    let output = output.expect("the close pass returns its clipboard request");
    assert!(
        output.commands.iter().any(|command| matches!(
            command,
            egui::OutputCommand::CopyText(text) if text == "x"
        )),
        "the selected text must be copied"
    );
}

#[test]
fn test_closing_editor_remembers_a_swatch_chosen_in_the_final_frame() {
    let ctx = create_egui_context(ThemeSetting::System).expect("the editor context initializes");
    let mut content = editor_editing_label(&ctx, "label");
    run_window_frame(&ctx, &mut content, Vec::new());
    let swatch = crate::test_support::widget_rect("swatch_blue")
        .expect("the blue swatch is recorded")
        .center();
    run_window_frame(&ctx, &mut content, vec![egui::Event::PointerMoved(swatch)]);
    let WindowContent::Editor(state) = content else {
        panic!("the window still contains the editor");
    };
    let [width, height] = crate::test_support::HEADLESS_SCREEN;
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(width, height),
        )),
        events: vec![
            crate::test_support::pointer_button(swatch, egui::PointerButton::Primary, true),
            crate::test_support::pointer_button(swatch, egui::PointerButton::Primary, false),
        ],
        ..Default::default()
    };

    let (document, changes, output) =
        editor_document_on_close(*state, &ctx, || Some(input), 2.0, UploadDestination::Sftp);
    assert!(output.is_some());
    let reopened = EditorState::new(document, changes);
    let [Annotation::Text { color, .. }] = reopened.document.annotations.as_slice() else {
        panic!("the reopened document contains the edited label");
    };
    let blue = COLOR_SWATCHES
        .iter()
        .find_map(|(name, color)| (*name == "Blue").then_some(*color))
        .expect("the blue swatch exists");
    assert_eq!(*color, blue, "the queued swatch changes the label");
    assert_eq!(
        reopened.active_color, *color,
        "the next editor uses the same color"
    );
}

#[test]
fn test_closing_editor_drops_an_uncommitted_size_preview() {
    let ctx = create_egui_context(ThemeSetting::System).expect("the editor context initializes");
    let WindowContent::Editor(mut state) = editor_editing_label(&ctx, "label") else {
        panic!("the window still contains the editor");
    };
    let original_size = state.font_size;
    state.preview_font_size(original_size + 12.0);
    assert!(matches!(
        state.active_draft,
        Some(ActiveDraft::SizeEdit { .. })
    ));

    let (document, changes, output) = editor_document_on_close(
        *state,
        &ctx,
        || panic!("only a pending text draft needs to take input"),
        2.0,
        UploadDestination::Sftp,
    );
    assert!(output.is_none());
    let reopened = EditorState::new(document, changes);
    assert_eq!(reopened.font_size, original_size);
}

#[test]
fn test_closing_editor_without_text_draft_leaves_input_unprocessed() {
    let ctx = create_egui_context(ThemeSetting::System).expect("the editor context initializes");
    let (document, _, output) = editor_document_on_close(
        editor_state(200, 150),
        &ctx,
        || panic!("only a pending text draft needs to take input"),
        2.0,
        UploadDestination::Sftp,
    );
    assert!(document.annotations.is_empty());
    assert!(output.is_none());
}

fn panel_state() -> crate::recording_panel_state::PanelState {
    crate::recording_panel_state::PanelState::new(std::time::Instant::now())
}

/// A recording panel content with a recording that started now.
fn panel_content() -> WindowContent {
    WindowContent::RecordingPanel(Box::new(panel_state()))
}

#[test]
fn test_new_editor_fits_a_large_capture_to_its_canvas() {
    let size = [
        crate::editor_window::DEFAULT_EDITOR_WINDOW_WIDTH,
        crate::editor_window::DEFAULT_EDITOR_WINDOW_HEIGHT,
    ];
    let ctx = egui::Context::default();
    crate::editor_ui::configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = editor_state(2000, 1500);
    let mut draw = |ctx: &egui::Context| {
        let _ = crate::editor_ui::draw_editor_ui(
            ctx,
            &mut state,
            &EditorTextures::placeholder(egui::TextureId::Managed(0)),
            1.0,
            UploadDestination::Sftp,
        );
    };
    crate::test_support::run_frame_with_screen(&ctx, size, Vec::new(), &mut draw);
    crate::test_support::run_frame_with_screen(&ctx, size, Vec::new(), &mut draw);

    let canvas = crate::test_support::widget_rect("canvas").expect("the canvas is recorded");
    let image = crate::test_support::widget_rect("image").expect("the image is recorded");
    assert!(
        state.zoom < 1.0,
        "a capture larger than the canvas must open fitted, got {}",
        state.zoom
    );
    assert_eq!(
        state.pan,
        [0.0, 0.0],
        "a fitted capture must open without a pan offset"
    );
    assert!(
        canvas.contains_rect(image),
        "the fitted image {image:?} must stay inside the canvas {canvas:?}"
    );
}

#[test]
fn test_new_editor_keeps_a_small_capture_at_full_zoom() {
    let size = [
        crate::editor_window::DEFAULT_EDITOR_WINDOW_WIDTH,
        crate::editor_window::DEFAULT_EDITOR_WINDOW_HEIGHT,
    ];
    for (image_width, image_height, scale_factor) in [(100_u32, 50_u32, 2.0_f32), (200, 100, 1.0)] {
        let ctx = egui::Context::default();
        crate::editor_ui::configure_egui_fonts(&ctx);
        crate::icons::install(&ctx).expect("the embedded icon masks install");
        let mut state = editor_state(image_width, image_height);
        let mut draw = |ctx: &egui::Context| {
            let _ = crate::editor_ui::draw_editor_ui(
                ctx,
                &mut state,
                &EditorTextures::placeholder(egui::TextureId::Managed(0)),
                scale_factor,
                UploadDestination::Sftp,
            );
        };
        crate::test_support::run_frame_with_screen(&ctx, size, Vec::new(), &mut draw);
        crate::test_support::run_frame_with_screen(&ctx, size, Vec::new(), &mut draw);

        let canvas = crate::test_support::widget_rect("canvas").expect("the canvas is recorded");
        let image = crate::test_support::widget_rect("image").expect("the image is recorded");
        assert!(
            (state.zoom - 1.0).abs() < 1e-6,
            "a small capture must open at 100% zoom, got {}",
            state.zoom
        );
        assert_eq!(
            state.pan,
            [0.0, 0.0],
            "a small capture must open without a pan offset"
        );
        assert!(
            canvas.contains_rect(image),
            "at {scale_factor}x the image {image:?} must stay inside the canvas {canvas:?}"
        );
        assert!(
            (image.center().x - canvas.center().x).abs() <= 0.5
                && (image.center().y - canvas.center().y).abs() <= 0.5,
            "at {scale_factor}x the image centre {:?} must sit in the canvas centre {:?}",
            image.center(),
            canvas.center()
        );
    }
}

#[test]
fn test_set_status_reports_no_editor_for_a_closed_window() {
    let mut host = WindowHost::new(UploadDestination::Sftp);

    assert!(
        !host.set_status(WindowId::dummy(), "Saved".to_string(), false),
        "a closed window takes no status"
    );
}

#[test]
fn test_present_window_restores_focuses_and_requests_redraw_in_order() {
    let window = FakeWindow::default();
    present_window(&window);
    assert_eq!(
        *window.calls.borrow(),
        vec!["unminimize", "focus", "redraw"]
    );
}

#[test]
fn test_dock_icon_tracker_reports_only_first_open_and_last_close() {
    let mut tracker = DockIconTracker::default();

    assert_eq!(tracker.update(0), None);
    assert_eq!(tracker.update(1), Some(true));
    assert_eq!(tracker.update(2), None);
    assert_eq!(tracker.update(1), None);
    assert_eq!(tracker.update(0), Some(false));
    assert_eq!(tracker.update(0), None);
}

#[test]
fn test_recording_panel_is_centred_on_the_selected_display() {
    let size = [240.0, 44.0];

    assert_eq!(
        recording_panel_frame([0.0, 0.0, 1440.0, 900.0], size),
        [600.0, 428.0, 240.0, 44.0],
        "the panel is centred on the main display"
    );
    assert_eq!(
        recording_panel_frame([1440.0, 100.0, 1280.0, 800.0], size),
        [1960.0, 478.0, 240.0, 44.0],
        "a display to the right keeps the panel in its AppKit frame"
    );
    assert_eq!(
        recording_panel_frame([0.0, 900.0, 1440.0, 600.0], size),
        [600.0, 1178.0, 240.0, 44.0],
        "a display above the main one keeps the panel in its AppKit points"
    );
    assert_eq!(
        recording_panel_frame([0.0, 0.0, 1512.0, 982.0], size),
        [636.0, 469.0, 240.0, 44.0],
        "a scaled display still centres the panel to the half point"
    );
}

#[test]
fn test_install_context_counts_images_results_and_preferences() {
    let mut unsaved = prefs_state();
    unsaved.filename_template = "changed-%Y".to_string();

    let contents = [
        WindowContent::Editor(Box::new(editor_state(20, 10))),
        WindowContent::Editor(Box::new(editor_state(20, 10))),
        WindowContent::Clip(Box::new(ClipState::new(RecordingExport::default()))),
        WindowContent::Preferences(Box::new(prefs_state())),
        WindowContent::Preferences(Box::new(unsaved)),
        WindowContent::HostKeyPrompt(host_key_prompt()),
        WindowContent::Onboarding(onboarding_window_state()),
        panel_content(),
    ];
    let summary = summarize_contents(contents.iter());

    assert_eq!(summary.editors, 2, "every editor counts");
    assert_eq!(summary.clips, 1, "every result window counts");
    assert!(
        summary.preferences_unsaved,
        "an edited Preferences draft would be lost"
    );
    assert_eq!(
        summary.other_windows, 2,
        "onboarding and the host key prompt are other windows"
    );

    let panel = summarize_contents([panel_content()].iter());
    assert_eq!(
        panel,
        crate::update_state::InstallContext::default(),
        "the recording panel loses nothing and never holds the install back"
    );
}

#[test]
fn test_recording_panel_stays_out_of_the_dock_and_updater_counts() {
    let panel = panel_content();
    assert!(
        !counts_for_dock(&panel),
        "the panel must never show the Dock icon on its own"
    );
    assert!(
        !counts_for_update(&panel),
        "the panel must never hold a verified update back"
    );

    for content in [
        WindowContent::Editor(Box::new(editor_state(20, 10))),
        WindowContent::Preferences(Box::new(prefs_state())),
        WindowContent::HostKeyPrompt(host_key_prompt()),
        WindowContent::Onboarding(onboarding_window_state()),
        WindowContent::Clip(Box::new(ClipState::new(RecordingExport::default()))),
    ] {
        assert!(
            counts_for_dock(&content),
            "{} must show the Dock icon",
            content_name(&content)
        );
        assert!(
            counts_for_update(&content),
            "{} must hold a verified update back",
            content_name(&content)
        );
    }

    let selection = WindowContent::Selection(Box::new(SelectionState::new(
        minisnap_core::recording::ScreenRect {
            x: 0,
            y: 0,
            width: 1440,
            height: 900,
        },
        None,
    )));
    assert!(
        !counts_for_dock(&selection),
        "the area overlay must never show the Dock icon on its own"
    );
    assert!(
        counts_for_update(&selection),
        "the area overlay still holds a verified update back"
    );
}
