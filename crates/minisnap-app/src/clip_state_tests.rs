use super::*;
use minisnap_core::config::{RecordingExport, UploadDestination, VideoFormat, VideoQuality};

fn info(duration: Duration) -> MediaInfo {
    MediaInfo {
        duration,
        size: [1280, 720],
        frame_interval: Duration::from_millis(20),
    }
}

fn clip_with_duration(duration: Duration) -> ClipState {
    let mut state = ClipState::new(RecordingExport::default());
    state.set_media_info(info(duration));
    state
}

fn export_key(start: Duration, end: Duration, quality: VideoQuality) -> ExportKey {
    ExportKey {
        start,
        end,
        settings: RecordingExport {
            format: VideoFormat::Mp4,
            quality,
        },
    }
}

#[test]
fn test_trim_handles_keep_minimum_gap() {
    let mut state = clip_with_duration(Duration::from_secs(10));

    state.set_trim(TrimHandle::Start, Duration::from_secs(20));
    assert_eq!(
        state.trim_start(),
        Duration::from_secs(10) - MIN_CLIP_DURATION
    );
    assert_eq!(state.trim_end(), Duration::from_secs(10));

    state.set_trim(TrimHandle::End, Duration::from_millis(100));
    assert_eq!(state.trim_end(), Duration::from_secs(10));
    assert_eq!(
        state.trim_end() - state.trim_start(),
        MIN_CLIP_DURATION,
        "the handles keep their minimum gap"
    );
}

#[test]
fn test_trim_handles_stay_inside_the_clip() {
    let mut state = clip_with_duration(Duration::from_secs(5));

    state.set_trim(TrimHandle::Start, Duration::ZERO);
    state.set_trim(TrimHandle::End, Duration::from_secs(60));
    assert_eq!(state.trim_start(), Duration::ZERO);
    assert_eq!(state.trim_end(), Duration::from_secs(5));

    state.set_trim(TrimHandle::Start, Duration::from_secs(60));
    assert_eq!(
        state.trim_start(),
        Duration::from_secs(5) - MIN_CLIP_DURATION
    );
}

#[test]
fn test_play_at_end_restarts_at_start() {
    let mut state = clip_with_duration(Duration::from_secs(5));
    state.set_trim(TrimHandle::Start, Duration::from_secs(1));
    state.seek(Duration::from_secs(5));

    assert_eq!(state.playhead(), Duration::from_secs(5));
    state.toggle_play();
    assert!(state.is_playing());
    assert_eq!(state.playhead(), Duration::from_secs(1));
}

#[test]
fn test_playback_pauses_at_trim_end() {
    let mut state = clip_with_duration(Duration::from_secs(5));
    state.set_trim(TrimHandle::End, Duration::from_secs(3));
    state.toggle_play();

    state.tick(Duration::from_secs(2));
    assert!(state.is_playing());
    assert_eq!(state.playhead(), Duration::from_secs(2));

    state.tick(Duration::from_secs(4));
    assert!(!state.is_playing());
    assert_eq!(state.playhead(), Duration::from_secs(3));
}

#[test]
fn test_seek_clamps_to_the_kept_range() {
    let mut state = clip_with_duration(Duration::from_secs(10));
    state.set_trim(TrimHandle::Start, Duration::from_secs(2));
    state.set_trim(TrimHandle::End, Duration::from_secs(8));

    state.seek(Duration::ZERO);
    assert_eq!(state.playhead(), Duration::from_secs(2));

    state.seek(Duration::from_secs(60));
    assert_eq!(state.playhead(), Duration::from_secs(8));
}

#[test]
fn test_unsaved_close_requires_confirmation() {
    let mut state = clip_with_duration(Duration::from_secs(5));
    assert!(state.needs_discard_prompt());

    state.mark_saved(PathBuf::from("/tmp/clip.mp4"));
    assert!(!state.needs_discard_prompt());

    let mut uploaded = clip_with_duration(Duration::from_secs(5));
    uploaded.mark_uploaded();
    assert!(!uploaded.needs_discard_prompt());
}

#[test]
fn test_close_decision_follows_the_discard_answer() {
    let mut unsaved = clip_with_duration(Duration::from_secs(5));
    assert!(
        !unsaved.close_allowed(false),
        "Cancel keeps an unsaved result window open"
    );
    assert!(
        unsaved.close_allowed(true),
        "Discard closes an unsaved result window"
    );

    unsaved.mark_saved(PathBuf::from("/tmp/clip.mp4"));
    assert!(
        unsaved.close_allowed(false),
        "a saved clip closes without asking"
    );
}

#[test]
fn test_same_export_key_reuses_output() {
    let mut state = clip_with_duration(Duration::from_secs(10));
    state.set_trim(TrimHandle::Start, Duration::from_secs(2));
    state.set_trim(TrimHandle::End, Duration::from_secs(8));
    let key = state.export_key();
    state.cache_export(key);

    assert!(state.uses_cache());
    assert_eq!(
        state.export_key(),
        export_key(
            Duration::from_secs(2),
            Duration::from_secs(8),
            VideoQuality::P1080
        )
    );

    state.set_quality(VideoQuality::P720);
    assert!(!state.uses_cache());

    state.cache_export(state.export_key());
    assert!(state.uses_cache());
    state.set_trim(TrimHandle::End, Duration::from_secs(7));
    assert!(!state.uses_cache());
}

#[test]
fn test_stale_job_cannot_finish_new_upload() {
    let mut state = clip_with_duration(Duration::from_secs(5));
    let mut first_counter = 0;
    let mut second_counter = 1;
    let first = UploadId::next(&mut first_counter);
    let second = UploadId::next(&mut second_counter);
    state.begin_upload(first);

    assert!(!state.finish_upload(
        second,
        UploadStatus::Problem {
            message: "stale".to_string(),
            retry: None,
        }
    ));
    assert!(state.is_uploading());
    assert!(state.finish_upload(
        first,
        UploadStatus::Problem {
            message: "done".to_string(),
            retry: None,
        }
    ));
    assert!(!state.is_uploading());
}

#[test]
fn test_second_export_cannot_start_while_one_runs() {
    let mut state = clip_with_duration(Duration::from_secs(5));
    let mut first_counter = 0;
    let mut second_counter = 1;
    let first = ClipJobId::next(&mut first_counter);
    let second = ClipJobId::next(&mut second_counter);

    assert!(state.begin_job(first, ClipIntent::Upload).is_some());
    assert_eq!(state.begin_job(second, ClipIntent::Upload), None);
    assert!(!state.job_progress(second, 50.0));
    assert!(state.job_progress(first, 50.0));
    assert_eq!(state.job().and_then(|job| job.progress), Some(50.0));
}

#[test]
fn test_upload_progress_follows_the_matching_upload() {
    let mut state = clip_with_duration(Duration::from_secs(5));
    let mut counter = 0;
    let current = UploadId::next(&mut counter);
    let stale = UploadId::next(&mut counter);

    state.begin_upload(current);
    assert!(!state.report_upload_progress(stale, 1, 10));
    assert_eq!(state.upload_percentage(), None);
    assert!(state.report_upload_progress(current, 5, 10));
    assert_eq!(state.upload_percentage(), Some(50.0));
    assert!(state.finish_upload(
        current,
        UploadStatus::Problem {
            message: "Uploaded with a warning".to_string(),
            retry: None,
        }
    ));
    assert_eq!(state.upload_percentage(), None);
}

#[test]
fn test_warning_upload_counts_as_uploaded_for_the_close_prompt() {
    let mut state = clip_with_duration(Duration::from_secs(5));
    let mut counter = 0;
    let id = UploadId::next(&mut counter);
    state.begin_upload(id);

    assert!(state.finish_upload(
        id,
        UploadStatus::Problem {
            message: "Uploaded: https://cdn.example.com/clip.mp4".to_string(),
            retry: None,
        }
    ));
    assert!(
        !state.needs_discard_prompt(),
        "a link that reached the server needs no discard confirmation"
    );
}

#[test]
fn test_failed_transfer_keeps_the_close_prompt() {
    let mut state = clip_with_duration(Duration::from_secs(5));
    let mut counter = 0;
    let id = UploadId::next(&mut counter);
    state.begin_upload(id);

    assert!(state.finish_upload(
        id,
        UploadStatus::Problem {
            message: "connection refused".to_string(),
            retry: Some(UploadDestination::Sftp),
        }
    ));
    assert!(
        state.needs_discard_prompt(),
        "an unsent recording is still unsaved"
    );
}

#[test]
fn test_failed_export_keeps_its_intent_for_a_retry() {
    let mut state = clip_with_duration(Duration::from_secs(5));
    let mut counter = 0;
    let id = ClipJobId::next(&mut counter);
    state.begin_job(id, ClipIntent::Upload);

    assert!(state.fail_job(id, "avconvert failed"));
    assert_eq!(
        state.failed_job().map(|job| job.intent),
        Some(ClipIntent::Upload)
    );
    assert!(state.finish_job(id).is_some());
    assert_eq!(state.failed_job(), None);
}

#[test]
fn test_playhead_within_one_player_tick_of_the_end_pauses() {
    let mut state = clip_with_duration(Duration::from_secs(5));
    state.set_trim(TrimHandle::End, Duration::from_secs(3));
    state.toggle_play();

    state.tick(Duration::from_millis(2_999));

    assert!(
        !state.is_playing(),
        "the player stops up to one 1/600 second tick before the end"
    );
    assert_eq!(state.playhead(), Duration::from_secs(3));
}

#[test]
fn test_media_ready_only_after_the_metadata_arrives() {
    let mut state = ClipState::new(RecordingExport::default());
    assert!(!state.has_media(), "a new window has no media yet");

    state.set_media_info(info(Duration::from_secs(5)));
    assert!(state.has_media());
}

#[test]
fn test_trim_handle_time_reports_the_clamped_position() {
    let mut state = clip_with_duration(Duration::from_secs(10));
    state.set_trim(TrimHandle::Start, Duration::from_secs(2));
    state.set_trim(TrimHandle::End, Duration::from_secs(8));

    state.set_trim(TrimHandle::End, Duration::from_secs(1));
    assert_eq!(
        state.trim_handle_time(TrimHandle::End),
        state.trim_end(),
        "a preview after an over-drag seeks to the accepted end"
    );

    state.set_trim(TrimHandle::Start, Duration::from_secs(20));
    assert_eq!(
        state.trim_handle_time(TrimHandle::Start),
        state.trim_start(),
        "a preview after an over-drag seeks to the accepted start"
    );
}

#[test]
fn test_success_status_exposes_its_expiry_deadline() {
    let mut state = clip_with_duration(Duration::from_secs(5));
    state.set_status("the image was copied", false);
    let now = Instant::now();

    let deadline = state
        .status_expiry()
        .expect("a success status expires after a delay");
    assert!(deadline > now, "the expiry lies in the future");
    assert!(deadline <= now + STATUS_SUCCESS_DURATION);
}

#[test]
fn test_dismiss_clears_a_failed_export_and_an_upload_problem() {
    let mut state = clip_with_duration(Duration::from_secs(5));
    let mut counter = 0;
    let job = ClipJobId::next(&mut counter);
    state.begin_job(job, ClipIntent::Upload);
    assert!(state.fail_job(job, "avconvert failed"));
    assert!(state.is_busy());

    state.dismiss_status();
    assert_eq!(state.failed_job(), None);
    assert!(
        !state.is_busy(),
        "a dismissed failure frees Save and Upload"
    );

    let upload = UploadId::next(&mut counter);
    state.begin_upload(upload);
    assert!(state.finish_upload(
        upload,
        UploadStatus::Problem {
            message: "connection refused".to_string(),
            retry: Some(UploadDestination::Sftp),
        }
    ));
    state.dismiss_status();
    assert_eq!(
        state.upload_status(),
        None,
        "a dismissed upload problem goes away"
    );
}

#[test]
fn test_dismiss_clears_only_the_visible_failure() {
    let mut state = clip_with_duration(Duration::from_secs(5));
    let mut counter = 0;
    let upload = UploadId::next(&mut counter);
    state.begin_upload(upload);
    assert!(state.finish_upload(
        upload,
        UploadStatus::Problem {
            message: "connection refused".to_string(),
            retry: Some(UploadDestination::Sftp),
        }
    ));
    state.set_status("the save failed", true);

    state.dismiss_status();

    assert!(
        state
            .upload_status()
            .is_some_and(|status| matches!(status, UploadStatus::Problem { retry: Some(_), .. })),
        "a failed upload hidden behind a later notice keeps its Retry"
    );
    assert!(
        matches!(
            state.visible_status(Instant::now()),
            Some(ClipStatus::Upload(UploadStatus::Problem {
                retry: Some(_),
                ..
            }))
        ),
        "the hidden upload becomes visible again with its Retry"
    );
}

#[test]
fn test_preview_trim_moves_a_paused_playhead_to_the_handle() {
    let mut state = clip_with_duration(Duration::from_secs(12));
    state.seek(Duration::from_secs(8));

    let position = state.preview_trim(TrimHandle::Start, Duration::from_secs(4));

    assert_eq!(position, Duration::from_secs(4));
    assert_eq!(
        state.playhead(),
        Duration::from_secs(4),
        "a paused preview moves the playhead with the handle"
    );

    state.toggle_play();
    let position = state.preview_trim(TrimHandle::Start, Duration::from_secs(2));
    assert_eq!(position, Duration::from_secs(2));
    assert_eq!(
        state.playhead(),
        Duration::from_secs(4),
        "playing playback keeps its own clock"
    );
}

#[test]
fn test_toggle_play_waits_for_media() {
    let mut state = ClipState::new(RecordingExport::default());

    state.toggle_play();

    assert!(!state.is_playing(), "Play does nothing before the metadata");
}

#[test]
fn test_pause_stops_playback_without_moving_the_playhead() {
    let mut state = clip_with_duration(Duration::from_secs(5));
    state.seek(Duration::from_secs(2));
    state.toggle_play();

    state.pause();

    assert!(!state.is_playing());
    assert_eq!(state.playhead(), Duration::from_secs(2));
}

#[test]
fn test_failed_save_retry_reuses_the_failed_key() {
    let mut state = clip_with_duration(Duration::from_secs(10));
    state.set_trim(TrimHandle::Start, Duration::from_secs(1));
    state.set_trim(TrimHandle::End, Duration::from_secs(3));
    let mut counter = 0;
    let failed_id = ClipJobId::next(&mut counter);
    let path = std::path::PathBuf::from("/tmp/clip.mp4");
    let export = state
        .begin_job(failed_id, ClipIntent::Save(path.clone()))
        .expect("the first export starts");
    assert!(state.fail_job(failed_id, "the disk is full"));
    let failed = state.failed_job().expect("the failed job stays for Retry");

    state.set_format(VideoFormat::Mov);
    state.clear_failed_job();
    let retry_id = ClipJobId::next(&mut counter);
    let retried = state
        .begin_job_with_key(retry_id, failed.intent, failed.key)
        .expect("the retry starts");

    assert_eq!(
        retried, export,
        "the retry keeps the trim, format and quality of the failed Save"
    );
}

#[test]
fn test_close_is_refused_while_an_upload_runs() {
    let mut state = clip_with_duration(Duration::from_secs(5));
    let mut counter = 0;
    let id = UploadId::next(&mut counter);
    state.begin_upload(id);

    assert!(
        !state.close_allowed(true),
        "a confirmed discard must not close a window while its upload runs"
    );
}

#[test]
fn test_saved_status_carries_the_written_path() {
    let mut state = clip_with_duration(Duration::from_secs(5));
    let path = std::path::PathBuf::from("/tmp/clip.mp4");

    state.mark_saved(path.clone());

    match state.visible_status(Instant::now()) {
        Some(ClipStatus::Saved(reported)) => assert_eq!(reported, path),
        other => panic!("the saved status shows the path, got {other:?}"),
    }
    assert_eq!(state.saved_path(), Some(path.as_path()));
}

#[test]
fn test_saved_status_does_not_expire() {
    let mut state = clip_with_duration(Duration::from_secs(5));
    state.mark_saved(std::path::PathBuf::from("/tmp/clip.mp4"));

    assert_eq!(state.status_expiry(), None, "a finished Save has no expiry");
    assert!(
        matches!(
            state.visible_status(Instant::now() + Duration::from_secs(3_600)),
            Some(ClipStatus::Saved(_))
        ),
        "the saved status stays until another status replaces it"
    );
}

#[test]
fn test_another_status_replaces_the_saved_status() {
    let mut state = clip_with_duration(Duration::from_secs(5));
    state.mark_saved(std::path::PathBuf::from("/tmp/clip.mp4"));

    state.set_status("Copy failed", true);

    assert_eq!(state.saved_path(), None);
    assert!(matches!(
        state.visible_status(Instant::now()),
        Some(ClipStatus::Notice(EditorNotice::Error { .. }))
    ));
}

#[test]
fn test_dismiss_clears_the_saved_status() {
    let mut state = clip_with_duration(Duration::from_secs(5));
    state.mark_saved(std::path::PathBuf::from("/tmp/clip.mp4"));

    state.dismiss_status();

    assert_eq!(state.saved_path(), None);
    assert_eq!(state.visible_status(Instant::now()), None);
}

#[test]
fn test_saved_status_clears_an_earlier_save_error() {
    let mut state = clip_with_duration(Duration::from_secs(5));
    state.set_status("the save failed", true);
    state.mark_saved(std::path::PathBuf::from("/tmp/clip.mp4"));

    state.dismiss_status();

    assert_eq!(
        state.visible_status(Instant::now()),
        None,
        "the error of the failed Save does not come back after Dismiss"
    );
}

#[test]
fn test_dismiss_clears_a_failed_export_before_a_hidden_saved_status() {
    let mut state = clip_with_duration(Duration::from_secs(5));
    let mut counter = 0;
    let job = ClipJobId::next(&mut counter);
    state
        .begin_job(job, ClipIntent::Upload)
        .expect("the export starts");
    state.mark_saved(std::path::PathBuf::from("/tmp/clip.mp4"));
    assert!(state.fail_job(job, "avconvert failed"));

    state.dismiss_status();

    assert_eq!(state.failed_job(), None, "the visible failure is dismissed");
    assert_eq!(
        state.saved_path(),
        Some(std::path::Path::new("/tmp/clip.mp4")),
        "the hidden saved status survives the dismiss"
    );
}

#[test]
fn test_saved_status_keeps_a_running_upload() {
    let mut state = clip_with_duration(Duration::from_secs(5));
    let mut counter = 0;
    let id = UploadId::next(&mut counter);
    state.begin_upload(id);

    state.mark_saved(std::path::PathBuf::from("/tmp/clip.mp4"));

    assert!(state.is_uploading());
    assert!(matches!(
        state.visible_status(Instant::now()),
        Some(ClipStatus::Saved(_))
    ));
    assert!(
        state.finish_upload(
            id,
            UploadStatus::Problem {
                message: "Uploaded".to_string(),
                retry: None,
            }
        ),
        "the saved status keeps the upload identity for its result"
    );
    assert_eq!(
        state.saved_path(),
        None,
        "the upload result replaces the saved status"
    );
    assert!(matches!(
        state.visible_status(Instant::now()),
        Some(ClipStatus::Upload(_))
    ));
}
