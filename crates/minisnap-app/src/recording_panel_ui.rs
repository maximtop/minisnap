//! The floating panel shown while a recording runs.
//!
//! [`draw_recording_panel`] only draws the red dot, the elapsed time, and the
//! two buttons; it reports the button the user pressed as a [`PanelAction`] and
//! the app loop carries it out.

use std::time::Instant;

use egui::{Align, Layout, RichText, Sense, Vec2};

use crate::recording_panel_state::{PanelState, format_elapsed, until_next_second};
use crate::theme;
use crate::widgets::{self, ButtonKind};

/// Width and height of the panel window in logical points.
pub const RECORDING_PANEL_SIZE: [f32; 2] = [240.0, 44.0];
/// Diameter of the red dot that marks the recording.
const DOT_SIZE: f32 = 8.0;
/// Width of the border around the panel.
const PANEL_BORDER_WIDTH: f32 = 1.0;
/// Vertical padding above and below the panel row, so one row of controls
/// fills the panel height.
///
/// The frame adds its border to each side of the row, so the padding subtracts
/// it and the row and both borders stay inside the window.
const PANEL_VERTICAL_PADDING: f32 =
    (RECORDING_PANEL_SIZE[1] - theme::CONTROL_HEIGHT) / 2.0 - PANEL_BORDER_WIDTH;

/// What the panel asks the app loop to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelAction {
    /// Stop the recording and open its result window.
    Stop,
    /// Stop the recording and delete it without a result window.
    Discard,
}

/// Draw the panel and report the button the user pressed this frame.
///
/// The panel repaints once per whole second, so the timer changes without a
/// continuous repaint.
pub fn draw_recording_panel(ctx: &egui::Context, state: &PanelState) -> Option<PanelAction> {
    let elapsed = state.elapsed(Instant::now());
    ctx.request_repaint_after(until_next_second(elapsed));

    let tokens = theme::tokens(ctx);
    let mut action = None;
    let frame = egui::Frame::NONE
        .fill(tokens.surface)
        .stroke(egui::Stroke::new(PANEL_BORDER_WIDTH, tokens.border_strong))
        .corner_radius(theme::RADIUS_LG)
        .inner_margin(egui::Margin::symmetric(
            theme::SPACE_MD as i8,
            PANEL_VERTICAL_PADDING as i8,
        ));

    egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
        let content = ui.max_rect();
        // The drag covers the whole window, frame padding and border included.
        // The helper starts it only when the press began on this background, so
        // a press on Stop or Discard that then moves never drags the window.
        let background = ui.interact(
            ctx.screen_rect(),
            ui.id().with("recording_panel_drag"),
            Sense::click_and_drag(),
        );

        ui.allocate_ui_with_layout(content.size(), Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = theme::SPACE_SM;

            let (dot, _) = ui.allocate_exact_size(Vec2::splat(DOT_SIZE), Sense::hover());
            ui.painter()
                .circle_filled(dot.center(), DOT_SIZE / 2.0, tokens.recording);

            let timer = ui.add(
                egui::Label::new(
                    RichText::new(format_elapsed(elapsed))
                        .monospace()
                        .color(tokens.fg),
                )
                .selectable(false)
                .wrap_mode(egui::TextWrapMode::Extend),
            );
            crate::widget_record::record_widget("recording_panel_timer", &timer);

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = theme::SPACE_SM;
                if panel_button(ui, "recording_panel_stop", ButtonKind::Primary, "Stop").clicked() {
                    action = Some(PanelAction::Stop);
                }
                if panel_button(
                    ui,
                    "recording_panel_discard",
                    ButtonKind::Default,
                    "Discard",
                )
                .clicked()
                {
                    action = Some(PanelAction::Discard);
                }
            });
        });

        if widgets::background_drag_started(ctx, background.layer_id, background.id) {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
    });

    action
}

/// Draw a text button and record it for the headless tests.
fn panel_button(
    ui: &mut egui::Ui,
    key: &'static str,
    kind: ButtonKind,
    label: &str,
) -> egui::Response {
    let response = widgets::button(ui, kind, label);
    crate::widget_record::record_widget(key, &response);
    response
}

#[cfg(test)]
#[path = "recording_panel_ui_tests.rs"]
mod tests;
