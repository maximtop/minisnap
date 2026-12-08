use egui::{Align2, TextBuffer};

use crate::events::ShortcutKind;
use crate::hotkeys::shortcut_keycaps;
use crate::icons::Icon;
use crate::prefs_state::{
    ConfigOverwritePrompt, HostKeyPromptState, PrefsSaveStatus, PrefsState, PrefsTab, SftpAuthKind,
};
use crate::update_state::{UpdateRow, UpdateRowButton};
use crate::widgets::{ButtonKind, PillKind, RecorderFace};
use global_hotkey::hotkey::Modifiers;
#[cfg(feature = "gdrive")]
use minisnap_core::config::UploadDestination;
use minisnap_core::config::{HotkeyConfig, ThemeSetting, UpdateChannel};
use minisnap_core::filename::FileExtension;
use minisnap_core::upload::{HostKeyDecision, HostKeyStatus};

/// The Preferences tabs, with their widget key and visible label.
#[cfg(feature = "gdrive")]
const PREFS_TABS: [(PrefsTab, &str, &str); 3] = [
    (PrefsTab::GeneralHotkeys, "tab_general", "General"),
    (PrefsTab::Sftp, "tab_sftp", "SFTP"),
    (PrefsTab::GoogleDrive, "tab_gdrive", "Google Drive"),
];
/// The Preferences tabs without the feature-gated Drive tab.
#[cfg(not(feature = "gdrive"))]
const PREFS_TABS: [(PrefsTab, &str, &str); 2] = [
    (PrefsTab::GeneralHotkeys, "tab_general", "General"),
    (PrefsTab::Sftp, "tab_sftp", "SFTP"),
];

const FIELD_WIDTH: f32 = 260.0;
/// Default egui text field padding on each side.
const TEXT_FIELD_HORIZONTAL_MARGIN: i8 = 4;
/// Width of the port field beside the SFTP host.
const SFTP_PORT_FIELD_WIDTH: f32 = 72.0;
/// Maximum number of characters the filename template field accepts.
const FILENAME_TEMPLATE_CHAR_LIMIT: usize = 100;
/// Id of the panel that shows the latest operation message above the footer.
const OPERATION_STATUS_PANEL_ID: &str = "prefs_operation_status";
/// Height cap of the operation message before it scrolls.
const OPERATION_TEXT_MAX_HEIGHT: f32 = 96.0;
/// Id the overwrite prompt window uses for its area.
const OVERWRITE_WINDOW_TITLE: &str = "Overwrite config.toml?";
/// Size of the check mark beside an up-to-date software update.
const SOFTWARE_UPDATE_ICON: f32 = 14.0;
/// Token help shown on the filename template field.
const FILENAME_TOKEN_HELP: &str = "%Y — 4-digit year, %y — 2-digit year, %m — month, %d — day, %H — hour, %M — minutes, %S — seconds, %R — 5 random hex digits";
/// Filename tokens offered as chips, with their record keys and tooltips.
const FILENAME_TOKENS: [(&str, &str, &str); 7] = [
    ("%Y", "token_year", "Year"),
    ("%m", "token_month", "Month"),
    ("%d", "token_day", "Day"),
    ("%H", "token_hour", "Hour"),
    ("%M", "token_minute", "Minute"),
    ("%S", "token_second", "Second"),
    ("%R", "token_random", "Five random hex digits"),
];
/// Title of the host key prompt, also used as the id of its egui window.
const HOST_KEY_WINDOW_TITLE: &str = "Server Host Key";
/// Target outer width of the host key card.
const HOST_KEY_CARD_WIDTH: f32 = 420.0;
/// Margin kept between the host key card and the native window edge.
const HOST_KEY_CARD_MARGIN: f32 = 32.0;
/// Padding inside the host key card.
const HOST_KEY_CARD_PADDING: f32 = 18.0;
/// Width of the border around the host key card.
const HOST_KEY_CARD_BORDER_WIDTH: f32 = 1.0;

/// Outcome the Preferences window asks the app loop to act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrefsAction {
    None,
    Save,
    TestSftp,
    #[cfg(feature = "gdrive")]
    ConnectGDrive,
    #[cfg(feature = "gdrive")]
    DisconnectGDrive,
    Close,
    ConfirmOverwrite,
    ReloadConfig,
    CancelOverwrite,
    CheckForUpdates,
    InstallAndRelaunch,
}

fn button(ui: &mut egui::Ui, key: &'static str, kind: ButtonKind, label: &str) -> egui::Response {
    let response = crate::widgets::button(ui, kind, label);
    crate::widget_record::record_widget(key, &response);
    response
}

fn segment(ui: &mut egui::Ui, key: &'static str, selected: bool, label: &str) -> egui::Response {
    let response = crate::widgets::segment(ui, selected, label);
    crate::widget_record::record_widget(key, &response);
    response
}

fn enabled_button(
    ui: &mut egui::Ui,
    key: &'static str,
    enabled: bool,
    kind: ButtonKind,
    label: &str,
) -> egui::Response {
    let response = ui.add_enabled(enabled, |ui: &mut egui::Ui| {
        crate::widgets::button(ui, kind, label)
    });
    crate::widget_record::record_widget(key, &response);
    response
}

fn text_field(
    ui: &mut egui::Ui,
    key: &'static str,
    width: f32,
    edit: egui::TextEdit<'_>,
) -> egui::Response {
    let font_id = egui::FontSelection::default().resolve(ui.style());
    let margin = crate::widgets::centred_field_margin(ui, &font_id, TEXT_FIELD_HORIZONTAL_MARGIN);
    let inner_width = (width - margin.sum().x).max(0.0);
    let response = ui.add(
        edit.desired_width(inner_width)
            .background_color(crate::theme::tokens(ui.ctx()).field)
            .margin(margin)
            .min_size(egui::vec2(0.0, crate::theme::CONTROL_HEIGHT)),
    );
    let outer = response.clone().with_new_rect(response.rect + margin);
    crate::widget_record::record_widget(key, &outer);
    // egui expands the painted frame when the field has focus.
    let frame_rect = outer.rect.expand(ui.style().interact(&response).expansion);
    crate::widgets::focus_ring(
        ui,
        &outer.with_new_rect(frame_rect),
        crate::theme::RADIUS_MD,
    );
    response
}

fn token_chip(ui: &mut egui::Ui, key: &'static str, label: &str, tip: &str) -> egui::Response {
    let response = crate::widgets::token_chip(ui, label, tip);
    crate::widget_record::record_widget(key, &response);
    response
}

/// Id of the filename template field, shared by the field and its token chips.
fn filename_template_id() -> egui::Id {
    egui::Id::new("prefs_filename_template")
}

/// Insert a filename token at the stored selection of the template field.
///
/// The whole replacement is checked against the field limit before anything
/// is deleted, so a token never truncates the template.
fn insert_filename_token(ctx: &egui::Context, id: egui::Id, template: &mut String, token: &str) {
    let mut edit = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
    let char_count = template.chars().count();
    let (start, end) = edit
        .cursor
        .char_range()
        .map(|range| {
            let [min, max] = range.sorted();
            (min.index.min(char_count), max.index.min(char_count))
        })
        .unwrap_or((char_count, char_count));

    let new_length = char_count - (end - start) + token.chars().count();
    if new_length > FILENAME_TEMPLATE_CHAR_LIMIT {
        ctx.memory_mut(|memory| memory.request_focus(id));
        return;
    }

    template.delete_char_range(start..end);
    template.insert_text(token, start);

    let caret = egui::text::CCursor::new(start + token.chars().count());
    edit.cursor
        .set_char_range(Some(egui::text::CCursorRange::one(caret)));
    egui::TextEdit::store_state(ctx, id, edit);
    ctx.memory_mut(|memory| memory.request_focus(id));
}

#[cfg(feature = "gdrive")]
fn public_switch(ui: &mut egui::Ui, checked: &mut bool) -> egui::Response {
    let response = crate::widgets::switch(ui, checked);
    crate::widget_record::record_widget("gdrive_public_checkbox", &response);
    response
}

fn reset_button(ui: &mut egui::Ui, key: &'static str, tip: &str) -> egui::Response {
    let response = crate::widgets::icon_button(ui, Icon::Reset, tip, false);
    crate::widget_record::record_widget(key, &response);
    response
}

/// Where the last painted rectangle of one recorder is remembered.
fn recorder_rect_key(kind: ShortcutKind) -> egui::Id {
    match kind {
        ShortcutKind::CaptureArea => egui::Id::new("prefs_recorder_area_rect"),
        ShortcutKind::CaptureFullscreen => egui::Id::new("prefs_recorder_fullscreen_rect"),
        ShortcutKind::RecordArea => egui::Id::new("prefs_recorder_record_area_rect"),
        ShortcutKind::RecordFullscreen => egui::Id::new("prefs_recorder_record_fullscreen_rect"),
    }
}

/// Stop listening when this frame's pointer press landed outside the recorder.
fn resolve_outside_recorder_click(ctx: &egui::Context, state: &mut PrefsState) {
    let Some(armed) = state.recording else {
        return;
    };
    if !ctx.input(|input| input.pointer.any_pressed()) {
        return;
    }
    let Some(position) = ctx.input(|input| input.pointer.interact_pos()) else {
        return;
    };
    let inside = ctx
        .data(|data| data.get_temp::<egui::Rect>(recorder_rect_key(armed)))
        .is_some_and(|rect| rect.contains(position));
    if !inside {
        state.recording = None;
    }
}

/// Offer the frame's key presses to the listening recorder before any control
/// can handle them.
fn take_recorded_keys(ctx: &egui::Context, state: &mut PrefsState) {
    if !state.is_listening() {
        return;
    }
    if !ctx.input(|input| input.focused) {
        state.recording = None;
        return;
    }

    let mut decided = false;
    ctx.input_mut(|input| {
        let mut kept = Vec::with_capacity(input.events.len());
        for event in input.events.drain(..) {
            match event {
                egui::Event::Key {
                    pressed: true,
                    repeat: false,
                    key,
                    physical_key,
                    modifiers,
                } if !decided => {
                    let chosen = physical_key.unwrap_or(key);
                    state.record_key(hotkey_modifiers(&modifiers), Some(chosen.name()));
                    if state.recording.is_none() {
                        decided = true;
                    }
                }
                egui::Event::Key { .. }
                | egui::Event::Text(_)
                | egui::Event::Ime(_)
                | egui::Event::Copy
                | egui::Event::Cut
                | egui::Event::Paste(_) => {}
                other => kept.push(other),
            }
        }
        input.events = kept;
    });
}

/// The global hotkey modifiers the given egui modifiers describe.
fn hotkey_modifiers(modifiers: &egui::Modifiers) -> Modifiers {
    let mut result = Modifiers::empty();
    if modifiers.ctrl {
        result |= Modifiers::CONTROL;
    }
    if modifiers.alt {
        result |= Modifiers::ALT;
    }
    if modifiers.shift {
        result |= Modifiers::SHIFT;
    }
    if modifiers.mac_cmd {
        result |= Modifiers::SUPER;
    }
    result
}

/// Whether a recorder response was activated by a fresh press, not a repeat.
fn recorder_activation(ui: &egui::Ui, response: &egui::Response) -> bool {
    if !response.clicked() {
        return false;
    }
    let (fresh, repeated) = ui.input(|input| {
        let mut fresh = false;
        let mut repeated = false;
        for event in &input.events {
            if let egui::Event::Key {
                key: egui::Key::Enter | egui::Key::Space,
                pressed: true,
                repeat,
                ..
            } = event
            {
                if *repeat {
                    repeated = true;
                } else {
                    fresh = true;
                }
            }
        }
        (fresh, repeated)
    });
    fresh || !repeated
}

/// Draw one shortcut row's recorder and apply its activation to the draft.
fn draw_shortcut_recorder(
    ui: &mut egui::Ui,
    state: &mut PrefsState,
    kind: ShortcutKind,
    key: &'static str,
    id: egui::Id,
) {
    let spec = match kind {
        ShortcutKind::CaptureArea => state.capture_area_hotkey.clone(),
        ShortcutKind::CaptureFullscreen => state.capture_fullscreen_hotkey.clone(),
        ShortcutKind::RecordArea => state.record_area_hotkey.clone(),
        ShortcutKind::RecordFullscreen => state.record_fullscreen_hotkey.clone(),
    };
    let armed = state.recording == Some(kind);
    let caps = if armed {
        None
    } else {
        crate::hotkeys::parse_hotkey(&spec)
            .ok()
            .map(shortcut_keycaps)
    };
    let face = if armed {
        RecorderFace::Listening
    } else {
        match &caps {
            Some(caps) => RecorderFace::Keycaps(caps),
            None => RecorderFace::Invalid(&spec),
        }
    };
    let response = crate::widgets::shortcut_recorder(ui, id, face);
    crate::widget_record::record_widget(key, &response);
    ui.ctx()
        .data_mut(|data| data.insert_temp(recorder_rect_key(kind), response.rect));

    if recorder_activation(ui, &response) {
        if armed {
            state.recording = None;
        } else {
            state.recording = Some(kind);
            response.request_focus();
            ui.ctx().request_repaint();
        }
    }
}

/// Draw the Preferences window and report the requested action.
pub fn draw_prefs_ui(ctx: &egui::Context, state: &mut PrefsState) -> PrefsAction {
    let mut action = PrefsAction::None;
    let prompt_open = state.pending_overwrite.is_some();
    if prompt_open {
        state.recording = None;
    }
    resolve_outside_recorder_click(ctx, state);
    take_recorded_keys(ctx, state);

    crate::widgets::top_bar(ctx, "prefs_tabs", |ui| {
        let labels: Vec<&str> = PREFS_TABS.iter().map(|(_, _, label)| *label).collect();
        let width = crate::widgets::segmented_width(ui, &labels);
        let centered_left = ui.max_rect().center().x - width / 2.0;
        let extra = centered_left - ui.cursor().left();
        if extra > 0.0 {
            ui.add_space(extra);
        }

        crate::widgets::bar_group(ui, width, crate::theme::SPACE_SM, false, |ui| {
            crate::widgets::segmented_group(ui, |ui| {
                for (tab, key, label) in PREFS_TABS {
                    let response = ui.add_enabled(!prompt_open, |ui: &mut egui::Ui| {
                        segment(ui, key, state.active_tab == tab, label)
                    });
                    if response.clicked() {
                        state.active_tab = tab;
                        state.recording = None;
                    }
                }
            });
        });
    });

    let status_before = state.save_status();
    crate::widgets::bottom_bar(ctx, "prefs_actions", |ui| {
        let (kind, label) = save_status_pill(status_before);
        let gap = crate::theme::SPACE_SM;
        let actions_width = crate::widgets::button_width(ui, "Close")
            + crate::widgets::button_width(ui, "Save")
            + gap;
        let status_width = (ui.available_width() - actions_width - gap).max(0.0);
        let status = ui.allocate_ui_with_layout(
            egui::vec2(status_width, crate::theme::CONTROL_HEIGHT),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| crate::widgets::status_pill(ui, kind, label),
        );
        crate::widget_record::record_widget_rect("save_status", status.response.rect);

        crate::widgets::bar_group(ui, actions_width, gap, true, |ui| {
            if enabled_button(ui, "close", !prompt_open, ButtonKind::Default, "Close").clicked() {
                action = PrefsAction::Close;
            }
            if enabled_button(ui, "save", !prompt_open, ButtonKind::Primary, "Save").clicked() {
                action = PrefsAction::Save;
            }
        });
    });

    if let Some((message, is_error)) = &state.status_banner {
        let tokens = crate::theme::tokens(ctx);
        let kind = if *is_error {
            PillKind::Danger
        } else {
            PillKind::Success
        };
        let color = match kind {
            PillKind::Danger => tokens.danger,
            PillKind::Success => tokens.success,
            PillKind::Neutral | PillKind::Busy => tokens.fg,
        };
        let panel = egui::TopBottomPanel::bottom(OPERATION_STATUS_PANEL_ID)
            .frame(
                egui::Frame::NONE
                    .fill(tokens.chrome)
                    .inner_margin(egui::Margin::symmetric(
                        crate::theme::SPACE_MD as i8,
                        crate::theme::SPACE_SM as i8,
                    )),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(OPERATION_TEXT_MAX_HEIGHT)
                    .show(ui, |ui| {
                        ui.add(egui::Label::new(egui::RichText::new(message).color(color)).wrap());
                    });
            });
        crate::widget_record::record_widget_rect("operation_panel", panel.response.rect);
    }

    egui::CentralPanel::default().show(ctx, |ui| {
        ui.add_enabled_ui(!prompt_open, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                egui::Frame::NONE
                    .inner_margin(egui::Margin::from(crate::theme::SPACE_LG))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = crate::theme::SPACE_LG;
                        match state.active_tab {
                            PrefsTab::GeneralHotkeys => draw_general_tab(ui, state, &mut action),
                            PrefsTab::Sftp => draw_sftp_tab(ui, state, &mut action),
                            #[cfg(feature = "gdrive")]
                            PrefsTab::GoogleDrive => draw_gdrive_tab(ui, state, &mut action),
                        }
                    });
            });
        });
    });

    let status_after = state.save_status();
    if status_before != status_after {
        ctx.request_repaint();
    }

    if let Some(prompt) = state.pending_overwrite.as_ref() {
        draw_overwrite_dialog(ctx, prompt, &mut action);
    }

    action
}

/// The footer pill for a save status.
fn save_status_pill(status: PrefsSaveStatus) -> (PillKind, &'static str) {
    match status {
        PrefsSaveStatus::NoChanges => (PillKind::Neutral, "No changes"),
        PrefsSaveStatus::UnsavedChanges => (PillKind::Neutral, "Unsaved changes"),
        PrefsSaveStatus::Saved => (PillKind::Success, "Preferences saved"),
    }
}

/// One status line and its button for the **Software update** row.
fn draw_software_update(ui: &mut egui::Ui, state: &PrefsState, action: &mut PrefsAction) {
    let row = &state.update_row;
    let text = row.text();
    let (key, label) = match row.button() {
        UpdateRowButton::Check => ("software_update_check", "Check for Updates"),
        UpdateRowButton::Install => ("software_update_install", "Install and Relaunch"),
    };
    let gap = crate::theme::SPACE_SM;
    let width = ui.available_width().max(0.0);
    let status_width = (width - crate::widgets::button_width(ui, label) - gap).max(0.0);

    ui.horizontal_top(|ui| {
        let status = ui.allocate_ui_with_layout(
            egui::Vec2::new(status_width, crate::theme::CONTROL_HEIGHT),
            egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true),
            |ui| {
                if matches!(row, UpdateRow::UpToDate) {
                    let tokens = crate::theme::tokens(ui.ctx());
                    ui.spacing_mut().item_spacing.x = crate::theme::SPACE_SM;
                    let (rect, _) = ui.allocate_exact_size(
                        egui::Vec2::splat(SOFTWARE_UPDATE_ICON),
                        egui::Sense::hover(),
                    );
                    crate::icons::paint(ui, Icon::Check, rect, tokens.success);
                    ui.add(
                        egui::Label::new(egui::RichText::new(text).color(tokens.success))
                            .wrap_mode(egui::TextWrapMode::Wrap)
                            .selectable(false),
                    )
                } else {
                    let kind = if matches!(row, UpdateRow::Failed(_)) {
                        PillKind::Danger
                    } else if row.spinner() {
                        PillKind::Busy
                    } else {
                        PillKind::Neutral
                    };
                    crate::widgets::status_pill_wrapped(ui, kind, &text, status_width)
                }
            },
        );
        crate::widget_record::record_widget("software_update_status", &status.inner);

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let kind = if row.primary() {
                ButtonKind::Primary
            } else {
                ButtonKind::Default
            };
            if enabled_button(ui, key, row.enabled(), kind, label).clicked() {
                *action = match row.button() {
                    UpdateRowButton::Check => PrefsAction::CheckForUpdates,
                    UpdateRowButton::Install => PrefsAction::InstallAndRelaunch,
                };
            }
        });
    });
}

fn draw_overwrite_dialog(
    ctx: &egui::Context,
    prompt: &ConfigOverwritePrompt,
    action: &mut PrefsAction,
) {
    let area_id = egui::Id::new(OVERWRITE_WINDOW_TITLE);
    let old_size = ctx
        .memory(|memory| memory.area_rect(area_id))
        .map(|rect| rect.size());
    let window = egui::Window::new(OVERWRITE_WINDOW_TITLE)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            let danger = crate::theme::tokens(ctx).danger;
            match prompt {
                ConfigOverwritePrompt::Malformed(error) => {
                    ui.colored_label(danger, "config.toml could not be read.");
                    ui.label(error);
                    ui.label(
                        "Preferences was opened with default or earlier values. Overwriting replaces config.toml with the current form values.",
                    );
                }
                ConfigOverwritePrompt::Repaired => {
                    ui.colored_label(
                        danger,
                        "config.toml was repaired on disk after Preferences opened.",
                    );
                    ui.label(
                        "Preferences still shows the draft loaded while config.toml was malformed. Reload to keep the repaired file, or Overwrite to replace it.",
                    );
                }
            }

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let cancel = button(ui, "overwrite_cancel", ButtonKind::Default, "Cancel");
                if ctx.memory(|memory| memory.focused().is_none()) {
                    cancel.request_focus();
                }
                if cancel.clicked() {
                    *action = PrefsAction::CancelOverwrite;
                }
                if matches!(prompt, ConfigOverwritePrompt::Repaired)
                    && button(ui, "overwrite_reload", ButtonKind::Default, "Reload").clicked()
                {
                    *action = PrefsAction::ReloadConfig;
                }
                if button(ui, "overwrite_confirm", ButtonKind::Default, "Overwrite").clicked() {
                    *action = PrefsAction::ConfirmOverwrite;
                }
            });

            if ctx.input(|input| input.key_pressed(egui::Key::Escape))
                && *action == PrefsAction::None
            {
                *action = PrefsAction::CancelOverwrite;
            }
        });

    if let Some(window) = window {
        crate::widget_record::record_widget_rect("overwrite_panel", window.response.rect);
        if let Some(old_size) = old_size
            && old_size != window.response.rect.size()
        {
            ctx.request_repaint();
        }
    }
}

fn draw_general_tab(ui: &mut egui::Ui, state: &mut PrefsState, action: &mut PrefsAction) {
    let defaults = HotkeyConfig::default();
    let appearance = crate::widgets::form_group(ui, "Appearance", |ui| {
        let label = crate::widgets::form_row(ui, "Theme", true, |ui| {
            crate::widgets::segmented_group(ui, |ui| {
                for (setting, key, label) in [
                    (ThemeSetting::System, "theme_system", "System"),
                    (ThemeSetting::Light, "theme_light", "Light"),
                    (ThemeSetting::Dark, "theme_dark", "Dark"),
                ] {
                    if segment(ui, key, state.theme == setting, label).clicked() {
                        state.theme = setting;
                    }
                }
            });
        });
        crate::widget_record::record_widget("theme_label", &label);
    });
    crate::widget_record::record_widget_rect("appearance_group", appearance);

    let capture = crate::widgets::form_group(ui, "Capture", |ui| {
        let label = crate::widgets::form_row(ui, "After capture", true, |ui| {
            let response = crate::widgets::switch(ui, &mut state.copy_on_capture);
            crate::widget_record::record_widget("copy_on_capture_switch", &response);
            let muted = crate::theme::tokens(ui.ctx()).muted;
            ui.add(
                egui::Label::new(egui::RichText::new("Copy to the clipboard").color(muted))
                    .selectable(false),
            );
        });
        crate::widget_record::record_widget("copy_on_capture_label", &label);
    });
    crate::widget_record::record_widget_rect("capture_group", capture);

    #[cfg(feature = "gdrive")]
    let upload = crate::widgets::form_group(ui, "Upload", |ui| {
        let label = crate::widgets::form_row(ui, "Default upload", true, |ui| {
            crate::widgets::segmented_group(ui, |ui| {
                for (destination, key, label) in [
                    (UploadDestination::Sftp, "default_upload_sftp", "SFTP"),
                    (
                        UploadDestination::GDrive,
                        "default_upload_gdrive",
                        "Google Drive",
                    ),
                ] {
                    if segment(ui, key, state.default_upload == destination, label).clicked() {
                        state.default_upload = destination;
                    }
                }
            });
        });
        crate::widget_record::record_widget("default_upload_label", &label);
    });
    #[cfg(feature = "gdrive")]
    crate::widget_record::record_widget_rect("upload_group", upload);

    let selected_channel = state
        .update_channel
        .unwrap_or(state.effective_update_channel);
    let updates = crate::widgets::form_group(ui, "Updates", |ui| {
        let label = crate::widgets::form_row(ui, "Update channel", true, |ui| {
            crate::widgets::segmented_group(ui, |ui| {
                for (channel, key, label) in [
                    (UpdateChannel::Stable, "update_channel_stable", "Stable"),
                    (UpdateChannel::Nightly, "update_channel_nightly", "Nightly"),
                ] {
                    let selected = selected_channel == channel;
                    if segment(ui, key, selected, label).clicked() && !selected {
                        state.update_channel = Some(channel);
                    }
                }
            });
        });
        crate::widget_record::record_widget("update_channel_label", &label);

        crate::widgets::form_row(ui, "Running version", false, |ui| {
            let response = ui.add(
                egui::Label::new(format!("Version {}", state.running_version)).selectable(false),
            );
            crate::widget_record::record_widget("running_version", &response);
        });

        crate::widgets::form_row(ui, "Software update", false, |ui| {
            draw_software_update(ui, state, action);
        });
    });
    crate::widget_record::record_widget_rect("updates_group", updates);

    let shortcuts = crate::widgets::form_group(ui, "Capture and recording shortcuts", |ui| {
        crate::widgets::form_row(ui, "Capture area", true, |ui| {
            draw_shortcut_recorder(
                ui,
                state,
                ShortcutKind::CaptureArea,
                "record_area",
                egui::Id::new("prefs_capture_area"),
            );
            if reset_button(
                ui,
                "reset_area",
                &format!("Reset to {}", defaults.capture_area),
            )
            .clicked()
            {
                state.reset_shortcut(ShortcutKind::CaptureArea);
            }
        });
        crate::widgets::form_row(ui, "Capture fullscreen", false, |ui| {
            draw_shortcut_recorder(
                ui,
                state,
                ShortcutKind::CaptureFullscreen,
                "record_fullscreen",
                egui::Id::new("prefs_capture_fullscreen"),
            );
            if reset_button(
                ui,
                "reset_fullscreen",
                &format!("Reset to {}", defaults.capture_fullscreen),
            )
            .clicked()
            {
                state.reset_shortcut(ShortcutKind::CaptureFullscreen);
            }
        });
        crate::widgets::form_row(ui, "Record area", false, |ui| {
            draw_shortcut_recorder(
                ui,
                state,
                ShortcutKind::RecordArea,
                "record_recording_area",
                egui::Id::new("prefs_record_area"),
            );
            if reset_button(
                ui,
                "reset_record_area",
                &format!("Reset to {}", defaults.record_area),
            )
            .clicked()
            {
                state.reset_shortcut(ShortcutKind::RecordArea);
            }
        });
        crate::widgets::form_row(ui, "Record fullscreen", false, |ui| {
            draw_shortcut_recorder(
                ui,
                state,
                ShortcutKind::RecordFullscreen,
                "record_recording_fullscreen",
                egui::Id::new("prefs_record_fullscreen"),
            );
            if reset_button(
                ui,
                "reset_record_fullscreen",
                &format!("Reset to {}", defaults.record_fullscreen),
            )
            .clicked()
            {
                state.reset_shortcut(ShortcutKind::RecordFullscreen);
            }
        });
    });
    crate::widget_record::record_widget_rect("shortcuts_group", shortcuts);

    if !state.hotkey_warnings.is_empty() {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = crate::theme::SPACE_SM;
            ui.heading("Shortcut Conflicts");
            let danger = crate::theme::tokens(ui.ctx()).danger;
            for warning in &state.hotkey_warnings {
                ui.colored_label(danger, warning);
            }
        });
    }

    let filename = crate::widgets::form_group(ui, "Filename", |ui| {
        crate::widgets::form_row(ui, "Template", true, |ui| {
            text_field(
                ui,
                "filename_template_input",
                FIELD_WIDTH,
                egui::TextEdit::singleline(&mut state.filename_template)
                    .id(filename_template_id())
                    .hint_text(minisnap_core::filename::DEFAULT_FILENAME_TEMPLATE)
                    .char_limit(FILENAME_TEMPLATE_CHAR_LIMIT),
            )
            .on_hover_text(FILENAME_TOKEN_HELP);
        });

        crate::widgets::form_row(ui, "Insert", false, |ui| {
            for (token, key, tip) in FILENAME_TOKENS {
                if token_chip(ui, key, token, tip).clicked() {
                    insert_filename_token(
                        ui.ctx(),
                        filename_template_id(),
                        &mut state.filename_template,
                        token,
                    );
                }
            }
        });

        crate::widgets::form_row(ui, "Preview", false, |ui| {
            ui.add(egui::Label::new(minisnap_core::filename::preview_filename(
                &state.filename_template,
                FileExtension::Png,
            )));
        });
    });
    crate::widget_record::record_widget_rect("filename_group", filename);
}

fn draw_sftp_tab(ui: &mut egui::Ui, state: &mut PrefsState, action: &mut PrefsAction) {
    let server = crate::widgets::form_group(ui, "Server", |ui| {
        crate::widgets::form_row(ui, "Host and port", true, |ui| {
            // The host grows to fill the row, so the two inputs stay together
            // instead of the port wrapping below the host.
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = crate::theme::SPACE_SM;
                let port_width = SFTP_PORT_FIELD_WIDTH;
                let host_width =
                    (ui.available_width() - port_width - crate::theme::SPACE_SM).max(0.0);
                text_field(
                    ui,
                    "sftp_host",
                    host_width,
                    egui::TextEdit::singleline(&mut state.sftp_host)
                        .id(egui::Id::new("prefs_sftp_host")),
                );
                text_field(
                    ui,
                    "sftp_port",
                    port_width,
                    egui::TextEdit::singleline(&mut state.sftp_port)
                        .id(egui::Id::new("prefs_sftp_port")),
                );
            });
        });

        crate::widgets::form_row(ui, "Username", false, |ui| {
            let width = ui.available_width();
            text_field(
                ui,
                "sftp_username",
                width,
                egui::TextEdit::singleline(&mut state.sftp_username)
                    .id(egui::Id::new("prefs_sftp_username")),
            );
        });

        crate::widgets::form_row(ui, "Authentication", false, |ui| {
            crate::widgets::segmented_group(ui, |ui| {
                for (kind, key, label) in [
                    (SftpAuthKind::SshAgent, "auth_ssh_agent", "SSH Agent"),
                    (
                        SftpAuthKind::PrivateKeyFile,
                        "auth_private_key",
                        "Private Key",
                    ),
                    (SftpAuthKind::Password, "auth_password", "Password"),
                ] {
                    if segment(ui, key, state.sftp_auth_kind == kind, label).clicked() {
                        state.sftp_auth_kind = kind;
                    }
                }
            });
        });

        match state.sftp_auth_kind {
            SftpAuthKind::PrivateKeyFile => {
                crate::widgets::form_row(ui, "Key path", false, |ui| {
                    let width = ui.available_width();
                    text_field(
                        ui,
                        "sftp_key_path",
                        width,
                        egui::TextEdit::singleline(&mut state.sftp_key_path)
                            .id(egui::Id::new("prefs_sftp_key_path")),
                    );
                });
                crate::widgets::form_row(ui, "Passphrase", false, |ui| {
                    let width = ui.available_width();
                    text_field(
                        ui,
                        "sftp_passphrase",
                        width,
                        egui::TextEdit::singleline(&mut state.sftp_passphrase)
                            .id(egui::Id::new("prefs_sftp_passphrase"))
                            .password(true),
                    );
                });
            }
            SftpAuthKind::Password => {
                crate::widgets::form_row(ui, "Password", false, |ui| {
                    let width = ui.available_width();
                    text_field(
                        ui,
                        "sftp_password",
                        width,
                        egui::TextEdit::singleline(&mut state.sftp_password)
                            .id(egui::Id::new("prefs_sftp_password"))
                            .password(true),
                    );
                });
            }
            SftpAuthKind::SshAgent => {}
        }
    });
    crate::widget_record::record_widget_rect("server_group", server);

    crate::widgets::form_group(ui, "Destination", |ui| {
        crate::widgets::form_row(ui, "Remote directory", true, |ui| {
            let width = ui.available_width();
            text_field(
                ui,
                "sftp_remote_dir",
                width,
                egui::TextEdit::singleline(&mut state.sftp_remote_dir)
                    .id(egui::Id::new("prefs_sftp_remote_dir")),
            );
        });
        crate::widgets::form_row(ui, "Public base URL", false, |ui| {
            let width = ui.available_width();
            text_field(
                ui,
                "sftp_public_base_url",
                width,
                egui::TextEdit::singleline(&mut state.sftp_public_base_url)
                    .id(egui::Id::new("prefs_sftp_public_base_url")),
            );
        });
    });

    ui.horizontal(|ui| {
        if enabled_button(
            ui,
            "test_connection",
            !state.sftp_test_in_progress,
            ButtonKind::Default,
            "Test Connection",
        )
        .clicked()
        {
            *action = PrefsAction::TestSftp;
        }

        if state.sftp_test_in_progress {
            crate::widgets::status_pill(ui, PillKind::Busy, "Testing connection...");
        }
    });
}

#[cfg(feature = "gdrive")]
fn draw_gdrive_tab(ui: &mut egui::Ui, state: &mut PrefsState, action: &mut PrefsAction) {
    let auth_in_progress = state.gdrive_auth_in_progress;

    ui.add_enabled_ui(!auth_in_progress, |ui| {
        crate::widgets::form_group(ui, "Account", |ui| {
            crate::widgets::form_row(ui, "Status", true, |ui| {
                if state.gdrive_connected {
                    crate::widgets::status_pill(ui, PillKind::Success, "Connected");
                } else {
                    crate::widgets::status_pill(ui, PillKind::Neutral, "Not connected");
                }

                if auth_in_progress {
                    enabled_button(
                        ui,
                        "connect_gdrive",
                        false,
                        ButtonKind::Default,
                        "Authorizing...",
                    );
                } else if enabled_button(
                    ui,
                    "connect_gdrive",
                    true,
                    ButtonKind::Default,
                    "Connect Google Account",
                )
                .clicked()
                {
                    *action = PrefsAction::ConnectGDrive;
                }

                if enabled_button(
                    ui,
                    "disconnect_gdrive",
                    state.gdrive_connected && !auth_in_progress,
                    ButtonKind::Default,
                    "Disconnect",
                )
                .clicked()
                {
                    *action = PrefsAction::DisconnectGDrive;
                }
            });
        });

        crate::widgets::form_group(ui, "OAuth client", |ui| {
            crate::widgets::form_row(ui, "Client ID", true, |ui| {
                let width = ui.available_width();
                text_field(
                    ui,
                    "gdrive_client_id_input",
                    width,
                    egui::TextEdit::singleline(&mut state.gdrive_client_id)
                        .id(egui::Id::new("prefs_gdrive_client_id")),
                );
            });
            crate::widgets::form_row(ui, "Client secret", false, |ui| {
                let width = ui.available_width();
                text_field(
                    ui,
                    "gdrive_client_secret_input",
                    width,
                    egui::TextEdit::singleline(&mut state.gdrive_client_secret)
                        .id(egui::Id::new("prefs_gdrive_client_secret"))
                        .password(true)
                        .hint_text("Optional for desktop clients"),
                );
            });
        });

        let uploads = crate::widgets::form_group(ui, "Uploads", |ui| {
            crate::widgets::form_row(ui, "Folder ID or URL", true, |ui| {
                let width = ui.available_width();
                text_field(
                    ui,
                    "gdrive_folder_input",
                    width,
                    egui::TextEdit::singleline(&mut state.gdrive_folder_input)
                        .id(egui::Id::new("prefs_gdrive_folder"))
                        .hint_text("Paste a Drive folder URL or ID; leave empty for My Drive"),
                );
            });
            crate::widgets::form_row(ui, "Public by default", false, |ui| {
                public_switch(ui, &mut state.gdrive_public_by_default);
                let muted = crate::theme::tokens(ui.ctx()).muted;
                ui.add(
                    egui::Label::new(
                        egui::RichText::new("Anyone with the link can open the file").color(muted),
                    )
                    .selectable(false),
                );
            });
        });
        crate::widget_record::record_widget_rect("uploads_group", uploads);
    });

    crate::widgets::form_group(ui, "How to create an OAuth client", |ui| {
        egui::Frame::NONE
            .inner_margin(egui::Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = crate::theme::SPACE_SM;
                for step in [
                    "1. Open console.cloud.google.com and create or select a project.",
                    "2. Enable the Google Drive API for that project.",
                    "3. Create an OAuth client ID of type Desktop app.",
                    "4. Paste the client ID above and click Connect Google Account (saves Google Drive settings).",
                ] {
                    ui.add(egui::Label::new(step));
                }
            });
    });
}

/// Draw the modal host key prompt and report the chosen decision.
pub fn draw_host_key_dialog(
    ctx: &egui::Context,
    state: &HostKeyPromptState,
) -> Option<HostKeyDecision> {
    let mut decision = None;
    let tokens = crate::theme::tokens(ctx);
    let native_width = ctx.screen_rect().width();
    let outer_width = HOST_KEY_CARD_WIDTH
        .min(native_width - HOST_KEY_CARD_MARGIN)
        .max(0.0);
    let content_width =
        (outer_width - 2.0 * (HOST_KEY_CARD_PADDING + HOST_KEY_CARD_BORDER_WIDTH)).max(0.0);
    let frame = egui::Frame::NONE
        .fill(tokens.surface)
        .stroke(egui::Stroke::new(HOST_KEY_CARD_BORDER_WIDTH, tokens.border))
        .corner_radius(crate::theme::RADIUS_LG)
        .inner_margin(egui::Margin::same(HOST_KEY_CARD_PADDING as i8))
        .outer_margin(egui::Margin::ZERO);

    let window = egui::Window::new(HOST_KEY_WINDOW_TITLE)
        .id(egui::Id::new(HOST_KEY_WINDOW_TITLE))
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .frame(frame)
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = crate::theme::SPACE_MD;
            ui.set_width(content_width);
            match &state.status {
                HostKeyStatus::Matched => {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new("The server host key matches the saved key.")
                                .color(tokens.muted),
                        )
                        .wrap(),
                    );
                }
                HostKeyStatus::Unknown {
                    host,
                    key_type,
                    fingerprint_sha256,
                } => {
                    host_key_mixed_line(
                        ui,
                        "The host key of ",
                        host,
                        " is not known yet.",
                        tokens.muted,
                        tokens.fg,
                    );
                    host_key_line(ui, "Key type: ", key_type);
                    host_key_line(ui, "Fingerprint: ", fingerprint_sha256);
                    host_key_actions(ui, &["Trust and Save", "Cancel"], |ui| {
                        if button(ui, "trust_and_save", ButtonKind::Primary, "Trust and Save")
                            .clicked()
                        {
                            decision = Some(HostKeyDecision::TrustAndSave);
                        }
                        if button(ui, "cancel", ButtonKind::Default, "Cancel").clicked() {
                            decision = Some(HostKeyDecision::Cancel);
                        }
                    });
                }
                HostKeyStatus::Mismatch {
                    host,
                    key_type,
                    old_fingerprint,
                    new_fingerprint,
                } => {
                    host_key_mixed_line(
                        ui,
                        "Warning: the host key of ",
                        host,
                        " has changed.",
                        tokens.danger,
                        tokens.danger,
                    );
                    host_key_line(ui, "Key type: ", key_type);
                    host_key_line(ui, "Saved fingerprint: ", old_fingerprint);
                    host_key_line(ui, "New fingerprint: ", new_fingerprint);
                    host_key_actions(ui, &["Cancel", "Replace Key and Continue"], |ui| {
                        let cancel = button(ui, "cancel", ButtonKind::Default, "Cancel");
                        if ctx.memory(|memory| memory.focused().is_none()) {
                            cancel.request_focus();
                        }
                        if cancel.clicked() {
                            decision = Some(HostKeyDecision::Cancel);
                        }
                        if button(
                            ui,
                            "replace_key",
                            ButtonKind::Default,
                            "Replace Key and Continue",
                        )
                        .clicked()
                        {
                            decision = Some(HostKeyDecision::ReplaceAndContinue);
                        }
                    });
                }
            }
        });

    if let Some(window) = window {
        crate::widget_record::record_widget_rect("host_key_panel", window.response.rect);
    }

    decision
}

/// Draw one host key prompt line: a muted label and a monospace value.
fn host_key_line(ui: &mut egui::Ui, label: &str, value: &str) {
    let tokens = crate::theme::tokens(ui.ctx());
    let body = egui::TextStyle::Body.resolve(ui.style());
    let mut job = egui::text::LayoutJob::default();
    job.wrap.break_anywhere = true;
    job.append(
        label,
        0.0,
        egui::TextFormat::simple(body.clone(), tokens.muted),
    );
    job.append(
        value,
        0.0,
        egui::TextFormat::simple(egui::FontId::monospace(body.size), tokens.fg),
    );
    ui.add(egui::Label::new(job).wrap());
}

/// Draw one wrapping host key prompt line with a monospace value inside it.
fn host_key_mixed_line(
    ui: &mut egui::Ui,
    prefix: &str,
    value: &str,
    suffix: &str,
    label_color: egui::Color32,
    value_color: egui::Color32,
) {
    let body = egui::TextStyle::Body.resolve(ui.style());
    let mut job = egui::text::LayoutJob::default();
    job.wrap.break_anywhere = true;
    job.append(
        prefix,
        0.0,
        egui::TextFormat::simple(body.clone(), label_color),
    );
    job.append(
        value,
        0.0,
        egui::TextFormat::simple(egui::FontId::monospace(body.size), value_color),
    );
    job.append(suffix, 0.0, egui::TextFormat::simple(body, label_color));
    ui.add(egui::Label::new(job).wrap());
}

/// Draw a host key prompt button row aligned to the trailing edge.
fn host_key_actions(ui: &mut egui::Ui, labels: &[&str], add: impl FnOnce(&mut egui::Ui)) {
    let gap = crate::theme::SPACE_SM;
    let total = labels
        .iter()
        .map(|label| crate::widgets::button_width(ui, label))
        .sum::<f32>()
        + gap * labels.len().saturating_sub(1) as f32;
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), crate::theme::CONTROL_HEIGHT),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = gap;
            let slack = ui.available_width() - total;
            if slack > 0.0 {
                ui.add_space(slack);
            }
            add(ui);
        },
    );
}

#[cfg(test)]
#[path = "prefs_ui_tests.rs"]
mod tests;
