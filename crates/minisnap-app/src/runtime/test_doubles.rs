use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use image::{Rgba, RgbaImage};
use minisnap_core::capture::{CaptureBackend, CaptureError, CaptureOutcome};

use super::EventSender;
use crate::events::AppEvent;

/// Longest a test waits for a background upload to report.
pub(super) const UPLOAD_TEST_TIMEOUT: Duration = Duration::from_secs(5);

/// [`EventSender`] that hands events to a test over a blocking channel.
pub(super) struct ChannelSender {
    pub(super) sender: std::sync::mpsc::Sender<AppEvent>,
}

impl EventSender for ChannelSender {
    fn send(&self, event: AppEvent) {
        let _ = self.sender.send(event);
    }
}

#[derive(Default)]
pub(super) struct RecordingSender {
    events: Mutex<Vec<AppEvent>>,
}

impl RecordingSender {
    pub(super) fn take(&self) -> Vec<AppEvent> {
        let mut guard = self
            .events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        std::mem::take(&mut *guard)
    }
}

impl EventSender for RecordingSender {
    fn send(&self, event: AppEvent) {
        self.events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(event);
    }
}

pub(super) enum Reply {
    Captured(RgbaImage),
    Cancelled,
    PermissionDenied,
    CommandFailed,
}

impl Reply {
    fn outcome(&self) -> Result<CaptureOutcome, CaptureError> {
        match self {
            Reply::Captured(image) => Ok(CaptureOutcome::Captured(image.clone())),
            Reply::Cancelled => Ok(CaptureOutcome::Cancelled),
            Reply::PermissionDenied => Err(CaptureError::PermissionDenied),
            Reply::CommandFailed => Err(CaptureError::CommandFailed {
                status: Some(1),
                stderr: "screencapture exploded".to_string(),
            }),
        }
    }
}

pub(super) struct MockCapture {
    area: Reply,
    fullscreen: Reply,
    request_result: bool,
    permission_requests: AtomicUsize,
}

impl MockCapture {
    pub(super) fn new(area: Reply, fullscreen: Reply) -> Self {
        Self {
            area,
            fullscreen,
            request_result: true,
            permission_requests: AtomicUsize::new(0),
        }
    }

    /// A backend whose permission request is refused.
    pub(super) fn denying_requests(area: Reply, fullscreen: Reply) -> Self {
        Self {
            request_result: false,
            ..Self::new(area, fullscreen)
        }
    }

    pub(super) fn request_count(&self) -> usize {
        self.permission_requests.load(Ordering::SeqCst)
    }
}

impl CaptureBackend for MockCapture {
    fn capture_area(&self) -> Result<CaptureOutcome, CaptureError> {
        self.area.outcome()
    }

    fn capture_fullscreen(&self) -> Result<CaptureOutcome, CaptureError> {
        self.fullscreen.outcome()
    }

    fn has_permission(&self) -> bool {
        true
    }

    fn request_permission(&self) -> bool {
        self.permission_requests.fetch_add(1, Ordering::SeqCst);
        self.request_result
    }
}

pub(super) fn sample_image() -> RgbaImage {
    RgbaImage::from_pixel(3, 2, Rgba([9, 8, 7, 255]))
}

/// Fresh temporary directory for one file test.
pub(super) fn unique_temp_dir(label: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let dir = std::env::temp_dir().join(format!(
        "minisnap-runtime-{label}-{}-{nanos}-{sequence}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("the temp directory is created");
    dir
}
