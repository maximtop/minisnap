use super::*;
use crate::events::ShortcutKind;
use crate::prefs_state::{PrefsSaveOutcome, PrefsState};
use crate::test_support::{
    click_widget_with_screen, find_text_shape, frame_shapes_with_screen, frame_texts_with_screen,
    frame_viewport_commands, pointer_button, press_key, run_frame_with_screen, widget_enabled,
    widget_id, widget_rect,
};

/// Screen height that fits the whole General tab in a `gdrive` build.
const PREFS_SCREEN: [f32; 2] = [900.0, 960.0];

fn run_frame<R>(
    ctx: &egui::Context,
    events: Vec<egui::Event>,
    draw: impl FnMut(&egui::Context) -> R,
) -> R {
    run_frame_with_screen(ctx, PREFS_SCREEN, events, draw)
}

fn click_widget<R>(ctx: &egui::Context, key: &str, draw: impl FnMut(&egui::Context) -> R) -> R {
    click_widget_with_screen(ctx, PREFS_SCREEN, key, draw)
}

fn frame_texts(
    ctx: &egui::Context,
    events: Vec<egui::Event>,
    draw: impl FnMut(&egui::Context),
) -> Vec<String> {
    frame_texts_with_screen(ctx, PREFS_SCREEN, events, draw)
}

fn frame_shapes(
    ctx: &egui::Context,
    events: Vec<egui::Event>,
    draw: impl FnMut(&egui::Context),
) -> Vec<egui::Shape> {
    frame_shapes_with_screen(ctx, PREFS_SCREEN, events, draw)
}
use minisnap_core::config::{
    AppConfig, MemorySecretStore, ThemeSetting, UpdateChannel, UploadDestination,
};
use minisnap_core::upload::{HostKeyDecision, HostKeyStatus};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

fn primary_button(position: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos: position,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::default(),
    }
}

fn key_down(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn key_repeat(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: true,
        modifiers,
    }
}

fn key_up(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: false,
        repeat: false,
        modifiers,
    }
}

fn control_alt() -> egui::Modifiers {
    egui::Modifiers {
        ctrl: true,
        alt: true,
        ..Default::default()
    }
}

/// Text drawn inside `rect` together with the top-left corner of each galley.
fn text_entries_in_rect(shapes: &[egui::Shape], rect: egui::Rect) -> Vec<(String, egui::Pos2)> {
    fn walk(shape: &egui::Shape, rect: egui::Rect, entries: &mut Vec<(String, egui::Pos2)>) {
        match shape {
            egui::Shape::Text(text) => {
                if rect.contains(text.pos) {
                    entries.push((text.galley.text().to_string(), text.pos));
                }
            }
            egui::Shape::Vec(children) => {
                for child in children {
                    walk(child, rect, entries);
                }
            }
            _ => {}
        }
    }

    let mut entries = Vec::new();
    for shape in shapes {
        walk(shape, rect, &mut entries);
    }
    entries
}

/// Keycap fills inside a recorder field.
fn keycap_rects(
    shapes: &[egui::Shape],
    recorder: egui::Rect,
    tokens: &crate::theme::Tokens,
) -> Vec<egui::Rect> {
    fn walk(
        shape: &egui::Shape,
        recorder: egui::Rect,
        tokens: &crate::theme::Tokens,
        rects: &mut Vec<egui::Rect>,
    ) {
        match shape {
            egui::Shape::Rect(rect)
                if recorder.contains_rect(rect.rect) && rect.fill == tokens.control =>
            {
                rects.push(rect.rect);
            }
            egui::Shape::Vec(children) => {
                for child in children {
                    walk(child, recorder, tokens, rects);
                }
            }
            _ => {}
        }
    }

    let mut rects = Vec::new();
    for shape in shapes {
        walk(shape, recorder, tokens, &mut rects);
    }
    rects
}

/// Keycap outlines painted at the given fills.
fn keycap_outlines(
    shapes: &[egui::Shape],
    caps: &[egui::Rect],
    tokens: &crate::theme::Tokens,
) -> Vec<egui::Rect> {
    fn walk(
        shape: &egui::Shape,
        caps: &[egui::Rect],
        tokens: &crate::theme::Tokens,
        rects: &mut Vec<egui::Rect>,
    ) {
        match shape {
            egui::Shape::Rect(rect)
                if caps.contains(&rect.rect) && rect.stroke.color == tokens.border_strong =>
            {
                rects.push(rect.rect);
            }
            egui::Shape::Vec(children) => {
                for child in children {
                    walk(child, caps, tokens, rects);
                }
            }
            _ => {}
        }
    }

    let mut rects = Vec::new();
    for shape in shapes {
        walk(shape, caps, tokens, &mut rects);
    }
    rects
}

/// The fill painted exactly at `rect`, ignoring its outline shape.
fn rect_fill_at(shapes: &[egui::Shape], rect: egui::Rect) -> Option<egui::Color32> {
    fn walk(shape: &egui::Shape, rect: egui::Rect) -> Option<egui::Color32> {
        match shape {
            egui::Shape::Rect(shape)
                if shape.rect == rect && shape.fill != egui::Color32::TRANSPARENT =>
            {
                Some(shape.fill)
            }
            egui::Shape::Vec(children) => children.iter().find_map(|child| walk(child, rect)),
            _ => None,
        }
    }

    shapes.iter().find_map(|shape| walk(shape, rect))
}

/// The full text of an elided galley painted inside `rect`.
fn elided_text_in_rect(shapes: &[egui::Shape], rect: egui::Rect) -> Option<String> {
    fn walk(shape: &egui::Shape, rect: egui::Rect) -> Option<String> {
        match shape {
            egui::Shape::Text(text) if rect.contains(text.pos) && text.galley.elided => {
                Some(text.galley.job.text.clone())
            }
            egui::Shape::Vec(children) => children.iter().find_map(|child| walk(child, rect)),
            _ => None,
        }
    }

    shapes.iter().find_map(|shape| walk(shape, rect))
}

fn prefs_state() -> PrefsState {
    PrefsState::from_config_and_secrets(
        &AppConfig::default(),
        &MemorySecretStore::new(),
        Vec::new(),
        None,
        UpdateChannel::Stable,
    )
}

fn unique_temp_dir(label: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let dir = std::env::temp_dir().join(format!(
        "minisnap-prefs-ui-{label}-{}-{nanos}-{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("temp directory creation succeeds");
    dir
}

fn host_key_state(status: HostKeyStatus) -> HostKeyPromptState {
    let (reply, _receiver) = tokio::sync::oneshot::channel();
    HostKeyPromptState::new(status, reply)
}

/// Focus a recorded widget and type text into it, reporting the frame's action.
fn fill_field(ctx: &egui::Context, state: &mut PrefsState, key: &str, text: &str) -> PrefsAction {
    run_frame(ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, state);
    });
    let id = widget_id(key).unwrap_or_else(|| panic!("no widget named `{key}` was drawn"));
    ctx.memory_mut(|memory| memory.request_focus(id));
    run_frame(ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, state);
    });
    run_frame(ctx, vec![egui::Event::Text(text.to_string())], |ctx| {
        draw_prefs_ui(ctx, state)
    })
}

/// The top-left corner of the galley that draws exactly `text`.
fn text_position(shapes: &[egui::Shape], text: &str) -> Option<egui::Pos2> {
    find_text_shape(shapes, |shape| shape.galley.text() == text).map(|shape| shape.pos)
}

/// Whether hovering the painted text `text` asks for the text cursor.
fn text_hover_uses_text_cursor(ctx: &egui::Context, state: &mut PrefsState, text: &str) -> bool {
    let shapes = frame_shapes(ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, state);
    });
    let position =
        text_position(&shapes, text).unwrap_or_else(|| panic!("`{text}` must be painted"));
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(PREFS_SCREEN[0], PREFS_SCREEN[1]),
        )),
        events: vec![egui::Event::PointerMoved(position + egui::vec2(2.0, 2.0))],
        ..Default::default()
    };
    let output = ctx.run(input, |ctx| {
        let _ = draw_prefs_ui(ctx, state);
    });
    output.platform_output.cursor_icon == egui::CursorIcon::Text
}

/// The smallest painted rectangle that encloses `target` and is larger than it.
fn enclosing_rect(shapes: &[egui::Shape], target: egui::Rect) -> Option<egui::Rect> {
    fn walk(shape: &egui::Shape, target: egui::Rect, best: &mut Option<egui::Rect>) {
        match shape {
            egui::Shape::Rect(rect) if rect.rect.contains_rect(target) && rect.rect != target => {
                if best.is_none_or(|current| rect.rect.area() < current.area()) {
                    *best = Some(rect.rect);
                }
            }
            egui::Shape::Vec(children) => {
                for child in children {
                    walk(child, target, best);
                }
            }
            _ => {}
        }
    }

    let mut best = None;
    for shape in shapes {
        walk(shape, target, &mut best);
    }
    best
}

/// Warm the frame, then focus the filename template field for a key or chip.
fn focus_filename_template(ctx: &egui::Context, state: &mut PrefsState) -> egui::Id {
    run_frame(ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, state);
    });
    let id = widget_id("filename_template_input").expect("the filename field is recorded");
    ctx.memory_mut(|memory| memory.request_focus(id));
    run_frame(ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, state);
    });
    id
}

/// Replace the stored character selection of the filename template field.
fn select_template_chars(ctx: &egui::Context, id: egui::Id, range: egui::text::CCursorRange) {
    let mut edit = egui::TextEdit::load_state(ctx, id).expect("the filename field keeps its state");
    edit.cursor.set_char_range(Some(range));
    egui::TextEdit::store_state(ctx, id, edit);
}

/// The stored character selection of the filename template field.
fn template_selection(ctx: &egui::Context, id: egui::Id) -> Option<egui::text::CCursorRange> {
    egui::TextEdit::load_state(ctx, id)
        .expect("the filename field keeps its state")
        .cursor
        .char_range()
}

#[test]
fn test_draw_prefs_ui_malformed_overwrite_prompt_disables_save_and_defaults_to_cancel() {
    let ctx = egui::Context::default();
    let mut state = prefs_state();
    state.active_tab = PrefsTab::Sftp;
    state.pending_overwrite = Some(ConfigOverwritePrompt::Malformed(
        "could not parse the configuration file".to_string(),
    ));

    run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    for expected in [
        "config.toml could not be read.",
        "could not parse the configuration file",
        "Preferences was opened with default or earlier values.",
    ] {
        assert!(
            texts.iter().any(|text| text.contains(expected)),
            "the malformed prompt must show `{expected}`: {texts:?}"
        );
    }
    for key in ["save", "close", "tab_sftp"] {
        assert_eq!(
            widget_enabled(key),
            Some(false),
            "`{key}` must be disabled while the prompt is open"
        );
    }
    assert!(
        widget_rect("overwrite_reload").is_none(),
        "a malformed file has nothing to reload"
    );
    assert!(
        widget_rect("overwrite_confirm").is_some(),
        "the malformed prompt must offer Overwrite"
    );
    assert!(
        widget_rect("overwrite_cancel").is_some(),
        "the malformed prompt must offer Cancel"
    );

    let action = press_key(&ctx, egui::Key::Enter, |ctx| draw_prefs_ui(ctx, &mut state));
    assert_eq!(
        action,
        PrefsAction::CancelOverwrite,
        "Enter must default to Cancel"
    );

    let action = press_key(&ctx, egui::Key::Escape, |ctx| {
        draw_prefs_ui(ctx, &mut state)
    });
    assert_eq!(
        action,
        PrefsAction::CancelOverwrite,
        "Escape must cancel the prompt"
    );

    let action = click_widget(&ctx, "overwrite_confirm", |ctx| {
        draw_prefs_ui(ctx, &mut state)
    });
    assert_eq!(action, PrefsAction::ConfirmOverwrite);

    let action = click_widget(&ctx, "overwrite_cancel", |ctx| {
        draw_prefs_ui(ctx, &mut state)
    });
    assert_eq!(action, PrefsAction::CancelOverwrite);
}

#[test]
fn test_draw_prefs_ui_repaired_overwrite_prompt_offers_reload_and_confirm() {
    let ctx = egui::Context::default();
    let mut state = prefs_state();
    state.active_tab = PrefsTab::Sftp;
    state.pending_overwrite = Some(ConfigOverwritePrompt::Repaired);

    run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    for expected in [
        "config.toml was repaired on disk after Preferences opened.",
        "Reload to keep the repaired file",
    ] {
        assert!(
            texts.iter().any(|text| text.contains(expected)),
            "the repaired prompt must show `{expected}`: {texts:?}"
        );
    }
    for key in ["save", "close", "tab_sftp"] {
        assert_eq!(
            widget_enabled(key),
            Some(false),
            "`{key}` must be disabled while the prompt is open"
        );
    }
    for key in ["overwrite_reload", "overwrite_confirm", "overwrite_cancel"] {
        assert!(
            widget_rect(key).is_some(),
            "the repaired prompt must show `{key}`"
        );
    }

    let action = press_key(&ctx, egui::Key::Enter, |ctx| draw_prefs_ui(ctx, &mut state));
    assert_eq!(
        action,
        PrefsAction::CancelOverwrite,
        "Enter must default to Cancel"
    );

    let action = click_widget(&ctx, "overwrite_reload", |ctx| {
        draw_prefs_ui(ctx, &mut state)
    });
    assert_eq!(action, PrefsAction::ReloadConfig);

    let action = click_widget(&ctx, "overwrite_confirm", |ctx| {
        draw_prefs_ui(ctx, &mut state)
    });
    assert_eq!(action, PrefsAction::ConfirmOverwrite);
}

#[test]
fn test_draw_prefs_ui_switches_tabs_and_triggers_save_and_test_actions() {
    let ctx = egui::Context::default();
    let mut state = prefs_state();
    assert_eq!(state.active_tab, PrefsTab::GeneralHotkeys);

    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    #[cfg(feature = "gdrive")]
    let tab_labels = ["General", "SFTP", "Google Drive"];
    #[cfg(not(feature = "gdrive"))]
    let tab_labels = ["General", "SFTP"];
    for label in tab_labels {
        assert!(
            texts.iter().any(|text| text == label),
            "the top bar must show the `{label}` tab: {texts:?}"
        );
    }
    assert!(
        texts
            .iter()
            .any(|text| text == "Capture and recording shortcuts"),
        "the General tab must show its content: {texts:?}"
    );
    assert!(
        !texts.iter().any(|text| text == "Server"),
        "the SFTP content must not show on the General tab: {texts:?}"
    );

    click_widget(&ctx, "tab_sftp", |ctx| draw_prefs_ui(ctx, &mut state));
    assert_eq!(state.active_tab, PrefsTab::Sftp);
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert!(
        texts.iter().any(|text| text == "Server"),
        "the SFTP tab must show its content: {texts:?}"
    );
    assert!(
        !texts
            .iter()
            .any(|text| text == "Capture and recording shortcuts"),
        "the General content must not show on the SFTP tab: {texts:?}"
    );

    let action = fill_field(&ctx, &mut state, "sftp_host", "files.example.com");
    assert_ne!(
        action,
        PrefsAction::TestSftp,
        "typing in an SFTP field must not start a connection test"
    );
    let action = click_widget(&ctx, "auth_password", |ctx| draw_prefs_ui(ctx, &mut state));
    assert_eq!(
        action,
        PrefsAction::None,
        "changing the authentication mode must not start a connection test"
    );
    let action = click_widget(&ctx, "tab_general", |ctx| draw_prefs_ui(ctx, &mut state));
    assert_eq!(
        action,
        PrefsAction::None,
        "changing tabs must not start a connection test"
    );
    click_widget(&ctx, "tab_sftp", |ctx| draw_prefs_ui(ctx, &mut state));
    assert_eq!(state.active_tab, PrefsTab::Sftp);

    state.sftp_host.clear();
    let action = click_widget(&ctx, "test_connection", |ctx| {
        draw_prefs_ui(ctx, &mut state)
    });
    assert_eq!(
        action,
        PrefsAction::TestSftp,
        "Test Connection must start a test even with an empty host"
    );

    state.sftp_test_in_progress = true;
    let action = click_widget(&ctx, "test_connection", |ctx| {
        draw_prefs_ui(ctx, &mut state)
    });
    assert_eq!(
        action,
        PrefsAction::None,
        "Test Connection must be disabled while a test runs"
    );
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert!(
        texts.iter().any(|text| text == "Testing connection..."),
        "the tab must show progress while testing: {texts:?}"
    );

    let action = click_widget(&ctx, "save", |ctx| draw_prefs_ui(ctx, &mut state));
    assert_eq!(action, PrefsAction::Save);

    let action = click_widget(&ctx, "close", |ctx| draw_prefs_ui(ctx, &mut state));
    assert_eq!(action, PrefsAction::Close);

    check_drive_tab_switches(&ctx, &mut state);

    click_widget(&ctx, "tab_general", |ctx| draw_prefs_ui(ctx, &mut state));
    assert_eq!(state.active_tab, PrefsTab::GeneralHotkeys);
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert!(
        texts
            .iter()
            .any(|text| text == "Capture and recording shortcuts"),
        "the General tab must show its content again: {texts:?}"
    );
    assert!(
        !texts.iter().any(|text| text == "OAuth client"),
        "the Google Drive content must not show on the General tab: {texts:?}"
    );
}

/// Switch to the Drive tab and check its content; without the feature there is none.
#[cfg(feature = "gdrive")]
fn check_drive_tab_switches(ctx: &egui::Context, state: &mut PrefsState) {
    click_widget(ctx, "tab_gdrive", |ctx| draw_prefs_ui(ctx, state));
    assert_eq!(state.active_tab, PrefsTab::GoogleDrive);
    let texts = frame_texts(ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, state);
    });
    assert!(
        texts.iter().any(|text| text == "OAuth client"),
        "the Google Drive tab must show its content: {texts:?}"
    );
    assert!(
        !texts.iter().any(|text| text == "Server"),
        "the SFTP content must not show on the Google Drive tab: {texts:?}"
    );
}

#[cfg(not(feature = "gdrive"))]
fn check_drive_tab_switches(_ctx: &egui::Context, _state: &mut PrefsState) {}

#[cfg(not(feature = "gdrive"))]
#[test]
fn test_preferences_without_gdrive_hides_the_drive_tab_and_upload_group() {
    let ctx = egui::Context::default();
    let mut state = prefs_state();

    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert!(texts.iter().any(|text| text == "General"), "{texts:?}");
    assert!(texts.iter().any(|text| text == "SFTP"), "{texts:?}");
    assert!(
        !texts.iter().any(|text| text == "Google Drive"),
        "the Drive tab must not appear: {texts:?}"
    );
    assert!(widget_rect("tab_gdrive").is_none());
    assert!(
        widget_rect("upload_group").is_none(),
        "the Default upload group must be gone without the feature"
    );
    assert!(widget_rect("default_upload_sftp").is_none());
    assert!(widget_rect("default_upload_gdrive").is_none());
    assert!(
        !texts.iter().any(|text| text == "Default upload"),
        "the General tab must not offer an upload destination: {texts:?}"
    );
}

#[test]
fn test_tab_group_centers_clear_of_traffic_lights_and_only_background_drags() {
    for width in [600.0_f32, 660.0] {
        let ctx = egui::Context::default();
        let mut state = prefs_state();

        run_frame_with_screen(&ctx, [width, 700.0], Vec::new(), |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        });

        let general = widget_rect("tab_general").expect("the General tab is recorded");
        let sftp = widget_rect("tab_sftp").expect("the SFTP tab is recorded");
        #[cfg(feature = "gdrive")]
        let tabs = [
            general,
            sftp,
            widget_rect("tab_gdrive").expect("the Google Drive tab is recorded"),
        ];
        #[cfg(not(feature = "gdrive"))]
        let tabs = [general, sftp];
        for pair in tabs.windows(2) {
            assert!(
                pair[0].right() <= pair[1].left(),
                "the tabs must stay in one row at {width} pt"
            );
        }

        let midpoint = (tabs[0].left() + tabs[tabs.len() - 1].right()) / 2.0;
        assert!(
            (midpoint - width / 2.0).abs() <= 1.0,
            "the tab group must be centered at {width} pt: midpoint {midpoint}"
        );
        assert!(
            general.left() >= crate::theme::TRAFFIC_LIGHTS_INSET,
            "the first tab must stay clear of the traffic lights at {width} pt: left {}",
            general.left()
        );
    }

    let ctx = egui::Context::default();
    let mut state = prefs_state();
    run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    let sftp = widget_rect("tab_sftp").expect("the SFTP tab is recorded");
    let mut commands = frame_viewport_commands(
        &ctx,
        vec![
            egui::Event::PointerMoved(sftp.center()),
            primary_button(sftp.center(), true),
        ],
        |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        },
    );
    commands.extend(frame_viewport_commands(
        &ctx,
        vec![primary_button(sftp.center(), false)],
        |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        },
    ));
    assert!(
        !commands.contains(&egui::ViewportCommand::StartDrag),
        "a click on a tab must not move the window: {commands:?}"
    );

    let ctx = egui::Context::default();
    let mut state = prefs_state();
    run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    let general = widget_rect("tab_general").expect("the General tab is recorded");
    let start = general.center();
    let past = egui::pos2(general.right() + 60.0, start.y);
    let mut commands = frame_viewport_commands(
        &ctx,
        vec![
            egui::Event::PointerMoved(start),
            primary_button(start, true),
        ],
        |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        },
    );
    for position in [
        egui::pos2(general.right() + 10.0, start.y),
        egui::pos2(general.right() + 30.0, start.y),
        past,
    ] {
        commands.extend(frame_viewport_commands(
            &ctx,
            vec![egui::Event::PointerMoved(position)],
            |ctx| {
                let _ = draw_prefs_ui(ctx, &mut state);
            },
        ));
    }
    commands.extend(frame_viewport_commands(
        &ctx,
        vec![primary_button(past, false)],
        |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        },
    ));
    assert!(
        !commands.contains(&egui::ViewportCommand::StartDrag),
        "a drag that starts on a tab must not move the window: {commands:?}"
    );

    let ctx = egui::Context::default();
    let mut state = prefs_state();
    run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    let empty = egui::pos2(crate::test_support::HEADLESS_SCREEN[0] - 80.0, 23.0);
    let mut commands = frame_viewport_commands(
        &ctx,
        vec![
            egui::Event::PointerMoved(empty),
            primary_button(empty, true),
        ],
        |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        },
    );
    for offset in [30.0_f32, 60.0, 120.0] {
        commands.extend(frame_viewport_commands(
            &ctx,
            vec![egui::Event::PointerMoved(egui::pos2(
                empty.x - offset,
                empty.y,
            ))],
            |ctx| {
                let _ = draw_prefs_ui(ctx, &mut state);
            },
        ));
    }
    assert!(
        commands.contains(&egui::ViewportCommand::StartDrag),
        "a drag from empty bar space must move the window: {commands:?}"
    );
}

#[test]
fn test_draw_prefs_ui_renders_hotkey_warnings_and_masked_secret_fields() {
    let ctx = egui::Context::default();
    let mut state = prefs_state();
    state.hotkey_warnings = vec!["Could not register ⌥⌘5: already taken".to_string()];
    state.sftp_auth_kind = SftpAuthKind::PrivateKeyFile;
    state.sftp_password = "s3cret-password".to_string();
    state.sftp_passphrase = "s3cret-passphrase".to_string();

    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert!(
        texts.iter().any(|text| text.contains("already taken")),
        "the shortcut warning must be visible: {texts:?}"
    );

    click_widget(&ctx, "tab_sftp", |ctx| draw_prefs_ui(ctx, &mut state));
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    for secret in ["s3cret-password", "s3cret-passphrase"] {
        assert!(
            !texts.iter().any(|text| text.contains(secret)),
            "secret fields must be masked: {texts:?}"
        );
    }
    assert!(
        texts.iter().any(|text| text.contains('•')),
        "masked fields must render placeholder characters: {texts:?}"
    );
}

#[test]
fn test_sftp_authentication_switches_rows_without_losing_draft_credentials() {
    let ctx = egui::Context::default();
    crate::editor_ui::configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = prefs_state();

    click_widget(&ctx, "tab_sftp", |ctx| draw_prefs_ui(ctx, &mut state));
    assert_eq!(state.active_tab, PrefsTab::Sftp);
    assert_eq!(
        state.sftp_auth_kind,
        SftpAuthKind::SshAgent,
        "the SFTP tab must start with SSH Agent authentication"
    );
    for key in [
        "sftp_host",
        "sftp_port",
        "sftp_username",
        "sftp_remote_dir",
        "sftp_public_base_url",
    ] {
        assert!(widget_rect(key).is_some(), "SSH Agent must show `{key}`");
    }
    for key in ["sftp_key_path", "sftp_passphrase", "sftp_password"] {
        assert!(widget_rect(key).is_none(), "SSH Agent must hide `{key}`");
    }

    click_widget(&ctx, "auth_private_key", |ctx| {
        draw_prefs_ui(ctx, &mut state)
    });
    assert_eq!(state.sftp_auth_kind, SftpAuthKind::PrivateKeyFile);
    assert!(
        widget_rect("sftp_key_path").is_some(),
        "Private Key must show the key path"
    );
    assert!(
        widget_rect("sftp_passphrase").is_some(),
        "Private Key must show the passphrase"
    );
    assert!(
        widget_rect("sftp_password").is_none(),
        "Private Key must hide the password"
    );

    let _ = fill_field(&ctx, &mut state, "sftp_key_path", "~/.ssh/id_ed25519");
    let _ = fill_field(&ctx, &mut state, "sftp_passphrase", "s3cret-passphrase");
    assert_eq!(state.sftp_key_path, "~/.ssh/id_ed25519");
    assert_eq!(state.sftp_passphrase, "s3cret-passphrase");
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert!(
        !texts.iter().any(|text| text.contains("s3cret-passphrase")),
        "the passphrase must stay masked: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text.contains('•')),
        "the masked passphrase must render placeholder characters: {texts:?}"
    );

    click_widget(&ctx, "auth_password", |ctx| draw_prefs_ui(ctx, &mut state));
    assert_eq!(state.sftp_auth_kind, SftpAuthKind::Password);
    assert!(
        widget_rect("sftp_password").is_some(),
        "Password authentication must show the password"
    );
    assert!(
        widget_rect("sftp_key_path").is_none(),
        "Password authentication must hide the key path"
    );
    assert!(
        widget_rect("sftp_passphrase").is_none(),
        "Password authentication must hide the passphrase"
    );
    let _ = fill_field(&ctx, &mut state, "sftp_password", "s3cret-password");
    assert_eq!(state.sftp_password, "s3cret-password");
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert!(
        !texts.iter().any(|text| text.contains("s3cret-password")),
        "the password must stay masked: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text.contains('•')),
        "the masked password must render placeholder characters: {texts:?}"
    );

    click_widget(&ctx, "auth_private_key", |ctx| {
        draw_prefs_ui(ctx, &mut state)
    });
    assert_eq!(
        state.sftp_key_path, "~/.ssh/id_ed25519",
        "switching back must keep the typed key path"
    );
    assert_eq!(
        state.sftp_passphrase, "s3cret-passphrase",
        "switching back must keep the typed passphrase"
    );
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert!(
        texts.iter().any(|text| text.contains("~/.ssh/id_ed25519")),
        "the restored key path must be visible: {texts:?}"
    );

    let shapes = frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    let host = widget_rect("sftp_host").expect("the host field is recorded");
    let port = widget_rect("sftp_port").expect("the port field is recorded");
    let label = text_position(&shapes, "Host and port").expect("the row label is painted");
    let field_fill = crate::theme::tokens(&ctx).field;
    let port_frame =
        field_frame_rect(&shapes, port, field_fill).expect("the port field frame is painted");
    let port_width = port_frame.width();
    assert!(
        (port_width - 72.0).abs() < 0.5,
        "the port field must be 72 pt wide: {port_width}"
    );
    assert!(
        port.width() < host.width(),
        "the port must be narrower than the host field: host {host:?}, port {port:?}"
    );
    assert!(
        host.right() <= port.left(),
        "the host must sit left of the port: host {host:?}, port {port:?}"
    );
    assert!(
        (host.center().y - port.center().y).abs() < 1.0,
        "the host and port must share one row: host {host:?}, port {port:?}"
    );
    assert!(
        label.x < host.left(),
        "the `Host and port` label must precede both inputs: label {label:?}, host {host:?}"
    );
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    let server = texts
        .iter()
        .position(|text| text == "Server")
        .expect("the Server group is painted");
    let destination = texts
        .iter()
        .position(|text| text == "Destination")
        .expect("the Destination group is painted");
    assert!(
        server < destination,
        "the Server group must precede Destination: {texts:?}"
    );

    run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    let port_id = widget_id("sftp_port").expect("the port field is recorded");
    ctx.memory_mut(|memory| memory.request_focus(port_id));
    let shapes = frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    let port = widget_rect("sftp_port").expect("the port field is recorded");
    let group = widget_rect("server_group").expect("the Server group is recorded");
    let port_frame = field_frame_rect(&shapes, port, field_fill)
        .expect("the focused port field frame is painted");
    let ring = port_frame.expand(crate::theme::FOCUS_RING_GAP);
    let accent = crate::theme::tokens(&ctx).accent;
    assert!(
        find_rect_shape(&shapes, ring, accent),
        "the focused port ring must sit outside the painted frame on every side"
    );
    assert!(
        group.contains_rect(ring.expand(crate::theme::FOCUS_RING_WIDTH)),
        "the port ring must stay inside the Server group: group {group:?}, ring {ring:?}"
    );

    click_widget(&ctx, "auth_ssh_agent", |ctx| draw_prefs_ui(ctx, &mut state));
    assert_eq!(state.sftp_auth_kind, SftpAuthKind::SshAgent);
    for key in ["sftp_key_path", "sftp_passphrase", "sftp_password"] {
        assert!(
            widget_rect(key).is_none(),
            "SSH Agent must hide both secret fields and the key path: `{key}`"
        );
    }
}

#[test]
fn test_prefs_host_click_near_first_glyph_bottom_places_caret_at_first_character() {
    const HOST: &str = "gyp-files.example.com";
    const GLYPH_BOTTOM_INSET: f32 = 1.0;

    let ctx = egui::Context::default();
    crate::editor_ui::configure_egui_fonts(&ctx);
    let mut state = prefs_state();
    state.active_tab = PrefsTab::Sftp;
    state.sftp_host = HOST.to_string();

    let shapes = frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    let id = widget_id("sftp_host").expect("the host field is recorded");
    let text = find_text_shape(&shapes, |shape| shape.galley.text() == HOST)
        .expect("the host value is painted");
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
        |ctx| draw_prefs_ui(ctx, &mut state),
    );
    run_frame(
        &ctx,
        vec![pointer_button(point, egui::PointerButton::Primary, false)],
        |ctx| draw_prefs_ui(ctx, &mut state),
    );

    let caret = egui::TextEdit::load_state(&ctx, id)
        .expect("the host field keeps its state")
        .cursor
        .char_range()
        .expect("the click places the caret");
    assert!(
        caret.primary.index == caret.secondary.index && caret.primary.index <= 1,
        "the click must place the caret at the first character, got {caret:?}"
    );
}

#[test]
fn test_prefs_text_fields_centre_text_and_placeholder_vertically() {
    const ALIGNMENT_TOLERANCE: f32 = 1.0;
    const SIZE_TOLERANCE: f32 = 0.5;

    let ctx = egui::Context::default();
    let mut state = prefs_state();
    state.active_tab = PrefsTab::Sftp;
    state.sftp_host = "files.example.com".to_string();

    let shapes = frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    let field = widget_rect("sftp_host").expect("the host field is recorded");
    let value = find_text_shape(&shapes, |shape| shape.galley.text() == "files.example.com")
        .expect("the host value is painted");
    let value_center = value.pos.y + value.galley.size().y / 2.0;
    let value_offset = (value_center - field.center().y).abs();
    assert!(
        value_offset <= ALIGNMENT_TOLERANCE,
        "the host value must centre vertically in {field:?}: offset {value_offset}"
    );
    assert!(
        (field.height() - crate::theme::CONTROL_HEIGHT).abs() < SIZE_TOLERANCE,
        "the host field must keep the control height: {field:?}"
    );

    state.active_tab = PrefsTab::GeneralHotkeys;
    state.filename_template.clear();
    let shapes = frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    let template = widget_rect("filename_template_input").expect("the filename field is recorded");
    let hint = find_text_shape(&shapes, |shape| {
        shape.galley.text() == minisnap_core::filename::DEFAULT_FILENAME_TEMPLATE
    })
    .expect("the filename placeholder is painted");
    let hint_center = hint.pos.y + hint.galley.size().y / 2.0;
    let hint_offset = (hint_center - template.center().y).abs();
    assert!(
        hint_offset <= ALIGNMENT_TOLERANCE,
        "the filename placeholder must centre vertically in {template:?}: offset {hint_offset}"
    );
}

#[test]
fn test_draw_host_key_dialog_renders_unknown_and_mismatch_with_cancel_default() {
    let fingerprint = "SHA256:C5+QriG3HpI2QV5d0bE9MO9O8hKp+PMTSuY51oVenc8".to_string();

    let ctx = egui::Context::default();
    crate::editor_ui::configure_egui_fonts(&ctx);
    ctx.style_mut(|style| style.animation_time = 0.0);
    let state = host_key_state(HostKeyStatus::Unknown {
        host: "files.example.com".to_string(),
        key_type: "ssh-ed25519".to_string(),
        fingerprint_sha256: fingerprint.clone(),
    });
    run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_host_key_dialog(ctx, &state);
    });
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_host_key_dialog(ctx, &state);
    });
    for expected in ["files.example.com", "ssh-ed25519", fingerprint.as_str()] {
        assert!(
            texts.iter().any(|text| text.contains(expected)),
            "the unknown host dialog must show `{expected}`: {texts:?}"
        );
    }
    assert!(
        ctx.memory(|memory| memory.focused().is_none()),
        "the unknown host prompt must not force an initial focus"
    );
    let decision = press_key(&ctx, egui::Key::Enter, |ctx| {
        draw_host_key_dialog(ctx, &state)
    });
    assert_eq!(
        decision, None,
        "unfocused Enter must not answer the unknown host prompt"
    );

    let decision = click_widget(&ctx, "trust_and_save", |ctx| {
        draw_host_key_dialog(ctx, &state)
    });
    assert_eq!(decision, Some(HostKeyDecision::TrustAndSave));
    let decision = click_widget(&ctx, "cancel", |ctx| draw_host_key_dialog(ctx, &state));
    assert_eq!(decision, Some(HostKeyDecision::Cancel));
    let decision = run_frame(
        &ctx,
        vec![key_down(egui::Key::Escape, egui::Modifiers::default())],
        |ctx| draw_host_key_dialog(ctx, &state),
    );
    assert_eq!(
        decision, None,
        "bare Esc must not answer the unknown host prompt"
    );

    let old_fingerprint = "SHA256:niS1U1bvKhIatf0aPuijyRkeg384U+OZo2npBE/xg/c".to_string();
    let new_fingerprint = "SHA256:85fyYKJ1zE1C55ZcVWFnvz8Giu1JHTWo9bOMjC25a7A".to_string();
    let host = "files.example.com";
    let warning = format!("Warning: the host key of {host} has changed.");

    let ctx = egui::Context::default();
    crate::editor_ui::configure_egui_fonts(&ctx);
    ctx.style_mut(|style| style.animation_time = 0.0);
    let state = host_key_state(HostKeyStatus::Mismatch {
        host: host.to_string(),
        key_type: "ssh-ed25519".to_string(),
        old_fingerprint: old_fingerprint.clone(),
        new_fingerprint: new_fingerprint.clone(),
    });
    run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_host_key_dialog(ctx, &state);
    });
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_host_key_dialog(ctx, &state);
    });
    for expected in [
        warning.as_str(),
        old_fingerprint.as_str(),
        new_fingerprint.as_str(),
    ] {
        assert!(
            texts.iter().any(|text| text.contains(expected)),
            "the changed key dialog must show `{expected}`: {texts:?}"
        );
    }
    let shapes = frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_host_key_dialog(ctx, &state);
    });
    let tokens = crate::theme::tokens(&ctx);
    assert!(
        text_shape_sections_are(&shapes, &warning, tokens.danger),
        "the changed key warning must paint in danger"
    );
    let content_width = widget_rect("host_key_panel")
        .expect("the host key surface is recorded")
        .width()
        - 2.0 * (HOST_KEY_CARD_PADDING + HOST_KEY_CARD_BORDER_WIDTH);
    for fingerprint in [&old_fingerprint, &new_fingerprint] {
        let width = text_shape_width(&shapes, fingerprint)
            .unwrap_or_else(|| panic!("the `{fingerprint}` row is painted"));
        assert!(
            width <= content_width,
            "the fingerprint must wrap inside the card: {width} > {content_width}"
        );
    }
    for key in ["cancel", "replace_key"] {
        let action = widget_rect(key).unwrap_or_else(|| panic!("`{key}` is recorded"));
        assert_eq!(
            rect_fill_at(&shapes, action),
            Some(tokens.control),
            "`{key}` must stay neutral while idle"
        );
    }

    run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_host_key_dialog(ctx, &state);
    });
    run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_host_key_dialog(ctx, &state);
    });
    let decision = press_key(&ctx, egui::Key::Enter, |ctx| {
        draw_host_key_dialog(ctx, &state)
    });
    assert_eq!(
        decision,
        Some(HostKeyDecision::Cancel),
        "Enter must default to Cancel on a changed key"
    );

    let decision = click_widget(&ctx, "cancel", |ctx| draw_host_key_dialog(ctx, &state));
    assert_eq!(decision, Some(HostKeyDecision::Cancel));
    let decision = click_widget(&ctx, "replace_key", |ctx| draw_host_key_dialog(ctx, &state));
    assert_eq!(decision, Some(HostKeyDecision::ReplaceAndContinue));
    let decision = run_frame(
        &ctx,
        vec![key_down(egui::Key::Escape, egui::Modifiers::default())],
        |ctx| draw_host_key_dialog(ctx, &state),
    );
    assert_eq!(
        decision, None,
        "bare Esc must not answer the changed key prompt"
    );

    let ctx = egui::Context::default();
    crate::editor_ui::configure_egui_fonts(&ctx);
    ctx.style_mut(|style| style.animation_time = 0.0);
    let state = host_key_state(HostKeyStatus::Matched);
    run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_host_key_dialog(ctx, &state);
    });
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_host_key_dialog(ctx, &state);
    });
    assert!(
        texts
            .iter()
            .any(|text| text.contains("The server host key matches the saved key.")),
        "the matched dialog must stay informational: {texts:?}"
    );
    for key in ["trust_and_save", "cancel", "replace_key"] {
        assert!(
            widget_rect(key).is_none(),
            "the matched dialog offers no `{key}` button"
        );
    }
}

#[test]
fn test_host_key_prompt_keeps_focused_actions_inside_its_surface() {
    let unknown = HostKeyStatus::Unknown {
        host: "files.example.com".to_string(),
        key_type: "ssh-ed25519".to_string(),
        fingerprint_sha256: "SHA256:C5+QriG3HpI2QV5d0bE9MO9O8hKp+PMTSuY51oVenc8".to_string(),
    };
    let mismatch = HostKeyStatus::Mismatch {
        host: "files.example.com".to_string(),
        key_type: "ssh-ed25519".to_string(),
        old_fingerprint: "SHA256:niS1U1bvKhIatf0aPuijyRkeg384U+OZo2npBE/xg/c".to_string(),
        new_fingerprint: "SHA256:85fyYKJ1zE1C55ZcVWFnvz8Giu1JHTWo9bOMjC25a7A".to_string(),
    };

    for setting in [ThemeSetting::Light, ThemeSetting::Dark] {
        for (status, keys) in [
            (unknown.clone(), ["trust_and_save", "cancel"]),
            (mismatch.clone(), ["cancel", "replace_key"]),
        ] {
            let ctx = egui::Context::default();
            crate::editor_ui::configure_egui_fonts(&ctx);
            crate::icons::install(&ctx).expect("the embedded icon masks install");
            crate::theme::apply(&ctx, setting);
            ctx.style_mut(|style| style.animation_time = 0.0);
            let state = host_key_state(status.clone());

            run_frame(&ctx, Vec::new(), |ctx| {
                let _ = draw_host_key_dialog(ctx, &state);
            });
            run_frame(&ctx, Vec::new(), |ctx| {
                let _ = draw_host_key_dialog(ctx, &state);
            });

            let idle = frame_shapes(&ctx, Vec::new(), |ctx| {
                let _ = draw_host_key_dialog(ctx, &state);
            });
            let tokens = crate::theme::tokens(&ctx);
            match &status {
                HostKeyStatus::Unknown { .. } => {
                    let accept =
                        widget_rect("trust_and_save").expect("the accept button is recorded");
                    assert_eq!(
                        rect_fill_at(&idle, accept),
                        Some(tokens.accent_solid),
                        "the unknown host accept action must keep the primary fill in the \
                         {setting:?} theme"
                    );
                }
                HostKeyStatus::Mismatch { .. } => {
                    for key in ["cancel", "replace_key"] {
                        let action =
                            widget_rect(key).unwrap_or_else(|| panic!("`{key}` is recorded"));
                        assert_eq!(
                            rect_fill_at(&idle, action),
                            Some(tokens.control),
                            "`{key}` must stay neutral while idle in the {setting:?} theme"
                        );
                    }
                }
                HostKeyStatus::Matched => {}
            }

            for key in keys {
                let focus =
                    widget_id(key).unwrap_or_else(|| panic!("the `{key}` button is recorded"));
                ctx.memory_mut(|memory| memory.request_focus(focus));

                let shapes = frame_shapes(&ctx, Vec::new(), |ctx| {
                    let _ = draw_host_key_dialog(ctx, &state);
                });
                let control =
                    widget_rect(key).unwrap_or_else(|| panic!("the `{key}` button is recorded"));
                let ring = control.expand(crate::theme::FOCUS_RING_GAP);
                let accent = crate::theme::tokens(&ctx).accent;
                assert!(
                    find_rect_shape(&shapes, ring, accent),
                    "the focused `{key}` must paint its ring in the {setting:?} theme"
                );
                let panel =
                    widget_rect("host_key_panel").expect("the host key surface is recorded");
                assert!(
                    panel.contains_rect(ring.expand(crate::theme::FOCUS_RING_WIDTH)),
                    "the `{key}` ring must stay inside the host key surface: \
                     panel {panel:?}, ring {ring:?}"
                );
            }
        }
    }
}

#[test]
fn test_draw_general_tab_previews_filename_template() {
    let ctx = egui::Context::default();
    let mut state = prefs_state();
    state.filename_template = "shot one".to_string();

    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });

    assert!(
        texts.iter().any(|text| text == "Preview"),
        "the filename group must label its preview row: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text == "shot-one.png"),
        "the General tab must preview the rendered filename: {texts:?}"
    );

    let mut typed = prefs_state();
    typed.filename_template = "%y".to_string();
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut typed);
    });
    let two_digit_year = minisnap_core::filename::preview_filename(
        "%y",
        minisnap_core::filename::FileExtension::Png,
    );
    assert!(
        texts.iter().any(|text| text == &two_digit_year),
        "a typed `%y` must still expand: {texts:?}"
    );

    let mut empty = prefs_state();
    empty.filename_template = String::new();
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut empty);
    });
    let fallback = texts
        .iter()
        .find(|text| text.starts_with("minisnap-") && text.ends_with(".png"))
        .unwrap_or_else(|| {
            panic!("an empty template must preview the default filename: {texts:?}")
        });
    assert!(
        fallback.ends_with("abcde.png"),
        "the default preview must end with the fixed random sample: {fallback}"
    );
    assert_eq!(
        fallback.chars().count(),
        "minisnap-00000000-000000-abcde.png".chars().count(),
        "the default preview must keep the shape of the default template: {fallback}"
    );
}

#[test]
fn test_filename_preview_and_oauth_steps_are_selectable() {
    let ctx = egui::Context::default();
    crate::editor_ui::configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = prefs_state();
    state.filename_template = "shot one".to_string();
    assert!(
        text_hover_uses_text_cursor(&ctx, &mut state, "shot-one.png"),
        "the filename preview must stay selectable"
    );

    assert_oauth_steps_selectable(&ctx, &mut state);
}

/// Check the OAuth setup text on the Drive tab; without the feature there is none.
#[cfg(feature = "gdrive")]
fn assert_oauth_steps_selectable(ctx: &egui::Context, state: &mut PrefsState) {
    state.active_tab = PrefsTab::GoogleDrive;
    assert!(
        text_hover_uses_text_cursor(
            ctx,
            state,
            "1. Open console.cloud.google.com and create or select a project.",
        ),
        "the OAuth setup steps must stay selectable"
    );
}

#[cfg(not(feature = "gdrive"))]
fn assert_oauth_steps_selectable(_ctx: &egui::Context, _state: &mut PrefsState) {}

#[test]
fn test_filename_chips_replace_unicode_selection_and_restore_the_caret() {
    for reversed in [false, true] {
        let ctx = egui::Context::default();
        crate::editor_ui::configure_egui_fonts(&ctx);
        crate::icons::install(&ctx).expect("the embedded icon masks install");
        let mut state = prefs_state();
        state.filename_template = "é猫ab".to_string();

        let id = focus_filename_template(&ctx, &mut state);
        let range = if reversed {
            egui::text::CCursorRange::two(egui::text::CCursor::new(3), egui::text::CCursor::new(1))
        } else {
            egui::text::CCursorRange::two(egui::text::CCursor::new(1), egui::text::CCursor::new(3))
        };
        select_template_chars(&ctx, id, range);

        let action = click_widget(&ctx, "token_random", |ctx| draw_prefs_ui(ctx, &mut state));
        assert_eq!(action, PrefsAction::None);
        assert_eq!(
            state.filename_template, "é%Rb",
            "the chip must replace the selected characters: reversed {reversed}"
        );

        let texts = frame_texts(&ctx, Vec::new(), |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        });
        assert!(
            texts.iter().any(|text| text == "-abcdeb.png"),
            "the preview must follow the insert: {texts:?}"
        );

        run_frame(&ctx, vec![egui::Event::Text("!".to_string())], |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        });
        assert_eq!(
            state.filename_template, "é%R!b",
            "typing must continue after the inserted token: reversed {reversed}"
        );
    }

    let chips = [
        ("token_year", "%Y", "Year"),
        ("token_month", "%m", "Month"),
        ("token_day", "%d", "Day"),
        ("token_hour", "%H", "Hour"),
        ("token_minute", "%M", "Minute"),
        ("token_second", "%S", "Second"),
        ("token_random", "%R", "Five random hex digits"),
    ];
    for (key, _, tip) in chips {
        let ctx = egui::Context::default();
        crate::editor_ui::configure_egui_fonts(&ctx);
        crate::icons::install(&ctx).expect("the embedded icon masks install");
        ctx.style_mut(|style| {
            style.interaction.tooltip_delay = 0.0;
            style.interaction.show_tooltips_only_when_still = false;
        });
        let mut state = prefs_state();

        run_frame(&ctx, Vec::new(), |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        });
        let rect = widget_rect(key).unwrap_or_else(|| panic!("`{key}` is recorded"));
        run_frame(
            &ctx,
            vec![egui::Event::PointerMoved(rect.center())],
            |ctx| {
                let _ = draw_prefs_ui(ctx, &mut state);
            },
        );
        let texts = frame_texts(&ctx, Vec::new(), |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        });
        assert!(
            texts.iter().any(|text| text == tip),
            "`{key}` must show its tooltip `{tip}`: {texts:?}"
        );
    }

    let ctx = egui::Context::default();
    crate::editor_ui::configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = prefs_state();
    state.filename_template = String::new();
    for (key, token, _) in chips {
        click_widget(&ctx, key, |ctx| draw_prefs_ui(ctx, &mut state));
        assert!(
            state.filename_template.ends_with(token),
            "`{key}` must append `{token}`: {}",
            state.filename_template
        );
        let id = widget_id("filename_template_input").expect("the filename field is recorded");
        let expected = egui::text::CCursorRange::one(egui::text::CCursor::new(
            state.filename_template.chars().count(),
        ));
        assert_eq!(
            template_selection(&ctx, id),
            Some(expected),
            "the caret must follow the appended `{token}`"
        );
    }

    let mut random = prefs_state();
    random.filename_template = "%R".to_string();
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut random);
    });
    assert!(
        texts.iter().any(|text| text == "abcde.png"),
        "the random-only preview must use the fixed sample value: {texts:?}"
    );

    for setting in [ThemeSetting::Light, ThemeSetting::Dark] {
        let ctx = egui::Context::default();
        crate::editor_ui::configure_egui_fonts(&ctx);
        crate::icons::install(&ctx).expect("the embedded icon masks install");
        crate::theme::apply(&ctx, setting);
        ctx.style_mut(|style| style.animation_time = 0.0);
        let mut state = prefs_state();

        run_frame(&ctx, Vec::new(), |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        });
        let focus = widget_id("token_random").expect("the random chip is recorded");
        ctx.memory_mut(|memory| memory.request_focus(focus));
        run_frame(&ctx, Vec::new(), |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        });

        let shapes = frame_shapes(&ctx, Vec::new(), |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        });
        let group = widget_rect("filename_group").expect("the filename group is recorded");
        let chip = widget_rect("token_random").expect("the random chip is recorded");
        let ring = chip.expand(crate::theme::FOCUS_RING_GAP);
        let accent = crate::theme::tokens(&ctx).accent;

        assert!(
            find_rect_shape(&shapes, ring, accent),
            "the focused token chip must paint its ring in the {setting:?} theme"
        );
        assert!(
            group.contains_rect(ring.expand(crate::theme::FOCUS_RING_WIDTH)),
            "the chip ring must stay inside its group: group {group:?}, ring {ring:?}"
        );
    }
}

#[test]
fn test_filename_chip_inserts_only_a_whole_token_within_the_field_limit() {
    let ctx = egui::Context::default();
    crate::editor_ui::configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = prefs_state();
    state.filename_template = "a".repeat(98);
    let id = focus_filename_template(&ctx, &mut state);
    select_template_chars(
        &ctx,
        id,
        egui::text::CCursorRange::one(egui::text::CCursor::new(98)),
    );
    click_widget(&ctx, "token_random", |ctx| draw_prefs_ui(ctx, &mut state));
    assert_eq!(
        state.filename_template.chars().count(),
        100,
        "a chip must fit when it reaches the limit"
    );
    assert!(state.filename_template.ends_with("%R"));

    for length in [99_usize, 100] {
        let ctx = egui::Context::default();
        crate::editor_ui::configure_egui_fonts(&ctx);
        crate::icons::install(&ctx).expect("the embedded icon masks install");
        let mut state = prefs_state();
        state.filename_template = "a".repeat(length);
        let id = focus_filename_template(&ctx, &mut state);
        select_template_chars(
            &ctx,
            id,
            egui::text::CCursorRange::one(egui::text::CCursor::new(length)),
        );

        click_widget(&ctx, "token_random", |ctx| draw_prefs_ui(ctx, &mut state));
        assert_eq!(
            state.filename_template,
            "a".repeat(length),
            "a chip must not push the field past its limit"
        );
        assert_eq!(
            template_selection(&ctx, id),
            Some(egui::text::CCursorRange::one(egui::text::CCursor::new(
                length
            ))),
            "a rejected chip must keep the selection"
        );
    }

    let ctx = egui::Context::default();
    crate::editor_ui::configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = prefs_state();
    state.filename_template = "a".repeat(100);
    let id = focus_filename_template(&ctx, &mut state);
    select_template_chars(
        &ctx,
        id,
        egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(3)),
    );

    run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    let chip = widget_id("token_random").expect("the random chip is recorded");
    ctx.memory_mut(|memory| memory.request_focus(chip));
    run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    let action = press_key(&ctx, egui::Key::Enter, |ctx| draw_prefs_ui(ctx, &mut state));
    assert_eq!(action, PrefsAction::None);
    assert_eq!(
        state.filename_template,
        format!("%R{}", "a".repeat(97)),
        "the chip must replace the selected prefix"
    );

    run_frame(&ctx, vec![egui::Event::Text("z".to_string())], |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert_eq!(
        state.filename_template,
        format!("%Rz{}", "a".repeat(97)),
        "typing after the chip must keep the untouched suffix"
    );
    assert_eq!(state.filename_template.chars().count(), 100);
}

#[test]
fn test_rejected_filename_token_returns_focus_to_the_field() {
    let ctx = egui::Context::default();
    crate::editor_ui::configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = prefs_state();
    state.filename_template = "a".repeat(99);
    let id = focus_filename_template(&ctx, &mut state);
    select_template_chars(
        &ctx,
        id,
        egui::text::CCursorRange::one(egui::text::CCursor::new(99)),
    );

    let action = click_widget(&ctx, "token_random", |ctx| draw_prefs_ui(ctx, &mut state));
    assert_eq!(action, PrefsAction::None);
    assert_eq!(
        state.filename_template,
        "a".repeat(99),
        "a rejected token must not change the template"
    );
    assert_eq!(
        ctx.memory(|memory| memory.focused()),
        Some(id),
        "a rejected token must return focus to the template field"
    );

    run_frame(&ctx, vec![egui::Event::Text("z".to_string())], |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert_eq!(
        state.filename_template,
        format!("{}z", "a".repeat(99)),
        "typing after a rejected token must continue in the field"
    );
}

#[test]
fn test_draw_general_tab_theme_row_selects_the_theme() {
    let ctx = egui::Context::default();
    crate::theme::apply(&ctx, ThemeSetting::Light);
    ctx.style_mut(|style| style.animation_time = 0.0);
    let mut state = prefs_state();
    assert_eq!(state.theme, ThemeSetting::System);
    assert_eq!(ctx.theme(), egui::Theme::Light);

    for (key, expected) in [
        ("theme_dark", ThemeSetting::Dark),
        ("theme_light", ThemeSetting::Light),
        ("theme_system", ThemeSetting::System),
    ] {
        click_widget(&ctx, key, |ctx| draw_prefs_ui(ctx, &mut state));
        assert_eq!(state.theme, expected, "clicking `{key}` must select it");
        assert_eq!(
            ctx.theme(),
            egui::Theme::Light,
            "clicking `{key}` must change only the draft until Save"
        );
    }
}

#[test]
fn test_general_tab_copy_on_capture_switch_toggles_the_draft() {
    let ctx = egui::Context::default();
    crate::theme::apply(&ctx, ThemeSetting::Light);
    ctx.style_mut(|style| style.animation_time = 0.0);
    let mut state = prefs_state();
    assert!(
        !state.copy_on_capture,
        "a fresh form must start with the copy after capture off"
    );

    let action = click_widget(&ctx, "copy_on_capture_switch", |ctx| {
        draw_prefs_ui(ctx, &mut state)
    });

    assert!(
        state.copy_on_capture,
        "clicking the switch must turn the copy after capture on"
    );
    assert_eq!(
        action,
        PrefsAction::None,
        "toggling the switch must report no action"
    );
}

#[test]
fn test_general_tab_update_channel_picker_and_running_version() {
    let ctx = egui::Context::default();
    let mut state = prefs_state();
    state.running_version = "0.1.0-nightly.20261204.1".to_string();
    state.effective_update_channel = UpdateChannel::Nightly;
    assert_eq!(state.update_channel, None);

    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert!(
        texts
            .iter()
            .any(|text| text == "Version 0.1.0-nightly.20261204.1"),
        "the running version row must name the build: {texts:?}"
    );

    click_widget(&ctx, "update_channel_nightly", |ctx| {
        draw_prefs_ui(ctx, &mut state)
    });
    assert_eq!(
        state.update_channel, None,
        "clicking the already-selected effective channel must not make it explicit"
    );

    click_widget(&ctx, "update_channel_stable", |ctx| {
        draw_prefs_ui(ctx, &mut state)
    });
    assert_eq!(
        state.update_channel,
        Some(UpdateChannel::Stable),
        "clicking Stable makes the channel explicit"
    );

    click_widget(&ctx, "update_channel_stable", |ctx| {
        draw_prefs_ui(ctx, &mut state)
    });
    assert_eq!(
        state.update_channel,
        Some(UpdateChannel::Stable),
        "clicking the selected segment again changes nothing"
    );

    click_widget(&ctx, "update_channel_nightly", |ctx| {
        draw_prefs_ui(ctx, &mut state)
    });
    assert_eq!(state.update_channel, Some(UpdateChannel::Nightly));
}

#[test]
fn test_general_tab_software_update_row_offers_install() {
    let ctx = egui::Context::default();
    let mut state = prefs_state();
    state.update_row = UpdateRow::Ready("0.2.0".to_string());

    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert!(
        texts.iter().any(|text| text == "Version 0.2.0 is ready"),
        "the row must name the ready update: {texts:?}"
    );
    assert!(
        widget_enabled("software_update_install").unwrap_or(false),
        "a ready update offers Install and Relaunch"
    );

    let action = click_widget(&ctx, "software_update_install", |ctx| {
        draw_prefs_ui(ctx, &mut state)
    });
    assert_eq!(action, PrefsAction::InstallAndRelaunch);
}

#[test]
fn test_general_tab_software_update_row_disables_while_work_runs() {
    let ctx = egui::Context::default();
    let mut state = prefs_state();
    state.update_row = UpdateRow::InstallsWhenIdle;

    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert!(
        texts
            .iter()
            .any(|text| text == "Installs when the current work finishes"),
        "the row must say the install waits: {texts:?}"
    );
    assert!(
        !widget_enabled("software_update_install").unwrap_or(true),
        "the install button stays disabled while the work runs"
    );
}

#[test]
fn test_general_tab_software_update_row_reports_up_to_date_and_errors() {
    let ctx = egui::Context::default();
    let mut state = prefs_state();
    state.update_row = UpdateRow::UpToDate;

    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert!(
        texts.iter().any(|text| text == "Minisnap is up to date"),
        "an up-to-date check reports in the row: {texts:?}"
    );
    assert!(
        widget_enabled("software_update_check").unwrap_or(false),
        "an up-to-date build can check again"
    );

    state.update_row = UpdateRow::Failed("offline".to_string());
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert!(
        texts
            .iter()
            .any(|text| text == "Update check failed: offline"),
        "a failed check names the error: {texts:?}"
    );
    assert!(
        widget_enabled("software_update_check").unwrap_or(false),
        "a failed check can be retried"
    );
}

#[test]
fn test_general_groups_align_labels_and_wrap_at_narrow_widths() {
    for width in [660.0_f32, 480.0] {
        let ctx = egui::Context::default();
        crate::editor_ui::configure_egui_fonts(&ctx);
        crate::icons::install(&ctx).expect("the embedded icon masks install");
        let mut state = prefs_state();
        for _ in 0..2 {
            run_frame_with_screen(&ctx, [width, 640.0], Vec::new(), |ctx| {
                let _ = draw_prefs_ui(ctx, &mut state);
            });
        }

        let appearance = widget_rect("appearance_group").expect("the Appearance group is recorded");
        let theme_label = widget_rect("theme_label").expect("the Theme label is recorded");
        let theme_system = widget_rect("theme_system").expect("the System segment is recorded");
        let record_area = widget_rect("record_area").expect("the area recorder is recorded");
        let capture = widget_rect("capture_group").expect("the Capture group is recorded");
        let capture_label =
            widget_rect("copy_on_capture_label").expect("the After capture label is recorded");
        let capture_switch =
            widget_rect("copy_on_capture_switch").expect("the copy switch is recorded");
        for (rect, what) in [
            (theme_label, "Theme label"),
            (theme_system, "Theme segments"),
        ] {
            assert!(
                appearance.contains_rect(rect),
                "`{what}` must sit inside the Appearance group at {width} pt: \
                 {appearance:?} vs {rect:?}"
            );
        }
        for (rect, what) in [
            (capture_label, "After capture label"),
            (capture_switch, "copy switch"),
        ] {
            assert!(
                capture.contains_rect(rect),
                "`{what}` must sit inside the Capture group at {width} pt: \
                 {capture:?} vs {rect:?}"
            );
        }

        let updates = widget_rect("updates_group").expect("the Updates group is recorded");
        let update_status =
            widget_rect("software_update_status").expect("the software update status is recorded");
        let update_check =
            widget_rect("software_update_check").expect("the software update button is recorded");
        for (rect, what) in [
            (update_status, "software update status"),
            (update_check, "software update button"),
        ] {
            assert!(
                updates.contains_rect(rect),
                "`{what}` must sit inside the Updates group at {width} pt: \
                 {updates:?} vs {rect:?}"
            );
        }

        state.update_row = UpdateRow::Ready("0.1.0-nightly.20261208.1".to_string());
        for _ in 0..2 {
            run_frame_with_screen(&ctx, [width, PREFS_SCREEN[1]], Vec::new(), |ctx| {
                let _ = draw_prefs_ui(ctx, &mut state);
            });
        }
        let shapes = frame_shapes_with_screen(&ctx, [width, PREFS_SCREEN[1]], Vec::new(), |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        });
        let long_status = find_text_shape(&shapes, |shape| {
            shape.galley.text() == "Version 0.1.0-nightly.20261208.1 is ready"
        })
        .expect("the long update status is painted");
        let status_right = long_status.pos.x + long_status.galley.size().x;
        let install = widget_rect("software_update_install")
            .expect("the Install and Relaunch button is recorded");
        assert!(
            status_right <= install.left(),
            "a long nightly status must wrap left of the button at {width} pt: \
             right {status_right} vs left {}",
            install.left()
        );

        #[cfg(feature = "gdrive")]
        {
            let upload = widget_rect("upload_group").expect("the Upload group is recorded");
            let upload_label =
                widget_rect("default_upload_label").expect("the Default upload label is recorded");
            let upload_sftp =
                widget_rect("default_upload_sftp").expect("the SFTP segment is recorded");
            assert_ne!(
                appearance, upload,
                "Theme and Default upload need separate groups"
            );
            for (rect, what) in [
                (upload_label, "Default upload label"),
                (upload_sftp, "Default upload segments"),
            ] {
                assert!(
                    upload.contains_rect(rect),
                    "`{what}` must sit inside its group at {width} pt: \
                     {upload:?} vs {rect:?}"
                );
            }
            assert!(
                !upload.contains_rect(theme_label) && !appearance.contains_rect(upload_label),
                "Theme and Default upload must live in different groups at {width} pt"
            );
        }

        if width > 560.0 {
            assert!(
                theme_label.right() <= theme_system.left(),
                "the Theme label must sit left of its segments at {width} pt"
            );
            assert!(
                (capture_label.left() - theme_label.left()).abs() <= 1.0,
                "the After capture label must share the Theme label column at {width} pt"
            );
            assert!(
                capture_label.right() <= capture_switch.left(),
                "the After capture label must sit left of the switch at {width} pt"
            );
            // The segments are inset inside their group frame, so compare the
            // frame, which is the row's control column, with the bare recorder.
            let shapes = frame_shapes(&ctx, Vec::new(), |ctx| {
                let _ = draw_prefs_ui(ctx, &mut state);
            });
            let theme_frame = enclosing_rect(&shapes, theme_system)
                .expect("the Theme segments sit inside a group frame");
            assert!(
                theme_label.left() < theme_frame.left(),
                "the Theme label must sit left of its row's control column at {width} pt"
            );
            #[cfg(feature = "gdrive")]
            let first_controls = {
                let upload_label = widget_rect("default_upload_label")
                    .expect("the Default upload label is recorded");
                let upload_sftp =
                    widget_rect("default_upload_sftp").expect("the SFTP segment is recorded");
                assert!(
                    upload_label.right() <= upload_sftp.left(),
                    "the Default upload label must sit left of its segments at {width} pt"
                );
                let upload_frame = enclosing_rect(&shapes, upload_sftp)
                    .expect("the Default upload segments sit inside a group frame");
                assert!(
                    (theme_system.left() - upload_sftp.left()).abs() <= 1.0,
                    "the first segment of the Theme and Default upload rows must share a \
                     left edge at {width} pt: {} vs {}",
                    theme_system.left(),
                    upload_sftp.left()
                );
                assert!(
                    upload_label.left() < upload_frame.left(),
                    "the Default upload label must sit left of its row's control column \
                     at {width} pt"
                );
                vec![
                    theme_frame.left(),
                    record_area.left(),
                    capture_switch.left(),
                    upload_frame.left(),
                ]
            };
            #[cfg(not(feature = "gdrive"))]
            let first_controls = vec![
                theme_frame.left(),
                record_area.left(),
                capture_switch.left(),
            ];
            assert!(
                first_controls
                    .iter()
                    .all(|left| (left - first_controls[0]).abs() <= 1.0),
                "the first control of each row must share a left edge at {width} pt: \
                 {first_controls:?}"
            );
        } else {
            assert!(
                theme_label.bottom() <= theme_system.top(),
                "the Theme label must stack above its segments at {width} pt"
            );
            assert!(
                capture_label.bottom() <= capture_switch.top(),
                "the After capture label must stack above the switch at {width} pt"
            );
            #[cfg(feature = "gdrive")]
            {
                let upload_label = widget_rect("default_upload_label")
                    .expect("the Default upload label is recorded");
                let upload_sftp =
                    widget_rect("default_upload_sftp").expect("the SFTP segment is recorded");
                assert!(
                    upload_label.bottom() <= upload_sftp.top(),
                    "the Default upload label must stack above its segments at {width} pt"
                );
            }
        }
    }

    for setting in [ThemeSetting::Light, ThemeSetting::Dark] {
        let ctx = egui::Context::default();
        crate::editor_ui::configure_egui_fonts(&ctx);
        crate::icons::install(&ctx).expect("the embedded icon masks install");
        crate::theme::apply(&ctx, setting);
        ctx.style_mut(|style| style.animation_time = 0.0);
        let mut state = prefs_state();

        run_frame(&ctx, Vec::new(), |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        });
        let focus = widget_id("theme_light").expect("the Light segment is recorded");
        ctx.memory_mut(|memory| memory.request_focus(focus));
        run_frame(&ctx, Vec::new(), |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        });

        let shapes = frame_shapes(&ctx, Vec::new(), |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        });
        let group = widget_rect("appearance_group").expect("the Appearance group is recorded");
        let segment = widget_rect("theme_light").expect("the Light segment is recorded");
        let ring = segment.expand(crate::theme::FOCUS_RING_GAP);
        let accent = crate::theme::tokens(&ctx).accent;

        assert!(
            find_rect_shape(&shapes, ring, accent),
            "the focused Light segment must paint its ring in the {setting:?} theme"
        );
        assert!(
            group.contains_rect(ring.expand(crate::theme::FOCUS_RING_WIDTH)),
            "the ring of the focused Light segment must stay inside its group: \
             group {group:?}, ring {ring:?}"
        );
    }
}

/// Inner width of the Preferences window, where the Capture row must fit one line.
const PREFERENCES_WIDTH: f32 = 600.0;

#[test]
fn test_general_capture_row_fits_one_line_at_the_preferences_width() {
    let ctx = egui::Context::default();
    crate::editor_ui::configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = prefs_state();
    for _ in 0..2 {
        run_frame_with_screen(&ctx, [PREFERENCES_WIDTH, 960.0], Vec::new(), |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        });
    }

    let appearance = widget_rect("appearance_group").expect("the Appearance group is recorded");
    let capture = widget_rect("capture_group").expect("the Capture group is recorded");
    let switch = widget_rect("copy_on_capture_switch").expect("the copy switch is recorded");
    assert!(
        capture.height() <= appearance.height(),
        "the Capture group must stay one row tall at {PREFERENCES_WIDTH} pt: \
         {capture:?} vs {appearance:?}"
    );
    assert!(
        capture.contains_rect(switch),
        "the switch must sit inside the Capture group: {capture:?} vs {switch:?}"
    );
}

#[test]
fn test_default_upload_selection_survives_save_and_close_discards_the_draft() {
    let dir = unique_temp_dir("default-upload");
    let config_path = dir.join("config.toml");
    let original = "[hotkeys]\ncapture_area = \"⌥⌘5\"\ncapture_fullscreen = \"⌥⌘6\"\n";
    fs::write(&config_path, original).expect("the old config file is written");
    let secrets = MemorySecretStore::new();

    let loaded = AppConfig::load_existing(&config_path)
        .expect("the old config loads")
        .expect("the old config file exists");
    assert_eq!(loaded.theme, ThemeSetting::System);
    assert_eq!(loaded.default_upload, UploadDestination::Sftp);

    let ctx = egui::Context::default();
    let mut state = PrefsState::from_config_and_secrets(
        &loaded,
        &secrets,
        Vec::new(),
        None,
        UpdateChannel::Stable,
    );
    assert_eq!(state.theme, ThemeSetting::System);
    assert_eq!(state.default_upload, UploadDestination::Sftp);

    #[cfg(feature = "gdrive")]
    {
        click_widget(&ctx, "default_upload_gdrive", |ctx| {
            draw_prefs_ui(ctx, &mut state)
        });
        assert_eq!(state.default_upload, UploadDestination::GDrive);
    }
    click_widget(&ctx, "theme_dark", |ctx| draw_prefs_ui(ctx, &mut state));
    assert_eq!(state.theme, ThemeSetting::Dark);
    let action = click_widget(&ctx, "close", |ctx| draw_prefs_ui(ctx, &mut state));
    assert_eq!(action, PrefsAction::Close);

    let reopened = AppConfig::load_existing(&config_path)
        .expect("the unchanged config loads")
        .expect("the unchanged config file exists");
    let mut state = PrefsState::from_config_and_secrets(
        &reopened,
        &secrets,
        Vec::new(),
        None,
        UpdateChannel::Stable,
    );
    assert_eq!(
        state.theme,
        ThemeSetting::System,
        "Close must discard the draft theme"
    );
    assert_eq!(
        state.default_upload,
        UploadDestination::Sftp,
        "Close must discard the draft default upload"
    );

    #[cfg(feature = "gdrive")]
    {
        click_widget(&ctx, "default_upload_gdrive", |ctx| {
            draw_prefs_ui(ctx, &mut state)
        });
    }
    click_widget(&ctx, "theme_dark", |ctx| draw_prefs_ui(ctx, &mut state));
    let action = click_widget(&ctx, "save", |ctx| draw_prefs_ui(ctx, &mut state));
    assert_eq!(action, PrefsAction::Save);

    let outcome = state.request_save(&config_path, &secrets, None);
    assert!(
        matches!(outcome, PrefsSaveOutcome::Saved(_)),
        "Save must write the draft settings"
    );

    let reloaded = AppConfig::load(&config_path).expect("the saved config loads");
    assert_eq!(
        reloaded.theme,
        ThemeSetting::Dark,
        "Save must persist the theme"
    );
    #[cfg(feature = "gdrive")]
    {
        assert_eq!(
            reloaded.default_upload,
            UploadDestination::GDrive,
            "Save must persist the default upload"
        );
        let mut fresh = PrefsState::from_config_and_secrets(
            &reloaded,
            &secrets,
            Vec::new(),
            None,
            UpdateChannel::Stable,
        );
        assert_eq!(fresh.default_upload, UploadDestination::GDrive);
        click_widget(&ctx, "default_upload_sftp", |ctx| {
            draw_prefs_ui(ctx, &mut fresh)
        });
        assert_eq!(
            fresh.default_upload,
            UploadDestination::Sftp,
            "the reverse destination must be selectable"
        );
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_duplicate_capture_shows_save_error_in_the_open_form() {
    let dir = unique_temp_dir("duplicate-capture");
    let config_path = dir.join("config.toml");
    AppConfig::default()
        .save(&config_path)
        .expect("the temporary config is written");
    let secrets = MemorySecretStore::new();

    let ctx = egui::Context::default();
    let mut state = PrefsState::from_config_and_secrets(
        &AppConfig::default(),
        &secrets,
        Vec::new(),
        None,
        UpdateChannel::Stable,
    );
    assert_eq!(state.active_tab, PrefsTab::GeneralHotkeys);

    let action = click_widget(&ctx, "record_area", |ctx| draw_prefs_ui(ctx, &mut state));
    assert_eq!(action, PrefsAction::None);
    run_frame(&ctx, vec![key_down(egui::Key::A, control_alt())], |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    run_frame(&ctx, vec![key_up(egui::Key::A, control_alt())], |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert_eq!(state.capture_area_hotkey, "⌃⌥A");

    let action = click_widget(&ctx, "record_fullscreen", |ctx| {
        draw_prefs_ui(ctx, &mut state)
    });
    assert_eq!(action, PrefsAction::None);
    run_frame(&ctx, vec![key_down(egui::Key::A, control_alt())], |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    run_frame(&ctx, vec![key_up(egui::Key::A, control_alt())], |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert_eq!(state.capture_fullscreen_hotkey, "⌃⌥A");

    let action = click_widget(&ctx, "save", |ctx| draw_prefs_ui(ctx, &mut state));
    assert_eq!(action, PrefsAction::Save);

    match state.request_save(&config_path, &secrets, None) {
        PrefsSaveOutcome::Error(message) => {
            assert_eq!(message, "the capture shortcuts must differ")
        }
        other => panic!("Save must reject the duplicate shortcuts, got {other:?}"),
    }

    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert!(
        texts
            .iter()
            .any(|text| text.contains("the capture shortcuts must differ")),
        "the open form must show the save error: {texts:?}"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_overwrite_prompt_does_not_clip_the_focus_ring_of_its_default_button() {
    for theme in [ThemeSetting::Light, ThemeSetting::Dark] {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, theme);
        ctx.style_mut(|style| style.animation_time = 0.0);
        let mut state = prefs_state();
        state.pending_overwrite = Some(ConfigOverwritePrompt::Malformed(
            "could not parse the configuration file".to_string(),
        ));

        let _ = run_prefs_frame(&ctx, &mut state);
        let output = run_prefs_frame(&ctx, &mut state);

        let panel =
            widget_rect("overwrite_panel").expect("the painted overwrite panel is recorded");
        let cancel =
            widget_rect("overwrite_cancel").expect("the default Cancel button is recorded");
        let ring = cancel.expand(crate::theme::FOCUS_RING_GAP);
        let required = cancel.expand(crate::theme::FOCUS_RING_GAP + crate::theme::FOCUS_RING_WIDTH);
        let accent = crate::theme::tokens(&ctx).accent;

        let clip = find_rect_shape_clip_rect(&output.shapes, ring, accent)
            .expect("the focus ring around the default Cancel button is painted");
        assert!(
            panel.contains_rect(required),
            "the default Cancel ring must stay inside the painted panel: \
             panel {panel:?}, required {required:?}"
        );
        assert!(
            clip.contains_rect(required),
            "the focus ring around the default Cancel button must not be clipped: \
             clip {clip:?}, required {required:?}"
        );
    }
}

#[test]
fn test_footer_reports_form_and_operation_status_and_keeps_actions_visible() {
    let dir = unique_temp_dir("footer-status");
    let config_path = dir.join("config.toml");
    AppConfig::default()
        .save(&config_path)
        .expect("the temporary config is written");
    let secrets = MemorySecretStore::new();
    let ctx = egui::Context::default();
    let mut state = PrefsState::from_config_and_secrets(
        &AppConfig::default(),
        &secrets,
        Vec::new(),
        None,
        UpdateChannel::Stable,
    );

    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert!(
        texts.iter().any(|text| text == "No changes"),
        "a fresh form shows `No changes`: {texts:?}"
    );

    let _ = click_widget(&ctx, "theme_dark", |ctx| draw_prefs_ui(ctx, &mut state));
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert!(
        texts.iter().any(|text| text == "Unsaved changes"),
        "an edit shows `Unsaved changes`: {texts:?}"
    );

    let _ = click_widget(&ctx, "theme_system", |ctx| draw_prefs_ui(ctx, &mut state));
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert!(
        texts.iter().any(|text| text == "No changes"),
        "reverting the edit cleans the footer: {texts:?}"
    );

    let action = click_widget(&ctx, "save", |ctx| draw_prefs_ui(ctx, &mut state));
    assert_eq!(action, PrefsAction::Save);
    match state.request_save(&config_path, &secrets, None) {
        PrefsSaveOutcome::Saved(_) => {}
        other => panic!("a clean form saves, got {other:?}"),
    }
    state.note_saved();
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert!(
        texts.iter().any(|text| text == "Preferences saved"),
        "a successful save shows `Preferences saved`: {texts:?}"
    );
    assert_eq!(widget_enabled("close"), Some(true));
    assert_eq!(widget_enabled("save"), Some(true));
    assert!(
        widget_rect("operation_panel").is_none(),
        "a successful save has no operation message panel"
    );

    let _ = click_widget(&ctx, "theme_dark", |ctx| draw_prefs_ui(ctx, &mut state));
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert!(
        texts.iter().any(|text| text == "Unsaved changes"),
        "an edit after a save shows `Unsaved changes`: {texts:?}"
    );
    let _ = click_widget(&ctx, "theme_system", |ctx| draw_prefs_ui(ctx, &mut state));
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert!(
        texts.iter().any(|text| text == "No changes"),
        "reverting after a save returns to `No changes`: {texts:?}"
    );

    state.status_banner = Some(("Preferences saved".to_string(), false));
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert!(
        texts.iter().any(|text| text == "No changes"),
        "the footer state must not follow the operation banner: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text == "Preferences saved"),
        "the operation message must be shown in its own panel: {texts:?}"
    );
    let panel = widget_rect("operation_panel").expect("the operation message has its own panel");
    let footer = widget_rect("save_status").expect("the footer status is recorded");
    assert!(
        panel.bottom() <= footer.top(),
        "the operation panel must sit above the footer: panel {panel:?}, footer {footer:?}"
    );

    let long_error = "the SFTP connection could not be established: connection refused ".repeat(8);
    state.sftp_host = "dirty.example.com".to_string();
    state.status_banner = Some((long_error.clone(), true));
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert!(
        texts.iter().any(|text| text == &long_error),
        "the complete backend error must be readable at the default size: {texts:?}"
    );

    let narrow_screen = [480.0, 420.0];
    run_frame_with_screen(&ctx, narrow_screen, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    let window = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(480.0, 420.0));
    let panel = widget_rect("operation_panel").expect("the error panel is recorded");
    let status = widget_rect("save_status").expect("the footer status is recorded");
    let close = widget_rect("close").expect("Close is recorded");
    let save = widget_rect("save").expect("Save is recorded");
    assert!(
        panel.bottom() <= status.top(),
        "the error panel must sit above the footer: panel {panel:?}, status {status:?}"
    );
    assert!(
        status.left() < close.left(),
        "the status must sit at the left of the footer: status {status:?}, close {close:?}"
    );
    assert!(
        window.contains_rect(close),
        "Close must stay inside the narrow window: close {close:?}"
    );
    assert!(
        window.contains_rect(save),
        "Save must stay inside the narrow window: save {save:?}"
    );
    assert!(
        close.right() <= save.left(),
        "Close must sit immediately before Save: close {close:?}, save {save:?}"
    );

    let close_center = close.center();
    let _ = run_frame_with_screen(
        &ctx,
        narrow_screen,
        vec![
            egui::Event::PointerMoved(close_center),
            primary_button(close_center, true),
        ],
        |ctx| draw_prefs_ui(ctx, &mut state),
    );
    let action = run_frame_with_screen(
        &ctx,
        narrow_screen,
        vec![primary_button(close_center, false)],
        |ctx| draw_prefs_ui(ctx, &mut state),
    );
    assert_eq!(action, PrefsAction::Close, "Close reports only Close");

    let save_center = save.center();
    let _ = run_frame_with_screen(
        &ctx,
        narrow_screen,
        vec![
            egui::Event::PointerMoved(save_center),
            primary_button(save_center, true),
        ],
        |ctx| draw_prefs_ui(ctx, &mut state),
    );
    let action = run_frame_with_screen(
        &ctx,
        narrow_screen,
        vec![primary_button(save_center, false)],
        |ctx| draw_prefs_ui(ctx, &mut state),
    );
    assert_eq!(action, PrefsAction::Save, "Save reports only Save");

    let _ = fs::remove_dir_all(&dir);
}

fn run_prefs_frame(ctx: &egui::Context, state: &mut PrefsState) -> egui::FullOutput {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(PREFS_SCREEN[0], PREFS_SCREEN[1]),
        )),
        ..Default::default()
    };

    ctx.run(input, |ctx| {
        let _ = draw_prefs_ui(ctx, state);
    })
}

fn find_rect_shape_clip_rect(
    shapes: &[egui::epaint::ClippedShape],
    rect: egui::Rect,
    color: egui::Color32,
) -> Option<egui::Rect> {
    fn walk(
        shape: &egui::Shape,
        clip_rect: egui::Rect,
        rect: egui::Rect,
        color: egui::Color32,
    ) -> Option<egui::Rect> {
        match shape {
            egui::Shape::Rect(shape) if shape.rect == rect && shape.stroke.color == color => {
                Some(clip_rect)
            }
            egui::Shape::Vec(shapes) => shapes
                .iter()
                .find_map(|shape| walk(shape, clip_rect, rect, color)),
            _ => None,
        }
    }

    shapes
        .iter()
        .find_map(|clipped| walk(&clipped.shape, clipped.clip_rect, rect, color))
}

#[cfg(feature = "gdrive")]
fn find_circle_center(
    shapes: &[egui::Shape],
    rect: egui::Rect,
    fill: egui::Color32,
) -> Option<egui::Pos2> {
    fn walk(shape: &egui::Shape, rect: egui::Rect, fill: egui::Color32) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Circle(shape) if rect.contains(shape.center) && shape.fill == fill => {
                Some(shape.center)
            }
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| walk(shape, rect, fill)),
            _ => None,
        }
    }

    shapes.iter().find_map(|shape| walk(shape, rect, fill))
}

/// The smallest filled field frame that contains the response center.
fn field_frame_rect(
    shapes: &[egui::Shape],
    response: egui::Rect,
    fill: egui::Color32,
) -> Option<egui::Rect> {
    fn walk(
        shape: &egui::Shape,
        response: egui::Rect,
        fill: egui::Color32,
        best: &mut Option<egui::Rect>,
    ) {
        match shape {
            egui::Shape::Rect(shape)
                if shape.fill == fill && shape.rect.contains(response.center()) =>
            {
                if best.is_none_or(|rect| shape.rect.area() < rect.area()) {
                    *best = Some(shape.rect);
                }
            }
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    walk(shape, response, fill, best);
                }
            }
            _ => {}
        }
    }

    let mut best = None;
    for shape in shapes {
        walk(shape, response, fill, &mut best);
    }
    best
}

fn find_rect_shape(shapes: &[egui::Shape], rect: egui::Rect, color: egui::Color32) -> bool {
    fn walk(shape: &egui::Shape, rect: egui::Rect, color: egui::Color32) -> bool {
        match shape {
            egui::Shape::Rect(shape) => shape.rect == rect && shape.stroke.color == color,
            egui::Shape::Vec(shapes) => shapes.iter().any(|shape| walk(shape, rect, color)),
            _ => false,
        }
    }

    shapes.iter().any(|shape| walk(shape, rect, color))
}

/// Whether every painted section of the galley with exactly `text` uses `color`.
fn text_shape_sections_are(shapes: &[egui::Shape], text: &str, color: egui::Color32) -> bool {
    fn walk(shape: &egui::Shape, text: &str, color: egui::Color32) -> bool {
        match shape {
            egui::Shape::Text(shape) if shape.galley.text() == text => shape
                .galley
                .job
                .sections
                .iter()
                .all(|section| section.format.color == color),
            egui::Shape::Vec(children) => children.iter().any(|child| walk(child, text, color)),
            _ => false,
        }
    }

    shapes.iter().any(|shape| walk(shape, text, color))
}

/// Width of the painted galley whose text contains `needle`.
fn text_shape_width(shapes: &[egui::Shape], needle: &str) -> Option<f32> {
    fn walk(shape: &egui::Shape, needle: &str) -> Option<f32> {
        match shape {
            egui::Shape::Text(shape) if shape.galley.text().contains(needle) => {
                Some(shape.galley.size().x)
            }
            egui::Shape::Vec(children) => children.iter().find_map(|child| walk(child, needle)),
            _ => None,
        }
    }

    shapes.iter().find_map(|shape| walk(shape, needle))
}

#[cfg(feature = "gdrive")]
#[test]
fn test_draw_prefs_ui_disables_gdrive_fields_while_authorizing() {
    let ctx = egui::Context::default();
    let mut state = prefs_state();
    state.active_tab = PrefsTab::GoogleDrive;
    state.gdrive_client_id = "client.apps.googleusercontent.com".to_string();
    state.gdrive_folder_input = "folder-identifier".to_string();

    run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert_eq!(
        widget_enabled("gdrive_client_id_input"),
        Some(true),
        "the client ID must be editable while no authorization runs"
    );
    ctx.memory_mut(|memory| memory.request_focus(egui::Id::new("prefs_gdrive_client_id")));
    run_frame(&ctx, vec![egui::Event::Text("x".to_string())], |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert!(
        state.gdrive_client_id.ends_with('x'),
        "the client ID must accept typing while no authorization runs"
    );

    let ctx = egui::Context::default();
    state.gdrive_client_id = "client.apps.googleusercontent.com".to_string();
    state.gdrive_auth_in_progress = true;

    run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    for key in [
        "gdrive_client_id_input",
        "gdrive_client_secret_input",
        "gdrive_folder_input",
        "gdrive_public_checkbox",
        "connect_gdrive",
        "disconnect_gdrive",
    ] {
        assert_eq!(
            widget_enabled(key),
            Some(false),
            "`{key}` must be disabled while authorizing"
        );
    }

    click_widget(&ctx, "gdrive_client_id_input", |ctx| {
        draw_prefs_ui(ctx, &mut state)
    });
    run_frame(&ctx, vec![egui::Event::Text("x".to_string())], |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    click_widget(&ctx, "gdrive_client_secret_input", |ctx| {
        draw_prefs_ui(ctx, &mut state)
    });
    run_frame(&ctx, vec![egui::Event::Text("z".to_string())], |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    click_widget(&ctx, "gdrive_folder_input", |ctx| {
        draw_prefs_ui(ctx, &mut state)
    });
    run_frame(&ctx, vec![egui::Event::Text("y".to_string())], |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    click_widget(&ctx, "gdrive_public_checkbox", |ctx| {
        draw_prefs_ui(ctx, &mut state)
    });
    let action = click_widget(&ctx, "connect_gdrive", |ctx| draw_prefs_ui(ctx, &mut state));
    assert_eq!(
        action,
        PrefsAction::None,
        "Connect must stay inert while authorizing"
    );
    let action = click_widget(&ctx, "disconnect_gdrive", |ctx| {
        draw_prefs_ui(ctx, &mut state)
    });
    assert_eq!(
        action,
        PrefsAction::None,
        "Disconnect must stay inert while authorizing"
    );

    assert_eq!(
        state.gdrive_client_id, "client.apps.googleusercontent.com",
        "the client ID must be frozen while authorizing"
    );
    assert!(
        state.gdrive_client_secret.is_empty(),
        "the client secret must be frozen while authorizing"
    );
    assert_eq!(
        state.gdrive_folder_input, "folder-identifier",
        "the folder must be frozen while authorizing"
    );
    assert!(
        !state.gdrive_public_by_default,
        "the public default must be frozen while authorizing"
    );
}

#[cfg(feature = "gdrive")]
#[test]
fn test_draw_prefs_ui_renders_gdrive_tab_and_triggers_connect_and_disconnect() {
    let ctx = egui::Context::default();
    let mut state = prefs_state();
    state.gdrive_client_secret = "s3cret-client-secret".to_string();

    click_widget(&ctx, "tab_gdrive", |ctx| draw_prefs_ui(ctx, &mut state));
    assert_eq!(state.active_tab, PrefsTab::GoogleDrive);

    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    for expected in [
        "Account",
        "Status",
        "Not connected",
        "OAuth client",
        "Client ID",
        "Client secret",
        "Uploads",
        "Folder ID or URL",
        "Paste a Drive folder URL or ID",
        "Public by default",
        "Anyone with the link can open the file",
        "Connect Google Account",
        "Disconnect",
        "How to create an OAuth client",
    ] {
        assert!(
            texts.iter().any(|text| text.contains(expected)),
            "the Google Drive tab must show `{expected}`: {texts:?}"
        );
    }
    assert!(
        !texts
            .iter()
            .any(|text| text.contains("s3cret-client-secret")),
        "the client secret must be masked: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text.contains('•')),
        "the masked client secret must render placeholder characters: {texts:?}"
    );
    assert!(
        widget_rect("disconnect_gdrive").is_some(),
        "Disconnect must stay visible while no account is connected"
    );
    assert_eq!(
        widget_enabled("disconnect_gdrive"),
        Some(false),
        "Disconnect must be disabled while no account is connected"
    );

    let action = click_widget(&ctx, "connect_gdrive", |ctx| draw_prefs_ui(ctx, &mut state));
    assert_eq!(
        action,
        PrefsAction::ConnectGDrive,
        "a blank client ID must still ask the app to connect"
    );

    state.gdrive_auth_in_progress = true;
    let action = click_widget(&ctx, "connect_gdrive", |ctx| draw_prefs_ui(ctx, &mut state));
    assert_eq!(
        action,
        PrefsAction::None,
        "Connect must be disabled while authorization runs"
    );
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert!(
        texts.iter().any(|text| text.contains("Authorizing...")),
        "the tab must show authorization progress: {texts:?}"
    );

    state.gdrive_auth_in_progress = false;
    state.gdrive_connected = true;
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert!(
        texts.iter().any(|text| text == "Connected"),
        "a connected account must be reported: {texts:?}"
    );
    assert_eq!(
        widget_enabled("disconnect_gdrive"),
        Some(true),
        "Disconnect must be enabled while an account is connected"
    );
    let action = click_widget(&ctx, "connect_gdrive", |ctx| draw_prefs_ui(ctx, &mut state));
    assert_eq!(
        action,
        PrefsAction::ConnectGDrive,
        "Connect must still ask the app to connect while an account is connected"
    );
    let action = click_widget(&ctx, "disconnect_gdrive", |ctx| {
        draw_prefs_ui(ctx, &mut state)
    });
    assert_eq!(action, PrefsAction::DisconnectGDrive);

    state.gdrive_connected = false;
    let action = click_widget(&ctx, "disconnect_gdrive", |ctx| {
        draw_prefs_ui(ctx, &mut state)
    });
    assert_eq!(
        action,
        PrefsAction::None,
        "Disconnect must be disabled when no account is connected"
    );
}

#[cfg(feature = "gdrive")]
#[test]
fn test_drive_public_switch_responds_to_keyboard_and_shows_focus() {
    for setting in [ThemeSetting::Light, ThemeSetting::Dark] {
        let ctx = egui::Context::default();
        crate::editor_ui::configure_egui_fonts(&ctx);
        crate::icons::install(&ctx).expect("the embedded icon masks install");
        crate::theme::apply(&ctx, setting);
        ctx.style_mut(|style| style.animation_time = 0.0);
        let mut state = prefs_state();
        assert!(!state.gdrive_public_by_default);

        click_widget(&ctx, "tab_gdrive", |ctx| draw_prefs_ui(ctx, &mut state));
        run_frame(&ctx, Vec::new(), |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        });
        let focus = widget_id("gdrive_public_checkbox").expect("the public switch is recorded");
        ctx.memory_mut(|memory| memory.request_focus(focus));
        let shapes = frame_shapes(&ctx, Vec::new(), |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        });
        let switch = widget_rect("gdrive_public_checkbox").expect("the public switch is recorded");
        let tokens = crate::theme::tokens(&ctx);
        let off_center = find_circle_center(&shapes, switch, tokens.on_accent)
            .expect("the switch thumb is painted");
        let ring = switch.expand(crate::theme::FOCUS_RING_GAP);
        assert!(
            find_rect_shape(&shapes, ring, tokens.accent),
            "the focused switch must paint its ring in the {setting:?} theme"
        );
        let group = widget_rect("uploads_group").expect("the Uploads group is recorded");
        assert!(
            group.contains_rect(ring.expand(crate::theme::FOCUS_RING_WIDTH)),
            "the switch ring must stay inside the Uploads group in the {setting:?} theme: \
             group {group:?}, ring {ring:?}"
        );

        let action = run_frame(
            &ctx,
            vec![key_down(egui::Key::Space, egui::Modifiers::default())],
            |ctx| draw_prefs_ui(ctx, &mut state),
        );
        assert_eq!(action, PrefsAction::None);
        run_frame(
            &ctx,
            vec![key_up(egui::Key::Space, egui::Modifiers::default())],
            |ctx| {
                let _ = draw_prefs_ui(ctx, &mut state);
            },
        );
        assert!(
            state.gdrive_public_by_default,
            "the first Space press must turn the public switch on"
        );
        let shapes = frame_shapes(&ctx, Vec::new(), |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        });
        let on_center = find_circle_center(&shapes, switch, tokens.on_accent)
            .expect("the switch thumb is painted while on");
        assert!(
            on_center.x > off_center.x,
            "the thumb must move right when the switch turns on: off {off_center:?}, on {on_center:?}"
        );

        let action = run_frame(
            &ctx,
            vec![key_down(egui::Key::Space, egui::Modifiers::default())],
            |ctx| draw_prefs_ui(ctx, &mut state),
        );
        assert_eq!(action, PrefsAction::None);
        run_frame(
            &ctx,
            vec![key_up(egui::Key::Space, egui::Modifiers::default())],
            |ctx| {
                let _ = draw_prefs_ui(ctx, &mut state);
            },
        );
        assert!(
            !state.gdrive_public_by_default,
            "the second Space press must turn the public switch off again"
        );
        let shapes = frame_shapes(&ctx, Vec::new(), |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        });
        let back_center = find_circle_center(&shapes, switch, tokens.on_accent)
            .expect("the switch thumb is painted while off");
        assert!(
            (back_center.x - off_center.x).abs() < 0.5,
            "the thumb must return to its off position: off {off_center:?}, back {back_center:?}"
        );

        let texts = frame_texts(&ctx, Vec::new(), |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        });
        for expected in [
            "Account",
            "Not connected",
            "Connect Google Account",
            "Disconnect",
            "OAuth client",
            "Client ID",
            "Client secret",
            "Optional for desktop clients",
            "Uploads",
            "Folder ID or URL",
            "Public by default",
            "Anyone with the link can open the file",
        ] {
            assert!(
                texts.iter().any(|text| text.contains(expected)),
                "the {setting:?} theme must show `{expected}`: {texts:?}"
            );
        }
        for step in [
            "1. Open console.cloud.google.com and create or select a project.",
            "2. Enable the Google Drive API for that project.",
            "3. Create an OAuth client ID of type Desktop app.",
            "4. Paste the client ID above and click Connect Google Account (saves Google Drive settings).",
        ] {
            assert!(
                texts.iter().any(|text| text.contains(step)),
                "the help step `{step}` must be visible without a disclosure: {texts:?}"
            );
        }
    }
}

#[test]
fn test_recorder_shows_individual_keycaps_and_cancels_without_an_action() {
    let ctx = egui::Context::default();
    crate::editor_ui::configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = prefs_state();
    let area_default = state.capture_area_hotkey.clone();
    let fullscreen_default = state.capture_fullscreen_hotkey.clone();

    let action = click_widget(&ctx, "record_area", |ctx| draw_prefs_ui(ctx, &mut state));
    assert_eq!(action, PrefsAction::None);
    assert_eq!(state.recording, Some(ShortcutKind::CaptureArea));
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert!(
        texts.iter().any(|text| text == "Type shortcut…"),
        "an armed recorder must invite a shortcut: {texts:?}"
    );

    run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert_eq!(
        state.recording,
        Some(ShortcutKind::CaptureArea),
        "a frame without a key must leave the recorder listening"
    );

    let action = run_frame(
        &ctx,
        vec![
            key_down(egui::Key::A, egui::Modifiers::default()),
            egui::Event::Text("a".to_string()),
        ],
        |ctx| draw_prefs_ui(ctx, &mut state),
    );
    assert_eq!(action, PrefsAction::None);
    assert_eq!(state.capture_area_hotkey, area_default);
    assert_eq!(state.capture_fullscreen_hotkey, fullscreen_default);
    assert_eq!(state.recording, Some(ShortcutKind::CaptureArea));
    run_frame(
        &ctx,
        vec![key_up(egui::Key::A, egui::Modifiers::default())],
        |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        },
    );

    let shifted = egui::Modifiers {
        shift: true,
        ..Default::default()
    };
    run_frame(
        &ctx,
        vec![
            key_down(egui::Key::A, shifted),
            egui::Event::Text("A".to_string()),
        ],
        |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        },
    );
    assert_eq!(state.capture_area_hotkey, area_default);
    assert_eq!(state.recording, Some(ShortcutKind::CaptureArea));
    run_frame(&ctx, vec![key_up(egui::Key::A, shifted)], |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });

    let control = egui::Modifiers {
        ctrl: true,
        ..Default::default()
    };
    run_frame(&ctx, vec![key_down(egui::Key::ArrowLeft, control)], |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert_eq!(state.capture_area_hotkey, area_default);
    assert_eq!(state.recording, Some(ShortcutKind::CaptureArea));
    run_frame(&ctx, vec![key_up(egui::Key::ArrowLeft, control)], |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });

    let action = run_frame(&ctx, vec![key_down(egui::Key::A, control_alt())], |ctx| {
        draw_prefs_ui(ctx, &mut state)
    });
    assert_eq!(action, PrefsAction::None);
    run_frame(&ctx, vec![key_up(egui::Key::A, control_alt())], |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert_eq!(state.capture_area_hotkey, "⌃⌥A");
    assert_eq!(
        state.capture_fullscreen_hotkey, fullscreen_default,
        "only the listening row changes"
    );
    assert_eq!(state.recording, None);

    let shapes = frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    let area_rect = widget_rect("record_area").expect("the area recorder is recorded");
    let entries = text_entries_in_rect(&shapes, area_rect);
    let caps: Vec<&str> = entries.iter().map(|(text, _)| text.as_str()).collect();
    assert_eq!(
        caps,
        vec!["⌃", "⌥", "A"],
        "the caps must follow their order"
    );
    let tokens = crate::theme::tokens(&ctx);
    let cap_rects = keycap_rects(&shapes, area_rect, tokens);
    let outlines = keycap_outlines(&shapes, &cap_rects, tokens);
    assert_eq!(cap_rects.len(), 3, "each cap must paint its own fill");
    assert_eq!(
        outlines.len(),
        3,
        "each cap must paint its own outline: {outlines:?}"
    );
    for (_, position) in &entries {
        assert!(
            cap_rects.iter().any(|rect| rect.contains(*position)),
            "each cap text must sit inside a cap outline"
        );
    }
    assert!(
        cap_rects
            .windows(2)
            .all(|pair| pair[0].right() <= pair[1].left()),
        "the caps must be painted left to right: {cap_rects:?}"
    );

    run_frame(
        &ctx,
        vec![egui::Event::PointerMoved(area_rect.center())],
        |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        },
    );
    let shapes = frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    let area_rect = widget_rect("record_area").expect("the area recorder is recorded");
    let fill = rect_fill_at(&shapes, area_rect).expect("the recorder field is painted");
    assert_eq!(
        fill,
        crate::theme::mix(tokens.field, tokens.fg, crate::theme::HOVER_MIX),
        "a hovered recorder must use the shared neutral hover fill"
    );

    let action = click_widget(&ctx, "record_area", |ctx| draw_prefs_ui(ctx, &mut state));
    assert_eq!(action, PrefsAction::None);
    assert_eq!(state.recording, Some(ShortcutKind::CaptureArea));
    let action = run_frame(
        &ctx,
        vec![key_down(egui::Key::Escape, egui::Modifiers::default())],
        |ctx| draw_prefs_ui(ctx, &mut state),
    );
    assert_eq!(action, PrefsAction::None);
    assert_eq!(state.recording, None, "Escape must stop listening");
    assert_eq!(
        state.capture_area_hotkey, "⌃⌥A",
        "Escape must keep the previous shortcut"
    );
    let shapes = frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    let area_rect = widget_rect("record_area").expect("the area recorder is recorded");
    let caps: Vec<String> = text_entries_in_rect(&shapes, area_rect)
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    assert_eq!(caps, vec!["⌃", "⌥", "A"]);

    let control_shift = egui::Modifiers {
        ctrl: true,
        shift: true,
        ..Default::default()
    };
    click_widget(&ctx, "record_fullscreen", |ctx| {
        draw_prefs_ui(ctx, &mut state)
    });
    assert_eq!(state.recording, Some(ShortcutKind::CaptureFullscreen));
    let action = run_frame(
        &ctx,
        vec![key_down(egui::Key::Enter, control_shift)],
        |ctx| draw_prefs_ui(ctx, &mut state),
    );
    assert_eq!(action, PrefsAction::None);
    assert_eq!(state.capture_fullscreen_hotkey, "⌃⇧Enter");
    assert_eq!(state.recording, None);

    click_widget(&ctx, "record_fullscreen", |ctx| {
        draw_prefs_ui(ctx, &mut state)
    });
    let option = egui::Modifiers {
        alt: true,
        ..Default::default()
    };
    let action = run_frame(&ctx, vec![key_down(egui::Key::Space, option)], |ctx| {
        draw_prefs_ui(ctx, &mut state)
    });
    assert_eq!(action, PrefsAction::None);
    assert_eq!(state.capture_fullscreen_hotkey, "⌥Space");
    assert_eq!(state.recording, None);

    // Hold the combination before arming, so the frame after the click is a
    // genuine auto-repeat and not a fresh press.
    run_frame(&ctx, vec![key_down(egui::Key::A, control_alt())], |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    click_widget(&ctx, "record_area", |ctx| draw_prefs_ui(ctx, &mut state));
    assert_eq!(state.recording, Some(ShortcutKind::CaptureArea));
    let before = state.capture_area_hotkey.clone();
    run_frame(&ctx, vec![key_repeat(egui::Key::A, control_alt())], |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    run_frame(&ctx, vec![key_up(egui::Key::A, control_alt())], |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert_eq!(
        state.capture_area_hotkey, before,
        "a held repeat and a release alone must not assign a shortcut"
    );
    assert_eq!(state.recording, Some(ShortcutKind::CaptureArea));
}

#[test]
fn test_shortcut_resets_and_registration_warnings_stay_per_row() {
    for (key, expected) in [
        ("reset_area", "Reset to ⌥⌘5"),
        ("reset_fullscreen", "Reset to ⌥⌘6"),
    ] {
        let ctx = egui::Context::default();
        crate::editor_ui::configure_egui_fonts(&ctx);
        crate::icons::install(&ctx).expect("the embedded icon masks install");
        ctx.style_mut(|style| {
            style.interaction.tooltip_delay = 0.0;
            style.interaction.show_tooltips_only_when_still = false;
            style.animation_time = 0.0;
        });
        let mut state = prefs_state();
        state.capture_area_hotkey = "⌃⌥A".to_string();
        state.capture_fullscreen_hotkey = "⌘F12".to_string();

        run_frame(&ctx, Vec::new(), |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        });
        let rect = widget_rect(key).unwrap_or_else(|| panic!("`{key}` is recorded"));
        run_frame(
            &ctx,
            vec![egui::Event::PointerMoved(rect.center())],
            |ctx| {
                let _ = draw_prefs_ui(ctx, &mut state);
            },
        );
        let texts = frame_texts(&ctx, Vec::new(), |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        });
        assert!(
            texts.iter().any(|text| text == expected),
            "`{key}` must show its tooltip: {texts:?}"
        );
    }

    let ctx = egui::Context::default();
    crate::editor_ui::configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    ctx.style_mut(|style| style.animation_time = 0.0);
    let mut state = prefs_state();
    state.capture_area_hotkey = "⌃⌥A".to_string();
    state.capture_fullscreen_hotkey = "⌘F12".to_string();
    state.hotkey_warnings = vec!["Could not register ⌥⌘5: already taken".to_string()];

    click_widget(&ctx, "reset_area", |ctx| draw_prefs_ui(ctx, &mut state));
    assert_eq!(state.capture_area_hotkey, "⌥⌘5");
    assert_eq!(
        state.capture_fullscreen_hotkey, "⌘F12",
        "resetting area must keep fullscreen"
    );
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert!(
        texts.iter().any(|text| text.contains("already taken")),
        "the registration warning must stay visible: {texts:?}"
    );

    click_widget(&ctx, "reset_fullscreen", |ctx| {
        draw_prefs_ui(ctx, &mut state)
    });
    assert_eq!(state.capture_fullscreen_hotkey, "⌥⌘6");
    assert_eq!(
        state.capture_area_hotkey, "⌥⌘5",
        "resetting fullscreen must keep area"
    );

    click_widget(&ctx, "record_area", |ctx| draw_prefs_ui(ctx, &mut state));
    assert_eq!(state.recording, Some(ShortcutKind::CaptureArea));
    click_widget(&ctx, "record_fullscreen", |ctx| {
        draw_prefs_ui(ctx, &mut state)
    });
    assert_eq!(
        state.recording,
        Some(ShortcutKind::CaptureFullscreen),
        "clicking the other recorder must transfer the listener"
    );
    click_widget(&ctx, "tab_sftp", |ctx| draw_prefs_ui(ctx, &mut state));
    assert_eq!(state.recording, None, "changing tabs must stop listening");
    click_widget(&ctx, "tab_general", |ctx| draw_prefs_ui(ctx, &mut state));
    assert_eq!(state.capture_area_hotkey, "⌥⌘5");
    assert_eq!(state.capture_fullscreen_hotkey, "⌥⌘6");

    for setting in [ThemeSetting::Light, ThemeSetting::Dark] {
        let ctx = egui::Context::default();
        crate::editor_ui::configure_egui_fonts(&ctx);
        crate::icons::install(&ctx).expect("the embedded icon masks install");
        crate::theme::apply(&ctx, setting);
        ctx.style_mut(|style| style.animation_time = 0.0);
        let mut state = prefs_state();

        run_frame(&ctx, Vec::new(), |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        });
        let focus = widget_id("record_area").expect("the area recorder is recorded");
        ctx.memory_mut(|memory| memory.request_focus(focus));
        run_frame(&ctx, Vec::new(), |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        });
        let action = run_frame(
            &ctx,
            vec![key_down(egui::Key::Enter, egui::Modifiers::default())],
            |ctx| draw_prefs_ui(ctx, &mut state),
        );
        assert_eq!(action, PrefsAction::None);
        assert_eq!(state.recording, Some(ShortcutKind::CaptureArea));
        run_frame(&ctx, Vec::new(), |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        });
        let action = run_frame(
            &ctx,
            vec![key_down(egui::Key::Escape, egui::Modifiers::default())],
            |ctx| draw_prefs_ui(ctx, &mut state),
        );
        assert_eq!(action, PrefsAction::None);
        assert_eq!(state.recording, None);

        let shapes = frame_shapes(&ctx, Vec::new(), |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        });
        let group = widget_rect("shortcuts_group").expect("the shortcuts group is recorded");
        let recorder = widget_rect("record_area").expect("the area recorder is recorded");
        let ring = recorder.expand(crate::theme::FOCUS_RING_GAP);
        let accent = crate::theme::tokens(&ctx).accent;
        assert!(
            find_rect_shape(&shapes, ring, accent),
            "the focused recorder must paint its ring in the {setting:?} theme"
        );
        assert!(
            group.contains_rect(ring.expand(crate::theme::FOCUS_RING_WIDTH)),
            "the recorder ring must stay inside the shortcuts group: \
             group {group:?}, ring {ring:?}"
        );
    }
}

#[test]
fn test_recorder_displays_legacy_and_invalid_specs_without_editing_them() {
    let ctx = egui::Context::default();
    crate::editor_ui::configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    ctx.style_mut(|style| {
        style.interaction.tooltip_delay = 0.0;
        style.interaction.show_tooltips_only_when_still = false;
    });
    let mut state = prefs_state();
    state.capture_area_hotkey = "Shift+Return".to_string();
    state.capture_fullscreen_hotkey = "A".to_string();

    let shapes = frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    let area_rect = widget_rect("record_area").expect("the area recorder is recorded");
    let fullscreen_rect =
        widget_rect("record_fullscreen").expect("the fullscreen recorder is recorded");
    let area_caps: Vec<String> = text_entries_in_rect(&shapes, area_rect)
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    assert_eq!(area_caps, vec!["⇧", "Enter"]);
    let fullscreen_caps: Vec<String> = text_entries_in_rect(&shapes, fullscreen_rect)
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    assert_eq!(fullscreen_caps, vec!["A"]);

    let invalid = "Hyper+ThisIsNotARealKey+AnotherLongTokenName".to_string();
    let mut state = prefs_state();
    state.capture_area_hotkey = invalid.clone();
    run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    let area_rect = widget_rect("record_area").expect("the area recorder is recorded");
    let shapes = frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert_eq!(
        elided_text_in_rect(&shapes, area_rect),
        Some(invalid.clone()),
        "a long invalid specification must be painted as one elided row"
    );

    run_frame(
        &ctx,
        vec![egui::Event::PointerMoved(area_rect.center())],
        |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        },
    );
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    assert!(
        texts.iter().any(|text| text == &invalid),
        "hovering an invalid specification must show its full text: {texts:?}"
    );
    assert_eq!(state.capture_area_hotkey, invalid);
}

#[test]
fn test_recorder_focus_lock_ends_with_the_recording() {
    for (cancel, shift) in [(false, false), (true, false), (false, true)] {
        let ctx = egui::Context::default();
        crate::editor_ui::configure_egui_fonts(&ctx);
        crate::icons::install(&ctx).expect("the embedded icon masks install");
        let mut state = prefs_state();

        let _ = click_widget(&ctx, "record_area", |ctx| draw_prefs_ui(ctx, &mut state));
        assert_eq!(state.recording, Some(ShortcutKind::CaptureArea));
        run_frame(&ctx, Vec::new(), |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        });

        if cancel {
            run_frame(
                &ctx,
                vec![key_down(egui::Key::Escape, egui::Modifiers::default())],
                |ctx| {
                    let _ = draw_prefs_ui(ctx, &mut state);
                },
            );
        } else {
            run_frame(&ctx, vec![key_down(egui::Key::A, control_alt())], |ctx| {
                let _ = draw_prefs_ui(ctx, &mut state);
            });
            run_frame(&ctx, vec![key_up(egui::Key::A, control_alt())], |ctx| {
                let _ = draw_prefs_ui(ctx, &mut state);
            });
        }
        assert_eq!(state.recording, None, "the recorder must stop listening");

        let recorder = widget_id("record_area").expect("the area recorder is recorded");
        assert_eq!(
            ctx.memory(|memory| memory.focused()),
            Some(recorder),
            "the recorder keeps focus after it stops listening"
        );

        let modifiers = if shift {
            egui::Modifiers {
                shift: true,
                ..Default::default()
            }
        } else {
            egui::Modifiers::default()
        };
        run_frame(&ctx, vec![key_down(egui::Key::Tab, modifiers)], |ctx| {
            let _ = draw_prefs_ui(ctx, &mut state);
        });
        if shift {
            // A backward tab is applied on the next frame so the newly focused
            // widget reports that it gained focus.
            run_frame(&ctx, Vec::new(), |ctx| {
                let _ = draw_prefs_ui(ctx, &mut state);
            });
            assert_ne!(
                ctx.memory(|memory| memory.focused()),
                Some(recorder),
                "Shift+Tab must leave the idle recorder"
            );
        } else {
            assert_eq!(
                ctx.memory(|memory| memory.focused()),
                widget_id("reset_area"),
                "Tab must move from the idle recorder to reset_area"
            );
        }
    }
}

#[test]
fn test_prefs_field_selection_keeps_its_opaque_fill() {
    let ctx = egui::Context::default();
    crate::editor_ui::configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    crate::theme::apply(&ctx, ThemeSetting::Dark);
    let mut state = prefs_state();
    state.filename_template = "label".to_string();

    let id = focus_filename_template(&ctx, &mut state);
    select_template_chars(
        &ctx,
        id,
        egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(3)),
    );
    run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });

    let shapes = frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_prefs_ui(ctx, &mut state);
    });
    let field = find_text_shape(&shapes, |text| text.galley.text() == "label")
        .expect("the filename field paints the template");
    let fill = ctx.style().visuals.selection.bg_fill;
    assert_eq!(
        fill.a(),
        255,
        "the Preferences selection fill must stay opaque"
    );
    let colors = crate::test_support::text_vertex_colors(field);
    assert!(
        colors.contains(&fill),
        "the Preferences field must paint the opaque theme selection: {colors:?}"
    );
}

#[test]
fn test_record_rows_reset_to_defaults() {
    let ctx = egui::Context::default();
    crate::editor_ui::configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = prefs_state();
    state.record_area_hotkey = "⌃⌥A".to_string();
    state.record_fullscreen_hotkey = "⌘F12".to_string();

    click_widget(&ctx, "reset_record_area", |ctx| {
        draw_prefs_ui(ctx, &mut state)
    });
    assert_eq!(
        state.record_area_hotkey,
        minisnap_core::config::HotkeyConfig::default().record_area
    );
    assert_eq!(state.record_fullscreen_hotkey, "⌘F12");

    click_widget(&ctx, "reset_record_fullscreen", |ctx| {
        draw_prefs_ui(ctx, &mut state)
    });
    assert_eq!(
        state.record_fullscreen_hotkey,
        minisnap_core::config::HotkeyConfig::default().record_fullscreen
    );

    click_widget(&ctx, "record_recording_area", |ctx| {
        draw_prefs_ui(ctx, &mut state)
    });
    assert_eq!(state.recording, Some(ShortcutKind::RecordArea));
}
