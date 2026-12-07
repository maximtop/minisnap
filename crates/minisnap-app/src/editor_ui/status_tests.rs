use super::*;

use egui::Shape;
use minisnap_core::config::UploadDestination;

use crate::editor_state::{
    EditorNotice, EditorState, STATUS_SUCCESS_DURATION, UploadId, UploadStatus, VisibleStatus,
};

use super::super::EditorAction;
use super::super::fonts::configure_egui_fonts;
use super::super::overlay::{OVERLAY_CANVAS_MARGIN, OVERLAY_WIDTH_CAP};
use super::super::test_helpers::{
    draw_editor_frame, editor_context, flatten_shapes, pointer_button, run_editor, run_frame,
    test_state,
};

/// Draw only the canvas status element and report its painted frame.
fn draw_status_at(
    ctx: &egui::Context,
    state: &mut EditorState,
    canvas: egui::Rect,
    now: std::time::Instant,
) -> Option<egui::Rect> {
    crate::test_support::run_frame(ctx, Vec::new(), |ctx| {
        let mut action = EditorAction::None;
        draw_canvas_status(ctx, state, canvas, now, &mut action)
    })
}

/// Draw the canvas status until the Area has settled on its painted size.
fn settle_status(
    ctx: &egui::Context,
    state: &mut EditorState,
    canvas: egui::Rect,
    now: std::time::Instant,
) {
    for _ in 0..3 {
        let _ = draw_status_at(ctx, state, canvas, now);
    }
}

/// Draw only the canvas status element and report the repaint delay it asked for.
fn status_repaint_delay(
    ctx: &egui::Context,
    state: &mut EditorState,
    canvas: egui::Rect,
    now: std::time::Instant,
) -> std::time::Duration {
    crate::test_support::frame_repaint_delay(ctx, |ctx| {
        let mut action = EditorAction::None;
        let _ = draw_canvas_status(ctx, state, canvas, now, &mut action);
    })
}

#[test]
fn test_canvas_status_shows_progress_link_and_persistent_retry() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(120, 90);

    // Warm the canvas layout before the status area appears.
    crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert!(
        crate::test_support::widget_rect("canvas_status").is_none(),
        "an editor with nothing to report shows no status element"
    );

    state.begin_upload(UploadId(1));
    // The first frame with a new area is only a sizing pass, so warm it.
    crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    let texts = crate::test_support::frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert!(
        texts.iter().any(|text| text.contains("Uploading")),
        "progress must be shown on the canvas: {texts:?}"
    );

    let url = "https://files.example.com/shots/screenshot-2026-12-02-at-12-00-00.png";
    let now = std::time::Instant::now();
    state.apply_upload_status(UploadStatus::Copied {
        url: url.to_string(),
        expires_at: now + STATUS_SUCCESS_DURATION,
    });
    crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    let texts = crate::test_support::frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert!(
        texts.iter().any(|text| text.contains("Link copied")),
        "the copied link needs its own label: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text.contains("files.example.com")),
        "the copied URL must be shown: {texts:?}"
    );

    let canvas =
        crate::test_support::widget_rect("canvas").expect("the canvas rectangle is recorded");
    let frame =
        crate::test_support::widget_rect("canvas_status").expect("the status frame is recorded");
    assert!(
        (frame.center().x - canvas.center().x).abs() < 1.0,
        "the status frame {frame:?} must be centred in the canvas {canvas:?}"
    );
    assert!(
        (frame.bottom() - (canvas.bottom() - STATUS_INSET)).abs() < 1.0,
        "the status frame {frame:?} must sit {STATUS_INSET} points above the canvas bottom"
    );

    state.apply_upload_status(UploadStatus::Problem {
        message: "Upload failed: connection refused".to_string(),
        retry: Some(UploadDestination::Sftp),
    });
    crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    let texts = crate::test_support::frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert!(
        texts.iter().any(|text| text.contains("connection refused")),
        "the backend failure must keep its message: {texts:?}"
    );
    assert_eq!(
        crate::test_support::widget_enabled("retry_upload"),
        Some(true),
        "Retry must be an enabled button"
    );
    let action = crate::test_support::click_widget(&ctx, "retry_upload", |ctx| {
        draw_editor_frame(ctx, &mut state)
    });
    assert_eq!(action, EditorAction::RetryUpload);

    state.apply_upload_status(UploadStatus::Problem {
        message: "Upload failed".to_string(),
        retry: None,
    });
    state.set_status("Saved", false);
    crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert!(
        matches!(
            state.visible_status(std::time::Instant::now()),
            Some(VisibleStatus::Notice(EditorNotice::Success { .. }))
        ),
        "the newer notice must be shown ahead of the upload problem"
    );
    assert!(
        state.upload_status.is_some(),
        "a newer notice must not remove the upload problem"
    );

    state.notice = None;
    crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    crate::test_support::click_widget(&ctx, "dismiss_status", |ctx| {
        draw_editor_frame(ctx, &mut state)
    });
    assert!(
        state.upload_status.is_none(),
        "dismissing removes the displayed upload problem"
    );

    state.upload_status = None;
    state.notice = None;
    state.set_status("Copy failed", true);
    crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    let texts = crate::test_support::frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert!(
        texts.iter().any(|text| text.contains("Copy failed")),
        "a generic error must be shown with its severity: {texts:?}"
    );
    crate::test_support::click_widget(&ctx, "dismiss_status", |ctx| {
        draw_editor_frame(ctx, &mut state)
    });
    assert!(
        state.visible_status(std::time::Instant::now()).is_none(),
        "dismissing clears the displayed generic error"
    );

    state.notice = None;
    let long_message = format!(
        "Upload failed: {}",
        "the remote host closed the connection while the file was being written ".repeat(4)
    );
    state.apply_upload_status(UploadStatus::Problem {
        message: long_message,
        retry: Some(UploadDestination::GDrive),
    });
    crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });

    let canvas =
        crate::test_support::widget_rect("canvas").expect("the canvas rectangle is recorded");
    let frame =
        crate::test_support::widget_rect("canvas_status").expect("the status frame is recorded");
    let cap = 520.0_f32.min(canvas.width() - 24.0);
    assert!(
        frame.width() <= cap + 0.5,
        "a long message must wrap within {cap} points, got {frame:?}"
    );
    let retry = crate::test_support::widget_rect("retry_upload").expect("Retry stays reachable");
    let dismiss =
        crate::test_support::widget_rect("dismiss_status").expect("Dismiss stays reachable");
    assert!(
        frame.contains_rect(retry) && frame.contains_rect(dismiss),
        "Retry {retry:?} and Dismiss {dismiss:?} must stay inside {frame:?}"
    );

    let deadline = now + STATUS_SUCCESS_DURATION;
    state.apply_upload_status(UploadStatus::Copied {
        url: url.to_string(),
        expires_at: deadline,
    });
    let before = draw_status_at(
        &ctx,
        &mut state,
        canvas,
        deadline - std::time::Duration::from_millis(1),
    );
    assert!(
        before.is_some(),
        "the copied link must stay visible one instant before its deadline"
    );
    let after = draw_status_at(&ctx, &mut state, canvas, deadline);
    assert!(
        after.is_none(),
        "the copied link must be gone at its deadline"
    );
    assert!(state.upload_status.is_none());
}

#[test]
fn test_canvas_status_size_change_requests_an_immediate_repaint() {
    let canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 600.0));
    let now = std::time::Instant::now();
    let long_url =
        "https://files.example.com/shots/screenshot-2026-12-02-at-12-00-00-with-a-long-name.png";

    {
        let ctx = egui::Context::default();
        configure_egui_fonts(&ctx);
        crate::icons::install(&ctx).expect("the embedded icon masks install");
        ctx.style_mut(|style| style.animation_time = 0.0);
        let mut state = test_state(120, 90);
        state.set_status("Saved", false);

        let mut delay = status_repaint_delay(&ctx, &mut state, canvas, now);
        let mut warm_frames = 0;
        while delay.is_zero() && warm_frames < 8 {
            delay = status_repaint_delay(&ctx, &mut state, canvas, now);
            warm_frames += 1;
        }
        assert!(
            !delay.is_zero(),
            "a settled notice must not keep asking for immediate repaints"
        );
        let short =
            crate::test_support::widget_rect("canvas_status").expect("the short notice is painted");

        state.apply_upload_status(UploadStatus::Copied {
            url: long_url.to_string(),
            expires_at: now + STATUS_SUCCESS_DURATION,
        });
        let delay = status_repaint_delay(&ctx, &mut state, canvas, now);
        let long =
            crate::test_support::widget_rect("canvas_status").expect("the copied link is painted");
        assert_ne!(
            short.size(),
            long.size(),
            "the longer notice must paint a different frame size"
        );
        assert_eq!(
            delay,
            std::time::Duration::ZERO,
            "a painted size change must request an immediate repaint"
        );

        status_repaint_delay(&ctx, &mut state, canvas, now);
        let aligned = crate::test_support::widget_rect("canvas_status")
            .expect("the next frame paints the status");
        assert!(
            (aligned.center().x - canvas.center().x).abs() < 1.0,
            "the next frame {aligned:?} must centre the new size in {canvas:?}"
        );
        assert!(
            (aligned.bottom() - (canvas.bottom() - STATUS_INSET)).abs() < 1.0,
            "the next frame {aligned:?} must sit above the canvas bottom"
        );

        let mut delay = status_repaint_delay(&ctx, &mut state, canvas, now);
        let mut settled_frames = 0;
        while delay.is_zero() && settled_frames < 8 {
            delay = status_repaint_delay(&ctx, &mut state, canvas, now);
            settled_frames += 1;
        }
        assert!(
            !delay.is_zero() && delay <= STATUS_SUCCESS_DURATION,
            "the settled copied link must wake for its own deadline, got {delay:?}"
        );

        let deadline = now + STATUS_SUCCESS_DURATION;
        state.notice = None;
        let painted = draw_status_at(&ctx, &mut state, canvas, deadline);
        assert!(
            painted.is_none(),
            "the copied link must disappear at its deadline"
        );
    }

    {
        let ctx = egui::Context::default();
        configure_egui_fonts(&ctx);
        crate::icons::install(&ctx).expect("the embedded icon masks install");
        ctx.style_mut(|style| style.animation_time = 0.0);
        let mut state = test_state(120, 90);
        state.begin_upload(UploadId(1));
        // The spinner asks for repaints on its own; only the switch frame matters.
        status_repaint_delay(&ctx, &mut state, canvas, now);

        state.apply_upload_status(UploadStatus::Copied {
            url: long_url.to_string(),
            expires_at: now + STATUS_SUCCESS_DURATION,
        });
        let delay = status_repaint_delay(&ctx, &mut state, canvas, now);
        assert_eq!(
            delay,
            std::time::Duration::ZERO,
            "switching from progress to the copied link must request an immediate repaint"
        );

        status_repaint_delay(&ctx, &mut state, canvas, now);
        let aligned = crate::test_support::widget_rect("canvas_status")
            .expect("the next frame paints the status");
        assert!(
            (aligned.center().x - canvas.center().x).abs() < 1.0,
            "the next frame {aligned:?} must centre the copied link in {canvas:?}"
        );
        assert!(
            (aligned.bottom() - (canvas.bottom() - STATUS_INSET)).abs() < 1.0,
            "the next frame {aligned:?} must sit above the canvas bottom"
        );
    }
}

#[test]
fn test_short_notice_centres_indicator_on_first_line() {
    let canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 600.0));
    let now = std::time::Instant::now();
    let ctx = editor_context();
    let mut state = test_state(120, 90);

    let url = "https://files.example.com/shots/screenshot-2026-12-02-at-12-00-00.png";
    state.apply_upload_status(UploadStatus::Copied {
        url: url.to_string(),
        expires_at: now + STATUS_SUCCESS_DURATION,
    });
    settle_status(&ctx, &mut state, canvas, now);

    let indicator =
        crate::test_support::widget_rect("status_indicator").expect("the indicator is painted");
    let first_line =
        crate::test_support::widget_rect("status_first_line").expect("the message line is painted");
    assert!(
        (indicator.center().y - first_line.center().y).abs() <= 0.5,
        "the indicator {indicator:?} must centre on the first line {first_line:?}"
    );
    let frame =
        crate::test_support::widget_rect("canvas_status").expect("the status frame is painted");
    let height_bound = crate::theme::CONTROL_HEIGHT + 2.0 * f32::from(STATUS_PADDING_Y) + 0.5;
    assert!(
        frame.height() <= height_bound,
        "a one-line copied link must keep one row, got {frame:?} over {height_bound}"
    );

    state.upload_status = None;
    state.notice = None;
    state.set_status("Saved", false);
    settle_status(&ctx, &mut state, canvas, now);

    let indicator =
        crate::test_support::widget_rect("status_indicator").expect("the indicator is painted");
    let first_line =
        crate::test_support::widget_rect("status_first_line").expect("the message line is painted");
    assert!(
        (indicator.center().y - first_line.center().y).abs() <= 0.5,
        "the indicator {indicator:?} must centre on the Save line {first_line:?}"
    );
    let frame =
        crate::test_support::widget_rect("canvas_status").expect("the status frame is painted");
    assert!(
        frame.height() <= height_bound,
        "a short Save notice must keep one row, got {frame:?} over {height_bound}"
    );

    state.notice = None;
    state.apply_upload_status(UploadStatus::Problem {
        message: "Upload failed: connection refused".to_string(),
        retry: Some(UploadDestination::Sftp),
    });
    settle_status(&ctx, &mut state, canvas, now);

    let indicator =
        crate::test_support::widget_rect("status_indicator").expect("the indicator is painted");
    let first_line =
        crate::test_support::widget_rect("status_first_line").expect("the message line is painted");
    let retry = crate::test_support::widget_rect("retry_upload").expect("Retry is painted");
    assert!(
        (indicator.center().y - first_line.center().y).abs() <= 0.5,
        "the indicator {indicator:?} must centre on the failure line {first_line:?}"
    );
    assert!(
        (first_line.center().y - retry.center().y).abs() <= 0.5,
        "a one-line failure {first_line:?} must share the action centre {retry:?}"
    );
}

#[test]
fn test_long_saved_notice_wraps_and_keeps_the_filename() {
    let ctx = editor_context();
    let now = std::time::Instant::now();
    let mut state = test_state(120, 90);
    let canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 600.0));
    let filename = "screenshot-2026-12-02-at-12-00-00-with-a-long-name.png";
    state.set_status(
        format!("Saved to '/Users/example/Pictures/minisnap/{filename}'"),
        false,
    );
    settle_status(&ctx, &mut state, canvas, now);

    let indicator =
        crate::test_support::widget_rect("status_indicator").expect("the indicator is painted");
    let first_line =
        crate::test_support::widget_rect("status_first_line").expect("the message line is painted");
    assert!(
        (indicator.center().y - first_line.center().y).abs() <= 0.5,
        "the indicator {indicator:?} must centre on the Save line {first_line:?}"
    );

    let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
        let mut action = EditorAction::None;
        let _ = draw_canvas_status(ctx, &mut state, canvas, now, &mut action);
    });
    let mut flat = Vec::new();
    flatten_shapes(&shapes, &mut flat);
    let notice = flat
        .iter()
        .find_map(|shape| match shape {
            Shape::Text(text) if text.galley.text().contains(filename) => Some(text),
            _ => None,
        })
        .expect("the Save notice galley must be painted");
    assert!(
        notice.galley.rows.len() > 1,
        "a long Save notice must wrap, got {:?}",
        notice.galley.rows.len()
    );
}

#[test]
fn test_copied_long_url_fits_one_status_row() {
    let url =
        "https://files.example.com/shots/screenshot-2026-12-02-at-12-00-00-with-a-long-name.png";
    for width in [900.0_f32, 320.0] {
        let ctx = editor_context();
        let now = std::time::Instant::now();
        let mut state = test_state(120, 90);
        state.apply_upload_status(UploadStatus::Copied {
            url: url.to_string(),
            expires_at: now + STATUS_SUCCESS_DURATION,
        });
        let canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 600.0));
        settle_status(&ctx, &mut state, canvas, now);

        let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
            let mut action = EditorAction::None;
            let _ = draw_canvas_status(ctx, &mut state, canvas, now, &mut action);
        });
        let frame =
            crate::test_support::widget_rect("canvas_status").expect("the status frame is painted");
        let cap = OVERLAY_WIDTH_CAP.min(width - OVERLAY_CANVAS_MARGIN);
        assert!(
            frame.width() <= cap + 0.5,
            "at width {width} the status {frame:?} must stay within {cap}"
        );
        let height_bound = crate::theme::CONTROL_HEIGHT + 2.0 * f32::from(STATUS_PADDING_Y) + 0.5;
        assert!(
            frame.height() <= height_bound,
            "at width {width} the copied link must keep one row, got {frame:?}"
        );

        let caption =
            crate::test_support::widget_rect("status_first_line").expect("the caption is painted");
        let url_rect = crate::test_support::widget_rect("status_url").expect("the URL is painted");
        assert!(
            url_rect.left() >= caption.right(),
            "at width {width} the URL {url_rect:?} must follow the caption {caption:?}"
        );
        assert!(
            (url_rect.center().y - caption.center().y).abs() <= 0.5,
            "at width {width} the URL {url_rect:?} must share the caption centre {caption:?}"
        );
        assert!(
            frame.contains_rect(url_rect),
            "at width {width} the URL {url_rect:?} must stay inside {frame:?}"
        );

        let url_text =
            crate::test_support::find_text_shape(&shapes, |text| text.galley.text() == url)
                .unwrap_or_else(|| panic!("at width {width} the URL galley must be painted"));
        let last_row = url_text
            .galley
            .rows
            .last()
            .expect("the URL galley has one row")
            .text();
        assert!(
            last_row.ends_with('…'),
            "at width {width} an overlong URL must end in an ellipsis, got `{last_row}`"
        );
    }
}

#[test]
fn test_status_change_clears_a_label_selection() {
    let ctx = editor_context();
    let mut state = test_state(120, 90);
    state.apply_upload_status(UploadStatus::Uploading { id: UploadId(1) });
    for _ in 0..3 {
        run_editor(&ctx, &mut state, Vec::new());
    }

    let text =
        crate::test_support::widget_rect("status_text").expect("the status text is recorded");
    let start = egui::pos2(text.left() + text.width() * 0.3, text.center().y);
    let end = egui::pos2(text.left() + text.width() * 0.7, text.center().y);
    run_editor(&ctx, &mut state, vec![egui::Event::PointerMoved(start)]);
    run_editor(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(start),
            pointer_button(start, true),
        ],
    );
    run_editor(&ctx, &mut state, vec![egui::Event::PointerMoved(end)]);
    run_editor(&ctx, &mut state, vec![pointer_button(end, false)]);
    assert!(
        egui::text_selection::LabelSelectionState::load(&ctx).has_selection(),
        "the drag must select part of the status text"
    );

    state.apply_upload_status(UploadStatus::Copied {
        url: "https://example.com/a.png".to_string(),
        expires_at: std::time::Instant::now() + STATUS_SUCCESS_DURATION,
    });
    run_editor(&ctx, &mut state, Vec::new());
    assert!(
        !egui::text_selection::LabelSelectionState::load(&ctx).has_selection(),
        "a changed status must clear the old label selection"
    );
    assert_eq!(
        run_frame(&ctx, &mut state, vec![egui::Event::Copy]),
        EditorAction::Copy,
        "command-c after a status change must copy the image"
    );
}

#[test]
fn test_long_failure_scrolls_with_actions_inside_status() {
    let ctx = editor_context();
    let now = std::time::Instant::now();
    let mut state = test_state(120, 90);
    state.apply_upload_status(UploadStatus::Problem {
        message: "The remote host closed the connection while the file was being written. "
            .repeat(30),
        retry: Some(UploadDestination::Sftp),
    });
    let canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 600.0));
    settle_status(&ctx, &mut state, canvas, now);

    let indicator =
        crate::test_support::widget_rect("status_indicator").expect("the indicator is painted");
    let first_line =
        crate::test_support::widget_rect("status_first_line").expect("the message line is painted");
    assert!(
        (indicator.center().y - first_line.center().y).abs() <= 0.5,
        "the indicator {indicator:?} must centre on the scrolled first line {first_line:?}"
    );

    let text_column =
        crate::test_support::widget_rect("status_text").expect("the text column is recorded");
    let retry_before = crate::test_support::widget_rect("retry_upload").expect("Retry is painted");
    let dismiss_before =
        crate::test_support::widget_rect("dismiss_status").expect("Dismiss is painted");
    let frame =
        crate::test_support::widget_rect("canvas_status").expect("the status frame is painted");
    assert!(
        retry_before.left() >= text_column.right() - 0.5,
        "Retry {retry_before:?} must sit right of the text column {text_column:?}"
    );
    assert!(
        frame.contains_rect(retry_before) && frame.contains_rect(dismiss_before),
        "Retry {retry_before:?} and Dismiss {dismiss_before:?} must stay inside {frame:?}"
    );

    let hover = text_column.center();
    for _ in 0..6 {
        crate::test_support::run_frame(
            &ctx,
            vec![
                egui::Event::PointerMoved(hover),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, -120.0),
                    modifiers: egui::Modifiers::default(),
                },
            ],
            |ctx| {
                let mut action = EditorAction::None;
                let _ = draw_canvas_status(ctx, &mut state, canvas, now, &mut action);
            },
        );
    }

    let first_line_after = crate::test_support::widget_rect("status_first_line")
        .expect("the scrolled line is painted");
    let indicator_after =
        crate::test_support::widget_rect("status_indicator").expect("the indicator stays painted");
    let retry_after =
        crate::test_support::widget_rect("retry_upload").expect("Retry stays painted");
    let dismiss_after =
        crate::test_support::widget_rect("dismiss_status").expect("Dismiss stays painted");
    assert!(
        first_line_after.top() < first_line.top() - 0.5,
        "scrolling must move the message line from {first_line:?} to {first_line_after:?}"
    );
    assert!(
        (indicator_after.center().y - indicator.center().y).abs() <= 0.5,
        "the indicator must stay fixed while the text scrolls"
    );
    assert!(
        (retry_after.center().y - retry_before.center().y).abs() <= 0.5
            && (dismiss_after.center().y - dismiss_before.center().y).abs() <= 0.5,
        "the actions must stay fixed while the text scrolls"
    );
    assert!(
        frame.contains_rect(retry_after) && frame.contains_rect(dismiss_after),
        "the actions must stay inside {frame:?}"
    );
}

#[test]
fn test_new_failure_opens_at_top_of_status_scroll() {
    let ctx = editor_context();
    let now = std::time::Instant::now();
    let mut state = test_state(120, 90);
    let canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 600.0));
    let message =
        "The remote host closed the connection while the file was being written. ".repeat(30);
    state.apply_upload_status(UploadStatus::Problem {
        message: message.clone(),
        retry: Some(UploadDestination::Sftp),
    });
    settle_status(&ctx, &mut state, canvas, now);

    let text_column =
        crate::test_support::widget_rect("status_text").expect("the text column is recorded");
    let first_line =
        crate::test_support::widget_rect("status_first_line").expect("the message line is painted");
    let hover = text_column.center();
    for _ in 0..6 {
        crate::test_support::run_frame(
            &ctx,
            vec![
                egui::Event::PointerMoved(hover),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, -120.0),
                    modifiers: egui::Modifiers::default(),
                },
            ],
            |ctx| {
                let mut action = EditorAction::None;
                let _ = draw_canvas_status(ctx, &mut state, canvas, now, &mut action);
            },
        );
    }
    for _ in 0..40 {
        crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
            let mut action = EditorAction::None;
            let _ = draw_canvas_status(ctx, &mut state, canvas, now, &mut action);
        });
    }
    let scrolled = crate::test_support::widget_rect("status_first_line")
        .expect("the scrolled line is painted");
    assert!(
        scrolled.top() < first_line.top() - 0.5,
        "the failure must scroll before the retry"
    );

    state.begin_upload(UploadId(2));
    let _ = draw_status_at(&ctx, &mut state, canvas, now);
    state.apply_upload_status(UploadStatus::Problem {
        message,
        retry: Some(UploadDestination::Sftp),
    });
    settle_status(&ctx, &mut state, canvas, now);

    let text_column =
        crate::test_support::widget_rect("status_text").expect("the new text column is recorded");
    let first_line = crate::test_support::widget_rect("status_first_line")
        .expect("the new message line is painted");
    assert!(
        (first_line.top() - text_column.top()).abs() <= 0.5,
        "a new failure {first_line:?} must open at the top of {text_column:?}"
    );
}
