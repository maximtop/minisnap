use std::time::Duration;

use super::*;
use crate::clip_state::{ClipIntent, ClipJobId, ClipState, TrimHandle};
use crate::editor_state::STATUS_SUCCESS_DURATION;
use crate::test_support::{
    click_widget, frame_repaint_delay, frame_shapes, frame_texts, painted_icon, run_frame,
    widget_enabled, widget_rect,
};
use minisnap_core::config::RecordingExport;
use minisnap_core::media::MediaInfo;

fn state() -> ClipState {
    let mut state = ClipState::new(RecordingExport::default());
    state.set_media_info(MediaInfo {
        duration: Duration::from_secs(12),
        size: [1280, 720],
        frame_interval: Duration::from_millis(20),
    });
    state
}

fn draw(ctx: &egui::Context, state: &mut ClipState) -> ClipAction {
    draw_clip_ui(ctx, state, None, &[])
}

#[test]
fn test_footer_buttons_return_clip_actions() {
    let ctx = egui::Context::default();
    let mut state = state();

    let action = click_widget(&ctx, "clip_save", |ctx| draw(ctx, &mut state));
    assert_eq!(action, ClipAction::Save);

    let action = click_widget(&ctx, "clip_upload", |ctx| draw(ctx, &mut state));
    assert_eq!(action, ClipAction::Upload);

    let action = click_widget(&ctx, "clip_discard", |ctx| draw(ctx, &mut state));
    assert_eq!(action, ClipAction::Discard);
}

#[test]
fn test_play_control_swaps_its_icon_with_the_playback_state() {
    let ctx = egui::Context::default();
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = state();

    let shapes = frame_shapes(&ctx, Vec::new(), |ctx| {
        draw(ctx, &mut state);
    });
    let rect = widget_rect("clip_play").expect("the play control records its rectangle");
    assert_eq!(
        painted_icon(&ctx, &shapes, rect),
        Some(crate::icons::Icon::Play),
        "a paused result window paints Play"
    );

    state.toggle_play();
    let shapes = frame_shapes(&ctx, Vec::new(), |ctx| {
        draw(ctx, &mut state);
    });
    let rect = widget_rect("clip_play").expect("the play control records its rectangle");
    assert_eq!(
        painted_icon(&ctx, &shapes, rect),
        Some(crate::icons::Icon::Pause),
        "a playing result window paints Pause"
    );
}

#[test]
fn test_space_toggles_playback() {
    let ctx = egui::Context::default();
    let mut state = state();

    let action = run_frame(
        &ctx,
        vec![egui::Event::Key {
            key: egui::Key::Space,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::default(),
        }],
        |ctx| draw(ctx, &mut state),
    );
    assert_eq!(action, ClipAction::TogglePlay);
}

#[test]
fn test_escape_requests_close() {
    let ctx = egui::Context::default();
    let mut state = state();

    let action = run_frame(
        &ctx,
        vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::default(),
        }],
        |ctx| draw(ctx, &mut state),
    );
    assert_eq!(action, ClipAction::Close);
}

#[test]
fn test_player_error_shows_only_the_discard_button() {
    let ctx = egui::Context::default();
    let mut state = state();
    state.set_player_error("the recording could not be opened");

    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        draw(ctx, &mut state);
    });
    assert!(texts.iter().any(|text| text == "Discard"));
    assert!(
        texts
            .iter()
            .any(|text| text == "the recording could not be opened"),
        "the window shows the player error"
    );
    assert_eq!(
        widget_enabled("clip_play"),
        None,
        "the play button hides with the player error"
    );
    assert!(!texts.iter().any(|text| text == "Save..."));
    assert!(!texts.iter().any(|text| text == "Upload to SFTP"));
}

#[test]
fn test_save_and_upload_wait_for_the_media_metadata() {
    let ctx = egui::Context::default();
    let mut state = ClipState::new(RecordingExport::default());

    let _ = run_frame(&ctx, Vec::new(), |ctx| draw(ctx, &mut state));
    assert_eq!(
        widget_enabled("clip_save"),
        Some(false),
        "Save waits until the metadata arrives"
    );
    assert_eq!(widget_enabled("clip_upload"), Some(false));

    state.set_media_info(MediaInfo {
        duration: Duration::from_secs(12),
        size: [1280, 720],
        frame_interval: Duration::from_millis(20),
    });
    let _ = run_frame(&ctx, Vec::new(), |ctx| draw(ctx, &mut state));
    assert_eq!(widget_enabled("clip_save"), Some(true));
    assert_eq!(widget_enabled("clip_upload"), Some(true));
}

#[test]
fn test_trim_handle_has_a_wide_grab_area_and_a_visible_grip() {
    let strip = egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::Vec2::new(300.0, CLIP_TIMELINE_HEIGHT),
    );
    let center = strip.center();
    let hit = handle_hit_rect(center, strip);
    let visual = handle_visual_rect(center, strip);

    assert!(
        hit.width() >= 10.0,
        "the grab area is at least 10 points wide"
    );
    assert!(
        visual.width() < hit.width(),
        "the visible grip stays slimmer than its grab area"
    );
    assert!(
        visual.height() >= strip.height(),
        "the visible grip spans the strip"
    );
}

#[test]
fn test_timeline_handle_starts_a_trim_action() {
    let ctx = egui::Context::default();
    let mut state = state();

    run_frame(&ctx, Vec::new(), |ctx| draw(ctx, &mut state));
    let rect = crate::test_support::widget_rect("clip_timeline")
        .expect("the timeline records its rectangle");

    let start = egui::pos2(rect.left() + TRIM_HANDLE_WIDTH, rect.center().y);
    run_frame(
        &ctx,
        vec![
            egui::Event::PointerMoved(start),
            crate::test_support::pointer_button(start, egui::PointerButton::Primary, true),
        ],
        |ctx| draw(ctx, &mut state),
    );
    let action = run_frame(
        &ctx,
        vec![crate::test_support::pointer_button(
            egui::pos2(rect.left() + rect.width() / 4.0, rect.center().y),
            egui::PointerButton::Primary,
            false,
        )],
        |ctx| draw(ctx, &mut state),
    );

    assert!(matches!(action, ClipAction::SetTrim(TrimHandle::Start, _)));
}

#[test]
fn test_narrow_trim_range_still_grabs_the_start_handle() {
    let ctx = egui::Context::default();
    let mut state = ClipState::new(RecordingExport::default());
    state.set_media_info(MediaInfo {
        duration: Duration::from_secs(600),
        size: [1280, 720],
        frame_interval: Duration::from_millis(20),
    });
    state.set_trim(TrimHandle::Start, Duration::from_secs(300));
    state.set_trim(TrimHandle::End, Duration::from_millis(300_500));

    let _ = run_frame(&ctx, Vec::new(), |ctx| draw(ctx, &mut state));
    let rect = crate::test_support::widget_rect("clip_timeline")
        .expect("the timeline records its rectangle");
    let strip = rect.shrink2(egui::Vec2::new(TRIM_HANDLE_WIDTH, TIMELINE_STRIP_INSET_Y));
    let start = egui::pos2(strip.left() + strip.width() / 2.0, strip.center().y);

    run_frame(
        &ctx,
        vec![
            egui::Event::PointerMoved(start),
            crate::test_support::pointer_button(start, egui::PointerButton::Primary, true),
        ],
        |ctx| draw(ctx, &mut state),
    );
    let action = run_frame(
        &ctx,
        vec![crate::test_support::pointer_button(
            start,
            egui::PointerButton::Primary,
            false,
        )],
        |ctx| draw(ctx, &mut state),
    );

    assert!(
        matches!(action, ClipAction::SetTrim(TrimHandle::Start, _)),
        "the Start handle stays grabbable inside a narrow range"
    );
}

#[test]
fn test_time_readout_is_relative_to_the_trim_start() {
    let ctx = egui::Context::default();
    let mut state = state();
    state.set_trim(TrimHandle::Start, Duration::from_secs(8));
    state.set_trim(TrimHandle::End, Duration::from_secs(12));
    state.seek(Duration::from_secs(9));

    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        draw(ctx, &mut state);
    });

    assert!(
        texts.iter().any(|text| text == "0:01 / 0:04"),
        "the readout shows the position inside the kept range"
    );
}

#[test]
fn test_success_status_requests_a_repaint_at_its_expiry() {
    let ctx = egui::Context::default();
    let mut state = state();
    state.set_status("the image was copied", false);

    let _ = run_frame(&ctx, Vec::new(), |ctx| draw(ctx, &mut state));
    let delay = frame_repaint_delay(&ctx, |ctx| {
        draw(ctx, &mut state);
    });

    assert!(
        delay > Duration::ZERO && delay <= STATUS_SUCCESS_DURATION,
        "a paused window wakes up when its success status expires"
    );
}

#[test]
fn test_space_waits_for_the_media_metadata() {
    let ctx = egui::Context::default();
    let mut state = ClipState::new(RecordingExport::default());

    let action = run_frame(
        &ctx,
        vec![egui::Event::Key {
            key: egui::Key::Space,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::default(),
        }],
        |ctx| draw(ctx, &mut state),
    );
    assert_eq!(action, ClipAction::None);
    assert_eq!(
        widget_enabled("clip_play"),
        None,
        "the Play button waits until the metadata arrives"
    );

    state.set_media_info(MediaInfo {
        duration: Duration::from_secs(12),
        size: [1280, 720],
        frame_interval: Duration::from_millis(20),
    });
    let action = run_frame(
        &ctx,
        vec![egui::Event::Key {
            key: egui::Key::Space,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::default(),
        }],
        |ctx| draw(ctx, &mut state),
    );
    assert_eq!(action, ClipAction::TogglePlay);
}

#[test]
fn test_trim_and_settings_wait_for_a_running_or_failed_job() {
    let ctx = egui::Context::default();
    let mut state = state();
    let mut counter = 0;
    let job = ClipJobId::next(&mut counter);
    state
        .begin_job(job, ClipIntent::Upload)
        .expect("the export starts");

    let _ = run_frame(&ctx, Vec::new(), |ctx| draw(ctx, &mut state));

    for widget in [
        "clip_trim_start",
        "clip_trim_end",
        "clip_format_mp4",
        "clip_quality_1080p",
    ] {
        assert_eq!(
            widget_enabled(widget),
            Some(false),
            "`{widget}` must not change the job's range or settings"
        );
    }

    assert!(state.fail_job(job, "avconvert failed"));
    let _ = run_frame(&ctx, Vec::new(), |ctx| draw(ctx, &mut state));
    assert_eq!(
        widget_enabled("clip_trim_start"),
        Some(false),
        "a failed job keeps its range until Retry finishes"
    );
}

#[test]
fn test_failed_export_offers_retry_and_dismiss() {
    let ctx = egui::Context::default();
    let mut state = state();
    let mut counter = 0;
    let job = ClipJobId::next(&mut counter);
    state
        .begin_job(job, ClipIntent::Upload)
        .expect("the export starts");
    assert!(state.fail_job(job, "avconvert failed"));

    let action = click_widget(&ctx, "clip_dismiss", |ctx| draw(ctx, &mut state));
    assert_eq!(action, ClipAction::DismissStatus);

    let action = click_widget(&ctx, "clip_retry", |ctx| draw(ctx, &mut state));
    assert_eq!(action, ClipAction::Retry);
}

#[test]
fn test_footer_actions_end_at_the_right_padding() {
    let ctx = egui::Context::default();
    let width = crate::window_host::CLIP_MIN_WIDTH;
    let mut state = state();
    let draw = |ctx: &egui::Context, state: &mut ClipState| {
        let _ = draw_clip_ui(ctx, state, None, &[]);
    };

    crate::test_support::run_frame_with_screen(&ctx, [width, 700.0], Vec::new(), |ctx| {
        draw(ctx, &mut state)
    });

    let upload = crate::test_support::widget_rect("clip_upload")
        .expect("the footer records its Upload button");
    assert!(
        (upload.right() - (width - crate::theme::SPACE_MD)).abs() <= 1.0,
        "at the narrowest width the Upload button ends at the right padding, got {upload:?}"
    );
}

#[test]
fn test_discard_is_disabled_while_an_upload_runs() {
    let ctx = egui::Context::default();
    let mut state = state();
    let mut counter = 0;
    state.begin_upload(crate::editor_state::UploadId::next(&mut counter));

    let _ = run_frame(&ctx, Vec::new(), |ctx| draw(ctx, &mut state));

    assert_eq!(
        widget_enabled("clip_discard"),
        Some(false),
        "a discarded window must not publish a running upload"
    );
}

#[test]
fn test_saved_status_shows_the_path_and_offers_show_in_finder() {
    let ctx = egui::Context::default();
    let mut state = state();
    state.mark_saved(std::path::PathBuf::from("/tmp/clip.mp4"));

    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        draw(ctx, &mut state);
    });
    assert!(
        texts.iter().any(|text| text == "Saved to /tmp/clip.mp4"),
        "the status shows the saved path, got {texts:?}"
    );

    let action = click_widget(&ctx, "clip_reveal", |ctx| draw(ctx, &mut state));
    assert_eq!(action, ClipAction::RevealSaved);
}
