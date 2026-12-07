use std::time::{Duration, Instant};

use minisnap_core::config::UploadDestination;

use super::EditorState;

/// How long a success message stays visible after it arrives.
pub const STATUS_SUCCESS_DURATION: Duration = Duration::from_secs(4);

/// Identity of one user-started upload, unique for the life of the process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct UploadId(pub(crate) u64);

impl UploadId {
    /// Take the next identity from a process-wide counter.
    ///
    /// A `u64` counter of user-started uploads never wraps in practice.
    pub(crate) fn next(counter: &mut u64) -> Self {
        *counter = counter.wrapping_add(1);
        Self(*counter)
    }
}

/// What one editor knows about its upload: progress, copied link, or failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UploadStatus {
    /// The upload with this identity is running.
    Uploading { id: UploadId },
    /// The upload finished; the link is shown until the deadline.
    Copied { url: String, expires_at: Instant },
    /// The upload failed or could not finish cleanly; it stays until dismissed.
    Problem {
        message: String,
        retry: Option<UploadDestination>,
    },
}

/// A message about work that is not an upload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditorNotice {
    /// A success, which hides itself after [`STATUS_SUCCESS_DURATION`].
    Success {
        message: String,
        expires_at: Instant,
    },
    /// An error, which stays until dismissed.
    Error { message: String },
}

/// The element the editor shows now: whichever slot was written last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VisibleStatus<'a> {
    /// Progress, link, or problem of the current upload.
    Upload(&'a UploadStatus),
    /// A message about other work.
    Notice(&'a EditorNotice),
}

impl VisibleStatus<'_> {
    /// Deadline after which the displayed success hides, if it has one.
    pub fn expires_at(&self) -> Option<Instant> {
        match self {
            Self::Upload(UploadStatus::Copied { expires_at, .. })
            | Self::Notice(EditorNotice::Success { expires_at, .. }) => Some(*expires_at),
            Self::Upload(UploadStatus::Uploading { .. } | UploadStatus::Problem { .. })
            | Self::Notice(EditorNotice::Error { .. }) => None,
        }
    }
}

/// Which of the two status slots was written last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NewestStatus {
    Upload,
    Notice,
}

impl EditorState {
    /// Replace the upload slot with a running upload of the given identity.
    pub fn begin_upload(&mut self, id: UploadId) {
        self.apply_upload_status(UploadStatus::Uploading { id });
    }

    /// Apply a finished upload status if the editor still waits for this upload.
    ///
    /// Returns whether the status was applied. A result for another upload, or
    /// for an editor with no upload in flight, is dropped without a change.
    pub fn finish_upload(&mut self, id: UploadId, status: UploadStatus) -> bool {
        if !matches!(
            self.upload_status,
            Some(UploadStatus::Uploading { id: pending }) if pending == id
        ) {
            return false;
        }
        self.apply_upload_status(status);
        true
    }

    /// Replace the upload slot with a finished status and make it the newest.
    pub fn apply_upload_status(&mut self, status: UploadStatus) {
        self.upload_status = Some(status);
        self.newest_status = NewestStatus::Upload;
    }

    /// Show a message about work that is not an upload.
    ///
    /// A success is dated at receipt and hides after [`STATUS_SUCCESS_DURATION`];
    /// an error stays until dismissed.
    pub fn set_status(&mut self, message: impl Into<String>, is_error: bool) {
        let message = message.into();
        self.notice = Some(if is_error {
            EditorNotice::Error { message }
        } else {
            EditorNotice::Success {
                message,
                expires_at: Instant::now() + STATUS_SUCCESS_DURATION,
            }
        });
        self.newest_status = NewestStatus::Notice;
    }

    /// Expire due successes, then return whichever slot was written last.
    ///
    /// When the newer slot is gone, its older peer takes its place.
    pub fn visible_status(&mut self, now: Instant) -> Option<VisibleStatus<'_>> {
        if matches!(
            self.upload_status.as_ref(),
            Some(UploadStatus::Copied { expires_at, .. }) if *expires_at <= now
        ) {
            self.upload_status = None;
        }
        if matches!(
            self.notice.as_ref(),
            Some(EditorNotice::Success { expires_at, .. }) if *expires_at <= now
        ) {
            self.notice = None;
        }

        let newest_first = match self.newest_status {
            NewestStatus::Upload => (
                self.upload_status.as_ref().map(VisibleStatus::Upload),
                self.notice.as_ref().map(VisibleStatus::Notice),
            ),
            NewestStatus::Notice => (
                self.notice.as_ref().map(VisibleStatus::Notice),
                self.upload_status.as_ref().map(VisibleStatus::Upload),
            ),
        };
        newest_first.0.or(newest_first.1)
    }

    /// Remove the displayed upload problem or generic error; successes and
    /// running uploads have no dismiss control.
    pub fn dismiss_status(&mut self, now: Instant) {
        let (dismiss_notice, dismiss_upload) = match self.visible_status(now) {
            Some(VisibleStatus::Notice(EditorNotice::Error { .. })) => (true, false),
            Some(VisibleStatus::Upload(UploadStatus::Problem { .. })) => (false, true),
            Some(
                VisibleStatus::Upload(UploadStatus::Uploading { .. } | UploadStatus::Copied { .. })
                | VisibleStatus::Notice(EditorNotice::Success { .. }),
            )
            | None => (false, false),
        };

        if dismiss_notice {
            self.notice = None;
        }
        if dismiss_upload {
            self.upload_status = None;
        }
    }

    /// Whether the upload slot is running.
    pub fn is_uploading(&self) -> bool {
        matches!(self.upload_status, Some(UploadStatus::Uploading { .. }))
    }

    /// Destination of the failed upload, if it offers a retry.
    pub fn retry_destination(&self) -> Option<UploadDestination> {
        match self.upload_status.as_ref() {
            Some(UploadStatus::Problem { retry, .. }) => *retry,
            _ => None,
        }
    }
}

#[cfg(test)]
#[path = "status_tests.rs"]
mod tests;
