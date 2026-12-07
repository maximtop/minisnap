use minisnap_core::config::RecordingExport;

use super::super::test_helpers::{content_name, editor_state, host_key_prompt, prefs_state};
use super::super::windows::apply_hotkey_warnings;
use super::*;
use crate::editor_state::VisibleStatus;

#[test]
fn test_window_content_updates_prefs_state_and_editor_upload_retry_state() {
    let mut editor = WindowContent::Editor(Box::new(editor_state(20, 10)));
    assert!(!is_uploading_content(&editor));
    begin_content_upload(&mut editor, UploadId(1));
    assert!(is_uploading_content(&editor));
    match &editor {
        WindowContent::Editor(state) => {
            assert!(state.is_uploading());
            assert!(matches!(
                state.upload_status,
                Some(UploadStatus::Uploading { id: UploadId(1) })
            ));
        }
        other => panic!("expected an editor window, got {}", content_name(other)),
    }

    assert!(apply_upload_status(
        &mut editor,
        UploadId(1),
        UploadStatus::Problem {
            message: "Upload failed".to_string(),
            retry: Some(UploadDestination::Sftp),
        },
    ));
    assert!(!is_uploading_content(&editor));
    assert_eq!(
        retry_destination_for_content(&editor),
        Some(UploadDestination::Sftp)
    );
    match &mut editor {
        WindowContent::Editor(state) => match state.visible_status(std::time::Instant::now()) {
            Some(VisibleStatus::Upload(UploadStatus::Problem { message, retry })) => {
                assert_eq!(message, "Upload failed");
                assert_eq!(*retry, Some(UploadDestination::Sftp));
            }
            other => panic!("expected a failed upload, got {other:?}"),
        },
        other => panic!("expected an editor window, got {}", content_name(other)),
    }

    let mut preferences = WindowContent::Preferences(Box::new(prefs_state()));
    assert!(!is_uploading_content(&preferences));
    apply_sftp_test_result(&mut preferences, Err("connection refused".to_string()));
    apply_hotkey_warnings(&mut preferences, vec!["⌥⌘5 is taken".to_string()]);

    match &preferences {
        WindowContent::Preferences(state) => {
            assert_eq!(
                state.status_banner,
                Some(("connection refused".to_string(), true))
            );
            assert!(!state.sftp_test_in_progress);
            assert_eq!(state.hotkey_warnings, vec!["⌥⌘5 is taken".to_string()]);
        }
        other => panic!("expected a preferences window, got {}", content_name(other)),
    }

    let mut prompt = WindowContent::HostKeyPrompt(host_key_prompt());
    begin_content_upload(&mut prompt, UploadId(2));
    assert!(!apply_upload_status(
        &mut prompt,
        UploadId(2),
        UploadStatus::Uploading { id: UploadId(2) }
    ));
    assert!(!is_uploading_content(&prompt));
    apply_sftp_test_result(&mut prompt, Ok(()));
    apply_hotkey_warnings(&mut prompt, Vec::new());
}

#[cfg(feature = "gdrive")]
#[test]
fn test_window_content_exposes_gdrive_public_link_retry_and_auth_updates() {
    let mut editor = WindowContent::Editor(Box::new(editor_state(20, 10)));
    assert_eq!(gdrive_public_link_for_content(&editor), Some(false));
    assert_eq!(retry_destination_for_content(&editor), None);

    if let WindowContent::Editor(state) = &mut editor {
        state.gdrive_public_link = true;
    }
    assert_eq!(gdrive_public_link_for_content(&editor), Some(true));

    begin_content_upload(&mut editor, UploadId(3));
    assert!(is_uploading_content(&editor));
    assert_eq!(
        retry_destination_for_content(&editor),
        None,
        "an upload in progress offers no retry"
    );

    assert!(apply_upload_status(
        &mut editor,
        UploadId(3),
        UploadStatus::Problem {
            message: "Google Drive upload failed".to_string(),
            retry: Some(UploadDestination::GDrive),
        },
    ));
    assert!(!is_uploading_content(&editor));
    assert_eq!(
        retry_destination_for_content(&editor),
        Some(UploadDestination::GDrive)
    );

    let mut preferences = WindowContent::Preferences(Box::new(prefs_state()));
    assert_eq!(gdrive_public_link_for_content(&preferences), None);
    assert_eq!(retry_destination_for_content(&preferences), None);

    apply_gdrive_connected(
        &mut preferences,
        &minisnap_core::config::GDriveConfig::default(),
        None,
    );
    match &preferences {
        WindowContent::Preferences(state) => {
            assert!(state.gdrive_connected);
            assert_eq!(
                state.status_banner,
                Some((
                    "Google Drive connected and settings saved".to_string(),
                    false
                ))
            );
        }
        other => panic!("expected a preferences window, got {}", content_name(other)),
    }

    apply_gdrive_auth_error(&mut preferences, "access denied".to_string());
    match &preferences {
        WindowContent::Preferences(state) => {
            assert_eq!(
                state.status_banner,
                Some(("access denied".to_string(), true))
            );
        }
        other => panic!("expected a preferences window, got {}", content_name(other)),
    }

    apply_gdrive_disconnect_result(&mut preferences, Ok(()));
    match &preferences {
        WindowContent::Preferences(state) => {
            assert!(!state.gdrive_connected);
            assert_eq!(
                state.status_banner,
                Some(("Disconnected from Google Drive".to_string(), false))
            );
        }
        other => panic!("expected a preferences window, got {}", content_name(other)),
    }

    apply_gdrive_disconnect_result(&mut preferences, Err("the keychain is locked".to_string()));
    match &preferences {
        WindowContent::Preferences(state) => {
            assert_eq!(
                state.status_banner,
                Some(("the keychain is locked".to_string(), true))
            );
        }
        other => panic!("expected a preferences window, got {}", content_name(other)),
    }

    let mut prompt = WindowContent::HostKeyPrompt(host_key_prompt());
    assert_eq!(gdrive_public_link_for_content(&prompt), None);
    assert_eq!(retry_destination_for_content(&prompt), None);
    apply_gdrive_auth_error(&mut prompt, "ignored".to_string());
    apply_gdrive_disconnect_result(&mut prompt, Ok(()));
}

#[test]
fn test_stale_upload_result_preserves_replacement_editor_upload() {
    let mut counter = 0;
    let original_id = UploadId::next(&mut counter);
    let replacement_id = UploadId::next(&mut counter);

    let mut original = WindowContent::Editor(Box::new(editor_state(20, 10)));
    begin_content_upload(&mut original, original_id);
    drop(original);

    let mut replacement = WindowContent::Editor(Box::new(editor_state(20, 10)));
    begin_content_upload(&mut replacement, replacement_id);

    let applied = apply_upload_status(
        &mut replacement,
        original_id,
        UploadStatus::Problem {
            message: "Upload failed".to_string(),
            retry: Some(UploadDestination::Sftp),
        },
    );

    assert!(
        !applied,
        "a result for the discarded editor must not reach its replacement"
    );
    match &replacement {
        WindowContent::Editor(state) => assert_eq!(
            state.upload_status,
            Some(UploadStatus::Uploading { id: replacement_id }),
            "the replacement keeps waiting for its own upload"
        ),
        other => panic!("expected an editor window, got {}", content_name(other)),
    }
    assert!(is_uploading_content(&replacement));
}

#[test]
fn test_old_clip_completion_leaves_replacement_waiting() {
    let mut counter = 0;
    let original_id = UploadId::next(&mut counter);
    let replacement_id = UploadId::next(&mut counter);

    let mut original = crate::clip_state::ClipState::new(RecordingExport::default());
    original.begin_upload(original_id);
    drop(original);

    let mut replacement = crate::clip_state::ClipState::new(RecordingExport::default());
    replacement.begin_upload(replacement_id);

    let applied = replacement.finish_upload(
        original_id,
        UploadStatus::Copied {
            url: "https://cdn.example.com/clip.mp4".to_string(),
            expires_at: std::time::Instant::now() + std::time::Duration::from_secs(4),
        },
    );

    assert!(
        !applied,
        "a result for a closed result window must not reach its replacement"
    );
    assert_eq!(
        replacement.upload_status(),
        Some(&UploadStatus::Uploading { id: replacement_id }),
        "the replacement keeps waiting for its own upload"
    );
    assert!(replacement.is_uploading());

    // The shared helpers serve editor windows only; a result window's upload
    // goes through `WindowHost::begin_clip_upload` and `ClipState`.
    let mut clip_window = WindowContent::Clip(Box::new(crate::clip_state::ClipState::new(
        RecordingExport::default(),
    )));
    begin_content_upload(&mut clip_window, replacement_id);
    assert!(
        matches!(&clip_window, WindowContent::Clip(state) if state.upload_status().is_none()),
        "the editor helper must not touch a result window"
    );
    assert!(!is_uploading_content(&clip_window));
    assert_eq!(retry_destination_for_content(&clip_window), None);
}

#[test]
fn test_upload_retry_keeps_a_running_or_failed_transfer() {
    let mut counter = 0;
    let id = UploadId::next(&mut counter);

    assert!(
        upload_keeps_retry(&UploadStatus::Uploading { id }),
        "a running upload still needs its exported file"
    );
    assert!(!upload_keeps_retry(&UploadStatus::Copied {
        url: "https://cdn.example.com/clip.mp4".to_string(),
        expires_at: std::time::Instant::now() + std::time::Duration::from_secs(4),
    }));
    assert!(!upload_keeps_retry(&UploadStatus::Problem {
        message: "Uploaded with a warning".to_string(),
        retry: None,
    }));
    assert!(
        upload_keeps_retry(&UploadStatus::Problem {
            message: "connection refused".to_string(),
            retry: Some(UploadDestination::Sftp),
        }),
        "a failed transfer keeps its exported file for Retry"
    );
}
