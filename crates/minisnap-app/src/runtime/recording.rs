use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use minisnap_core::capture::TempFileGuard;
use minisnap_core::filename::FileExtension;
use minisnap_core::media::probe_media;
use minisnap_core::recording::{
    RecordTarget, RecordingBackend, RecordingExit, recording_output_is_usable,
};

use super::EventSender;
use crate::events::{AppEvent, FinishedRecording};
use crate::recording_state::RecordingSessionId;

/// Interval between checks of a live recording process.
const RECORDING_POLL_INTERVAL: Duration = Duration::from_millis(50);
/// Longest shutdown waits for one recording worker to stop, probe, and reap.
pub const RECORDING_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(10);
/// Name of the thread that supervises one recording process.
const RECORDING_THREAD_NAME: &str = "minisnap-recording";

/// One command the app loop sends to a running recording worker.
enum RecordingCommand {
    Stop,
}

/// Handle over one running recording worker.
///
/// The stop command is available before the worker starts its process, and the
/// finish acknowledgement arrives only after the process was reaped and its
/// result posted.
pub struct RecordingControl {
    stop: Option<mpsc::Sender<RecordingCommand>>,
    finished: mpsc::Receiver<()>,
    output_path: PathBuf,
}

impl RecordingControl {
    /// Ask the worker to stop; later calls do nothing.
    pub fn request_stop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(RecordingCommand::Stop);
        }
    }

    /// Temporary movie the worker writes.
    pub fn output_path(&self) -> &Path {
        &self.output_path
    }

    /// Wait until the worker reaped its process and posted its result.
    pub fn wait_for_finish(&mut self, timeout: Duration) -> bool {
        self.finished.recv_timeout(timeout).is_ok()
    }
}

/// Settle one finished recording into the result the app can show.
fn settle_recording(
    guard: Arc<TempFileGuard>,
    active: &dyn minisnap_core::recording::ActiveRecording,
    exit: RecordingExit,
) -> Result<FinishedRecording, String> {
    let path = guard.path();
    let usable = recording_output_is_usable(path);
    let diagnostics = active.diagnostics();

    if !usable {
        tracing::warn!(
            ?exit,
            diagnostics = %diagnostics.trim(),
            "screencapture left no usable recording"
        );
    }

    match exit {
        RecordingExit::Natural { status } => {
            if usable && status.is_some_and(|code| code != 0) {
                tracing::warn!(
                    status,
                    diagnostics = %diagnostics.trim(),
                    "screencapture exited on its own with a non-zero status"
                );
            }
            if !usable {
                return Err(format!(
                    "screencapture exited with status {} and wrote no readable recording",
                    status.map_or_else(|| "unknown".to_string(), |code| code.to_string())
                ));
            }
            Ok(FinishedRecording { guard })
        }
        RecordingExit::Stopped => {
            if !usable {
                return Err("the recording file is missing, empty, or unreadable".to_string());
            }
            Ok(FinishedRecording { guard })
        }
        RecordingExit::Forced => {
            if !usable {
                return Err("the recording file is missing, empty, or unreadable".to_string());
            }
            if let Err(err) = probe_media(path) {
                return Err(format!(
                    "the recording could not be read after it was stopped: {err}"
                ));
            }
            Ok(FinishedRecording { guard })
        }
    }
}

/// Supervise one recording process until it exits or the app stops it.
fn execute_recording(
    id: RecordingSessionId,
    target: RecordTarget,
    backend: &dyn RecordingBackend,
    guard: Arc<TempFileGuard>,
    stop: &mpsc::Receiver<RecordingCommand>,
) -> Result<FinishedRecording, String> {
    let mut active = backend
        .start(target, guard.path())
        .map_err(|err| err.to_string())?;

    let exit = loop {
        match stop.recv_timeout(RECORDING_POLL_INTERVAL) {
            Ok(RecordingCommand::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                break active.stop().map_err(|err| err.to_string())?;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if let Some(exit) = active.try_exit().map_err(|err| err.to_string())? {
                    break exit;
                }
            }
        }
    };

    trace_recording_exit(id, &exit);
    settle_recording(guard, active.as_ref(), exit)
}

/// Log how a recording process ended before its file is offered.
fn trace_recording_exit(id: RecordingSessionId, exit: &RecordingExit) {
    match exit {
        RecordingExit::Natural { status } => {
            tracing::info!(session = id.0, status, "the recording exited on its own");
        }
        RecordingExit::Stopped => {
            tracing::info!(session = id.0, "the recording stopped");
        }
        RecordingExit::Forced => {
            tracing::warn!(
                session = id.0,
                "the recording ignored the interrupt and was killed"
            );
        }
    }
}

/// Start one recording worker and return the handle that can stop it.
pub fn spawn_recording(
    id: RecordingSessionId,
    target: RecordTarget,
    backend: Arc<dyn RecordingBackend>,
    sender: Arc<dyn EventSender>,
) -> Result<RecordingControl, String> {
    let (stop_sender, stop_receiver) = mpsc::channel();
    let (done_sender, done_receiver) = mpsc::channel();
    let guard = Arc::new(TempFileGuard::new_unique(FileExtension::Mov));
    let output_path = guard.path().to_path_buf();
    let worker_guard = Arc::clone(&guard);

    std::thread::Builder::new()
        .name(RECORDING_THREAD_NAME.to_string())
        .spawn(move || {
            let result =
                execute_recording(id, target, backend.as_ref(), worker_guard, &stop_receiver);
            if let Err(err) = &result {
                tracing::warn!(session = id.0, error = %err, "the recording failed");
            }
            sender.send(AppEvent::RecordingFinished { id, result });
            let _ = done_sender.send(());
        })
        .map_err(|err| format!("the recording thread could not start: {err}"))?;

    Ok(RecordingControl {
        stop: Some(stop_sender),
        finished: done_receiver,
        output_path,
    })
}

#[cfg(test)]
#[path = "recording_tests.rs"]
mod tests;
