use super::super::test_helpers::editor;
use super::*;

#[test]
fn test_editor_state_uploading_and_retry_status() {
    use std::time::Instant;

    let mut state = editor(120, 80);
    let now = Instant::now();

    assert!(!state.is_uploading());
    state.begin_upload(UploadId(1));
    assert!(state.is_uploading());
    assert!(
        matches!(
            state.visible_status(now),
            Some(VisibleStatus::Upload(UploadStatus::Uploading {
                id: UploadId(1)
            }))
        ),
        "an upload in progress is shown first"
    );

    state.apply_upload_status(UploadStatus::Problem {
        message: "Upload failed".to_string(),
        retry: Some(UploadDestination::Sftp),
    });
    assert!(!state.is_uploading(), "a finished upload is not busy");
    assert_eq!(state.retry_destination(), Some(UploadDestination::Sftp));
    match state.visible_status(now) {
        Some(VisibleStatus::Upload(UploadStatus::Problem { message, retry })) => {
            assert_eq!(message, "Upload failed");
            assert_eq!(*retry, Some(UploadDestination::Sftp));
        }
        other => panic!("expected the failed upload to be shown, got {other:?}"),
    }

    state.set_status("Image copied to the clipboard", false);
    match state.notice.as_ref().expect("the notice is shown") {
        EditorNotice::Success {
            message,
            expires_at,
        } => {
            assert_eq!(message, "Image copied to the clipboard");
            assert!(*expires_at > now, "a success is dated at receipt");
        }
        other => panic!("expected a success notice, got {other:?}"),
    }
    assert_eq!(
        state.retry_destination(),
        Some(UploadDestination::Sftp),
        "a plain status leaves the upload slot and its retry alone"
    );
    assert!(
        matches!(
            state.visible_status(now),
            Some(VisibleStatus::Notice(EditorNotice::Success { .. }))
        ),
        "the newer notice is shown ahead of the failed upload"
    );
}

#[test]
fn test_visible_status_keeps_only_live_notices_behind_uploads() {
    use std::time::{Duration, Instant};

    let base = Instant::now();
    let duration = STATUS_SUCCESS_DURATION;
    let mut state = editor(120, 80);

    state.notice = Some(EditorNotice::Error {
        message: "The clipboard is locked".to_string(),
    });
    assert!(matches!(
        state.visible_status(base),
        Some(VisibleStatus::Notice(EditorNotice::Error { .. }))
    ));

    state.begin_upload(UploadId(2));
    assert!(
        matches!(
            state.visible_status(base),
            Some(VisibleStatus::Upload(UploadStatus::Uploading {
                id: UploadId(2)
            }))
        ),
        "a running upload outranks a generic error"
    );

    state.notice = Some(EditorNotice::Success {
        message: "Saved".to_string(),
        expires_at: base + duration,
    });
    state.apply_upload_status(UploadStatus::Problem {
        message: "Upload failed".to_string(),
        retry: Some(UploadDestination::Sftp),
    });

    match state.visible_status(base) {
        Some(VisibleStatus::Upload(UploadStatus::Problem { message, retry })) => {
            assert_eq!(message, "Upload failed");
            assert_eq!(*retry, Some(UploadDestination::Sftp));
        }
        other => panic!("the failed upload must be shown first, got {other:?}"),
    }
    assert_eq!(state.retry_destination(), Some(UploadDestination::Sftp));
    assert!(!state.is_uploading(), "a failure is no longer busy");

    let almost_due = base + Duration::from_millis(3999);
    state.dismiss_status(almost_due);
    match state.visible_status(almost_due) {
        Some(VisibleStatus::Notice(EditorNotice::Success { message, .. })) => {
            assert_eq!(message, "Saved");
        }
        other => panic!("dismissing the upload must reveal the queued success, got {other:?}"),
    }
    assert_eq!(
        state
            .visible_status(almost_due)
            .and_then(|status| status.expires_at()),
        Some(base + duration),
        "the success keeps the deadline it was queued with"
    );
    assert_eq!(
        (base + duration) - almost_due,
        Duration::from_millis(1),
        "the success has one millisecond left to show"
    );
    assert!(
        state.visible_status(base + duration).is_none(),
        "the success is gone once its deadline passes"
    );

    state.notice = Some(EditorNotice::Success {
        message: "Copied".to_string(),
        expires_at: base + duration,
    });
    state.apply_upload_status(UploadStatus::Problem {
        message: "Upload failed".to_string(),
        retry: Some(UploadDestination::GDrive),
    });
    assert!(matches!(
        state.visible_status(base),
        Some(VisibleStatus::Upload(_))
    ));
    let after_due = base + duration + Duration::from_millis(1);
    state.dismiss_status(after_due);
    assert!(
        state.visible_status(after_due).is_none(),
        "an expired notice must not come back after the upload is dismissed"
    );

    state.notice = Some(EditorNotice::Error {
        message: "The clipboard is locked".to_string(),
    });
    state.apply_upload_status(UploadStatus::Problem {
        message: "Upload failed".to_string(),
        retry: None,
    });
    let minute = Duration::from_secs(60);
    state.dismiss_status(base + minute);
    match state.visible_status(base + minute) {
        Some(VisibleStatus::Notice(EditorNotice::Error { message })) => {
            assert_eq!(
                message, "The clipboard is locked",
                "a generic error has no deadline"
            );
        }
        other => panic!("the generic error must survive, got {other:?}"),
    }

    state.notice = None;
    state.apply_upload_status(UploadStatus::Copied {
        url: "https://cdn.example.com/shot.png".to_string(),
        expires_at: base + duration,
    });
    match state.visible_status(base) {
        Some(VisibleStatus::Upload(UploadStatus::Copied { url, .. })) => {
            assert_eq!(url, "https://cdn.example.com/shot.png");
        }
        other => panic!("the copied link must be shown, got {other:?}"),
    }
    assert_eq!(
        state
            .visible_status(base)
            .and_then(|status| status.expires_at()),
        Some(base + duration)
    );
    state.dismiss_status(base);
    assert!(
        matches!(
            state.visible_status(base),
            Some(VisibleStatus::Upload(UploadStatus::Copied { .. }))
        ),
        "a copied link has no dismiss control"
    );
    assert!(
        state.visible_status(base + duration).is_none(),
        "a copied link expires on its own four-second deadline"
    );

    state.notice = Some(EditorNotice::Success {
        message: "Saved".to_string(),
        expires_at: base + 2 * duration,
    });
    state.upload_status = None;
    state.begin_upload(UploadId(3));
    assert!(
        matches!(state.notice, Some(EditorNotice::Success { .. })),
        "starting another upload keeps the queued notice"
    );
    assert!(matches!(
        state.visible_status(base),
        Some(VisibleStatus::Upload(UploadStatus::Uploading {
            id: UploadId(3)
        }))
    ));
}

#[test]
fn test_newer_notice_hides_an_upload_problem_until_it_expires() {
    use std::time::{Duration, Instant};

    let mut state = editor(120, 80);
    state.apply_upload_status(UploadStatus::Problem {
        message: "Upload failed".to_string(),
        retry: Some(UploadDestination::Sftp),
    });
    state.set_status("Saved", false);

    assert!(
        matches!(
            state.visible_status(Instant::now()),
            Some(VisibleStatus::Notice(EditorNotice::Success { .. }))
        ),
        "a newer success notice must be shown ahead of the upload problem"
    );

    let after_due = Instant::now() + STATUS_SUCCESS_DURATION + Duration::from_millis(1);
    match state.visible_status(after_due) {
        Some(VisibleStatus::Upload(UploadStatus::Problem { message, retry })) => {
            assert_eq!(message, "Upload failed");
            assert_eq!(*retry, Some(UploadDestination::Sftp));
        }
        other => panic!("the expired notice must reveal the upload problem, got {other:?}"),
    }
}

#[test]
fn test_newer_notice_error_is_dismissed_before_the_upload_problem() {
    use std::time::Instant;

    let mut state = editor(120, 80);
    state.apply_upload_status(UploadStatus::Problem {
        message: "Upload failed".to_string(),
        retry: Some(UploadDestination::Sftp),
    });
    state.set_status("The clipboard is locked", true);

    assert!(
        matches!(
            state.visible_status(Instant::now()),
            Some(VisibleStatus::Notice(EditorNotice::Error { .. }))
        ),
        "a newer error notice must be shown ahead of the upload problem"
    );

    state.dismiss_status(Instant::now());
    assert!(
        matches!(
            state.visible_status(Instant::now()),
            Some(VisibleStatus::Upload(UploadStatus::Problem { .. }))
        ),
        "dismissing the notice must reveal the upload problem"
    );

    state.dismiss_status(Instant::now());
    assert!(
        state.visible_status(Instant::now()).is_none(),
        "a second dismiss must leave nothing"
    );
}

#[test]
fn test_begin_upload_hides_a_visible_notice_success() {
    use std::time::Instant;

    let mut state = editor(120, 80);
    state.set_status("Saved", false);
    state.begin_upload(UploadId(4));

    assert!(
        matches!(
            state.visible_status(Instant::now()),
            Some(VisibleStatus::Upload(UploadStatus::Uploading { .. }))
        ),
        "a newer running upload must be shown ahead of the notice"
    );
}

#[test]
fn test_a_finished_upload_hides_a_visible_notice_success() {
    use std::time::Instant;

    let now = Instant::now();
    let mut state = editor(120, 80);
    state.begin_upload(UploadId(5));
    state.set_status("Saved", false);

    assert!(
        matches!(
            state.visible_status(now),
            Some(VisibleStatus::Notice(EditorNotice::Success { .. }))
        ),
        "the newer notice must be shown ahead of the running upload"
    );

    state.apply_upload_status(UploadStatus::Copied {
        url: "https://cdn.example.com/shot.png".to_string(),
        expires_at: now + STATUS_SUCCESS_DURATION,
    });
    assert!(
        matches!(
            state.visible_status(now),
            Some(VisibleStatus::Upload(UploadStatus::Copied { .. }))
        ),
        "the finished upload must replace the notice"
    );
}

#[test]
fn test_finish_upload_rejects_a_stale_id() {
    let mut counter = 0;
    let first = UploadId::next(&mut counter);
    let second = UploadId::next(&mut counter);
    let mut state = editor(120, 80);
    state.begin_upload(first);

    assert!(
        !state.finish_upload(
            second,
            UploadStatus::Problem {
                message: "a stale result".to_string(),
                retry: None,
            },
        ),
        "a result for another upload must not apply"
    );
    assert!(
        matches!(state.upload_status, Some(UploadStatus::Uploading { id }) if id == first),
        "the running upload keeps its place"
    );
}

#[test]
fn test_finish_upload_applies_a_matching_result_once() {
    let mut counter = 0;
    let id = UploadId::next(&mut counter);
    let mut state = editor(120, 80);
    state.begin_upload(id);

    assert!(state.finish_upload(
        id,
        UploadStatus::Problem {
            message: "connection refused".to_string(),
            retry: Some(UploadDestination::Sftp),
        },
    ));
    assert_eq!(state.retry_destination(), Some(UploadDestination::Sftp));

    assert!(
        !state.finish_upload(
            id,
            UploadStatus::Problem {
                message: "a repeated result".to_string(),
                retry: None,
            },
        ),
        "the same terminal result must not apply twice"
    );
    assert_eq!(
        state.retry_destination(),
        Some(UploadDestination::Sftp),
        "the first terminal status stays in place"
    );
}

#[test]
fn test_finish_upload_accepts_only_the_pending_id() {
    let mut counter = 0;
    let first = UploadId::next(&mut counter);
    let second = UploadId::next(&mut counter);
    assert_ne!(first, second, "each upload gets its own identity");
    let mut state = editor(120, 80);

    state.begin_upload(first);
    assert!(state.finish_upload(
        first,
        UploadStatus::Problem {
            message: "first upload failed".to_string(),
            retry: None,
        },
    ));
    assert!(!state.is_uploading());

    state.begin_upload(second);
    assert!(
        !state.finish_upload(
            first,
            UploadStatus::Problem {
                message: "stale first result".to_string(),
                retry: None,
            },
        ),
        "a replayed result of the first upload must not replace the second"
    );
    assert!(
        matches!(state.upload_status, Some(UploadStatus::Uploading { id }) if id == second),
        "the second upload stays busy after the stale result"
    );

    assert!(state.finish_upload(
        second,
        UploadStatus::Problem {
            message: "second upload failed".to_string(),
            retry: None,
        },
    ));
    assert!(!state.is_uploading());
}

#[test]
fn test_finish_upload_drops_a_result_with_no_upload_in_flight() {
    use std::time::Instant;

    let mut state = editor(120, 80);
    assert!(state.upload_status.is_none());

    assert!(
        !state.finish_upload(
            UploadId(7),
            UploadStatus::Copied {
                url: "https://cdn.example.com/shot.png".to_string(),
                expires_at: Instant::now(),
            },
        ),
        "a result for an idle editor must not apply"
    );
    assert!(
        state.upload_status.is_none(),
        "a result must not create an upload slot"
    );
}

#[cfg(feature = "gdrive")]
#[test]
fn test_editor_state_gdrive_public_link_and_retry_variant() {
    let state = editor(120, 80);

    assert!(
        !state.gdrive_public_link,
        "a new editor must keep folder-inherited access by default"
    );

    let state = state.with_gdrive_public_link(true);
    assert!(state.gdrive_public_link);

    let mut state = state.with_gdrive_public_link(false);
    state.apply_upload_status(UploadStatus::Problem {
        message: "Upload failed: token expired".to_string(),
        retry: Some(UploadDestination::GDrive),
    });

    assert_eq!(state.retry_destination(), Some(UploadDestination::GDrive));
    match state
        .upload_status
        .as_ref()
        .expect("the upload problem is shown")
    {
        UploadStatus::Problem { message, retry } => {
            assert_eq!(message, "Upload failed: token expired");
            assert_eq!(*retry, Some(UploadDestination::GDrive));
        }
        other => panic!("expected an upload problem, got {other:?}"),
    }
}
