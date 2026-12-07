use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use minisnap_core::capture::TempFileGuard;
use minisnap_core::config::{AppConfig, RecordingExport, UploadDestination};
use minisnap_core::media::{AvMediaPlayer, ExportKey, MediaPlayer};
use minisnap_core::notify::Notifier;
use winit::event_loop::ActiveEventLoop;
use winit::window::WindowId;

use crate::clip_state::{ClipAction, ClipIntent, ClipJob, ClipJobId, ClipState};
use crate::editor_state::{STATUS_SUCCESS_DURATION, UploadId, UploadStatus};
use crate::events::{AppEvent, UploadOutcome};
use crate::macos;
use crate::runtime::{self, UploadServices};

use super::AppState;

/// Number of frames in the result window thumbnail strip.
const CLIP_THUMBNAIL_COUNT: usize = 10;

/// Plan the intent a retried job repeats.
///
/// A Save retry whose destination exists now asks for a new path, because
/// another window may have written a file there since the first attempt. A
/// cancelled panel returns `None` and leaves the failed job in place.
fn plan_clip_retry(
    job: &ClipJob,
    choose_path: impl FnOnce(&str, minisnap_core::config::VideoFormat) -> Option<PathBuf>,
) -> Option<ClipIntent> {
    match &job.intent {
        ClipIntent::Save(path) if path.exists() => {
            let name = path.file_name().map_or_else(
                || path.display().to_string(),
                |name| name.to_string_lossy().into_owned(),
            );
            choose_path(&name, job.key.settings.format).map(ClipIntent::Save)
        }
        intent => Some(intent.clone()),
    }
}

/// Clear the failed job of a retry once its Save destination is reserved.
///
/// Returns `false` when the reservation was refused; the failed job keeps its
/// key and Retry, and its error says why. The refusal replaces the job's error
/// rather than a notice, because the status row always shows a job first.
fn apply_retry_reservation(state: &mut ClipState, reservation: Result<(), String>) -> bool {
    match reservation {
        Ok(()) => {
            state.clear_failed_job();
            true
        }
        Err(message) => {
            if let Some(job) = state.failed_job() {
                state.fail_job(job.id, message);
            }
            false
        }
    }
}

/// Whether an async reply belongs to the live clip generation.
pub(super) fn clip_reply_is_current(current: Option<u64>, generation: u64) -> bool {
    current == Some(generation)
}

/// Delete temporary clip files, ignoring the ones their guards already removed.
pub(super) fn delete_temp_files(paths: impl IntoIterator<Item = PathBuf>) {
    for path in paths {
        if let Err(err) = std::fs::remove_file(&path)
            && err.kind() != std::io::ErrorKind::NotFound
        {
            tracing::debug!(
                error = %err,
                path = %path.display(),
                "a temporary clip file could not be deleted on exit"
            );
        }
    }
}

/// Upload status for one completed upload.
pub(super) fn upload_status(
    destination: UploadDestination,
    outcome: UploadOutcome,
    now: Instant,
) -> UploadStatus {
    match outcome {
        UploadOutcome::Copied { url, warning: None } => UploadStatus::Copied {
            url,
            expires_at: now + STATUS_SUCCESS_DURATION,
        },
        UploadOutcome::Copied {
            url,
            warning: Some(warning),
        } => UploadStatus::Problem {
            message: format!("Uploaded: {url} ({warning})"),
            retry: None,
        },
        UploadOutcome::ClipboardFailed {
            url,
            warning,
            error,
        } => {
            let message = match warning {
                Some(warning) => {
                    format!("Uploaded: {url} ({warning}) but could not copy to clipboard: {error}")
                }
                None => format!("Uploaded: {url} (could not copy to clipboard: {error})"),
            };
            UploadStatus::Problem {
                message,
                retry: None,
            }
        }
        UploadOutcome::Failed { error } => UploadStatus::Problem {
            message: error,
            retry: Some(destination),
        },
    }
}

/// Report an upload result whose window is no longer waiting for it.
///
/// A problem is logged as a warning and sent as a notification, so a warning
/// on a copied link is not lost. A plain copied link needs no notification
/// because the worker already sent one.
pub(super) fn report_unapplied_upload(
    window_id: WindowId,
    upload_id: UploadId,
    destination: UploadDestination,
    status: &UploadStatus,
    notifier: &dyn Notifier,
) {
    match status {
        UploadStatus::Problem { message, .. } => {
            tracing::warn!(
                window_id = ?window_id,
                upload_id = upload_id.0,
                target = ?destination,
                message = %message,
                "an upload finished after its window stopped waiting for it"
            );
            notifier.send(runtime::NOTIFICATION_TITLE, message);
        }
        UploadStatus::Copied { .. } => {
            tracing::info!(
                window_id = ?window_id,
                upload_id = upload_id.0,
                target = ?destination,
                "an upload finished after its window stopped waiting for it"
            );
        }
        UploadStatus::Uploading { .. } => {
            tracing::debug!(
                window_id = ?window_id,
                upload_id = upload_id.0,
                target = ?destination,
                "a running upload status reached the unapplied path"
            );
        }
    }
}

impl AppState {
    /// Carry out an action from the result window.
    pub(super) fn handle_clip_action(
        &mut self,
        _event_loop: &ActiveEventLoop,
        window_id: WindowId,
        action: ClipAction,
    ) {
        match action {
            ClipAction::None => {}
            ClipAction::TogglePlay => self.window_host.toggle_clip_playback(window_id),
            ClipAction::Seek(time) => self.window_host.seek_clip(window_id, time),
            ClipAction::SetTrim(handle, time) => {
                self.window_host.trim_clip(window_id, handle, time);
            }
            ClipAction::SetFormat(format) => self.window_host.set_clip_format(window_id, format),
            ClipAction::SetQuality(quality) => {
                self.window_host.set_clip_quality(window_id, quality);
            }
            ClipAction::Save => self.start_clip_save(window_id),
            ClipAction::Upload => self.start_clip_job(window_id, ClipIntent::Upload),
            ClipAction::RevealSaved => self.reveal_saved_clip(window_id),
            ClipAction::Retry => self.retry_clip_job(window_id),
            ClipAction::DismissStatus => self.window_host.dismiss_clip_status(window_id),
            ClipAction::Close => self.request_close_clip(window_id),
            ClipAction::Discard => self.close_clip_window(window_id),
        }
    }

    /// Ask for a destination, then Save the recording there.
    fn start_clip_save(&mut self, window_id: WindowId) {
        let Some(state) = self.window_host.clip_state(window_id) else {
            return;
        };
        if state.is_busy() || !state.has_media() {
            return;
        }
        let settings = state.settings();
        let suggested = minisnap_core::filename::next_screenshot_filename(
            &self.config.filename_template,
            settings.format.extension(),
        );
        let Some(path) = runtime::choose_video_save_path(&suggested, settings.format) else {
            return;
        };
        self.start_clip_job(window_id, ClipIntent::Save(path));
    }

    /// Export a result window, or use its cached file, for Save or Upload.
    fn start_clip_job(&mut self, window_id: WindowId, intent: ClipIntent) {
        self.start_clip_job_with_key(window_id, intent, None);
    }

    /// Export a result window with an optional key chosen by the caller.
    ///
    /// A retry of a failed Save passes the failed key, so the export matches
    /// the path the user already chose. A Save reserves its destination before
    /// the export starts, so no second window can write the same path.
    fn start_clip_job_with_key(
        &mut self,
        window_id: WindowId,
        intent: ClipIntent,
        fixed_key: Option<ExportKey>,
    ) {
        let Some(state) = self.window_host.clip_state(window_id) else {
            return;
        };
        if state.is_busy() || !state.has_media() {
            return;
        }

        if let ClipIntent::Save(path) = &intent {
            let already_reserved = self.reserved_clip_saves.get(&window_id) == Some(path);
            if !already_reserved {
                if let Err(message) = self.save_queue.reserve(path) {
                    if let Some(state) = self.window_host.clip_state_mut(window_id) {
                        state.set_status(message, true);
                    }
                    self.window_host.request_window_redraw(window_id);
                    return;
                }
                self.reserved_clip_saves.insert(window_id, path.clone());
            }
        }

        let key = fixed_key.unwrap_or_else(|| state.export_key());
        if fixed_key.is_none()
            && state.uses_cache()
            && let Some((cached_key, guard)) = self.window_host.clip_export(window_id)
            && cached_key == key
        {
            self.follow_clip_export(window_id, key, guard, intent);
            return;
        }

        self.window_host.clear_clip_export(window_id);
        let job_id = ClipJobId::next(&mut self.last_clip_job_id);
        let Some(key) =
            self.window_host
                .clip_state_mut(window_id)
                .and_then(|state| match fixed_key {
                    Some(key) => state.begin_job_with_key(job_id, intent.clone(), key),
                    None => state.begin_job(job_id, intent.clone()),
                })
        else {
            self.release_reserved_save(window_id);
            return;
        };
        self.persist_recording_export(key.settings);

        let Some(source) = self.window_host.clip_source(window_id) else {
            self.fail_clip_export(window_id, job_id, "the recording file is gone".to_string());
            return;
        };
        self.busy.start_export();
        self.window_host.request_window_redraw(window_id);

        let sender: Arc<dyn runtime::EventSender> = Arc::new(self.proxy.clone());
        match runtime::spawn_export(
            window_id,
            job_id,
            source,
            key,
            Arc::clone(&self.exporter),
            sender,
        ) {
            Ok(control) => {
                self.clip_temp_files
                    .insert(control.output_path().to_path_buf());
                self.exports.insert(job_id, control);
            }
            Err(err) => {
                tracing::warn!(error = %err, "the export worker could not start");
                self.busy.finish_export();
                self.fail_clip_export(
                    window_id,
                    job_id,
                    format!("The export could not start: {err}"),
                );
            }
        }
    }

    /// Use one complete export for its Save or Upload.
    fn follow_clip_export(
        &mut self,
        window_id: WindowId,
        key: ExportKey,
        guard: Arc<TempFileGuard>,
        intent: ClipIntent,
    ) {
        self.window_host
            .store_clip_export(window_id, key, Arc::clone(&guard));
        match intent {
            ClipIntent::Save(path) => {
                let Some(generation) = self.window_host.clip_generation(window_id) else {
                    self.release_reserved_save(window_id);
                    return;
                };
                self.reserved_clip_saves.remove(&window_id);
                self.save_queue
                    .enqueue_export(window_id, generation, guard, path);
            }
            ClipIntent::Upload => self.start_clip_upload(window_id, guard, key),
        }
    }

    /// Upload one exported recording to SFTP and show its progress.
    fn start_clip_upload(
        &mut self,
        window_id: WindowId,
        export: Arc<TempFileGuard>,
        key: ExportKey,
    ) {
        let upload_id = UploadId::next(&mut self.last_upload_id);
        let filename = minisnap_core::filename::next_screenshot_filename(
            &self.config.filename_template,
            key.settings.format.extension(),
        );
        self.busy.start_upload();
        self.window_host
            .begin_clip_upload(window_id, upload_id, key, Arc::clone(&export));
        runtime::spawn_upload_file(
            &self.async_rt,
            window_id,
            upload_id,
            export,
            filename,
            self.config.sftp.clone(),
            UploadServices {
                secrets: self.secrets.clone(),
                clipboard: self.clipboard.clone(),
                notifier: self.notifier.clone(),
                proxy: self.proxy.clone(),
            },
        );
        self.window_host.request_window_redraw(window_id);
    }

    /// Repeat the failed export or the failed transfer of one result window.
    fn retry_clip_job(&mut self, window_id: WindowId) {
        let failed = self
            .window_host
            .clip_state(window_id)
            .and_then(|state| state.failed_job().map(|job| (job, state.has_media())));
        if let Some((job, has_media)) = failed {
            if !has_media {
                return;
            }
            let Some(intent) = plan_clip_retry(&job, |name, format| {
                runtime::choose_video_save_path(name, format)
            }) else {
                return;
            };

            // A Save retry claims its destination before the failed job clears,
            // so a refused reservation keeps the job and its Retry.
            let reservation = match &intent {
                ClipIntent::Save(path) => match self.save_queue.reserve(path) {
                    Ok(()) => {
                        self.reserved_clip_saves.insert(window_id, path.clone());
                        Ok(())
                    }
                    Err(message) => Err(message),
                },
                ClipIntent::Upload => Ok(()),
            };
            let Some(state) = self.window_host.clip_state_mut(window_id) else {
                self.release_reserved_save(window_id);
                return;
            };
            if !apply_retry_reservation(state, reservation) {
                self.window_host.request_window_redraw(window_id);
                return;
            }

            self.start_clip_job_with_key(window_id, intent, Some(job.key));
            return;
        }

        let Some(state) = self.window_host.clip_state(window_id) else {
            return;
        };
        if !matches!(
            state.upload_status(),
            Some(UploadStatus::Problem { retry: Some(_), .. })
        ) {
            return;
        }
        if let Some((key, guard)) = self.window_host.clip_retry_upload(window_id) {
            self.start_clip_upload(window_id, guard, key);
        } else {
            tracing::warn!(
                window_id = ?window_id,
                "a retryable upload has no exported file to send"
            );
        }
    }

    /// Keep the remembered export settings in the live config, the open
    /// Preferences draft, and `config.toml`.
    fn persist_recording_export(&mut self, settings: RecordingExport) {
        self.config.recording_export = settings;
        if let Some(state) = self.window_host.prefs_state_mut() {
            state.set_recording_export(settings);
        }
        if let Err(err) = AppConfig::save_recording_export(&self.config_path, settings) {
            tracing::warn!(error = %err, "the recording export settings could not be saved");
        }
    }

    /// Mark one export job as failed and show its error.
    fn fail_clip_export(&mut self, window_id: WindowId, job_id: ClipJobId, message: String) {
        self.release_reserved_save(window_id);
        if let Some(state) = self.window_host.clip_state_mut(window_id)
            && state.fail_job(job_id, message)
        {
            self.window_host.request_window_redraw(window_id);
        }
    }

    /// Release a Save destination this result window reserved.
    fn release_reserved_save(&mut self, window_id: WindowId) {
        if let Some(path) = self.reserved_clip_saves.remove(&window_id) {
            self.save_queue.release(&path);
        }
    }

    /// Release every Save destination still reserved on exit.
    pub(super) fn release_all_reserved_saves(&mut self) {
        for (_, path) in self.reserved_clip_saves.drain() {
            self.save_queue.release(&path);
        }
    }

    /// Close a result window, asking first when the clip is unsaved.
    pub(super) fn request_close_clip(&mut self, window_id: WindowId) {
        if self
            .window_host
            .clip_state(window_id)
            .is_some_and(ClipState::is_uploading)
        {
            tracing::debug!(window_id = ?window_id, "the result window waits for its upload");
            return;
        }
        let unsaved = self
            .window_host
            .clip_state(window_id)
            .is_some_and(ClipState::needs_discard_prompt);
        let discard_confirmed = if unsaved {
            macos::activate_app();
            let answer = match self.window_host.clip_window(window_id) {
                Some(window) => runtime::confirm_discard_recording(window.as_ref()),
                None => false,
            };
            tracing::debug!(
                window_id = ?window_id,
                discard = answer,
                "the discard confirmation was answered"
            );
            answer
        } else {
            false
        };
        let close = self
            .window_host
            .clip_state(window_id)
            .is_some_and(|state| state.close_allowed(discard_confirmed));
        if close {
            self.close_clip_window(window_id);
        }
    }

    /// Drop a result window, its recording, its cached export, and its export.
    fn close_clip_window(&mut self, window_id: WindowId) {
        for control in self.exports.values() {
            if control.window_id() == window_id {
                control.cancel();
            }
        }
        self.release_reserved_save(window_id);
        self.close_window(window_id);
    }

    /// Attach the player of one result window after its metadata probe.
    pub(super) fn handle_clip_metadata_ready(
        &mut self,
        window_id: WindowId,
        generation: u64,
        info: minisnap_core::media::MediaInfo,
    ) {
        if !clip_reply_is_current(self.window_host.clip_generation(window_id), generation) {
            tracing::debug!(window_id = ?window_id, "a stale media probe was dropped");
            return;
        }
        let Some(source) = self.window_host.clip_source(window_id) else {
            tracing::debug!(window_id = ?window_id, "the result window closed before its metadata");
            return;
        };
        let path = source.path().to_path_buf();
        let proxy = self.proxy.clone();
        let mut player = AvMediaPlayer::new(info, move || {
            let _ = proxy.send_event(AppEvent::ClipFrameReady {
                window_id,
                generation,
            });
        });
        let preview = self.window_host.clip_preview_pixels(window_id, info.size);
        match player.open(&path, preview) {
            Ok(prepared) => {
                self.window_host
                    .attach_clip_player(window_id, Box::new(player), prepared);
            }
            Err(err) => {
                let message = err.to_string();
                tracing::warn!(window_id = ?window_id, error = %message, "the player could not open the recording");
                self.window_host.set_clip_player_error(window_id, message);
            }
        }

        let sender: Arc<dyn runtime::EventSender> = Arc::new(self.proxy.clone());
        if let Err(err) = runtime::spawn_clip_thumbnails(
            window_id,
            generation,
            source,
            info,
            CLIP_THUMBNAIL_COUNT,
            Arc::clone(&self.thumbnailer),
            sender,
        ) {
            tracing::warn!(error = %err, "the thumbnail worker could not start");
        }
    }

    /// Apply one settled export to its result window or drop it.
    pub(super) fn handle_clip_export_finished(
        &mut self,
        window_id: WindowId,
        job_id: ClipJobId,
        result: Result<Arc<TempFileGuard>, String>,
    ) {
        self.exports.remove(&job_id);
        self.busy.finish_export();

        match result {
            Ok(guard) => {
                let job = self
                    .window_host
                    .clip_state_mut(window_id)
                    .and_then(|state| {
                        let job = state.finish_job(job_id)?;
                        state.cache_export(job.key);
                        Some(job)
                    });
                let Some(job) = job else {
                    tracing::debug!(
                        window_id = ?window_id,
                        "an export finished after its window stopped waiting"
                    );
                    self.maybe_install_update();
                    return;
                };
                self.follow_clip_export(window_id, job.key, guard, job.intent);
            }
            Err(message) => {
                self.release_reserved_save(window_id);
                if let Some(state) = self.window_host.clip_state_mut(window_id)
                    && state.fail_job(job_id, message)
                {
                    self.window_host.request_window_redraw(window_id);
                }
            }
        }
        self.maybe_install_update();
    }

    /// Show a finished Save, or notify when its window closed.
    pub(super) fn handle_clip_save_finished(
        &mut self,
        window_id: WindowId,
        generation: u64,
        result: Result<PathBuf, String>,
    ) {
        let failure = result.as_ref().err().cloned();
        if !self
            .window_host
            .apply_clip_save_result(window_id, generation, result)
        {
            match failure {
                Some(message) => {
                    tracing::warn!(window_id = ?window_id, message = %message, "a recording save finished after its window closed");
                    self.notifier.send(runtime::NOTIFICATION_TITLE, &message);
                }
                None => tracing::debug!(
                    window_id = ?window_id,
                    "a recording save finished after its window closed"
                ),
            }
        }
        self.maybe_install_update();
    }

    /// Show the file of a finished Save in Finder.
    ///
    /// The file can be moved or deleted after the Save, so a missing path
    /// replaces the Saved status with an error and is logged.
    fn reveal_saved_clip(&mut self, window_id: WindowId) {
        let Some(path) = self
            .window_host
            .clip_state(window_id)
            .and_then(ClipState::saved_path)
            .map(|path| path.to_path_buf())
        else {
            return;
        };
        if let Err(err) = macos::reveal_in_finder(&path) {
            tracing::warn!(
                error = %err,
                path = %path.display(),
                "the saved recording was not shown in Finder"
            );
            if let Some(state) = self.window_host.clip_state_mut(window_id) {
                state.set_status(err, true);
            }
            self.window_host.request_window_redraw(window_id);
        }
    }
}

#[cfg(test)]
#[path = "clip_tests.rs"]
mod tests;
