use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use minisnap_core::capture::TempFileGuard;
use minisnap_core::media::{ExportKey, MediaInfo, Thumbnailer, VideoExporter, probe_media};
use winit::window::WindowId;

use super::EventSender;
use crate::clip_state::ClipJobId;
use crate::events::AppEvent;

/// Name of the thread that reads recording metadata.
const MEDIA_PROBE_THREAD_NAME: &str = "minisnap-media-probe";
/// Name of the thread that builds a thumbnail strip.
const THUMBNAIL_THREAD_NAME: &str = "minisnap-thumbnails";
/// Name of the thread that runs one export.
const EXPORT_THREAD_NAME: &str = "minisnap-export";

/// Read the metadata of one result window's recording on a worker thread.
///
/// The worker holds the recording guard until the probe finishes, so closing
/// the window cannot delete the file under it.
pub fn spawn_clip_probe(
    window_id: WindowId,
    generation: u64,
    source: Arc<TempFileGuard>,
    sender: Arc<dyn EventSender>,
) -> Result<(), String> {
    std::thread::Builder::new()
        .name(MEDIA_PROBE_THREAD_NAME.to_string())
        .spawn(move || match probe_media(source.path()) {
            Ok(info) => sender.send(AppEvent::ClipMetadataReady {
                window_id,
                generation,
                info,
            }),
            Err(err) => {
                let error = err.to_string();
                tracing::warn!(window_id = ?window_id, error = %error, "the recording could not be probed");
                sender.send(AppEvent::ClipPlayerFailed {
                    window_id,
                    generation,
                    error,
                });
            }
        })
        .map(|_| ())
        .map_err(|err| format!("the media probe thread could not start: {err}"))
}

/// Build the thumbnail strip of one result window on a worker thread.
///
/// The worker holds the recording guard until every thumbnail is read.
pub fn spawn_clip_thumbnails(
    window_id: WindowId,
    generation: u64,
    source: Arc<TempFileGuard>,
    info: MediaInfo,
    count: usize,
    thumbnailer: Arc<dyn Thumbnailer>,
    sender: Arc<dyn EventSender>,
) -> Result<(), String> {
    std::thread::Builder::new()
        .name(THUMBNAIL_THREAD_NAME.to_string())
        .spawn(move || {
            let result = thumbnailer
                .strip(source.path(), &info, count)
                .map_err(|err| err.to_string());
            if let Err(err) = &result {
                tracing::warn!(window_id = ?window_id, error = %err, "the thumbnail strip could not be built");
            }
            sender.send(AppEvent::ClipThumbnailsReady {
                window_id,
                generation,
                result,
            });
        })
        .map(|_| ())
        .map_err(|err| format!("the thumbnail thread could not start: {err}"))
}

/// Handle over one running export worker.
pub struct ExportControl {
    window_id: WindowId,
    output_path: PathBuf,
    cancel: Arc<AtomicBool>,
    finished: mpsc::Receiver<()>,
}

impl ExportControl {
    /// The result window that started the export.
    pub fn window_id(&self) -> WindowId {
        self.window_id
    }

    /// Temporary file the exporter writes.
    pub fn output_path(&self) -> &Path {
        &self.output_path
    }

    /// Stop the exporter and remove its partial output.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// Wait until the exporter reaped its process and posted its result.
    pub fn wait_for_finish(&mut self, timeout: Duration) -> bool {
        self.finished.recv_timeout(timeout).is_ok()
    }
}

/// Export one recording on a worker thread and post its guarded output.
pub fn spawn_export(
    window_id: WindowId,
    job_id: ClipJobId,
    source: Arc<TempFileGuard>,
    key: ExportKey,
    exporter: Arc<dyn VideoExporter>,
    sender: Arc<dyn EventSender>,
) -> Result<ExportControl, String> {
    let extension = key.settings.format.extension();
    let output = Arc::new(TempFileGuard::new_unique(extension));
    let output_path = output.path().to_path_buf();
    let worker_output = Arc::clone(&output);
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel);
    let (done_sender, done_receiver) = mpsc::channel();

    std::thread::Builder::new()
        .name(EXPORT_THREAD_NAME.to_string())
        .spawn(move || {
            let progress = |percent| {
                sender.send(AppEvent::ClipExportProgress {
                    window_id,
                    job_id,
                    progress: percent,
                });
            };
            let result = exporter
                .export(
                    source.path(),
                    worker_output.path(),
                    &key,
                    &worker_cancel,
                    &progress,
                )
                .map(|()| Arc::clone(&worker_output))
                .map_err(|err| err.to_string());
            // Drop this thread's own guard before the done signal, so a failed
            // export has removed its partial file when the app reaps the worker.
            drop(worker_output);
            if let Err(err) = &result {
                tracing::warn!(window_id = ?window_id, job_id = ?job_id, error = %err, "the export failed");
            }
            sender.send(AppEvent::ClipExportFinished {
                window_id,
                job_id,
                result,
            });
            let _ = done_sender.send(());
        })
        .map_err(|err| format!("the export thread could not start: {err}"))?;

    Ok(ExportControl {
        window_id,
        output_path,
        cancel,
        finished: done_receiver,
    })
}

#[cfg(test)]
#[path = "media_tests.rs"]
mod tests;
