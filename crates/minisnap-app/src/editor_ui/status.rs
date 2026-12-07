use std::sync::Arc;
use std::time::Instant;

use egui::{Color32, FontId, Rect, Sense, Vec2};

use crate::editor_state::{EditorNotice, EditorState, UploadStatus, VisibleStatus};
use crate::icons::Icon;

use super::EditorAction;
use super::crop::{CROP_STATUS_GAP, active_crop_rect, crop_strip_height};
use super::overlay::{canvas_overlay, overlay_content_limit, overlay_frame};

/// Distance between the canvas status frame and the canvas bottom.
const STATUS_INSET: f32 = 16.0;

/// Horizontal padding inside the canvas status popup frame.
const STATUS_PADDING_X: i8 = 12;

/// Vertical padding inside the canvas status popup frame.
const STATUS_PADDING_Y: i8 = 9;

/// Gap between the items of the canvas status row.
const STATUS_ITEM_GAP: f32 = 10.0;

/// Largest height of the scrollable status text.
const STATUS_TEXT_MAX_HEIGHT: f32 = 120.0;

/// Rounding tolerance for the scroll check, covering egui's fractional line
/// heights.
const STATUS_SCROLL_EPSILON: f32 = 0.5;

/// Font size of the canvas status message.
const STATUS_TEXT_SIZE: f32 = 13.0;

/// Font size of the muted URL shown with a copied link.
const STATUS_URL_SIZE: f32 = 11.5;

/// Side of the square outcome indicator in the canvas status.
const STATUS_INDICATOR_SIZE: f32 = 16.0;

/// The outcome indicator drawn at the start of the canvas status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StatusIndicator {
    Busy,
    Success,
    Danger,
}

/// Lay out one piece of canvas status text at a fixed wrap width.
fn layout_line(
    ctx: &egui::Context,
    text: &str,
    font: FontId,
    color: Color32,
    width: f32,
    wrap: bool,
) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(text.to_owned(), font, color, width);
    if !wrap {
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
    }
    ctx.fonts(|fonts| fonts.layout_job(job))
}

/// Draw the upload status or generic notice at the bottom of the canvas.
///
/// Returns the painted frame rectangle, or `None` when there is nothing to show.
pub(super) fn draw_canvas_status(
    ctx: &egui::Context,
    state: &mut EditorState,
    canvas: Rect,
    now: Instant,
    action: &mut EditorAction,
) -> Option<Rect> {
    use std::hash::{Hash, Hasher};

    let (message, url, indicator, offers_retry, dismissable, deadline) = {
        let status = state.visible_status(now)?;
        let deadline = status.expires_at();
        match status {
            VisibleStatus::Upload(UploadStatus::Uploading { .. }) => (
                "Uploading...".to_string(),
                None,
                StatusIndicator::Busy,
                false,
                false,
                deadline,
            ),
            VisibleStatus::Upload(UploadStatus::Copied { url, .. }) => (
                "Link copied".to_string(),
                Some(url.clone()),
                StatusIndicator::Success,
                false,
                false,
                deadline,
            ),
            VisibleStatus::Upload(UploadStatus::Problem { message, retry }) => (
                message.clone(),
                None,
                StatusIndicator::Danger,
                retry.is_some(),
                true,
                deadline,
            ),
            VisibleStatus::Notice(EditorNotice::Success { message, .. }) => (
                message.clone(),
                None,
                StatusIndicator::Success,
                false,
                false,
                deadline,
            ),
            VisibleStatus::Notice(EditorNotice::Error { message }) => (
                message.clone(),
                None,
                StatusIndicator::Danger,
                false,
                true,
                deadline,
            ),
        }
    };

    let style = ctx.style();
    let frame = overlay_frame(
        &style,
        egui::Margin::symmetric(STATUS_PADDING_X, STATUS_PADDING_Y),
    );
    let limit = overlay_content_limit(canvas, &frame);
    let crop_reserve = if active_crop_rect(state).is_some() {
        crop_strip_height(&style) + CROP_STATUS_GAP
    } else {
        0.0
    };
    let text_space =
        (canvas.height() - STATUS_INSET - frame.total_margin().sum().y - crop_reserve).max(0.0);
    let max_text_height = STATUS_TEXT_MAX_HEIGHT.min(text_space);

    let mut status_hasher = std::collections::hash_map::DefaultHasher::new();
    message.hash(&mut status_hasher);
    url.hash(&mut status_hasher);
    offers_retry.hash(&mut status_hasher);
    dismissable.hash(&mut status_hasher);
    matches!(indicator, StatusIndicator::Danger).hash(&mut status_hasher);
    let status_fingerprint = status_hasher.finish();
    let (status_epoch, status_changed) = ctx.data_mut(|data| {
        let state =
            data.get_temp_mut_or_default::<(u64, u64)>(egui::Id::new("editor_status_epoch"));
        let changed = state.0 != status_fingerprint;
        if changed {
            state.0 = status_fingerprint;
            state.1 = state.1.wrapping_add(1);
        }
        (state.1, changed)
    });

    // A selection belongs to the text that was showing; do not let it copy a
    // slice of the next status.
    if status_changed {
        let mut selection = egui::text_selection::LabelSelectionState::load(ctx);
        selection.clear_selection();
        selection.store(ctx);
    }

    let area_id = egui::Id::new("editor_notice");

    let mut retry_clicked = false;
    let mut dismiss_clicked = false;

    let tokens = crate::theme::tokens(ctx);
    let text_color = if matches!(indicator, StatusIndicator::Danger) {
        tokens.danger
    } else {
        tokens.fg
    };
    let wraps = url.is_none();

    let retry_width = if offers_retry {
        let style = ctx.style();
        let font = egui::TextStyle::Button.resolve(&style);
        let label_width = ctx.fonts(|fonts| {
            fonts
                .layout_no_wrap("Retry".to_owned(), font, tokens.fg)
                .size()
                .x
        });
        label_width + 2.0 * crate::theme::SPACE_MD
    } else {
        0.0
    };
    let dismiss_width = if dismissable {
        crate::widgets::ICON_BUTTON_WIDTH
    } else {
        0.0
    };
    let retry_gap = if offers_retry && dismissable {
        STATUS_ITEM_GAP
    } else {
        0.0
    };
    let actions_width = retry_width + retry_gap + dismiss_width;
    let actions_gap = if actions_width > 0.0 {
        STATUS_ITEM_GAP
    } else {
        0.0
    };
    let text_limit =
        (limit - STATUS_INDICATOR_SIZE - STATUS_ITEM_GAP - actions_gap - actions_width).max(0.0);

    let message_galley = layout_line(
        ctx,
        &message,
        FontId::proportional(STATUS_TEXT_SIZE),
        text_color,
        text_limit,
        wraps,
    );
    let url_galley = url.as_ref().and_then(|url| {
        let caption_width = message_galley.size().x;
        let url_limit = (text_limit - caption_width - STATUS_ITEM_GAP).max(0.0);
        (url_limit > 0.0).then(|| {
            layout_line(
                ctx,
                url,
                FontId::monospace(STATUS_URL_SIZE),
                tokens.muted,
                url_limit,
                false,
            )
        })
    });
    let text_width = match &url_galley {
        Some(galley) => message_galley.size().x + STATUS_ITEM_GAP + galley.size().x,
        None => message_galley.size().x,
    };
    let natural_text_height = match &url_galley {
        Some(galley) => message_galley.size().y.max(galley.size().y),
        None => message_galley.size().y,
    };
    let scrolls = wraps && natural_text_height > max_text_height + STATUS_SCROLL_EPSILON;
    let text_height = natural_text_height.min(max_text_height);
    let actions_height = if actions_width > 0.0 {
        crate::theme::CONTROL_HEIGHT
    } else {
        0.0
    };
    let row_height = text_height.max(STATUS_INDICATOR_SIZE).max(actions_height);
    let row_width =
        (STATUS_INDICATOR_SIZE + STATUS_ITEM_GAP + text_width + actions_gap + actions_width)
            .min(limit);
    let frame_size = Vec2::new(
        row_width + frame.total_margin().sum().x,
        row_height + frame.total_margin().sum().y,
    );

    let painted = canvas_overlay(
        ctx,
        area_id,
        canvas,
        egui::Align2::LEFT_TOP,
        egui::pos2(
            canvas.center().x - frame_size.x / 2.0,
            canvas.bottom() - STATUS_INSET - frame_size.y,
        ),
        frame,
        |ui| {
            let (row, _) = ui.allocate_exact_size(Vec2::new(row_width, row_height), Sense::hover());
            let text_left = row.left() + STATUS_INDICATOR_SIZE + STATUS_ITEM_GAP;
            let text_top = row.top() + (row_height - text_height) / 2.0;
            let first_line_center_y = text_top
                + message_galley
                    .rows
                    .first()
                    .map_or(0.0, |line| line.rect.center().y);
            let indicator_rect = Rect::from_center_size(
                egui::pos2(
                    row.left() + STATUS_INDICATOR_SIZE / 2.0,
                    first_line_center_y,
                ),
                Vec2::splat(STATUS_INDICATOR_SIZE),
            );
            draw_status_indicator(ui, indicator, indicator_rect);

            crate::widget_record::record_widget_rect(
                "status_text",
                Rect::from_min_size(
                    egui::pos2(text_left, text_top),
                    Vec2::new(text_width, text_height),
                ),
            );

            let text = if scrolls {
                let mut text = None;
                let viewport = Rect::from_min_size(
                    egui::pos2(text_left, text_top),
                    Vec2::new(text_width, text_height),
                );
                ui.allocate_new_ui(
                    egui::UiBuilder::new()
                        .max_rect(viewport)
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                    |ui| {
                        let mut scroll = egui::ScrollArea::vertical()
                            .id_salt(status_epoch)
                            .max_height(text_height)
                            .min_scrolled_height(0.0)
                            .auto_shrink([false, true]);
                        if status_changed {
                            scroll = scroll.vertical_scroll_offset(0.0);
                        }
                        scroll.show(ui, |ui| {
                            ui.set_width(text_width);
                            text = Some(ui.add(egui::Label::new(egui::WidgetText::Galley(
                                message_galley.clone(),
                            ))));
                        });
                    },
                );
                text
            } else {
                let text = ui.put(
                    Rect::from_min_size(egui::pos2(text_left, text_top), message_galley.size()),
                    egui::Label::new(egui::WidgetText::Galley(message_galley.clone())),
                );

                if let Some(galley) = &url_galley {
                    let url_left = text_left + message_galley.size().x + STATUS_ITEM_GAP;
                    let url_center =
                        egui::pos2(url_left + galley.size().x / 2.0, first_line_center_y);
                    let url_label = ui.put(
                        Rect::from_center_size(url_center, galley.size()),
                        egui::Label::new(egui::WidgetText::Galley(galley.clone())),
                    );
                    crate::widget_record::record_widget("status_url", &url_label);
                }

                Some(text)
            };

            if let Some(text) = &text {
                crate::widget_record::record_widget_rect(
                    "status_first_line",
                    message_galley.rows[0]
                        .rect
                        .translate(text.rect.left_top().to_vec2()),
                );
            }

            if actions_width > 0.0 {
                let actions_rect = Rect::from_min_size(
                    egui::pos2(
                        row.right() - actions_width,
                        row.top() + (row_height - crate::theme::CONTROL_HEIGHT) / 2.0,
                    ),
                    Vec2::new(actions_width, crate::theme::CONTROL_HEIGHT),
                );
                ui.allocate_new_ui(
                    egui::UiBuilder::new()
                        .max_rect(actions_rect)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = STATUS_ITEM_GAP;
                        if offers_retry {
                            let retry = crate::widgets::button(
                                ui,
                                crate::widgets::ButtonKind::Default,
                                "Retry",
                            );
                            crate::widget_record::record_widget("retry_upload", &retry);
                            if retry.clicked() {
                                retry_clicked = true;
                            }
                        }
                        if dismissable {
                            let close = crate::widgets::icon_button(ui, Icon::X, "Dismiss", false);
                            crate::widget_record::record_widget("dismiss_status", &close);
                            if close.clicked() {
                                dismiss_clicked = true;
                            }
                        }
                    },
                );
            }
        },
    );

    if retry_clicked {
        *action = EditorAction::RetryUpload;
    }
    if dismiss_clicked {
        state.dismiss_status(now);
    }

    if let Some(deadline) = deadline {
        ctx.request_repaint_after(deadline.saturating_duration_since(now));
    }

    crate::widget_record::record_widget_rect("canvas_status", painted);
    Some(painted)
}

/// Paint the outcome indicator that starts the canvas status.
fn draw_status_indicator(ui: &mut egui::Ui, indicator: StatusIndicator, rect: Rect) {
    let tokens = crate::theme::tokens(ui.ctx());

    match indicator {
        StatusIndicator::Busy => {
            ui.put(
                rect,
                egui::Spinner::new()
                    .size(STATUS_INDICATOR_SIZE)
                    .color(tokens.muted),
            );
        }
        StatusIndicator::Success => crate::icons::paint(ui, Icon::Check, rect, tokens.success),
        StatusIndicator::Danger => crate::icons::paint(ui, Icon::Warn, rect, tokens.danger),
    }

    crate::widget_record::record_widget_rect("status_indicator", rect);
}

#[cfg(test)]
#[path = "status_tests.rs"]
mod tests;
