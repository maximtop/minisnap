use std::sync::Arc;

use minisnap_core::capture::TempFileGuard;
use minisnap_core::config::UploadDestination;
use minisnap_core::media::ExportKey;
use winit::window::WindowId;

use super::clip::ClipExport;
use super::{WindowContent, WindowHost};
use crate::editor_state::{UploadId, UploadStatus};

/// Start the upload slot of a document window with the given identity.
pub fn begin_content_upload(content: &mut WindowContent, id: UploadId) {
    match content {
        WindowContent::Editor(state) => state.begin_upload(id),
        WindowContent::Preferences(_)
        | WindowContent::HostKeyPrompt(_)
        | WindowContent::Onboarding(_)
        | WindowContent::Selection(_)
        | WindowContent::RecordingPanel(_)
        | WindowContent::Clip(_) => {}
    }
}

/// Replace the upload slot of a document window with a finished status.
///
/// Returns `true` only when the window was still waiting for this upload
/// identity. A result for any other state is dropped without a change.
pub fn apply_upload_status(
    content: &mut WindowContent,
    id: UploadId,
    status: UploadStatus,
) -> bool {
    match content {
        WindowContent::Editor(state) => state.finish_upload(id, status),
        WindowContent::Clip(state) => state.finish_upload(id, status),
        WindowContent::Preferences(_)
        | WindowContent::HostKeyPrompt(_)
        | WindowContent::Onboarding(_)
        | WindowContent::Selection(_)
        | WindowContent::RecordingPanel(_) => false,
    }
}

/// Whether an upload slot keeps its exported file for Retry.
///
/// A running upload still needs the file, and a failed transfer offers Retry.
pub(super) fn upload_keeps_retry(status: &UploadStatus) -> bool {
    matches!(
        status,
        UploadStatus::Uploading { .. } | UploadStatus::Problem { retry: Some(_), .. }
    )
}

/// Whether a document window is currently uploading.
pub fn is_uploading_content(content: &WindowContent) -> bool {
    match content {
        WindowContent::Editor(state) => state.is_uploading(),
        WindowContent::Preferences(_)
        | WindowContent::HostKeyPrompt(_)
        | WindowContent::Onboarding(_)
        | WindowContent::Selection(_)
        | WindowContent::RecordingPanel(_)
        | WindowContent::Clip(_) => false,
    }
}

/// Destination a failed upload of a document window can repeat.
pub fn retry_destination_for_content(content: &WindowContent) -> Option<UploadDestination> {
    match content {
        WindowContent::Editor(state) => state.retry_destination(),
        WindowContent::Preferences(_)
        | WindowContent::HostKeyPrompt(_)
        | WindowContent::Onboarding(_)
        | WindowContent::Selection(_)
        | WindowContent::RecordingPanel(_)
        | WindowContent::Clip(_) => None,
    }
}

/// Whether the next Google Drive upload of an editor window is public.
#[cfg(feature = "gdrive")]
pub fn gdrive_public_link_for_content(content: &WindowContent) -> Option<bool> {
    match content {
        WindowContent::Editor(state) => Some(state.gdrive_public_link),
        WindowContent::Preferences(_)
        | WindowContent::HostKeyPrompt(_)
        | WindowContent::Onboarding(_)
        | WindowContent::Selection(_)
        | WindowContent::RecordingPanel(_)
        | WindowContent::Clip(_) => None,
    }
}

/// Report a failed Google Drive authorization flow.
#[cfg(feature = "gdrive")]
pub fn apply_gdrive_auth_error(content: &mut WindowContent, error: String) {
    if let WindowContent::Preferences(state) = content {
        state.as_mut().apply_gdrive_auth_error(error);
    }
}

/// Mark Google Drive as connected and mirror the saved settings into Preferences.
#[cfg(feature = "gdrive")]
pub fn apply_gdrive_connected(
    content: &mut WindowContent,
    config: &minisnap_core::config::GDriveConfig,
    warning: Option<String>,
) {
    if let WindowContent::Preferences(state) = content {
        state.as_mut().apply_gdrive_connected(config, warning);
    }
}

/// Report the outcome of disconnecting the Google Drive account.
#[cfg(feature = "gdrive")]
pub fn apply_gdrive_disconnect_result(content: &mut WindowContent, result: Result<(), String>) {
    if let WindowContent::Preferences(state) = content {
        state.as_mut().apply_gdrive_disconnect_result(result);
    }
}

/// Report an SFTP connection test in the Preferences window.
pub fn apply_sftp_test_result(content: &mut WindowContent, result: Result<(), String>) {
    if let WindowContent::Preferences(state) = content {
        state.as_mut().apply_test_result(result);
    }
}

impl WindowHost {
    /// Export of the last failed upload, kept for its Retry.
    pub fn clip_retry_upload(
        &self,
        window_id: WindowId,
    ) -> Option<(ExportKey, Arc<TempFileGuard>)> {
        self.windows
            .get(&window_id)
            .and_then(|managed| managed.clip_media.as_ref())
            .and_then(|media| media.failed_upload.as_ref())
            .map(|export| (export.key, Arc::clone(&export.guard)))
    }

    /// Start an upload of one result window with the export it sends.
    pub fn begin_clip_upload(
        &mut self,
        window_id: WindowId,
        upload_id: UploadId,
        key: ExportKey,
        guard: Arc<TempFileGuard>,
    ) {
        let Some(managed) = self.windows.get_mut(&window_id) else {
            return;
        };
        if let WindowContent::Clip(state) = &mut managed.content {
            state.begin_upload(upload_id);
        }
        if let Some(media) = managed.clip_media.as_mut() {
            media.failed_upload = Some(ClipExport { key, guard });
        }
        managed.window.request_redraw();
    }

    /// Replace the upload slot of one window with a running upload.
    pub fn begin_upload(&mut self, window_id: WindowId, id: UploadId) {
        self.update_content(window_id, |content| begin_content_upload(content, id));
    }

    /// Replace the upload slot of one window with a finished status.
    ///
    /// Returns `true` when the result belonged to the upload that window is
    /// waiting for. A stale result leaves the window unchanged and unrepainted.
    pub fn set_upload_status(
        &mut self,
        window_id: WindowId,
        id: UploadId,
        status: UploadStatus,
    ) -> bool {
        let Some(managed) = self.windows.get_mut(&window_id) else {
            return false;
        };
        if !apply_upload_status(&mut managed.content, id, status) {
            return false;
        }
        let keep_retry = matches!(
            &managed.content,
            WindowContent::Clip(state)
                if state.upload_status().is_some_and(upload_keeps_retry)
        );
        if !keep_retry && let Some(media) = managed.clip_media.as_mut() {
            media.failed_upload = None;
        }
        managed.window.request_redraw();
        true
    }

    /// Whether one window is currently uploading.
    pub fn is_uploading(&self, window_id: WindowId) -> bool {
        self.windows
            .get(&window_id)
            .is_some_and(|managed| is_uploading_content(&managed.content))
    }

    /// Report the outcome of `Test Connection` in the Preferences window.
    pub fn update_sftp_test_result(&mut self, result: Result<(), String>) {
        if let Some(window_id) = self.prefs_window_id {
            self.update_content(window_id, |content| {
                apply_sftp_test_result(content, result);
            });
        }
    }

    /// Whether the next Google Drive upload of one editor window is public.
    #[cfg(feature = "gdrive")]
    pub fn gdrive_public_link_for(&self, window_id: WindowId) -> Option<bool> {
        self.windows
            .get(&window_id)
            .and_then(|managed| gdrive_public_link_for_content(&managed.content))
    }

    /// Destination a failed upload of one editor window can repeat.
    pub fn retry_destination_for(&self, window_id: WindowId) -> Option<UploadDestination> {
        self.windows
            .get(&window_id)
            .and_then(|managed| retry_destination_for_content(&managed.content))
    }

    /// Report a failed Google Drive authorization flow.
    #[cfg(feature = "gdrive")]
    pub fn update_gdrive_auth_error(&mut self, error: String) {
        if let Some(window_id) = self.prefs_window_id {
            self.update_content(window_id, |content| {
                apply_gdrive_auth_error(content, error);
            });
        }
    }

    /// Mark Google Drive as connected and mirror the persisted settings.
    #[cfg(feature = "gdrive")]
    pub fn update_gdrive_connected(
        &mut self,
        config: &minisnap_core::config::GDriveConfig,
        warning: Option<String>,
    ) {
        if let Some(window_id) = self.prefs_window_id {
            self.update_content(window_id, |content| {
                apply_gdrive_connected(content, config, warning);
            });
        }
    }

    /// Report the outcome of disconnecting the Google Drive account.
    #[cfg(feature = "gdrive")]
    pub fn update_gdrive_disconnect_result(&mut self, result: Result<(), String>) {
        if let Some(window_id) = self.prefs_window_id {
            self.update_content(window_id, |content| {
                apply_gdrive_disconnect_result(content, result);
            });
        }
    }
}

#[cfg(test)]
#[path = "upload_tests.rs"]
mod tests;
