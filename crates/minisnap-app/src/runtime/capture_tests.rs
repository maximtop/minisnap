use image::Rgba;
use minisnap_core::clipboard::{ClipboardError, MockClipboard};
use minisnap_core::document::{Annotation, EditCommand};
use minisnap_core::notify::MockNotifier;

use super::super::test_doubles::{MockCapture, RecordingSender, Reply, sample_image};
use super::*;
use crate::editor_state::EditorInstanceId;

#[test]
fn test_execute_capture_reports_every_outcome_through_capture_finished() {
    let sender = RecordingSender::default();
    let notifier = MockNotifier::new();

    let captured = MockCapture::new(Reply::Captured(sample_image()), Reply::Cancelled);
    execute_capture(CaptureKind::Area, &captured, &notifier, &sender);
    let events = sender.take();
    assert_eq!(events.len(), 1);
    match &events[0] {
        AppEvent::CaptureFinished(CaptureResult::Captured(image)) => {
            assert_eq!(image.dimensions(), (3, 2));
            assert_eq!(image.get_pixel(0, 0).0, [9, 8, 7, 255]);
        }
        other => panic!("expected a captured event, got {other:?}"),
    }
    assert!(notifier.sent().is_empty());

    execute_capture(CaptureKind::Fullscreen, &captured, &notifier, &sender);
    let events = sender.take();
    assert!(
        matches!(
            events.as_slice(),
            [AppEvent::CaptureFinished(CaptureResult::Cancelled)]
        ),
        "a cancelled capture must still notify the event loop: {events:?}"
    );

    let denied = MockCapture::new(Reply::PermissionDenied, Reply::PermissionDenied);
    execute_capture(CaptureKind::Area, &denied, &notifier, &sender);
    let events = sender.take();
    assert!(
        matches!(
            events.as_slice(),
            [AppEvent::CaptureFinished(CaptureResult::PermissionDenied)]
        ),
        "a denied capture must report the missing permission: {events:?}"
    );

    let failed = MockCapture::new(Reply::CommandFailed, Reply::CommandFailed);
    execute_capture(CaptureKind::Area, &failed, &notifier, &sender);
    let events = sender.take();
    match &events[0] {
        AppEvent::CaptureFinished(CaptureResult::Failed(message)) => assert!(
            message.contains("screencapture exploded"),
            "the failure must carry the detail: {message}"
        ),
        other => panic!("expected a failed capture event, got {other:?}"),
    }
}

#[test]
fn test_execute_capture_scales_an_oversized_image_and_notifies() {
    let sender = RecordingSender::default();
    let notifier = MockNotifier::new();
    let oversized = RgbaImage::from_pixel(2, 20000, Rgba([5, 6, 7, 255]));
    let capture = MockCapture::new(Reply::Captured(oversized), Reply::Cancelled);

    execute_capture(CaptureKind::Area, &capture, &notifier, &sender);

    let events = sender.take();
    assert_eq!(events.len(), 1);
    match &events[0] {
        AppEvent::CaptureFinished(CaptureResult::Captured(image)) => {
            assert_eq!(image.dimensions(), (2, 16384));
        }
        other => panic!("expected a captured event, got {other:?}"),
    }
    let sent = notifier.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0].1,
        "Image was larger than 16384 px and was scaled down to 2 × 16384 px"
    );
}

#[test]
fn test_execute_capture_refuses_a_zero_side_image() {
    let sender = RecordingSender::default();
    let notifier = MockNotifier::new();
    let empty = RgbaImage::new(0, 5);
    let capture = MockCapture::new(Reply::Captured(empty), Reply::Cancelled);

    execute_capture(CaptureKind::Area, &capture, &notifier, &sender);

    assert!(
        matches!(
            sender.take().as_slice(),
            [AppEvent::CaptureFinished(CaptureResult::Cancelled)]
        ),
        "a refused capture must still notify the event loop"
    );
    let sent = notifier.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].1, INVALID_IMAGE_SIZE_MESSAGE);
}

#[test]
fn test_execute_clipboard_open_sends_editor_or_empty_notification() {
    let clipboard = MockClipboard::new();
    clipboard.set_image(Some(sample_image()));
    let notifier = MockNotifier::new();
    let sender = RecordingSender::default();

    execute_clipboard_open(&clipboard, &notifier, &sender);

    let events = sender.take();
    assert_eq!(events.len(), 1);
    match &events[0] {
        AppEvent::ClipboardReadFinished { image: Some(image) } => {
            assert_eq!(image.dimensions(), (3, 2));
        }
        other => panic!("expected a clipboard result, got {other:?}"),
    }
    assert!(notifier.sent().is_empty());

    let empty = MockClipboard::new();
    execute_clipboard_open(&empty, &notifier, &sender);

    let events = sender.take();
    assert!(
        matches!(
            events.as_slice(),
            [AppEvent::ClipboardReadFinished { image: None }]
        ),
        "an empty clipboard must still report the finished read: {events:?}"
    );
    let sent = notifier.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].1, EMPTY_CLIPBOARD_MESSAGE);
}

#[test]
fn test_execute_clipboard_open_scales_an_oversized_image_and_notifies() {
    let clipboard = MockClipboard::new();
    clipboard.set_image(Some(RgbaImage::from_pixel(2, 20000, Rgba([1, 2, 3, 255]))));
    let notifier = MockNotifier::new();
    let sender = RecordingSender::default();

    execute_clipboard_open(&clipboard, &notifier, &sender);

    let events = sender.take();
    assert_eq!(events.len(), 1);
    match &events[0] {
        AppEvent::ClipboardReadFinished { image: Some(image) } => {
            assert_eq!(image.dimensions(), (2, 16384))
        }
        other => panic!("expected a clipboard result, got {other:?}"),
    }
    let sent = notifier.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0].1,
        "Image was larger than 16384 px and was scaled down to 2 × 16384 px"
    );
}

#[test]
fn test_execute_clipboard_open_refuses_a_zero_side_image() {
    let clipboard = MockClipboard::new();
    clipboard.set_image(Some(RgbaImage::new(0, 4)));
    let notifier = MockNotifier::new();
    let sender = RecordingSender::default();

    execute_clipboard_open(&clipboard, &notifier, &sender);

    let events = sender.take();
    assert!(
        matches!(
            events.as_slice(),
            [AppEvent::ClipboardReadFinished { image: None }]
        ),
        "a refused image must finish the read without an editor: {events:?}"
    );
    let sent = notifier.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].1, INVALID_IMAGE_SIZE_MESSAGE);
}

#[test]
fn test_execute_copy_document_flattens_annotations_and_writes_clipboard_image() {
    let mut document =
        ImageDocument::new(RgbaImage::from_pixel(120, 80, Rgba([255, 255, 255, 255])));
    document
        .apply(EditCommand::AddAnnotation(Annotation::Arrow {
            start: [10.0, 40.0],
            end: [110.0, 40.0],
            color: [255, 0, 0, 255],
            stroke_width: 6.0,
        }))
        .expect("the arrow is added");

    let clipboard = MockClipboard::new();
    let sender = RecordingSender::default();

    execute_copy_document(
        WindowId::dummy(),
        CopySequence::FIRST,
        &CopyOrder::new(),
        &document,
        &clipboard,
        &sender,
    );

    let events = sender.take();
    assert_eq!(events.len(), 1);
    match &events[0] {
        AppEvent::CopyFinished {
            outcome: CopyOutcome::Copied,
            ..
        } => {}
        other => panic!("expected a copied image, got {other:?}"),
    }
    let written = clipboard
        .read_image()
        .expect("reading the mock clipboard succeeds")
        .expect("the clipboard holds the flattened image");
    assert_eq!(written.dimensions(), (120, 80));
    let shaft = written.get_pixel(40, 40);
    assert!(
        shaft[0] > 200 && shaft[1] < 80 && shaft[2] < 80,
        "the copied image must include the annotation, got {shaft:?}"
    );
}

#[test]
fn test_execute_copy_document_reports_copied_image() {
    let window_id = WindowId::dummy();
    let document = ImageDocument::new(sample_image());
    let clipboard = MockClipboard::new();
    let order = CopyOrder::new();
    let sender = RecordingSender::default();

    execute_copy_document(
        window_id,
        CopySequence::FIRST,
        &order,
        &document,
        &clipboard,
        &sender,
    );

    let events = sender.take();
    assert_eq!(events.len(), 1);
    match &events[0] {
        AppEvent::CopyFinished {
            window_id: event_window,
            outcome,
        } => {
            assert_eq!(*event_window, window_id);
            assert!(
                matches!(outcome, CopyOutcome::Copied),
                "the first copy must report that it reached the clipboard"
            );
        }
        other => panic!("expected a copy result, got {other:?}"),
    }
    let written = clipboard
        .read_image()
        .expect("reading the mock clipboard succeeds")
        .expect("the clipboard holds the copied image");
    assert_eq!(written.dimensions(), (3, 2));
}

#[test]
fn test_execute_copy_document_reports_a_failure_status() {
    let window_id = WindowId::dummy();
    let document = ImageDocument::new(sample_image());
    let clipboard = FailingImageClipboard;
    let order = CopyOrder::new();
    let sender = RecordingSender::default();

    execute_copy_document(
        window_id,
        CopySequence::FIRST,
        &order,
        &document,
        &clipboard,
        &sender,
    );

    let events = sender.take();
    assert_eq!(events.len(), 1);
    match &events[0] {
        AppEvent::CopyFinished {
            window_id: event_window,
            outcome: CopyOutcome::Failed(message),
        } => {
            assert_eq!(*event_window, window_id);
            assert!(
                message.contains("the pasteboard is locked"),
                "the failure must carry the detail: {message}"
            );
        }
        other => panic!("expected a failed copy result, got {other:?}"),
    }
}

#[test]
fn test_execute_copy_document_supersedes_an_older_copy_that_flattens_last() {
    let document = ImageDocument::new(sample_image());
    let clipboard = MockClipboard::new();
    let order = CopyOrder::new();
    let newer = CopySequence::FIRST.next();
    order
        .take_turn(newer, || ())
        .expect("the newer copy takes its turn");
    let sender = RecordingSender::default();

    execute_copy_document(
        WindowId::dummy(),
        CopySequence::FIRST,
        &order,
        &document,
        &clipboard,
        &sender,
    );

    match &sender.take()[0] {
        AppEvent::CopyFinished { outcome, .. } => {
            assert!(
                matches!(outcome, CopyOutcome::Superseded),
                "an older copy must report that a newer one went first"
            );
        }
        other => panic!("expected a copy result, got {other:?}"),
    }
    assert!(
        clipboard
            .read_image()
            .expect("reading the mock clipboard succeeds")
            .is_none(),
        "a superseded copy must leave the clipboard untouched"
    );
}

#[test]
fn test_execute_copy_document_lets_a_newer_copy_overwrite_an_older_turn() {
    let document = ImageDocument::new(sample_image());
    let clipboard = MockClipboard::new();
    let order = CopyOrder::new();
    order
        .take_turn(CopySequence::FIRST, || ())
        .expect("the older copy takes its turn");
    let sender = RecordingSender::default();

    execute_copy_document(
        WindowId::dummy(),
        CopySequence::FIRST.next(),
        &order,
        &document,
        &clipboard,
        &sender,
    );

    match &sender.take()[0] {
        AppEvent::CopyFinished { outcome, .. } => {
            assert!(
                matches!(outcome, CopyOutcome::Copied),
                "a newer copy must write even though an older one went first"
            );
        }
        other => panic!("expected a copy result, got {other:?}"),
    }
    let written = clipboard
        .read_image()
        .expect("reading the mock clipboard succeeds")
        .expect("the clipboard holds the newer copy");
    assert_eq!(written.dimensions(), (3, 2));
}

/// Clipboard that fails to store an image.
struct FailingImageClipboard;

impl ClipboardBackend for FailingImageClipboard {
    fn read_image(&self) -> Result<Option<RgbaImage>, ClipboardError> {
        Ok(None)
    }

    fn write_image(&self, _image: &RgbaImage) -> Result<(), ClipboardError> {
        Err(ClipboardError::Backend(
            "the pasteboard is locked".to_string(),
        ))
    }

    fn write_text(&self, _text: &str) -> Result<(), ClipboardError> {
        Ok(())
    }
}

#[test]
fn test_snapshot_for_export_shares_layer_pixels_and_copies_annotations() {
    let mut document = ImageDocument::new(RgbaImage::from_pixel(6, 4, Rgba([10, 20, 30, 255])));
    document
        .apply(EditCommand::AddAnnotation(Annotation::Text {
            position: [1.0, 1.0],
            content: "original".to_string(),
            color: [0, 0, 0, 255],
            font_size: 12.0,
            rotation_radians: 0.0,
        }))
        .expect("the annotation is added");

    let snapshot = snapshot_for_export(&document);
    assert_eq!(snapshot.layers().len(), document.layers().len());
    for (saved, live) in snapshot.layers().iter().zip(document.layers()) {
        assert_eq!(saved.id, live.id);
        assert_eq!(saved.rect, live.rect);
        assert_eq!(saved.pixels, live.pixels);
        assert_eq!(
            std::sync::Arc::as_ptr(&saved.pixels),
            std::sync::Arc::as_ptr(&live.pixels),
            "the snapshot must share the immutable pixel buffers"
        );
    }
    assert_eq!(
        [snapshot.width(), snapshot.height()],
        [document.width(), document.height()]
    );
    assert_eq!(snapshot.annotations, document.annotations);

    document.annotations.clear();
    assert_eq!(
        snapshot.layers()[0].pixels.get_pixel(0, 0).0,
        [10, 20, 30, 255]
    );
    assert_eq!(snapshot.annotations.len(), 1);
}

#[test]
fn test_permission_denial_reports_without_requesting_access() {
    let sender = RecordingSender::default();
    let notifier = MockNotifier::new();
    let capture = MockCapture::new(Reply::PermissionDenied, Reply::PermissionDenied);

    execute_capture(CaptureKind::Area, &capture, &notifier, &sender);

    assert!(
        matches!(
            sender.take().as_slice(),
            [AppEvent::CaptureFinished(CaptureResult::PermissionDenied)]
        ),
        "a denied capture must reach the event loop"
    );
    assert_eq!(
        capture.request_count(),
        0,
        "a denied capture must not request access"
    );
}

#[test]
fn test_snapshot_for_export_keeps_the_frozen_ink_layer() {
    use minisnap_core::document::CropRect;

    let mut document =
        ImageDocument::new(RgbaImage::from_pixel(100, 80, Rgba([255, 255, 255, 255])));
    document
        .apply(minisnap_core::document::EditCommand::AddAnnotation(
            Annotation::Arrow {
                start: [10.0, 40.0],
                end: [70.0, 40.0],
                color: [229, 57, 53, 255],
                stroke_width: 8.0,
            },
        ))
        .expect("the arrow is added");
    document
        .apply(minisnap_core::document::EditCommand::Crop(CropRect {
            x: 20,
            y: 20,
            width: 40,
            height: 40,
        }))
        .expect("the crop freezes the arrow");
    assert!(document.frozen_ink.is_some());

    let snapshot = snapshot_for_export(&document);
    assert_eq!(snapshot.frozen_ink, document.frozen_ink);
    assert!(
        !snapshot.can_undo(),
        "the worker snapshot carries no editor history"
    );
    assert_eq!(
        flatten_document(&snapshot).expect("flattening the snapshot succeeds"),
        flatten_document(&document).expect("flattening the document succeeds")
    );
}

#[test]
fn test_execute_clipboard_paste_sends_image_for_target_window() {
    let clipboard = MockClipboard::new();
    clipboard.set_image(Some(sample_image()));
    let notifier = MockNotifier::new();
    let sender = RecordingSender::default();
    let window_id = WindowId::dummy();
    let instance_id = EditorInstanceId::next();

    execute_clipboard_paste(window_id, instance_id, &clipboard, &notifier, &sender);

    let events = sender.take();
    assert_eq!(events.len(), 1);
    match &events[0] {
        AppEvent::ClipboardPasteFinished {
            window_id: event_window,
            instance_id: event_instance,
            image: Some(image),
        } => {
            assert_eq!(*event_window, window_id);
            assert_eq!(*event_instance, instance_id);
            assert_eq!(image.dimensions(), (3, 2));
        }
        other => panic!("expected a paste result, got {other:?}"),
    }
    assert!(notifier.sent().is_empty());
}

#[test]
fn test_execute_clipboard_paste_downscales_oversized_image() {
    let clipboard = MockClipboard::new();
    clipboard.set_image(Some(RgbaImage::from_pixel(2, 20000, Rgba([1, 2, 3, 255]))));
    let notifier = MockNotifier::new();
    let sender = RecordingSender::default();

    execute_clipboard_paste(
        WindowId::dummy(),
        EditorInstanceId::next(),
        &clipboard,
        &notifier,
        &sender,
    );

    let events = sender.take();
    assert_eq!(events.len(), 1);
    match &events[0] {
        AppEvent::ClipboardPasteFinished {
            image: Some(image), ..
        } => assert_eq!(image.dimensions(), (2, 16384)),
        other => panic!("expected a downscaled paste result, got {other:?}"),
    }
    let sent = notifier.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0].1,
        "Image was larger than 16384 px and was scaled down to 2 × 16384 px"
    );
}

#[test]
fn test_execute_clipboard_paste_emits_none_silently_on_empty_or_error() {
    let notifier = MockNotifier::new();
    let sender = RecordingSender::default();
    let window_id = WindowId::dummy();
    let instance_id = EditorInstanceId::next();

    let empty = MockClipboard::new();
    execute_clipboard_paste(window_id, instance_id, &empty, &notifier, &sender);
    assert!(
        matches!(
            sender.take().as_slice(),
            [AppEvent::ClipboardPasteFinished { window_id: event_window, instance_id: event_instance, image: None }]
                if *event_window == window_id && *event_instance == instance_id
        ),
        "an empty clipboard must report a silent empty paste"
    );

    execute_clipboard_paste(
        window_id,
        instance_id,
        &FailingReadClipboard,
        &notifier,
        &sender,
    );
    assert!(
        matches!(
            sender.take().as_slice(),
            [AppEvent::ClipboardPasteFinished { image: None, .. }]
        ),
        "a failed read must report a silent empty paste"
    );
    assert!(
        notifier.sent().is_empty(),
        "a paste with no image must show no notice"
    );
}

/// Clipboard whose image read fails.
struct FailingReadClipboard;

impl ClipboardBackend for FailingReadClipboard {
    fn read_image(&self) -> Result<Option<RgbaImage>, ClipboardError> {
        Err(ClipboardError::Backend(
            "the pasteboard is locked".to_string(),
        ))
    }

    fn write_image(&self, _image: &RgbaImage) -> Result<(), ClipboardError> {
        Ok(())
    }

    fn write_text(&self, _text: &str) -> Result<(), ClipboardError> {
        Ok(())
    }
}
