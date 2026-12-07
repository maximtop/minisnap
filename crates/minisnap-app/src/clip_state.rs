//! Pure state of one result window: playback, trim, export settings and jobs.
//!
//! The module holds no egui, winit, media object or window identity.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use minisnap_core::config::{RecordingExport, VideoFormat, VideoQuality};
use minisnap_core::media::{ExportKey, MediaInfo};

use crate::editor_state::{EditorNotice, STATUS_SUCCESS_DURATION, UploadId, UploadStatus};

/// Shortest range an export may keep, in time.
pub const MIN_CLIP_DURATION: Duration = Duration::from_millis(500);

/// One tick of the 1/600 second timescale AVPlayer uses for `CMTime`.
const PLAYER_TIME_TICK: Duration = Duration::from_nanos(1_000_000_000 / 600);

/// What the result window asks the app loop to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipAction {
    /// Nothing was requested.
    None,
    /// Start or pause playback.
    TogglePlay,
    /// Move the playhead to this moment.
    Seek(Duration),
    /// Move one trim handle to this moment.
    SetTrim(TrimHandle, Duration),
    /// Change the written container.
    SetFormat(VideoFormat),
    /// Change the export quality.
    SetQuality(VideoQuality),
    /// Save the recording to a chosen path.
    Save,
    /// Upload the recording to SFTP.
    Upload,
    /// Show the file of a finished Save in Finder.
    RevealSaved,
    /// Repeat the failed export or the failed transfer.
    Retry,
    /// Remove the visible failure, upload problem, or Saved status.
    DismissStatus,
    /// Close the window, asking first when the clip is unsaved.
    Close,
    /// Drop the recording and close the window.
    Discard,
}

/// Which end of the trim range a handle moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrimHandle {
    /// The first kept moment of the recording.
    Start,
    /// The first dropped moment of the recording.
    End,
}

/// What a job will do with its exported file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipIntent {
    /// Write the export to this path.
    Save(PathBuf),
    /// Upload the export to SFTP.
    Upload,
}

/// Identity of one export job, unique for the life of the process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ClipJobId(pub(crate) u64);

impl ClipJobId {
    /// Take the next identity from a process-wide counter.
    pub fn next(counter: &mut u64) -> Self {
        *counter = counter.wrapping_add(1);
        Self(*counter)
    }
}

/// One export job and its progress.
#[derive(Debug, Clone, PartialEq)]
pub struct ClipJob {
    /// Identity the progress and completion replies carry.
    pub id: ClipJobId,
    /// Range, format and quality the job exports.
    pub key: ExportKey,
    /// What to do with the exported file.
    pub intent: ClipIntent,
    /// Completion percentage of the exporter, when it has reported one.
    pub progress: Option<f32>,
    /// Why the export failed, when it did.
    pub error: Option<String>,
}

impl ClipJob {
    /// Whether the job stopped with an error.
    pub fn is_failed(&self) -> bool {
        self.error.is_some()
    }
}

/// The element the result window shows in its status row now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ClipStatus<'a> {
    /// A running or failed export.
    Job(&'a ClipJob),
    /// Progress, link, or problem of an upload.
    Upload(&'a UploadStatus),
    /// A message about other work.
    Notice(&'a EditorNotice),
    /// A finished Save and the file it wrote.
    Saved(&'a Path),
}

/// Which status slot was written last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NewestStatus {
    Job,
    Upload,
    Notice,
    Saved,
}

/// Playback, trim, settings and job state of one result window.
pub struct ClipState {
    duration: Duration,
    video_size: [u32; 2],
    trim_start: Duration,
    trim_end: Duration,
    playhead: Duration,
    playing: bool,
    has_media: bool,
    settings: RecordingExport,
    player_error: Option<String>,
    saved: bool,
    saved_path: Option<PathBuf>,
    uploaded: bool,
    cached_key: Option<ExportKey>,
    job: Option<ClipJob>,
    upload: Option<UploadStatus>,
    upload_progress: Option<f32>,
    notice: Option<EditorNotice>,
    newest: NewestStatus,
}

impl ClipState {
    /// Start with no media attached and the given remembered settings.
    pub fn new(settings: RecordingExport) -> Self {
        Self {
            duration: Duration::ZERO,
            video_size: [1, 1],
            trim_start: Duration::ZERO,
            trim_end: Duration::ZERO,
            playhead: Duration::ZERO,
            playing: false,
            has_media: false,
            settings,
            player_error: None,
            saved: false,
            saved_path: None,
            uploaded: false,
            cached_key: None,
            job: None,
            upload: None,
            upload_progress: None,
            notice: None,
            newest: NewestStatus::Notice,
        }
    }

    /// Adopt the metadata of the opened recording.
    pub fn set_media_info(&mut self, info: MediaInfo) {
        self.duration = info.duration;
        self.video_size = [info.size[0].max(1), info.size[1].max(1)];
        self.trim_start = Duration::ZERO;
        self.trim_end = info.duration;
        self.playhead = Duration::ZERO;
        self.playing = false;
        self.has_media = true;
    }

    /// Report that the player could not open the recording.
    pub fn set_player_error(&mut self, message: impl Into<String>) {
        self.player_error = Some(message.into());
        self.playing = false;
    }

    /// Error text of a player that could not open the recording.
    pub fn player_error(&self) -> Option<&str> {
        self.player_error.as_deref()
    }

    /// Length of the recording.
    pub fn duration(&self) -> Duration {
        self.duration
    }

    /// Pixel dimensions of the recording, used to letterbox the preview.
    pub fn video_size(&self) -> [u32; 2] {
        self.video_size
    }

    /// First kept moment of the recording.
    pub fn trim_start(&self) -> Duration {
        self.trim_start
    }

    /// First dropped moment of the recording.
    pub fn trim_end(&self) -> Duration {
        self.trim_end
    }

    /// Length of the kept range.
    pub fn trimmed_duration(&self) -> Duration {
        self.trim_end.saturating_sub(self.trim_start)
    }

    /// Current playback position.
    pub fn playhead(&self) -> Duration {
        self.playhead
    }

    /// Whether playback runs.
    pub fn is_playing(&self) -> bool {
        self.playing
    }

    /// Remembered export settings.
    pub fn settings(&self) -> RecordingExport {
        self.settings
    }

    /// Change the container written by an export.
    pub fn set_format(&mut self, format: VideoFormat) {
        self.settings.format = format;
    }

    /// Change the quality of an export.
    pub fn set_quality(&mut self, quality: VideoQuality) {
        self.settings.quality = quality;
    }

    /// Whether the recording metadata has arrived.
    pub fn has_media(&self) -> bool {
        self.has_media
    }

    /// Position one trim handle currently holds.
    pub fn trim_handle_time(&self, handle: TrimHandle) -> Duration {
        match handle {
            TrimHandle::Start => self.trim_start,
            TrimHandle::End => self.trim_end,
        }
    }

    /// Move one trim handle, keeping the minimum gap and the source length.
    pub fn set_trim(&mut self, handle: TrimHandle, time: Duration) {
        let time = time.min(self.duration);
        match handle {
            TrimHandle::Start => {
                let latest = self.trim_end.saturating_sub(MIN_CLIP_DURATION);
                self.trim_start = time.min(latest);
            }
            TrimHandle::End => {
                let earliest = self
                    .trim_start
                    .checked_add(MIN_CLIP_DURATION)
                    .unwrap_or(self.duration);
                self.trim_end = time.max(earliest).min(self.duration);
            }
        }
        self.playhead = self.playhead.clamp(self.trim_start, self.trim_end);
    }

    /// Move one trim handle and show its frame while playback is paused.
    ///
    /// Returns the moment the handle holds, which the player seeks to.
    pub fn preview_trim(&mut self, handle: TrimHandle, time: Duration) -> Duration {
        self.set_trim(handle, time);
        let position = self.trim_handle_time(handle);
        if !self.playing {
            self.seek(position);
        }
        position
    }

    /// Move the playhead inside the kept range.
    pub fn seek(&mut self, time: Duration) {
        self.playhead = time.clamp(self.trim_start, self.trim_end);
    }

    /// Start or pause playback.
    pub fn toggle_play(&mut self) {
        if !self.has_media {
            return;
        }
        if self.playing {
            self.playing = false;
            return;
        }
        if self.playhead >= self.trim_end {
            self.playhead = self.trim_start;
        }
        self.playing = true;
    }

    /// Stop playback without moving the playhead.
    pub fn pause(&mut self) {
        self.playing = false;
    }

    /// Follow the player clock, pausing at the end of the kept range.
    ///
    /// AVPlayer stops up to one 1/600 second tick below the requested end,
    /// so a time within one tick of the end already counts as the end.
    pub fn tick(&mut self, time: Duration) {
        if !self.playing {
            return;
        }
        self.playhead = time.clamp(self.trim_start, self.trim_end);
        let last_tick = self.trim_end.saturating_sub(PLAYER_TIME_TICK);
        if self.playhead >= last_tick {
            self.playhead = self.trim_end;
            self.playing = false;
        }
    }

    /// Range, format and quality of the next export.
    pub fn export_key(&self) -> ExportKey {
        ExportKey {
            start: self.trim_start,
            end: self.trim_end,
            settings: self.settings,
        }
    }

    /// Whether the cached export matches the current range and settings.
    pub fn uses_cache(&self) -> bool {
        self.cached_key == Some(self.export_key())
    }

    /// Remember the key of a complete exported file.
    pub fn cache_export(&mut self, key: ExportKey) {
        self.cached_key = Some(key);
    }

    /// Start an export job unless one already runs.
    pub fn begin_job(&mut self, id: ClipJobId, intent: ClipIntent) -> Option<ExportKey> {
        let key = self.export_key();
        self.begin_job_with_key(id, intent, key)
    }

    /// Start an export job with a key chosen by the caller.
    ///
    /// A retry of a failed Save passes the key of the failed job, so the
    /// export matches the path the user already chose.
    pub fn begin_job_with_key(
        &mut self,
        id: ClipJobId,
        intent: ClipIntent,
        key: ExportKey,
    ) -> Option<ExportKey> {
        if self.job.is_some() || self.is_uploading() {
            return None;
        }
        self.job = Some(ClipJob {
            id,
            key,
            intent,
            progress: None,
            error: None,
        });
        self.saved_path = None;
        self.newest = NewestStatus::Job;
        Some(key)
    }

    /// Update the progress of the running job.
    pub fn job_progress(&mut self, id: ClipJobId, progress: f32) -> bool {
        let Some(job) = self.job.as_mut().filter(|job| job.id == id) else {
            return false;
        };
        job.progress = Some(progress.clamp(0.0, 100.0));
        true
    }

    /// Mark the running job as failed.
    pub fn fail_job(&mut self, id: ClipJobId, message: impl Into<String>) -> bool {
        let Some(job) = self.job.as_mut().filter(|job| job.id == id) else {
            return false;
        };
        job.error = Some(message.into());
        true
    }

    /// Take the settled job when its identity matches.
    pub fn finish_job(&mut self, id: ClipJobId) -> Option<ClipJob> {
        if self.job.as_ref().is_some_and(|job| job.id == id) {
            self.job.take()
        } else {
            None
        }
    }

    /// The running or failed export job.
    #[cfg(test)]
    pub fn job(&self) -> Option<&ClipJob> {
        self.job.as_ref()
    }

    /// The failed job, with the key a retry must reuse.
    pub fn failed_job(&self) -> Option<ClipJob> {
        self.job.as_ref().filter(|job| job.is_failed()).cloned()
    }

    /// Whether an export job runs or failed and waits for Retry.
    pub fn has_job(&self) -> bool {
        self.job.is_some()
    }

    /// Drop a failed job so a retry can start a new one.
    pub fn clear_failed_job(&mut self) {
        if self.job.as_ref().is_some_and(ClipJob::is_failed) {
            self.job = None;
        }
    }

    /// Remove the visible failure, upload problem, or Saved status.
    ///
    /// Only the slot `visible_status` shows is cleared, so a failure hidden
    /// behind a later message keeps its Retry.
    pub fn dismiss_status(&mut self) {
        if self.job.as_ref().is_some_and(ClipJob::is_failed) {
            self.job = None;
            return;
        }
        if self.saved_path.is_some() && matches!(self.newest, NewestStatus::Saved) {
            self.saved_path = None;
            if self.upload.is_some() {
                self.newest = NewestStatus::Upload;
            } else if self.notice.is_some() {
                self.newest = NewestStatus::Notice;
            }
            return;
        }
        let upload_problem = matches!(self.upload, Some(UploadStatus::Problem { .. }));
        let notice_error = matches!(self.notice, Some(EditorNotice::Error { .. }));
        let clear_upload_first = matches!(self.newest, NewestStatus::Upload | NewestStatus::Job);
        if clear_upload_first && upload_problem {
            self.upload = None;
        } else if notice_error {
            self.notice = None;
        } else if upload_problem {
            self.upload = None;
        }
    }

    /// Deadline of the success status that must disappear next.
    pub fn status_expiry(&self) -> Option<Instant> {
        let upload = match &self.upload {
            Some(UploadStatus::Copied { expires_at, .. }) => Some(*expires_at),
            _ => None,
        };
        let notice = match &self.notice {
            Some(EditorNotice::Success { expires_at, .. }) => Some(*expires_at),
            _ => None,
        };
        match (upload, notice) {
            (Some(upload), Some(notice)) => Some(upload.min(notice)),
            (upload, notice) => upload.or(notice),
        }
    }

    /// Whether an export job (running or failed and awaiting Retry) or an
    /// upload is in flight.
    pub fn is_busy(&self) -> bool {
        self.job.is_some() || self.is_uploading()
    }

    /// Record a successful Save and the file it wrote.
    ///
    /// The upload slot keeps its identity: a Save can finish while an upload
    /// started after the export is still running. The notice slot is cleared,
    /// so a Save error from before does not come back after the Saved status
    /// is dismissed.
    pub fn mark_saved(&mut self, path: PathBuf) {
        self.saved = true;
        self.saved_path = Some(path);
        self.notice = None;
        self.newest = NewestStatus::Saved;
    }

    /// Path of the last finished Save.
    ///
    /// The path stays stored after another status hides the Saved row; only
    /// the visible row offers the Reveal button.
    pub fn saved_path(&self) -> Option<&Path> {
        self.saved_path.as_deref()
    }

    /// Record a successful upload.
    #[cfg(test)]
    pub fn mark_uploaded(&mut self) {
        self.uploaded = true;
    }

    /// Whether the recording was saved or uploaded.
    pub fn is_saved_or_uploaded(&self) -> bool {
        self.saved || self.uploaded
    }

    /// Whether closing the window needs the discard confirmation.
    pub fn needs_discard_prompt(&self) -> bool {
        !self.is_saved_or_uploaded()
    }

    /// Whether a close request may drop this clip after the confirmation answer.
    ///
    /// A saved or uploaded clip closes without asking. An unsaved clip closes
    /// only when the user confirmed the discard. An upload in flight refuses
    /// the close, so a discarded clip is never published.
    pub fn close_allowed(&self, discard_confirmed: bool) -> bool {
        !self.is_uploading() && (!self.needs_discard_prompt() || discard_confirmed)
    }

    /// Replace the upload slot with a running upload of the given identity.
    pub fn begin_upload(&mut self, id: UploadId) {
        self.upload = Some(UploadStatus::Uploading { id });
        self.upload_progress = None;
        self.saved_path = None;
        self.newest = NewestStatus::Upload;
    }

    /// Report how much of the exported file one upload has sent.
    ///
    /// Returns `false` when the window is no longer waiting for that upload.
    pub fn report_upload_progress(&mut self, id: UploadId, sent: u64, total: u64) -> bool {
        if !self.is_uploading_with(id) {
            return false;
        }
        self.upload_progress = Some(if total == 0 {
            0.0
        } else {
            (sent as f64 / total as f64 * 100.0).clamp(0.0, 100.0) as f32
        });
        true
    }

    /// Completion percentage of the running upload.
    pub fn upload_percentage(&self) -> Option<f32> {
        self.upload_progress
    }

    /// Apply a finished upload status if the window still waits for it.
    ///
    /// An upload that reached the server counts as uploaded even when the
    /// clipboard failed or the server reported a warning; only a failed
    /// transfer, which carries a retry, leaves the clip unsaved.
    pub fn finish_upload(&mut self, id: UploadId, status: UploadStatus) -> bool {
        if !self.is_uploading_with(id) {
            return false;
        }
        let reached_server = match &status {
            UploadStatus::Copied { .. } => true,
            UploadStatus::Problem { retry, .. } => retry.is_none(),
            UploadStatus::Uploading { .. } => false,
        };
        if reached_server {
            self.uploaded = true;
        }
        self.upload = Some(status);
        self.upload_progress = None;
        self.saved_path = None;
        self.newest = NewestStatus::Upload;
        true
    }

    /// Whether one upload with this identity is running.
    fn is_uploading_with(&self, id: UploadId) -> bool {
        matches!(
            self.upload,
            Some(UploadStatus::Uploading { id: pending }) if pending == id
        )
    }

    /// Whether an upload is running.
    pub fn is_uploading(&self) -> bool {
        matches!(self.upload, Some(UploadStatus::Uploading { .. }))
    }

    /// Current upload slot.
    pub fn upload_status(&self) -> Option<&UploadStatus> {
        self.upload.as_ref()
    }

    /// Show a message about work that is not an upload.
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
        self.saved_path = None;
        self.newest = NewestStatus::Notice;
    }

    /// Expire due successes, then return whichever slot was written last.
    pub fn visible_status(&mut self, now: Instant) -> Option<ClipStatus<'_>> {
        if matches!(
            self.upload.as_ref(),
            Some(UploadStatus::Copied { expires_at, .. }) if *expires_at <= now
        ) {
            self.upload = None;
        }
        if matches!(
            self.notice.as_ref(),
            Some(EditorNotice::Success { expires_at, .. }) if *expires_at <= now
        ) {
            self.notice = None;
        }
        if let Some(job) = &self.job {
            return Some(ClipStatus::Job(job));
        }
        if matches!(self.newest, NewestStatus::Saved)
            && let Some(path) = &self.saved_path
        {
            return Some(ClipStatus::Saved(path));
        }

        let newest_first = match self.newest {
            NewestStatus::Upload | NewestStatus::Job => (
                self.upload.as_ref().map(ClipStatus::Upload),
                self.notice.as_ref().map(ClipStatus::Notice),
            ),
            NewestStatus::Notice | NewestStatus::Saved => (
                self.notice.as_ref().map(ClipStatus::Notice),
                self.upload.as_ref().map(ClipStatus::Upload),
            ),
        };
        newest_first.0.or(newest_first.1)
    }
}

#[cfg(test)]
#[path = "clip_state_tests.rs"]
mod tests;
