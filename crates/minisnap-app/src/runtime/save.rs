use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::{Duration, Instant};

use minisnap_core::capture::TempFileGuard;
use minisnap_core::document::ImageDocument;
use minisnap_core::notify::Notifier;
use winit::window::WindowId;

use super::{EventSender, NOTIFICATION_TITLE};
use crate::editor_state;
use crate::events::AppEvent;

/// Result of one save, used by the worker's shutdown notification.
enum SaveOutcome {
    /// The file was written and the status event was sent.
    Saved,
    /// The save failed; carries the message already sent to the editor.
    Failed(String),
}

/// Write the flattened document to `path` and report the result to its window.
fn execute_save_document(
    window_id: WindowId,
    doc: &ImageDocument,
    path: &Path,
    sender: &dyn EventSender,
) -> SaveOutcome {
    match editor_state::save_document_to_path(doc, path) {
        Ok(()) => {
            sender.send(AppEvent::StatusMessage {
                window_id,
                message: format!("Saved to {}", path.display()),
                is_error: false,
            });
            SaveOutcome::Saved
        }
        Err(err) => {
            tracing::warn!(
                error = %err,
                window_id = ?window_id,
                path = %path.display(),
                "the document could not be saved"
            );
            let message = format!("Could not save {}: {err}", path.display());
            sender.send(AppEvent::StatusMessage {
                window_id,
                message: message.clone(),
                is_error: true,
            });
            SaveOutcome::Failed(message)
        }
    }
}

/// Name fragment of the staging sibling a recording Save writes first.
const SAVE_STAGING_NAME: &str = "minisnap-save";
/// Sequence that keeps concurrently accepted staging names apart.
static SAVE_STAGING_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Build a unique staging sibling next to a Save destination.
fn save_staging_path(destination: &Path) -> PathBuf {
    let parent = destination
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = destination
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "recording".to_string());
    let sequence = SAVE_STAGING_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    parent.join(format!(
        ".{name}.{SAVE_STAGING_NAME}-{}-{sequence}.tmp",
        std::process::id()
    ))
}

/// Copy a complete export to `destination` through a staging sibling.
///
/// The staging file is created exclusively, filled and flushed, then renamed
/// over the destination. A failure leaves an existing destination untouched
/// and keeps the source export for a retry.
pub fn save_export(source: &Path, destination: &Path) -> Result<(), String> {
    let staging = save_staging_path(destination);
    let _guard = TempFileGuard::new(staging.clone());

    let mut input = std::fs::File::open(source)
        .map_err(|err| format!("could not open {}: {err}", source.display()))?;
    let mut output = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&staging)
        .map_err(|err| format!("could not create {}: {err}", staging.display()))?;
    std::io::copy(&mut input, &mut output)
        .map_err(|err| format!("could not write {}: {err}", staging.display()))?;
    output
        .sync_all()
        .map_err(|err| format!("could not finish writing {}: {err}", staging.display()))?;
    drop(output);

    std::fs::rename(&staging, destination).map_err(|err| {
        let _ = std::fs::remove_file(&staging);
        format!(
            "could not move the recording to {}: {err}",
            destination.display()
        )
    })
}

/// Copy one export to its destination and report the result to its window.
fn execute_save_export(
    window_id: WindowId,
    generation: u64,
    source: &Path,
    destination: &Path,
    sender: &dyn EventSender,
) -> SaveOutcome {
    match save_export(source, destination) {
        Ok(()) => {
            sender.send(AppEvent::ClipSaveFinished {
                window_id,
                generation,
                result: Ok(destination.to_path_buf()),
            });
            SaveOutcome::Saved
        }
        Err(err) => {
            tracing::warn!(
                error = %err,
                window_id = ?window_id,
                path = %destination.display(),
                "the recording could not be saved"
            );
            let message = format!("Could not save {}: {err}", destination.display());
            sender.send(AppEvent::ClipSaveFinished {
                window_id,
                generation,
                result: Err(message.clone()),
            });
            SaveOutcome::Failed(message)
        }
    }
}

/// Longest the app waits for accepted saves when it quits.
pub const SAVE_ON_EXIT_TIMEOUT: Duration = Duration::from_secs(30);

/// Count of accepted saves that have not finished.
#[derive(Debug, Default)]
struct SaveTracker {
    pending: Mutex<usize>,
    finished: Condvar,
}

impl SaveTracker {
    fn lock(&self) -> std::sync::MutexGuard<'_, usize> {
        self.pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn begin(&self) {
        *self.lock() += 1;
    }

    fn finish(&self) {
        let mut pending = self.lock();
        *pending = pending.saturating_sub(1);
        self.finished.notify_all();
    }

    /// Wait until every accepted save finishes or `timeout` expires.
    ///
    /// Returns how many saves are still pending; zero means all finished.
    fn wait(&self, timeout: Duration) -> usize {
        let Some(deadline) = Instant::now().checked_add(timeout) else {
            return *self.lock();
        };
        let mut pending = self.lock();
        while *pending > 0 {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                return *pending;
            };
            let (guard, _) = self
                .finished
                .wait_timeout(pending, remaining)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            pending = guard;
        }
        *pending
    }
}

/// Decrements a [`SaveTracker`] when one queued save finishes.
struct PendingSave(Arc<SaveTracker>);

impl Drop for PendingSave {
    fn drop(&mut self) {
        self.0.finish();
    }
}

/// File name shown when a save path is already in the queue.
fn save_path_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(str::to_string)
        .unwrap_or_else(|| path.display().to_string())
}

/// Lock the set of paths queued or being written.
fn lock_save_paths(paths: &Mutex<HashSet<PathBuf>>) -> std::sync::MutexGuard<'_, HashSet<PathBuf>> {
    paths
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Removes one save path from the queue set when its job finishes or fails.
struct QueuedSavePath {
    paths: Arc<Mutex<HashSet<PathBuf>>>,
    path: PathBuf,
}

impl Drop for QueuedSavePath {
    fn drop(&mut self) {
        lock_save_paths(&self.paths).remove(&self.path);
    }
}

/// One accepted save waiting for the save worker.
enum SaveJob {
    /// Write a flattened document to a PNG or JPEG file.
    Document {
        window_id: WindowId,
        doc: ImageDocument,
        path: PathBuf,
    },
    /// Copy a complete exported recording to the destination the user chose.
    Export {
        window_id: WindowId,
        generation: u64,
        source: Arc<TempFileGuard>,
        path: PathBuf,
    },
}

/// Name of the thread that writes saved documents and exported recordings.
const SAVE_THREAD_NAME: &str = "minisnap-save";

/// Worker that writes accepted saves one after another in confirmation order.
pub struct SaveQueue {
    sender: mpsc::Sender<SaveJob>,
    reporter: Arc<dyn EventSender>,
    tracker: Arc<SaveTracker>,
    shutdown: Arc<AtomicBool>,
    paths: Arc<Mutex<HashSet<PathBuf>>>,
}

impl SaveQueue {
    /// Start the save worker that reports through `sender` and `notifier`.
    pub fn new(sender: Arc<dyn EventSender>, notifier: Arc<dyn Notifier>) -> Result<Self, String> {
        let (job_sender, job_receiver) = mpsc::channel::<SaveJob>();
        let tracker = Arc::new(SaveTracker::default());
        let worker_tracker = Arc::clone(&tracker);
        let shutdown = Arc::new(AtomicBool::new(false));
        let worker_shutdown = Arc::clone(&shutdown);
        let paths = Arc::new(Mutex::new(HashSet::new()));
        let worker_paths = Arc::clone(&paths);
        let reporter = Arc::clone(&sender);
        let worker_notifier = Arc::clone(&notifier);

        std::thread::Builder::new()
            .name(SAVE_THREAD_NAME.to_string())
            .spawn(move || {
                while let Ok(job) = job_receiver.recv() {
                    let _pending = PendingSave(Arc::clone(&worker_tracker));
                    let path = match &job {
                        SaveJob::Document { path, .. } | SaveJob::Export { path, .. } => {
                            path.clone()
                        }
                    };
                    let _queued = QueuedSavePath {
                        paths: Arc::clone(&worker_paths),
                        path,
                    };
                    let outcome = match &job {
                        SaveJob::Document {
                            window_id,
                            doc,
                            path,
                        } => execute_save_document(*window_id, doc, path, sender.as_ref()),
                        SaveJob::Export {
                            window_id,
                            generation,
                            source,
                            path,
                        } => execute_save_export(
                            *window_id,
                            *generation,
                            source.path(),
                            path,
                            sender.as_ref(),
                        ),
                    };
                    if let SaveOutcome::Failed(message) = outcome
                        && worker_shutdown.load(Ordering::Relaxed)
                    {
                        worker_notifier.send(NOTIFICATION_TITLE, &message);
                    }
                }
            })
            .map_err(|err| format!("the save worker thread could not start: {err}"))?;

        Ok(Self {
            sender: job_sender,
            reporter,
            tracker,
            shutdown,
            paths,
        })
    }

    /// Accept one save. The worker writes it after every earlier save.
    pub fn enqueue(&self, window_id: WindowId, doc: ImageDocument, path: PathBuf) {
        let job = SaveJob::Document {
            window_id,
            doc,
            path: path.clone(),
        };
        self.admit(&path, job, false, |message| {
            self.reporter.send(AppEvent::StatusMessage {
                window_id,
                message,
                is_error: true,
            });
        });
    }

    /// Accept one export copy. The worker writes it after every earlier save.
    ///
    /// The caller reserves `path` before the export starts, so the copy does
    /// not admit the path again.
    pub fn enqueue_export(
        &self,
        window_id: WindowId,
        generation: u64,
        source: Arc<TempFileGuard>,
        path: PathBuf,
    ) {
        let job = SaveJob::Export {
            window_id,
            generation,
            source,
            path: path.clone(),
        };
        self.admit(&path, job, true, |message| {
            self.reporter.send(AppEvent::ClipSaveFinished {
                window_id,
                generation,
                result: Err(message),
            });
        });
    }

    /// Reserve a Save destination before its export starts.
    ///
    /// Returns the message a second Save to the same path shows.
    pub fn reserve(&self, path: &Path) -> Result<(), String> {
        let mut paths = lock_save_paths(&self.paths);
        if paths.insert(path.to_path_buf()) {
            Ok(())
        } else {
            Err(format!("{} is still being saved", save_path_name(path)))
        }
    }

    /// Release a reserved Save destination.
    pub fn release(&self, path: &Path) {
        lock_save_paths(&self.paths).remove(path);
    }

    /// Admit one job and send it to the worker.
    ///
    /// A path that is already reserved is inserted only when
    /// `already_reserved` is false.
    fn admit(
        &self,
        path: &Path,
        job: SaveJob,
        already_reserved: bool,
        reject: impl FnOnce(String),
    ) {
        if !already_reserved {
            let mut paths = lock_save_paths(&self.paths);
            if !paths.insert(path.to_path_buf()) {
                drop(paths);
                reject(format!("{} is still being saved", save_path_name(path)));
                return;
            }
        }

        let window_id = match &job {
            SaveJob::Document { window_id, .. } | SaveJob::Export { window_id, .. } => *window_id,
        };
        self.tracker.begin();
        if self.sender.send(job).is_err() {
            self.tracker.finish();
            self.release(path);
            tracing::warn!(window_id = ?window_id, "the save worker is not running");
            reject("the save worker is not running".to_string());
        }
    }

    fn begin_shutdown(&self) {
        self.shutdown.store(true, Ordering::Relaxed);
    }

    /// Wait until accepted saves finish or `timeout` expires.
    ///
    /// Returns how many saves are still pending; zero means all finished.
    pub fn wait_for_pending(&self, timeout: Duration) -> usize {
        self.begin_shutdown();
        self.tracker.wait(timeout)
    }
}

/// Notify that some accepted saves did not finish before quitting.
pub(crate) fn report_unfinished_saves(pending: usize, notifier: &dyn Notifier) {
    let message = if pending == 1 {
        "1 save did not finish before minisnap quit".to_string()
    } else {
        format!("{pending} saves did not finish before minisnap quit")
    };
    notifier.send(NOTIFICATION_TITLE, &message);
}

#[cfg(test)]
#[path = "save_tests.rs"]
mod tests;
