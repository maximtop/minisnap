use std::sync::{Arc, Mutex};

use image::RgbaImage;
use minisnap_core::capture::{CaptureBackend, CaptureError, CaptureOutcome};
use minisnap_core::clipboard::ClipboardBackend;
use minisnap_core::document::{
    ImageDocument, ImportSize, MAX_IMAGE_DIM, compute_import_size, resample_image,
};
use minisnap_core::notify::Notifier;
use minisnap_core::render::flatten_document;
use winit::event_loop::EventLoopProxy;
use winit::window::WindowId;

use super::{EMPTY_CLIPBOARD_MESSAGE, EventSender, INVALID_IMAGE_SIZE_MESSAGE, NOTIFICATION_TITLE};
use crate::editor_state::EditorInstanceId;
use crate::events::{AppEvent, CaptureKind, CaptureResult, CopyOutcome};

/// Explain that an imported image was scaled down to fit the dimension limit.
fn scaled_down_message(width: u32, height: u32) -> String {
    format!("Image was larger than {MAX_IMAGE_DIM} px and was scaled down to {width} × {height} px")
}

/// Fit an imported image into the dimension bounds, or refuse it.
///
/// An image that already fits is returned unchanged and without a copy. An
/// oversized image is resized on the calling worker thread, with the same
/// helper as `EditCommand::Resize`, and the user is told why. A zero side is
/// refused with a notification and a log line.
fn fit_imported_image(image: RgbaImage, notifier: &dyn Notifier) -> Option<RgbaImage> {
    match compute_import_size(image.width(), image.height()) {
        ImportSize::Fits => Some(image),
        ImportSize::Downscale { width, height } => {
            let scaled = resample_image(&image, width, height);
            notifier.send(NOTIFICATION_TITLE, &scaled_down_message(width, height));
            Some(scaled)
        }
        ImportSize::Invalid => {
            tracing::warn!(
                width = image.width(),
                height = image.height(),
                "the imported image has a zero side"
            );
            notifier.send(NOTIFICATION_TITLE, INVALID_IMAGE_SIZE_MESSAGE);
            None
        }
    }
}

/// Run one capture and forward its result.
pub fn execute_capture(
    kind: CaptureKind,
    capture: &dyn CaptureBackend,
    notifier: &dyn Notifier,
    sender: &dyn EventSender,
) {
    let result = match kind {
        CaptureKind::Area => capture.capture_area(),
        CaptureKind::Fullscreen => capture.capture_fullscreen(),
    };

    let event = match result {
        Ok(CaptureOutcome::Captured(image)) => match fit_imported_image(image, notifier) {
            Some(image) => CaptureResult::Captured(image),
            None => CaptureResult::Cancelled,
        },
        Ok(CaptureOutcome::Cancelled) => CaptureResult::Cancelled,
        Err(CaptureError::PermissionDenied) => {
            tracing::warn!("screen recording permission is missing");
            CaptureResult::PermissionDenied
        }
        Err(err) => {
            tracing::warn!(error = %err, "the screen capture failed");
            CaptureResult::Failed(err.to_string())
        }
    };
    sender.send(AppEvent::CaptureFinished(event));
}

/// Read the clipboard and open an editor or notify that it holds no image.
pub fn execute_clipboard_open(
    clipboard: &dyn ClipboardBackend,
    notifier: &dyn Notifier,
    sender: &dyn EventSender,
) {
    let image = match clipboard.read_image() {
        Ok(Some(image)) => fit_imported_image(image, notifier),
        Ok(None) => {
            notifier.send(NOTIFICATION_TITLE, EMPTY_CLIPBOARD_MESSAGE);
            None
        }
        Err(err) => {
            tracing::warn!(error = %err, "the clipboard image could not be read");
            notifier.send(NOTIFICATION_TITLE, &err.to_string());
            None
        }
    };

    sender.send(AppEvent::ClipboardReadFinished { image });
}

/// Read the clipboard for a `⌘V` paste into one editor window.
///
/// A valid image is fitted to the dimension bounds and returned to its window.
/// An empty clipboard or a failed read leaves the document untouched and shows
/// no notice, so `⌘V` on a text-only clipboard changes nothing.
pub fn execute_clipboard_paste(
    window_id: WindowId,
    instance_id: EditorInstanceId,
    clipboard: &dyn ClipboardBackend,
    notifier: &dyn Notifier,
    sender: &dyn EventSender,
) {
    let image = match clipboard.read_image() {
        Ok(Some(image)) => fit_imported_image(image, notifier),
        Ok(None) => None,
        Err(err) => {
            tracing::warn!(error = %err, "the clipboard image could not be read for a paste");
            None
        }
    };

    sender.send(AppEvent::ClipboardPasteFinished {
        window_id,
        instance_id,
        image,
    });
}

/// Copy the document for a worker that copies, saves, or uploads it.
pub fn snapshot_for_export(doc: &ImageDocument) -> ImageDocument {
    doc.snapshot_without_history()
}

/// Capture on a worker thread and post the result to the event loop.
pub fn spawn_capture(
    kind: CaptureKind,
    capture: Arc<dyn CaptureBackend>,
    notifier: Arc<dyn Notifier>,
    proxy: EventLoopProxy<AppEvent>,
) {
    std::thread::spawn(move || {
        execute_capture(kind, capture.as_ref(), notifier.as_ref(), &proxy);
    });
}

/// Read the clipboard on a worker thread and post the result to the event loop.
pub fn spawn_clipboard_open(
    clipboard: Arc<dyn ClipboardBackend>,
    notifier: Arc<dyn Notifier>,
    proxy: EventLoopProxy<AppEvent>,
) {
    std::thread::spawn(move || {
        execute_clipboard_open(clipboard.as_ref(), notifier.as_ref(), &proxy);
    });
}

/// Read the clipboard for one `⌘V` paste on a worker thread.
pub fn spawn_clipboard_paste(
    window_id: WindowId,
    instance_id: EditorInstanceId,
    clipboard: Arc<dyn ClipboardBackend>,
    notifier: Arc<dyn Notifier>,
    proxy: EventLoopProxy<AppEvent>,
) {
    std::thread::spawn(move || {
        execute_clipboard_paste(
            window_id,
            instance_id,
            clipboard.as_ref(),
            notifier.as_ref(),
            &proxy,
        );
    });
}

/// Number of one copy request, handed out on the main thread in request order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CopySequence(u64);

impl CopySequence {
    /// The number of the first copy of a session.
    pub const FIRST: Self = Self(0);

    /// The number after this one.
    pub fn next(self) -> Self {
        Self(self.0 + 1)
    }
}

/// The turn each copy takes at the pasteboard.
///
/// A copy of a large capture can still be flattening when a newer copy, such as
/// a manual annotated one, already wrote. Each copy takes a number on the main
/// thread and writes only when no newer number took its turn first.
pub struct CopyOrder {
    highest_turn: Mutex<u64>,
}

impl CopyOrder {
    /// The order for one app session.
    pub fn new() -> Self {
        Self {
            highest_turn: Mutex::new(CopySequence::FIRST.0),
        }
    }

    /// Run the pasteboard write unless a newer copy already took its turn.
    ///
    /// The number is recorded before the write and both happen under the lock,
    /// so a failed write still holds its place. A poisoned lock is recovered,
    /// because the copy still has to report its outcome.
    pub fn take_turn<T>(&self, sequence: CopySequence, write: impl FnOnce() -> T) -> Option<T> {
        let mut highest = self
            .highest_turn
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if sequence.0 < *highest {
            return None;
        }
        *highest = sequence.0;
        Some(write())
    }
}

impl Default for CopyOrder {
    fn default() -> Self {
        Self::new()
    }
}

/// Copy a document and report the outcome to its window.
pub fn execute_copy_document(
    window_id: WindowId,
    sequence: CopySequence,
    order: &CopyOrder,
    doc: &ImageDocument,
    clipboard: &dyn ClipboardBackend,
    sender: &dyn EventSender,
) {
    let outcome = match flatten_document(doc) {
        Ok(flattened) => match order.take_turn(sequence, || clipboard.write_image(&flattened)) {
            Some(Ok(())) => CopyOutcome::Copied,
            Some(Err(err)) => {
                tracing::warn!(
                    error = %err,
                    window_id = ?window_id,
                    "the document image could not be copied to the clipboard"
                );
                CopyOutcome::Failed(err.to_string())
            }
            None => {
                tracing::debug!(
                    window_id = ?window_id,
                    "a newer copy took its turn at the clipboard first"
                );
                CopyOutcome::Superseded
            }
        },
        Err(err) => {
            tracing::warn!(
                error = %err,
                window_id = ?window_id,
                "the document image could not be flattened for the clipboard"
            );
            CopyOutcome::Failed(err.to_string())
        }
    };

    sender.send(AppEvent::CopyFinished { window_id, outcome });
}

/// Copy a document on a worker thread and report the outcome to its window.
pub fn spawn_copy_document(
    window_id: WindowId,
    sequence: CopySequence,
    order: Arc<CopyOrder>,
    doc: ImageDocument,
    clipboard: Arc<dyn ClipboardBackend>,
    proxy: EventLoopProxy<AppEvent>,
) {
    std::thread::spawn(move || {
        execute_copy_document(
            window_id,
            sequence,
            order.as_ref(),
            &doc,
            clipboard.as_ref(),
            &proxy,
        );
    });
}

#[cfg(test)]
#[path = "capture_tests.rs"]
mod tests;
