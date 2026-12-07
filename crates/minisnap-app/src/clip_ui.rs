//! The result window: preview, timeline, trim handles, settings and actions.

use std::time::Instant;

use egui::{Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

use crate::clip_state::{ClipAction, ClipState, ClipStatus, TrimHandle};
use crate::editor_state::{EditorNotice, UploadStatus};
use crate::theme;
use crate::widgets::{
    ButtonKind, PillKind, bar_group, bottom_bar, button, button_sized, icon_button,
    icon_text_button, top_bar,
};

/// Height of the thumbnail strip and its handles.
pub const CLIP_TIMELINE_HEIGHT: f32 = 56.0;
/// Height of the play and time row.
pub const CLIP_CONTROL_ROW_HEIGHT: f32 = 32.0;
/// Height reserved for the status row.
pub const CLIP_STATUS_ROW_HEIGHT: f32 = 28.0;
/// Width of the visible trim handle.
const TRIM_HANDLE_WIDTH: f32 = 10.0;
/// Width of the invisible grab area around a trim handle.
const TRIM_HANDLE_HIT_WIDTH: f32 = 18.0;
/// Extra height of the invisible grab area around a trim handle.
const TRIM_HANDLE_HIT_EXTRA_HEIGHT: f32 = 8.0;
/// Corner radius of a trim handle.
const TRIM_HANDLE_RADIUS: f32 = 3.0;
/// Width of the outline around a trim handle.
const TRIM_HANDLE_OUTLINE_WIDTH: f32 = 1.0;
/// Vertical inset of the thumbnail strip inside the timeline row.
const TIMELINE_STRIP_INSET_Y: f32 = 6.0;
/// Number of alternating blocks in the placeholder strip.
const PLACEHOLDER_BLOCKS: usize = 8;
/// Number of grip lines on a trim handle.
const TRIM_GRIP_LINES: usize = 3;
/// Distance between two grip lines.
const TRIM_GRIP_GAP: f32 = 2.5;
/// Share of the handle height covered by its grip.
const TRIM_GRIP_HEIGHT_RATIO: f32 = 0.42;
/// Alpha of the overlay that dims the trimmed-off strip.
const TRIM_DIM_ALPHA: u8 = 150;
/// Width of the playhead line.
const PLAYHEAD_WIDTH: f32 = 2.0;
/// Width of the background halo that separates the playhead.
const PLAYHEAD_HALO_WIDTH: f32 = 4.0;
/// Radius of the playhead handle.
const PLAYHEAD_RADIUS: f32 = 4.0;
/// Gap between the preview and the timeline.
const PREVIEW_GAP: f32 = 8.0;
/// Width of the format segment group.
const FORMAT_GROUP_WIDTH: f32 = 104.0;
/// Width of the quality segment group.
const QUALITY_GROUP_WIDTH: f32 = 296.0;
/// Width of the export settings group.
const SETTINGS_GROUP_WIDTH: f32 = FORMAT_GROUP_WIDTH + QUALITY_GROUP_WIDTH + theme::SPACE_SM;
/// Width of the Discard button.
const DISCARD_BUTTON_WIDTH: f32 = 92.0;
/// Width of the Save button.
const SAVE_BUTTON_WIDTH: f32 = 96.0;
/// Width of the Upload button.
const UPLOAD_BUTTON_WIDTH: f32 = 168.0;
/// Width of the footer action group.
const ACTIONS_GROUP_WIDTH: f32 =
    DISCARD_BUTTON_WIDTH + SAVE_BUTTON_WIDTH + UPLOAD_BUTTON_WIDTH + 2.0 * theme::SPACE_SM;
/// Width needed by the footer on one row, and so by the narrowest window.
pub const CLIP_FOOTER_SINGLE_ROW_WIDTH: f32 = theme::SPACE_MD
    + SETTINGS_GROUP_WIDTH
    + theme::SPACE_SM
    + ACTIONS_GROUP_WIDTH
    + theme::SPACE_MD;

/// Draw the result window and report the requested action.
pub fn draw_clip_ui(
    ctx: &egui::Context,
    state: &mut ClipState,
    frame_id: Option<egui::TextureId>,
    thumbnails: &[egui::TextureId],
) -> ClipAction {
    if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
        return ClipAction::Close;
    }
    let mut action = if state.player_error().is_none()
        && state.has_media()
        && ctx.input(|input| input.key_pressed(egui::Key::Space))
    {
        ClipAction::TogglePlay
    } else {
        ClipAction::None
    };

    draw_top_bar(ctx, state);
    draw_footer(ctx, state, &mut action);

    let tokens = theme::tokens(ctx);
    egui::CentralPanel::default()
        .frame(
            egui::Frame::NONE
                .fill(tokens.bg)
                .inner_margin(theme::SPACE_MD),
        )
        .show(ctx, |ui| {
            let reserved = CLIP_TIMELINE_HEIGHT
                + CLIP_CONTROL_ROW_HEIGHT
                + CLIP_STATUS_ROW_HEIGHT
                + 2.0 * PREVIEW_GAP;
            let preview_height = (ui.available_height() - reserved).max(0.0);
            draw_preview(ui, state, frame_id, preview_height);
            ui.add_space(PREVIEW_GAP);
            draw_timeline(ui, state, thumbnails, &mut action);
            draw_controls(ui, state, &mut action);
            draw_status(ui, state, &mut action);
        });

    action
}

/// Draw the draggable top bar with the kept duration.
fn draw_top_bar(ctx: &egui::Context, state: &ClipState) {
    top_bar(ctx, "clip_top_bar", |ui| {
        let tokens = theme::tokens(ui.ctx());
        let _ = ui.add(
            egui::Label::new(
                egui::RichText::new(format!(
                    "{} recording",
                    format_time(state.trimmed_duration())
                ))
                .color(tokens.muted),
            )
            .selectable(false),
        );
    });
}

/// Draw the letterboxed preview of the current frame.
fn draw_preview(
    ui: &mut egui::Ui,
    state: &ClipState,
    frame_id: Option<egui::TextureId>,
    height: f32,
) {
    let tokens = theme::tokens(ui.ctx());
    let size = Vec2::new(ui.available_width(), height);
    let (outer, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter()
        .rect_filled(outer, theme::RADIUS_MD, tokens.canvas);

    let [width, height] = state.video_size();
    let aspect = width as f32 / (height.max(1) as f32);
    let frame = fit_rect(outer.shrink(PREVIEW_GAP), aspect);

    if let Some(id) = frame_id {
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        ui.painter().image(id, frame, uv, Color32::WHITE);
    } else {
        ui.painter().rect_filled(frame, 0.0, tokens.chrome);
    }
}

/// Fit a rectangle with the given aspect ratio inside `outer`.
fn fit_rect(outer: Rect, aspect: f32) -> Rect {
    let width = outer.width().max(0.0);
    let height = outer.height().max(0.0);
    let (width, height) = if width / height.max(f32::EPSILON) > aspect {
        (height * aspect, height)
    } else {
        (width, width / aspect.max(f32::EPSILON))
    };
    Rect::from_center_size(outer.center(), Vec2::new(width, height))
}

/// Draw the thumbnail strip, the trim handles, and the playhead.
fn draw_timeline(
    ui: &mut egui::Ui,
    state: &ClipState,
    thumbnails: &[egui::TextureId],
    action: &mut ClipAction,
) {
    let tokens = theme::tokens(ui.ctx());
    let size = Vec2::new(ui.available_width(), CLIP_TIMELINE_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    crate::widget_record::record_widget("clip_timeline", &response);
    let strip = rect.shrink2(Vec2::new(TRIM_HANDLE_WIDTH, TIMELINE_STRIP_INSET_Y));

    ui.painter()
        .rect_filled(rect, theme::RADIUS_MD, tokens.chrome);
    if thumbnails.is_empty() {
        paint_placeholder_strip(ui, strip, tokens);
    } else {
        let count = thumbnails.len().max(1);
        let segment = strip.width() / count as f32;
        for (index, id) in thumbnails.iter().enumerate() {
            let left = strip.left() + segment * index as f32;
            let slot = Rect::from_min_size(
                Pos2::new(left, strip.top()),
                Vec2::new(segment, strip.height()),
            );
            let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            ui.painter().image(*id, slot, uv, Color32::WHITE);
        }
    }

    let duration = state.duration().as_secs_f64().max(f64::EPSILON);
    let x_at = |time: std::time::Duration| {
        strip.left() + (time.as_secs_f64() / duration) as f32 * strip.width()
    };
    let time_at = |x: f32| {
        let fraction = ((x - strip.left()) / strip.width().max(1.0)).clamp(0.0, 1.0);
        std::time::Duration::from_secs_f64(fraction as f64 * duration)
    };

    let start_x = x_at(state.trim_start());
    let end_x = x_at(state.trim_end());
    paint_trim_dim(ui, strip, start_x, end_x, tokens);

    let start_center = Pos2::new(start_x, strip.center().y);
    let end_center = Pos2::new(end_x, strip.center().y);
    let start_rect = handle_visual_rect(start_center, strip);
    let end_rect = handle_visual_rect(end_center, strip);
    let (start_hit, end_hit) = split_handle_hit_rects(
        handle_hit_rect(start_center, strip),
        handle_hit_rect(end_center, strip),
    );
    let editable = !state.has_job();
    let start_id = ui.id().with("clip_trim_start");
    let end_id = ui.id().with("clip_trim_end");
    let (start, end) = ui
        .add_enabled_ui(editable, |ui| {
            let start = ui.interact(start_hit, start_id, Sense::click_and_drag());
            let end = ui.interact(end_hit, end_id, Sense::click_and_drag());
            (start, end)
        })
        .inner;
    crate::widget_record::record_widget("clip_trim_start", &start);
    crate::widget_record::record_widget("clip_trim_end", &end);

    paint_handle(ui, start_rect, tokens.accent, tokens.on_accent);
    paint_handle(ui, end_rect, tokens.accent, tokens.on_accent);

    if start.dragged() || start.clicked() {
        if let Some(position) = start.interact_pointer_pos() {
            *action = ClipAction::SetTrim(TrimHandle::Start, time_at(position.x));
        }
    } else if end.dragged() || end.clicked() {
        if let Some(position) = end.interact_pointer_pos() {
            *action = ClipAction::SetTrim(TrimHandle::End, time_at(position.x));
        }
    } else if response.clicked()
        && let Some(position) = response.interact_pointer_pos()
    {
        *action = ClipAction::Seek(time_at(position.x));
    }

    let playhead = x_at(state.playhead());
    let playhead_top = Pos2::new(playhead, strip.top());
    let playhead_bottom = Pos2::new(playhead, strip.bottom());
    ui.painter().line_segment(
        [playhead_top, playhead_bottom],
        Stroke::new(PLAYHEAD_HALO_WIDTH, tokens.bg),
    );
    ui.painter().line_segment(
        [playhead_top, playhead_bottom],
        Stroke::new(PLAYHEAD_WIDTH, tokens.fg),
    );
    ui.painter()
        .circle_filled(playhead_top, PLAYHEAD_RADIUS, tokens.fg);
}

/// Fill an empty strip with alternating blocks.
fn paint_placeholder_strip(ui: &egui::Ui, strip: Rect, tokens: &theme::Tokens) {
    let blocks = PLACEHOLDER_BLOCKS;
    let width = strip.width() / blocks as f32;
    for index in 0..blocks {
        let slot = Rect::from_min_size(
            Pos2::new(strip.left() + width * index as f32, strip.top()),
            Vec2::new(width, strip.height()),
        );
        let fill = if index % 2 == 0 {
            tokens.checker_light
        } else {
            tokens.checker_dark
        };
        ui.painter().rect_filled(slot, 0.0, fill);
    }
}

/// Dim the parts of the strip outside the kept range.
fn paint_trim_dim(ui: &egui::Ui, strip: Rect, start: f32, end: f32, tokens: &theme::Tokens) {
    let dim = Color32::from_rgba_unmultiplied(
        tokens.bg.r(),
        tokens.bg.g(),
        tokens.bg.b(),
        TRIM_DIM_ALPHA,
    );
    if start > strip.left() {
        ui.painter().rect_filled(
            Rect::from_min_max(
                Pos2::new(strip.left(), strip.top()),
                Pos2::new(start, strip.bottom()),
            ),
            0.0,
            dim,
        );
    }
    if end < strip.right() {
        ui.painter().rect_filled(
            Rect::from_min_max(
                Pos2::new(end, strip.top()),
                Pos2::new(strip.right(), strip.bottom()),
            ),
            0.0,
            dim,
        );
    }
}

/// Rectangle of the visible body of one trim handle.
fn handle_visual_rect(center: Pos2, strip: Rect) -> Rect {
    Rect::from_center_size(center, Vec2::new(TRIM_HANDLE_WIDTH, strip.height()))
}

/// Rectangle of the invisible grab area around one trim handle.
fn handle_hit_rect(center: Pos2, strip: Rect) -> Rect {
    Rect::from_center_size(
        center,
        Vec2::new(
            TRIM_HANDLE_HIT_WIDTH,
            strip.height() + TRIM_HANDLE_HIT_EXTRA_HEIGHT,
        ),
    )
}

/// Split overlapping hit rectangles at the midpoint between their centres.
fn split_handle_hit_rects(start: Rect, end: Rect) -> (Rect, Rect) {
    if start.right() <= end.left() {
        return (start, end);
    }
    let middle = (start.center().x + end.center().x) / 2.0;
    (
        Rect::from_min_max(start.min, Pos2::new(middle, start.max.y)),
        Rect::from_min_max(Pos2::new(middle, end.min.y), end.max),
    )
}

/// Paint one trim handle with a visible grip.
fn paint_handle(ui: &egui::Ui, rect: Rect, fill: Color32, grip: Color32) {
    ui.painter().rect_filled(rect, TRIM_HANDLE_RADIUS, fill);
    ui.painter().rect_stroke(
        rect,
        TRIM_HANDLE_RADIUS,
        Stroke::new(TRIM_HANDLE_OUTLINE_WIDTH, grip),
        StrokeKind::Inside,
    );

    let grip_height = rect.height() * TRIM_GRIP_HEIGHT_RATIO;
    let center = rect.center();
    let first = -((TRIM_GRIP_LINES.saturating_sub(1)) as f32) / 2.0;
    for index in 0..TRIM_GRIP_LINES {
        let x = center.x + (first + index as f32) * TRIM_GRIP_GAP;
        ui.painter().line_segment(
            [
                Pos2::new(x, center.y - grip_height / 2.0),
                Pos2::new(x, center.y + grip_height / 2.0),
            ],
            Stroke::new(TRIM_HANDLE_OUTLINE_WIDTH, grip),
        );
    }
}

/// Draw the play and pause control with the current time.
fn draw_controls(ui: &mut egui::Ui, state: &ClipState, action: &mut ClipAction) {
    let (row, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), CLIP_CONTROL_ROW_HEIGHT),
        Sense::hover(),
    );
    let tokens = theme::tokens(ui.ctx());
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(row)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.spacing_mut().item_spacing.x = theme::SPACE_SM;

    if state.player_error().is_none() && state.has_media() {
        let (icon, tooltip) = if state.is_playing() {
            (crate::icons::Icon::Pause, "Pause")
        } else {
            (crate::icons::Icon::Play, "Play")
        };
        let play = icon_button(&mut child, icon, tooltip, false);
        crate::widget_record::record_widget("clip_play", &play);
        if play.clicked() {
            *action = ClipAction::TogglePlay;
        }
    }

    let elapsed = state.playhead().saturating_sub(state.trim_start());
    let _ = child.add(
        egui::Label::new(
            egui::RichText::new(format!(
                "{} / {}",
                format_time(elapsed),
                format_time(state.trimmed_duration())
            ))
            .color(tokens.muted),
        )
        .selectable(false),
    );
}

/// Minimum width the status message keeps when actions take the right side.
const MIN_STATUS_MESSAGE_WIDTH: f32 = 40.0;

/// Draw the current status with a Retry button when the work can repeat.
fn draw_status(ui: &mut egui::Ui, state: &mut ClipState, action: &mut ClipAction) {
    let now = Instant::now();
    if let Some(deadline) = state.status_expiry() {
        ui.ctx()
            .request_repaint_after(deadline.saturating_duration_since(now));
    }

    let player_error = state.player_error().map(str::to_string);
    let status = state.visible_status(now);
    let (kind, text, retry, dismiss, reveal) = match player_error {
        Some(error) => (PillKind::Danger, error, false, false, false),
        None => match status {
            Some(ClipStatus::Job(job)) if job.is_failed() => (
                PillKind::Danger,
                job.error.clone().unwrap_or_default(),
                true,
                true,
                false,
            ),
            Some(ClipStatus::Job(job)) => (
                PillKind::Busy,
                match job.progress {
                    Some(progress) => format!("Exporting {progress:.0}%"),
                    None => "Exporting…".to_string(),
                },
                false,
                false,
                false,
            ),
            Some(ClipStatus::Upload(UploadStatus::Uploading { .. })) => (
                PillKind::Busy,
                match state.upload_percentage() {
                    Some(progress) => format!("Uploading {progress:.0}%"),
                    None => "Uploading…".to_string(),
                },
                false,
                false,
                false,
            ),
            Some(ClipStatus::Upload(UploadStatus::Copied { url, .. })) => {
                (PillKind::Success, url.clone(), false, false, false)
            }
            Some(ClipStatus::Upload(UploadStatus::Problem { message, retry })) => (
                PillKind::Danger,
                message.clone(),
                retry.is_some(),
                true,
                false,
            ),
            Some(ClipStatus::Notice(EditorNotice::Success { message, .. })) => {
                (PillKind::Success, message.clone(), false, false, false)
            }
            Some(ClipStatus::Notice(EditorNotice::Error { message })) => {
                (PillKind::Danger, message.clone(), false, true, false)
            }
            Some(ClipStatus::Saved(path)) => (
                PillKind::Success,
                format!("Saved to {}", path.display()),
                false,
                true,
                true,
            ),
            None => {
                ui.add_space(CLIP_STATUS_ROW_HEIGHT);
                return;
            }
        },
    };

    let mut actions_width = 0.0;
    if reveal {
        actions_width += crate::widgets::button_width(ui, "Show in Finder");
    }
    if retry {
        actions_width += crate::widgets::button_width(ui, "Retry");
    }
    if dismiss {
        if actions_width > 0.0 {
            actions_width += theme::SPACE_SM;
        }
        actions_width += crate::widgets::ICON_BUTTON_WIDTH;
    }
    let gap = if actions_width > 0.0 {
        theme::SPACE_SM
    } else {
        0.0
    };

    let (row, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), CLIP_STATUS_ROW_HEIGHT),
        Sense::hover(),
    );
    let message_width = (row.width() - actions_width - gap).max(MIN_STATUS_MESSAGE_WIDTH);
    let message_rect = Rect::from_min_size(row.min, Vec2::new(message_width, row.height()));
    ui.allocate_new_ui(
        egui::UiBuilder::new()
            .max_rect(message_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
        |ui| {
            crate::widgets::status_pill_limited(ui, kind, &text, message_width);
        },
    );

    if actions_width > 0.0 {
        let actions_rect = Rect::from_min_size(
            Pos2::new(row.right() - actions_width, row.top()),
            Vec2::new(actions_width, row.height()),
        );
        ui.allocate_new_ui(
            egui::UiBuilder::new()
                .max_rect(actions_rect)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing.x = theme::SPACE_SM;
                if dismiss {
                    let close = icon_button(ui, crate::icons::Icon::X, "Dismiss", false);
                    crate::widget_record::record_widget("clip_dismiss", &close);
                    if close.clicked() {
                        *action = ClipAction::DismissStatus;
                    }
                }
                if retry {
                    let retry = button(ui, ButtonKind::Default, "Retry");
                    crate::widget_record::record_widget("clip_retry", &retry);
                    if retry.clicked() {
                        *action = ClipAction::Retry;
                    }
                }
                if reveal {
                    let reveal = button(ui, ButtonKind::Default, "Show in Finder");
                    crate::widget_record::record_widget("clip_reveal", &reveal);
                    if reveal.clicked() {
                        *action = ClipAction::RevealSaved;
                    }
                }
            },
        );
    }
}

/// Draw the format, quality, and action groups.
fn draw_footer(ctx: &egui::Context, state: &mut ClipState, action: &mut ClipAction) {
    bottom_bar(ctx, "clip_footer", |ui| {
        bar_group(ui, SETTINGS_GROUP_WIDTH, theme::SPACE_SM, false, |ui| {
            let editable = !state.has_job();
            ui.add_enabled_ui(editable, |ui| {
                crate::widgets::segmented_group(ui, |ui| {
                    for (format, label) in [
                        (minisnap_core::config::VideoFormat::Mp4, "MP4"),
                        (minisnap_core::config::VideoFormat::Mov, "MOV"),
                    ] {
                        let selected = state.settings().format == format;
                        let response = crate::widgets::segment(ui, selected, label);
                        crate::widget_record::record_widget(
                            match format {
                                minisnap_core::config::VideoFormat::Mp4 => "clip_format_mp4",
                                minisnap_core::config::VideoFormat::Mov => "clip_format_mov",
                            },
                            &response,
                        );
                        if response.clicked() && !selected {
                            *action = ClipAction::SetFormat(format);
                        }
                    }
                });

                crate::widgets::segmented_group(ui, |ui| {
                    for (quality, label) in [
                        (minisnap_core::config::VideoQuality::Original, "Original"),
                        (minisnap_core::config::VideoQuality::Full, "Full"),
                        (minisnap_core::config::VideoQuality::P1080, "1080p"),
                        (minisnap_core::config::VideoQuality::P720, "720p"),
                    ] {
                        let selected = state.settings().quality == quality;
                        let response = crate::widgets::segment(ui, selected, label);
                        crate::widget_record::record_widget(
                            match quality {
                                minisnap_core::config::VideoQuality::Original => {
                                    "clip_quality_original"
                                }
                                minisnap_core::config::VideoQuality::Full => "clip_quality_full",
                                minisnap_core::config::VideoQuality::P1080 => "clip_quality_1080p",
                                minisnap_core::config::VideoQuality::P720 => "clip_quality_720p",
                            },
                            &response,
                        );
                        if response.clicked() && !selected {
                            *action = ClipAction::SetQuality(quality);
                        }
                    }
                });
            });
        });

        bar_group(ui, ACTIONS_GROUP_WIDTH, theme::SPACE_SM, true, |ui| {
            let discard = ui
                .add_enabled_ui(!state.is_uploading(), |ui| {
                    button_sized(ui, ButtonKind::Default, "Discard", DISCARD_BUTTON_WIDTH)
                })
                .inner;
            crate::widget_record::record_widget("clip_discard", &discard);
            if discard.clicked() {
                *action = ClipAction::Discard;
            }

            if state.player_error().is_some() {
                return;
            }

            let enabled = state.has_media() && !state.is_busy();
            let save = ui
                .add_enabled_ui(enabled, |ui| {
                    icon_text_button(
                        ui,
                        ButtonKind::Default,
                        crate::icons::Icon::Save,
                        "Save...",
                        "",
                        SAVE_BUTTON_WIDTH,
                    )
                })
                .inner;
            crate::widget_record::record_widget("clip_save", &save);
            if save.clicked() {
                *action = ClipAction::Save;
            }

            let upload = ui
                .add_enabled_ui(enabled, |ui| {
                    icon_text_button(
                        ui,
                        ButtonKind::Primary,
                        crate::icons::Icon::Upload,
                        "Upload to SFTP",
                        "",
                        UPLOAD_BUTTON_WIDTH,
                    )
                })
                .inner;
            crate::widget_record::record_widget("clip_upload", &upload);
            if upload.clicked() {
                *action = ClipAction::Upload;
            }
        });
    });
}

/// Format a duration as `m:ss`, or `h:mm:ss` from one hour.
pub fn format_time(time: std::time::Duration) -> String {
    let total = time.as_secs();
    let seconds = total % 60;
    let minutes = (total / 60) % 60;
    let hours = total / 3600;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[cfg(test)]
#[path = "clip_ui_tests.rs"]
mod tests;
