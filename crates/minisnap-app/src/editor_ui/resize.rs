use egui::{Pos2, Rect, Sense, Vec2};

use crate::editor_state::EditorState;
use crate::icons::Icon;

use super::pointer::press_pointer_pos;

pub(super) fn resize_width_input_id() -> egui::Id {
    egui::Id::new("minisnap_resize_width")
}

pub(super) fn resize_height_input_id() -> egui::Id {
    egui::Id::new("minisnap_resize_height")
}

/// Outer width of the resize popover.
const RESIZE_POPOVER_WIDTH: f32 = 268.0;

/// Padding inside the resize popover frame.
const RESIZE_POPOVER_PADDING: f32 = 12.0;

/// Distance between the toolbar bottom and the resize popover.
pub(super) const RESIZE_POPOVER_OFFSET: f32 = 8.0;

/// Gap between the Width input, the lock and the Height input.
const RESIZE_COLUMN_GAP: f32 = 6.0;

/// Vertical gap between a resize label and its input.
const RESIZE_LABEL_GAP: f32 = 4.0;

/// Font size of a resize field label.
const RESIZE_LABEL_SIZE: f32 = 11.5;

/// Horizontal inner margin of a resize text input.
const RESIZE_FIELD_MARGIN_X: i8 = 4;

/// Vertical gap between the resize field row and the footer.
const RESIZE_ROW_GAP: f32 = 10.0;

/// Gap between the controls of the resize footer.
const RESIZE_FOOTER_GAP: f32 = 6.0;

/// Width of the Cancel button in the resize popover.
pub(super) const CANCEL_BUTTON_WIDTH: f32 = 64.0;

/// Draw one labelled resize input and report whether its text changed.
fn draw_resize_field(
    ui: &mut egui::Ui,
    label: &str,
    record_key: &'static str,
    id: egui::Id,
    value: &mut String,
    width: f32,
    changed: &mut bool,
) -> f32 {
    let mut label_height = 0.0;
    ui.vertical(|ui| {
        ui.set_width(width);
        ui.spacing_mut().item_spacing.y = RESIZE_LABEL_GAP;
        let tokens = crate::theme::tokens(ui.ctx());
        let label_response = ui.add(
            egui::Label::new(
                egui::RichText::new(label)
                    .size(RESIZE_LABEL_SIZE)
                    .color(tokens.muted),
            )
            .selectable(false)
            .wrap_mode(egui::TextWrapMode::Extend),
        );
        label_height = label_response.rect.height();
        let font_id = egui::FontSelection::default().resolve(ui.style());
        let margin = crate::widgets::centred_field_margin(ui, &font_id, RESIZE_FIELD_MARGIN_X);
        let response = ui.add(
            egui::TextEdit::singleline(value)
                .id(id)
                .desired_width(f32::INFINITY)
                .margin(margin)
                .min_size(Vec2::new(0.0, crate::theme::CONTROL_HEIGHT)),
        );
        let focus = response.clone().with_new_rect(response.rect + margin);
        crate::widgets::focus_ring(ui, &focus, crate::theme::RADIUS_MD);
        crate::widget_record::record_widget(record_key, &focus);
        if response.changed() {
            *changed = true;
        }
    });
    label_height
}

pub(super) fn draw_resize_popover(
    ctx: &egui::Context,
    state: &mut EditorState,
    anchor: Pos2,
    resize_button: Rect,
) {
    if state.resize_popover.is_none() {
        return;
    }

    let mut apply = false;
    let mut cancel = false;
    let mut preset = None;
    let mut width_changed = false;
    let mut height_changed = false;

    let style = ctx.style();
    let frame = egui::Frame::popup(&style).inner_margin(RESIZE_POPOVER_PADDING);
    let content_width = (RESIZE_POPOVER_WIDTH - frame.total_margin().sum().x).max(0.0);
    let field_width = (content_width - crate::widgets::ICON_BUTTON_WIDTH - 2.0 * RESIZE_COLUMN_GAP)
        .max(0.0)
        / 2.0;

    let area = egui::Area::new(egui::Id::new("resize_popover"))
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::LEFT_TOP)
        .fixed_pos(anchor)
        .constrain(true)
        .sense(Sense::CLICK | Sense::DRAG)
        .show(ctx, |ui| {
            let shown = frame.show(ui, |ui| {
                ui.set_width(content_width);
                ui.spacing_mut().item_spacing.y = 0.0;

                let Some(draft) = state.resize_popover.as_mut() else {
                    return;
                };

                ui.with_layout(egui::Layout::left_to_right(egui::Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.x = RESIZE_COLUMN_GAP;
                    let label_height = draw_resize_field(
                        ui,
                        "Width",
                        "resize_width",
                        resize_width_input_id(),
                        &mut draft.width_input,
                        field_width,
                        &mut width_changed,
                    );

                    ui.vertical(|ui| {
                        ui.add_space(label_height + RESIZE_LABEL_GAP);
                        let lock = crate::widgets::icon_button(
                            ui,
                            if draft.lock_aspect {
                                Icon::Lock
                            } else {
                                Icon::Unlock
                            },
                            "Lock aspect ratio",
                            draft.lock_aspect,
                        );
                        crate::widget_record::record_widget("resize_lock", &lock);
                        if lock.clicked() {
                            draft.lock_aspect = !draft.lock_aspect;
                        }
                    });

                    draw_resize_field(
                        ui,
                        "Height",
                        "resize_height",
                        resize_height_input_id(),
                        &mut draft.height_input,
                        field_width,
                        &mut height_changed,
                    );
                });

                ui.add_space(RESIZE_ROW_GAP);

                let footer =
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = RESIZE_FOOTER_GAP;

                        let fifty = crate::widgets::chip(ui, "50%");
                        crate::widget_record::record_widget("resize_50", &fifty);
                        if fifty.clicked() {
                            preset = Some((1, 2));
                        }

                        let seventy_five = crate::widgets::chip(ui, "75%");
                        crate::widget_record::record_widget("resize_75", &seventy_five);
                        if seventy_five.clicked() {
                            preset = Some((3, 4));
                        }

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let apply_button = crate::widgets::button(
                                ui,
                                crate::widgets::ButtonKind::Default,
                                "Apply",
                            );
                            crate::widget_record::record_widget("resize_apply", &apply_button);
                            if apply_button.clicked() {
                                apply = true;
                            }

                            let cancel_button =
                                crate::widgets::ghost_button(ui, "Cancel", CANCEL_BUTTON_WIDTH);
                            crate::widget_record::record_widget("resize_cancel", &cancel_button);
                            if cancel_button.clicked() {
                                cancel = true;
                            }
                        });
                    });
                crate::widget_record::record_widget("resize_footer", &footer.response);
            });
            crate::widget_record::record_widget("resize_panel", &shown.response);
            drop(shown);
        });

    let pressed_outside = press_pointer_pos(ctx)
        .is_some_and(|pos| !area.response.rect.contains(pos) && !resize_button.contains(pos));
    if pressed_outside {
        state.gestures.mark_click_dismissed();
        state.close_resize_popover();
        state.gestures.suppress_gesture_until_release();
        return;
    }

    if width_changed
        && let Some(input) = state
            .resize_popover
            .as_ref()
            .map(|draft| draft.width_input.clone())
    {
        state.update_resize_width(input);
    }
    if height_changed
        && let Some(input) = state
            .resize_popover
            .as_ref()
            .map(|draft| draft.height_input.clone())
    {
        state.update_resize_height(input);
    }
    if let Some((numerator, denominator)) = preset {
        state.apply_resize_preset(numerator, denominator);
    }
    if apply && let Err(err) = state.apply_resize() {
        state.set_status(err, true);
    }
    if cancel {
        state.close_resize_popover();
    }
}

#[cfg(test)]
#[path = "resize_tests.rs"]
mod tests;
