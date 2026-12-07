//! The Screen Recording onboarding window content.
//!
//! [`draw_onboarding`] only draws the current screen and reports the user's
//! request as an [`OnboardingAction`]; the app loop carries it out.

use egui::{Align, Layout, RichText, Sense, Vec2};

use crate::hotkeys::{parse_hotkey, shortcut_keycaps};
use crate::icons::{self, Icon};
use crate::onboarding_state::{OnboardingEvent, OnboardingScreen, OnboardingWindowState};
use crate::theme;
use crate::widgets::{self, ButtonKind};

/// Native window title, also drawn in the top bar.
pub const ONBOARDING_TITLE: &str = "Allow Screen Recording";

/// Title of the permission form group.
const GROUP_TITLE: &str = "Permission";
/// Label of the permission status row.
const STATUS_LABEL: &str = "Screen Recording";
/// Side of the status icon.
const ONBOARDING_STATUS_ICON: f32 = 16.0;
/// Text of the status row when the permission is missing.
const NOT_GRANTED_TEXT: &str = "Not granted";
/// Text of the status row when the permission is granted.
const GRANTED_TEXT: &str = "Granted";
/// Text of the status row when a relaunch still found the permission missing.
const STILL_MISSING_TEXT: &str = "Still not granted";
/// Explanation shown before access is requested.
const INTRO_TEXT: &str = "Minisnap captures the screen and records silent screencasts \
                         with the macOS screencapture tool. macOS asks for Screen \
                         Recording access once. A recording starts only when you ask \
                         for it, and a capture or recording goes only to the \
                         destination you choose.";
/// Instruction shown while the permission is still missing.
const AWAITING_TEXT: &str = "Turn on minisnap in the list, then relaunch.";

/// Event the onboarding window reports back to the app loop.
pub type OnboardingAction = OnboardingEvent;

/// Draw the onboarding window and report the requested action.
pub fn draw_onboarding(
    ctx: &egui::Context,
    state: &OnboardingWindowState,
) -> Option<OnboardingAction> {
    let mut action = None;
    if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        action = Some(OnboardingAction::Close);
    }

    let tokens = theme::tokens(ctx);
    widgets::top_bar(ctx, "onboarding_title", |ui| {
        let width = title_width(ui);
        let centered_left = ui.max_rect().center().x - width / 2.0;
        let extra = centered_left - ui.cursor().left();
        if extra > 0.0 {
            ui.add_space(extra);
        }
        widgets::bar_group(ui, width, theme::SPACE_SM, false, |ui| {
            ui.add(
                egui::Label::new(RichText::new(ONBOARDING_TITLE).strong())
                    .selectable(false)
                    .wrap_mode(egui::TextWrapMode::Extend),
            );
        });
    });

    let actions = widgets::bottom_bar(ctx, "onboarding_actions", |ui| {
        let request = action_for_screen(state.screen);
        let mut labels = vec![request.primary];
        if request.open_settings {
            labels.push("Open System Settings");
        }
        let gap = theme::SPACE_SM;
        let actions_width = labels
            .iter()
            .map(|label| widgets::button_width(ui, label))
            .sum::<f32>()
            + gap * labels.len().saturating_sub(1) as f32;

        widgets::bar_group(ui, actions_width, gap, true, |ui| {
            if request.open_settings
                && button(
                    ui,
                    "open_settings",
                    ButtonKind::Default,
                    "Open System Settings",
                )
                .clicked()
            {
                action = Some(OnboardingAction::OpenSettings);
            }
            if button(ui, request.key, ButtonKind::Primary, request.primary).clicked() {
                action = Some(request.event);
            }
        });
        ui.min_rect()
    });
    crate::widget_record::record_widget_rect("onboarding_actions_content", actions);

    if let Some(error) = &state.helper_error {
        let error_frame =
            egui::Frame::NONE
                .fill(tokens.chrome)
                .inner_margin(egui::Margin::symmetric(
                    theme::SPACE_MD as i8,
                    theme::SPACE_SM as i8,
                ));
        let error_panel = egui::TopBottomPanel::bottom("onboarding_error")
            .frame(error_frame)
            .show(ctx, |ui| {
                ui.add(egui::Label::new(RichText::new(error).color(tokens.danger)).wrap());
                ui.min_rect()
            });
        crate::widget_record::record_widget_rect("onboarding_error_content", error_panel.inner);
    }

    let content = egui::CentralPanel::default()
        .frame(egui::Frame::NONE.inner_margin(egui::Margin::from(theme::SPACE_LG)))
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = theme::SPACE_LG;
            widgets::form_group(ui, GROUP_TITLE, |ui| {
                let status = widgets::form_block(ui, true, |ui| status_row(ui, state.screen));
                crate::widget_record::record_widget_rect(
                    "onboarding_status_row",
                    status.response.rect,
                );

                let body = widgets::form_block(ui, false, |ui| {
                    let text = ui
                        .add(egui::Label::new(body_text(state.screen, &state.capture_area)).wrap());
                    crate::widget_record::record_widget("onboarding_body_text", &text);
                    text
                });
                crate::widget_record::record_widget_rect("onboarding_body_row", body.response.rect);
            });
            ui.min_rect()
        });
    crate::widget_record::record_widget_rect("onboarding_content", content.inner);

    action
}

/// Width of the title label in the top bar.
fn title_width(ui: &egui::Ui) -> f32 {
    let font = egui::TextStyle::Body.resolve(ui.style());
    ui.painter()
        .layout_no_wrap(
            ONBOARDING_TITLE.to_owned(),
            font,
            theme::tokens(ui.ctx()).fg,
        )
        .size()
        .x
}

/// The primary action a screen offers.
struct ScreenAction {
    key: &'static str,
    primary: &'static str,
    event: OnboardingAction,
    open_settings: bool,
}

/// The buttons of each screen.
fn action_for_screen(screen: OnboardingScreen) -> ScreenAction {
    match screen {
        OnboardingScreen::Intro => ScreenAction {
            key: "grant_access",
            primary: "Grant Access",
            event: OnboardingAction::Grant,
            open_settings: true,
        },
        OnboardingScreen::AwaitingGrant { .. } => ScreenAction {
            key: "relaunch",
            primary: "Relaunch minisnap",
            event: OnboardingAction::Relaunch,
            open_settings: true,
        },
        OnboardingScreen::Granted => ScreenAction {
            key: "done",
            primary: "Done",
            event: OnboardingAction::Done,
            open_settings: false,
        },
    }
}

/// Draw the status label, icon, and text of a screen.
fn status_row(ui: &mut egui::Ui, screen: OnboardingScreen) {
    let tokens = theme::tokens(ui.ctx());
    let (icon, icon_color, text_color, text) = match screen {
        OnboardingScreen::Intro
        | OnboardingScreen::AwaitingGrant {
            still_missing: false,
        } => (Icon::Warn, tokens.muted, tokens.fg, NOT_GRANTED_TEXT),
        OnboardingScreen::AwaitingGrant {
            still_missing: true,
        } => (Icon::Warn, tokens.danger, tokens.danger, STILL_MISSING_TEXT),
        OnboardingScreen::Granted => (Icon::Check, tokens.success, tokens.success, GRANTED_TEXT),
    };

    let width = ui.available_width().max(0.0);
    ui.allocate_ui_with_layout(
        Vec2::new(width, theme::CONTROL_HEIGHT),
        Layout::left_to_right(Align::Center),
        |ui| {
            let label = ui.add(
                egui::Label::new(RichText::new(STATUS_LABEL).color(tokens.fg))
                    .selectable(false)
                    .wrap_mode(egui::TextWrapMode::Extend),
            );
            crate::widget_record::record_widget("onboarding_status_label", &label);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = theme::SPACE_SM;
                let text = ui.add(
                    egui::Label::new(RichText::new(text).color(text_color))
                        .selectable(false)
                        .wrap_mode(egui::TextWrapMode::Extend),
                );
                crate::widget_record::record_widget("onboarding_status_text", &text);
                let (rect, _) =
                    ui.allocate_exact_size(Vec2::splat(ONBOARDING_STATUS_ICON), Sense::hover());
                icons::paint(ui, icon, rect, icon_color);
            });
        },
    );
}

/// Body text of a screen, shown under the status row.
fn body_text(screen: OnboardingScreen, capture_area: &str) -> String {
    match screen {
        OnboardingScreen::Intro => INTRO_TEXT.to_string(),
        OnboardingScreen::AwaitingGrant { .. } => AWAITING_TEXT.to_string(),
        OnboardingScreen::Granted => granted_text(capture_area),
    }
}

/// The granted screen text with the configured area shortcut.
fn granted_text(capture_area: &str) -> String {
    let shortcut = parse_hotkey(capture_area)
        .map(|binding| shortcut_keycaps(binding).join(""))
        .unwrap_or_else(|_| capture_area.to_string());
    format!("Screen Recording is on. Press {shortcut} to capture an area.")
}

/// Draw a text button and record its rectangle for the headless tests.
fn button(ui: &mut egui::Ui, key: &'static str, kind: ButtonKind, label: &str) -> egui::Response {
    let response = widgets::button(ui, kind, label);
    crate::widget_record::record_widget(key, &response);
    response
}

#[cfg(test)]
#[path = "onboarding_ui_tests.rs"]
mod tests;
