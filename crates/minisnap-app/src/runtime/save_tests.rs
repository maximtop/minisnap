use image::{Rgba, RgbaImage};
use minisnap_core::notify::MockNotifier;

use super::super::test_doubles::{RecordingSender, sample_image, unique_temp_dir};
use super::*;

#[test]
fn test_save_failure_preserves_destination_and_cached_export() {
    use std::os::unix::fs::PermissionsExt;

    let dir = unique_temp_dir("save-export");
    let source = dir.join("source.mp4");
    let destination = dir.join("destination.mp4");
    std::fs::write(&source, b"export").expect("the export is written");
    std::fs::write(&destination, b"old").expect("the destination is written");
    let guard = Arc::new(TempFileGuard::new(source.clone()));
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555))
        .expect("the directory becomes read-only");

    let result = save_export(guard.path(), &destination);
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755))
        .expect("the directory becomes writable");

    assert!(result.is_err(), "a read-only directory refuses the Save");
    assert_eq!(
        std::fs::read(&destination).expect("the destination is readable"),
        b"old",
        "a failed save must leave an existing destination untouched"
    );
    assert_eq!(
        std::fs::read(guard.path()).expect("the cached export is readable"),
        b"export",
        "a failed save keeps the cached export for a retry"
    );

    std::fs::remove_dir_all(&dir).expect("the temp directory is removed");
}

#[test]
fn test_save_export_replaces_an_existing_destination() {
    let dir = unique_temp_dir("save-replace");
    let source = dir.join("source.mp4");
    let destination = dir.join("destination.mp4");
    std::fs::write(&source, b"new export").expect("the export is written");
    std::fs::write(&destination, b"old").expect("the destination is written");
    let guard = Arc::new(TempFileGuard::new(source.clone()));

    save_export(guard.path(), &destination).expect("the export is saved");
    assert_eq!(
        std::fs::read(&destination).expect("the destination is readable"),
        b"new export"
    );
    assert!(
        source.exists(),
        "the cached export outlives the save for a later upload"
    );

    std::fs::remove_dir_all(&dir).expect("the temp directory is removed");
}

/// Longest a test waits for a queued save to finish.
const SAVE_TEST_TIMEOUT: Duration = Duration::from_secs(5);

#[test]
fn test_execute_save_document_writes_file_and_reports_saved() {
    let dir = unique_temp_dir("save-saved");
    let document = ImageDocument::new(sample_image());
    let path = dir.join("shot.png");
    let sender = RecordingSender::default();
    let window_id = WindowId::dummy();

    execute_save_document(window_id, &document, &path, &sender);

    assert!(path.exists(), "the save writes the chosen file");
    let saved = image::open(&path).expect("the saved PNG image decodes");
    assert_eq!((saved.width(), saved.height()), (3, 2));

    let events = sender.take();
    match events.as_slice() {
        [
            AppEvent::StatusMessage {
                window_id: event_window,
                message,
                is_error,
            },
        ] => {
            assert_eq!(*event_window, window_id);
            assert!(!is_error, "a written file is reported without an error");
            assert!(
                message.contains(&path.display().to_string()),
                "the status names the saved path: {message}"
            );
        }
        other => panic!("expected a saved status, got {other:?}"),
    }

    std::fs::remove_dir_all(&dir).expect("the temp directory is removed");
}

#[test]
fn test_execute_save_document_reports_write_failure() {
    let dir = unique_temp_dir("save-failure");
    let document = ImageDocument::new(sample_image());
    let path = dir.join("missing").join("shot.png");
    let sender = RecordingSender::default();
    let window_id = WindowId::dummy();

    execute_save_document(window_id, &document, &path, &sender);

    assert!(!path.exists(), "a failed save leaves no file");
    let events = sender.take();
    match events.as_slice() {
        [
            AppEvent::StatusMessage {
                window_id: event_window,
                message,
                is_error,
            },
        ] => {
            assert_eq!(*event_window, window_id);
            assert!(is_error, "an unwritable path is reported as an error");
            assert!(
                message.starts_with("Could not save"),
                "the failure names the action: {message}"
            );
            assert!(
                message.contains(&path.display().to_string()),
                "the failure names the path: {message}"
            );
        }
        other => panic!("expected a failed save status, got {other:?}"),
    }

    std::fs::remove_dir_all(&dir).expect("the temp directory is removed");
}

#[test]
fn test_save_queue_writes_queued_saves_in_confirmation_order() {
    let dir = unique_temp_dir("save-order");
    let first_path = dir.join("first.png");
    let second_path = dir.join("second.png");
    let recording = Arc::new(RecordingSender::default());
    let sender: Arc<dyn EventSender> = recording.clone();
    let notifier = Arc::new(MockNotifier::new());
    let queue = SaveQueue::new(sender, notifier).expect("the save worker starts");
    let window_id = WindowId::dummy();
    let first = ImageDocument::new(RgbaImage::from_pixel(2, 2, Rgba([255, 0, 0, 255])));
    let second = ImageDocument::new(RgbaImage::from_pixel(2, 2, Rgba([0, 0, 255, 255])));

    queue.enqueue(window_id, first, first_path.clone());
    queue.enqueue(window_id, second, second_path.clone());

    assert_eq!(
        queue.wait_for_pending(SAVE_TEST_TIMEOUT),
        0,
        "both queued saves finish"
    );

    let first_saved = image::open(&first_path)
        .expect("the first saved PNG decodes")
        .to_rgba8();
    assert_eq!(first_saved.get_pixel(0, 0).0, [255, 0, 0, 255]);
    let second_saved = image::open(&second_path)
        .expect("the second saved PNG decodes")
        .to_rgba8();
    assert_eq!(second_saved.get_pixel(0, 0).0, [0, 0, 255, 255]);

    let messages: Vec<String> = recording
        .take()
        .into_iter()
        .filter_map(|event| match event {
            AppEvent::StatusMessage { message, .. } => Some(message),
            _ => None,
        })
        .collect();
    assert_eq!(
        messages,
        vec![
            format!("Saved to {}", first_path.display()),
            format!("Saved to {}", second_path.display()),
        ],
        "the statuses follow the order the user confirmed"
    );

    std::fs::remove_dir_all(&dir).expect("the temp directory is removed");
}

#[test]
fn test_save_tracker_waits_for_pending_saves_to_finish() {
    let tracker = Arc::new(SaveTracker::default());
    tracker.begin();
    let finisher = Arc::clone(&tracker);
    let thread = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(20));
        finisher.finish();
    });

    assert_eq!(
        tracker.wait(Duration::from_secs(2)),
        0,
        "the wait returns once the pending save finishes"
    );
    thread.join().expect("the finisher thread exits");
}

#[test]
fn test_save_tracker_returns_after_the_timeout() {
    let tracker = SaveTracker::default();
    tracker.begin();

    assert_eq!(
        tracker.wait(Duration::from_millis(20)),
        1,
        "a save that never finishes is still pending at the timeout"
    );
    tracker.finish();
}

#[test]
fn test_save_queue_reservation_rejects_a_second_save_to_the_same_path() {
    let dir = unique_temp_dir("save-reservation");
    let path = dir.join("shot.mp4");
    let sender = Arc::new(RecordingSender::default());
    let notifier = Arc::new(MockNotifier::new());
    let queue = SaveQueue::new(sender, notifier).expect("the save worker starts");

    queue
        .reserve(&path)
        .expect("the first save reserves its path");
    assert_eq!(
        queue.reserve(&path),
        Err("shot.mp4 is still being saved".to_string()),
        "a second Save to a reserved path is rejected"
    );

    queue.release(&path);
    queue
        .reserve(&path)
        .expect("a released path can be reserved again");
    queue.release(&path);

    std::fs::remove_dir_all(&dir).expect("the temp directory is removed");
}

#[test]
fn test_save_queue_rejects_a_path_that_is_still_queued() {
    let dir = unique_temp_dir("save-duplicate");
    let path = dir.join("shot.png");
    let sender = Arc::new(RecordingSender::default());
    let notifier = Arc::new(MockNotifier::new());
    let queue = SaveQueue::new(sender.clone(), notifier).expect("the save worker starts");
    let window_id = WindowId::dummy();
    lock_save_paths(&queue.paths).insert(path.clone());

    queue.enqueue(window_id, ImageDocument::new(sample_image()), path.clone());

    let events = sender.take();
    match events.as_slice() {
        [
            AppEvent::StatusMessage {
                window_id: event_window,
                message,
                is_error,
            },
        ] => {
            assert_eq!(*event_window, window_id);
            assert!(is_error, "a duplicate path is reported as an error");
            assert_eq!(message, "shot.png is still being saved");
        }
        other => panic!("expected a duplicate save error, got {other:?}"),
    }

    std::fs::remove_dir_all(&dir).expect("the temp directory is removed");
}

#[test]
fn test_save_queue_releases_a_path_after_the_save() {
    let dir = unique_temp_dir("save-released");
    let path = dir.join("shot.png");
    let sender = Arc::new(RecordingSender::default());
    let notifier = Arc::new(MockNotifier::new());
    let queue = SaveQueue::new(sender.clone(), notifier).expect("the save worker starts");
    let window_id = WindowId::dummy();

    queue.enqueue(window_id, ImageDocument::new(sample_image()), path.clone());
    assert_eq!(
        queue.wait_for_pending(SAVE_TEST_TIMEOUT),
        0,
        "the first save finishes"
    );
    queue.enqueue(window_id, ImageDocument::new(sample_image()), path.clone());
    assert_eq!(
        queue.wait_for_pending(SAVE_TEST_TIMEOUT),
        0,
        "the same path can be saved again"
    );

    let events = sender.take();
    assert_eq!(events.len(), 2, "both saves report their status");
    assert!(
        events.iter().all(|event| matches!(
            event,
            AppEvent::StatusMessage {
                is_error: false,
                ..
            }
        )),
        "neither save is rejected as a duplicate"
    );

    std::fs::remove_dir_all(&dir).expect("the temp directory is removed");
}

#[test]
fn test_save_queue_notifies_a_failure_after_shutdown() {
    let dir = unique_temp_dir("save-quit-failure");
    let path = dir.join("missing").join("shot.png");
    let sender = Arc::new(RecordingSender::default());
    let notifier = Arc::new(MockNotifier::new());
    let queue = SaveQueue::new(sender, notifier.clone()).expect("the save worker starts");
    queue.begin_shutdown();

    queue.enqueue(WindowId::dummy(), ImageDocument::new(sample_image()), path);

    assert_eq!(
        queue.wait_for_pending(SAVE_TEST_TIMEOUT),
        0,
        "the failing save finishes"
    );
    let sent = notifier.sent();
    assert_eq!(sent.len(), 1, "the quit-time failure is notified");
    assert_eq!(sent[0].0, NOTIFICATION_TITLE);
    assert!(
        sent[0].1.starts_with("Could not save"),
        "the notification carries the save error: {}",
        sent[0].1
    );

    std::fs::remove_dir_all(&dir).expect("the temp directory is removed");
}

#[test]
fn test_save_queue_does_not_notify_a_failure_before_shutdown() {
    let dir = unique_temp_dir("save-normal-failure");
    let path = dir.join("missing").join("shot.png");
    let sender = Arc::new(RecordingSender::default());
    let notifier = Arc::new(MockNotifier::new());
    let queue = SaveQueue::new(sender, notifier.clone()).expect("the save worker starts");

    queue.enqueue(WindowId::dummy(), ImageDocument::new(sample_image()), path);

    assert_eq!(
        queue.tracker.wait(SAVE_TEST_TIMEOUT),
        0,
        "the failing save finishes"
    );
    assert!(
        notifier.sent().is_empty(),
        "a normal failure is reported only through StatusMessage"
    );

    std::fs::remove_dir_all(&dir).expect("the temp directory is removed");
}

#[test]
fn test_report_unfinished_saves_notifies_the_pending_count() {
    let notifier = MockNotifier::new();

    report_unfinished_saves(3, &notifier);

    assert_eq!(
        notifier.sent(),
        vec![(
            NOTIFICATION_TITLE.to_string(),
            "3 saves did not finish before minisnap quit".to_string()
        )]
    );
}
