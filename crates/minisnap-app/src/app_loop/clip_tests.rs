use super::*;
use minisnap_core::notify::MockNotifier;

#[test]
fn test_upload_status_represents_every_outcome() {
    let now = std::time::Instant::now();

    assert_eq!(
        upload_status(
            UploadDestination::Sftp,
            UploadOutcome::Copied {
                url: "https://cdn.example.com/shot.png".to_string(),
                warning: None,
            },
            now,
        ),
        UploadStatus::Copied {
            url: "https://cdn.example.com/shot.png".to_string(),
            expires_at: now + STATUS_SUCCESS_DURATION,
        }
    );

    assert_eq!(
        upload_status(
            UploadDestination::GDrive,
            UploadOutcome::Copied {
                url: "https://drive.google.com/file/d/1/view".to_string(),
                warning: Some("public link permission failed".to_string()),
            },
            now,
        ),
        UploadStatus::Problem {
            message: "Uploaded: https://drive.google.com/file/d/1/view \
                      (public link permission failed)"
                .to_string(),
            retry: None,
        }
    );

    assert_eq!(
        upload_status(
            UploadDestination::GDrive,
            UploadOutcome::ClipboardFailed {
                url: "https://drive.google.com/file/d/1/view".to_string(),
                warning: None,
                error: "the pasteboard is locked".to_string(),
            },
            now,
        ),
        UploadStatus::Problem {
            message: "Uploaded: https://drive.google.com/file/d/1/view \
                      (could not copy to clipboard: the pasteboard is locked)"
                .to_string(),
            retry: None,
        },
        "a clipboard failure must keep the URL and never offer a retry"
    );

    assert_eq!(
        upload_status(
            UploadDestination::Sftp,
            UploadOutcome::Failed {
                error: "connection refused".to_string(),
            },
            now,
        ),
        UploadStatus::Problem {
            message: "connection refused".to_string(),
            retry: Some(UploadDestination::Sftp),
        }
    );
}

#[test]
fn test_report_unapplied_upload_notifies_a_problem_once() {
    let notifier = MockNotifier::new();
    let status = UploadStatus::Problem {
        message: "connection refused".to_string(),
        retry: Some(UploadDestination::Sftp),
    };

    report_unapplied_upload(
        WindowId::dummy(),
        UploadId(1),
        UploadDestination::Sftp,
        &status,
        &notifier,
    );

    assert_eq!(
        notifier.sent(),
        vec![(
            runtime::NOTIFICATION_TITLE.to_string(),
            "connection refused".to_string()
        )],
        "a problem banner must become one notification"
    );
}

#[test]
fn test_report_unapplied_upload_skips_a_copied_link() {
    let notifier = MockNotifier::new();
    let status = UploadStatus::Copied {
        url: "https://cdn.example.com/shot.png".to_string(),
        expires_at: Instant::now() + STATUS_SUCCESS_DURATION,
    };

    report_unapplied_upload(
        WindowId::dummy(),
        UploadId(2),
        UploadDestination::GDrive,
        &status,
        &notifier,
    );

    assert!(
        notifier.sent().is_empty(),
        "a plain copied link already has its success notification"
    );
}

#[test]
fn test_clip_reply_generation_rejects_a_reused_window_id() {
    assert!(clip_reply_is_current(Some(4), 4));
    assert!(
        !clip_reply_is_current(Some(5), 4),
        "a reply from the previous window must be dropped"
    );
    assert!(
        !clip_reply_is_current(None, 4),
        "a reply for a closed window must be dropped"
    );
}

/// A fresh directory for the tests that write temporary files.
fn test_temp_dir(name: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let dir = std::env::temp_dir().join(format!(
        "minisnap-app-loop-{name}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("the temp directory is created");
    dir
}

fn failed_save_job(path: PathBuf) -> ClipJob {
    ClipJob {
        id: ClipJobId(1),
        key: ExportKey {
            start: std::time::Duration::ZERO,
            end: std::time::Duration::from_secs(4),
            settings: RecordingExport::default(),
        },
        intent: ClipIntent::Save(path),
        progress: None,
        error: Some("avconvert failed".to_string()),
    }
}

#[test]
fn test_failed_save_retry_asks_again_when_the_path_is_taken() {
    let dir = test_temp_dir("retry-taken");
    let taken = dir.join("clip.mp4");
    std::fs::write(&taken, b"another window's file").expect("the file is written");
    let chosen = dir.join("renamed.mp4");

    let intent = plan_clip_retry(&failed_save_job(taken), |name, format| {
        assert_eq!(name, "clip.mp4", "the panel suggests the old file name");
        assert_eq!(format, minisnap_core::config::VideoFormat::Mp4);
        Some(chosen.clone())
    });

    assert_eq!(intent, Some(ClipIntent::Save(chosen)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_failed_save_retry_keeps_a_free_path() {
    let dir = test_temp_dir("retry-free");
    let free = dir.join("clip.mp4");

    let intent = plan_clip_retry(&failed_save_job(free.clone()), |_, _| {
        panic!("a free path needs no panel")
    });

    assert_eq!(intent, Some(ClipIntent::Save(free)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_cancelled_save_panel_keeps_the_failed_job() {
    let dir = test_temp_dir("retry-cancelled");
    let taken = dir.join("clip.mp4");
    std::fs::write(&taken, b"another window's file").expect("the file is written");

    let intent = plan_clip_retry(&failed_save_job(taken), |_, _| None);

    assert_eq!(intent, None, "a cancelled panel repeats nothing");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_refused_retry_reservation_keeps_the_failed_job() {
    let mut state = ClipState::new(RecordingExport::default());
    let mut counter = 0;
    let id = ClipJobId::next(&mut counter);
    state
        .begin_job(id, ClipIntent::Upload)
        .expect("the export starts");
    assert!(state.fail_job(id, "avconvert failed"));

    let applied = apply_retry_reservation(&mut state, Err("the path is taken".to_string()));

    assert!(!applied);
    assert_eq!(
        state.failed_job().and_then(|job| job.error),
        Some("the path is taken".to_string()),
        "a refused reservation keeps the job and shows why in its status row"
    );

    assert!(apply_retry_reservation(&mut state, Ok(())));
    assert_eq!(state.failed_job(), None);
}

#[test]
fn test_temp_file_cleanup_ignores_a_file_a_guard_already_removed() {
    let dir = test_temp_dir("cleanup");
    let first = dir.join("first.mov");
    let second = dir.join("second.mp4");
    std::fs::write(&first, b"movie").expect("the first file is written");
    std::fs::write(&second, b"export").expect("the second file is written");

    delete_temp_files([first.clone(), dir.join("already-gone.mov"), second.clone()]);

    assert!(!first.exists(), "a known temporary recording is deleted");
    assert!(!second.exists(), "a known temporary export is deleted");
    let _ = std::fs::remove_dir_all(&dir);
}
