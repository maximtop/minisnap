use std::ffi::OsString;
use std::path::Path;
use std::process::{Child, ChildStderr, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::diagnostic::{self, DiagnosticText};

const SCREENCAPTURE_PROGRAM: &str = "/usr/sbin/screencapture";
const KILL_PROGRAM: &str = "/bin/kill";
const RECORDING_FLAGS: &[&str] = &["-v", "-x"];
const AREA_FLAG: &str = "-R";
const DISPLAY_FLAG: &str = "-D";
const MAIN_DISPLAY: &str = "1";
const INTERRUPT_SIGNAL: &str = "-INT";

/// How long a stop waits for `screencapture` after SIGINT before killing it.
pub const RECORDING_STOP_TIMEOUT: Duration = Duration::from_secs(5);
/// Interval between process state checks while a recording stops.
const RECORDING_POLL_INTERVAL: Duration = Duration::from_millis(50);
/// Name of the thread that drains the child's diagnostic pipe.
const DIAGNOSTICS_THREAD_NAME: &str = "minisnap-recording-diagnostics";

/// A rectangle in global display points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenRect {
    /// Left edge in global points, which may be negative.
    pub x: i32,
    /// Top edge in global points, which may be negative.
    pub y: i32,
    /// Width in points.
    pub width: u32,
    /// Height in points.
    pub height: u32,
}

/// What a recording captures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordTarget {
    /// A rectangle selected by the user.
    Area(ScreenRect),
    /// The main display.
    MainDisplay,
}

/// How a recording process ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordingExit {
    /// The process exited on its own, without a stop request.
    Natural {
        /// Exit code reported by the process, when it exited normally.
        status: Option<i32>,
    },
    /// The process exited after a stop request asked it to interrupt.
    Stopped,
    /// The process ignored the interrupt and had to be killed.
    Forced,
}

/// Reasons a recording could not be started, stopped, or observed.
#[derive(Debug, thiserror::Error)]
pub enum RecordingError {
    #[error("the recording could not start: {0}")]
    Start(#[from] std::io::Error),
    #[error("the recording process could not be interrupted: {0}")]
    Signal(String),
    #[error("the recording process could not be waited for: {0}")]
    Wait(std::io::Error),
}

/// Starts one screencast through the system `screencapture` tool.
pub trait RecordingBackend: Send + Sync {
    /// Spawn a recording and return the handle that owns its process.
    fn start(
        &self,
        target: RecordTarget,
        out: &Path,
    ) -> Result<Box<dyn ActiveRecording>, RecordingError>;
}

/// A recording process that is still running.
pub trait ActiveRecording: Send {
    /// Report a spontaneous exit, or `None` while the process still runs.
    fn try_exit(&mut self) -> Result<Option<RecordingExit>, RecordingError>;
    /// Stop the recording: interrupt it, wait up to [`RECORDING_STOP_TIMEOUT`],
    /// then kill it.
    fn stop(&mut self) -> Result<RecordingExit, RecordingError>;
    /// Diagnostics retained from the child, for the log.
    fn diagnostics(&self) -> String {
        String::new()
    }
}

/// Build the argument list for one `screencapture` recording.
///
/// The path goes through an [`OsString`], so a temporary directory that is not
/// valid UTF-8 still produces a usable argument.
pub fn recording_args(target: RecordTarget, out: &Path) -> Vec<OsString> {
    let mut args: Vec<OsString> = RECORDING_FLAGS.iter().map(OsString::from).collect();

    match target {
        RecordTarget::Area(area) => {
            args.push(OsString::from(AREA_FLAG));
            args.push(OsString::from(format!(
                "{},{},{},{}",
                area.x, area.y, area.width, area.height
            )));
        }
        RecordTarget::MainDisplay => {
            args.push(OsString::from(DISPLAY_FLAG));
            args.push(OsString::from(MAIN_DISPLAY));
        }
    }

    args.push(out.as_os_str().to_os_string());
    args
}

/// Whether a finished recording left a file worth offering to the user.
///
/// A missing, unreadable, or empty file is a failed recording even when the
/// process exited with zero. The caller still probes the movie before showing
/// it, because only AVFoundation can tell whether the container opens.
pub fn recording_output_is_usable(path: &Path) -> bool {
    match std::fs::metadata(path) {
        Ok(metadata) if metadata.is_file() && metadata.len() > 0 => {
            std::fs::File::open(path).is_ok()
        }
        _ => false,
    }
}

/// Recording on macOS through `/usr/sbin/screencapture -v`.
pub struct MacOsRecordingBackend;

impl MacOsRecordingBackend {
    /// Build the real backend.
    pub fn new() -> Self {
        Self
    }
}

impl Default for MacOsRecordingBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl RecordingBackend for MacOsRecordingBackend {
    fn start(
        &self,
        target: RecordTarget,
        out: &Path,
    ) -> Result<Box<dyn ActiveRecording>, RecordingError> {
        let mut child = Command::new(SCREENCAPTURE_PROGRAM)
            .args(recording_args(target, out))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;
        let diagnostics = child
            .stderr
            .take()
            .map(DiagnosticDrain::from_reader)
            .unwrap_or_else(DiagnosticDrain::empty);
        let process = RecordingProcess { child };
        Ok(Box::new(MacOsActiveRecording::new(
            Box::new(process),
            Box::new(SystemRecordingClock),
            diagnostics,
        )))
    }
}

/// The child operations a recording handle needs.
///
/// A fake replaces this in tests, so stop decisions can be checked without
/// running `screencapture`.
trait ChildProcess: Send {
    fn id(&self) -> u32;
    fn try_wait(&mut self) -> std::io::Result<Option<ExitStatus>>;
    fn signal_interrupt(&mut self) -> Result<(), String>;
    fn kill(&mut self) -> std::io::Result<()>;
    fn wait(&mut self) -> std::io::Result<ExitStatus>;
}

/// Real `screencapture` child.
struct RecordingProcess {
    child: Child,
}

impl ChildProcess for RecordingProcess {
    fn id(&self) -> u32 {
        self.child.id()
    }

    fn try_wait(&mut self) -> std::io::Result<Option<ExitStatus>> {
        self.child.try_wait()
    }

    fn signal_interrupt(&mut self) -> Result<(), String> {
        let status = Command::new(KILL_PROGRAM)
            .arg(INTERRUPT_SIGNAL)
            .arg(self.id().to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|err| format!("{KILL_PROGRAM} could not run: {err}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("{KILL_PROGRAM} exited with {status}"))
        }
    }

    fn kill(&mut self) -> std::io::Result<()> {
        self.child.kill()
    }

    fn wait(&mut self) -> std::io::Result<ExitStatus> {
        self.child.wait()
    }
}

/// Time source for the stop loop.
trait RecordingClock: Send {
    fn now(&self) -> Instant;
    fn sleep(&mut self, duration: Duration);
}

/// Wall clock and thread sleep used by the real backend.
struct SystemRecordingClock;

impl RecordingClock for SystemRecordingClock {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn sleep(&mut self, duration: Duration) {
        std::thread::sleep(duration);
    }
}

/// Bounded copy of the child's diagnostics.
struct DiagnosticDrain {
    text: DiagnosticText,
    reader: Option<std::thread::JoinHandle<()>>,
}

impl DiagnosticDrain {
    fn from_reader(stderr: ChildStderr) -> Self {
        let text = diagnostic::new_text();
        let reader = diagnostic::spawn(stderr, Arc::clone(&text), DIAGNOSTICS_THREAD_NAME);
        Self { text, reader }
    }

    fn empty() -> Self {
        Self {
            text: diagnostic::new_text(),
            reader: None,
        }
    }

    fn finish(&mut self) {
        if let Some(reader) = self.reader.take()
            && reader.join().is_err()
        {
            tracing::debug!("the recording diagnostics reader panicked");
        }
    }

    fn text(&self) -> String {
        diagnostic::text(&self.text)
    }

    /// Drop the reader handle without waiting for it.
    ///
    /// Used only when the child could not be reaped: a running child keeps its
    /// stderr open, so joining here could block shutdown indefinitely.
    fn abandon(&mut self) {
        self.reader.take();
    }
}

/// Handle over a live `screencapture` child.
struct MacOsActiveRecording {
    process: Box<dyn ChildProcess>,
    clock: Box<dyn RecordingClock>,
    diagnostics: DiagnosticDrain,
    settled: Option<RecordingExit>,
}

impl MacOsActiveRecording {
    fn new(
        process: Box<dyn ChildProcess>,
        clock: Box<dyn RecordingClock>,
        diagnostics: DiagnosticDrain,
    ) -> Self {
        Self {
            process,
            clock,
            diagnostics,
            settled: None,
        }
    }

    fn settle(&mut self, exit: RecordingExit) -> RecordingExit {
        self.settled = Some(exit);
        self.diagnostics.finish();
        exit
    }

    fn natural_exit(&mut self, status: ExitStatus) -> RecordingExit {
        self.settle(RecordingExit::Natural {
            status: status.code(),
        })
    }
}

impl ActiveRecording for MacOsActiveRecording {
    fn try_exit(&mut self) -> Result<Option<RecordingExit>, RecordingError> {
        if let Some(exit) = self.settled {
            return Ok(Some(exit));
        }

        match self.process.try_wait().map_err(RecordingError::Wait)? {
            Some(status) => Ok(Some(self.natural_exit(status))),
            None => Ok(None),
        }
    }

    fn stop(&mut self) -> Result<RecordingExit, RecordingError> {
        if let Some(exit) = self.settled {
            return Ok(exit);
        }

        // A process that already exited needs no signal.
        if let Some(status) = self.process.try_wait().map_err(RecordingError::Wait)? {
            return Ok(self.natural_exit(status));
        }

        if let Err(signal_error) = self.process.signal_interrupt() {
            // The process may have exited between the check and the signal.
            if let Some(status) = self.process.try_wait().map_err(RecordingError::Wait)? {
                return Ok(self.natural_exit(status));
            }
            return Err(RecordingError::Signal(signal_error));
        }

        let deadline = self.clock.now() + RECORDING_STOP_TIMEOUT;
        loop {
            self.clock.sleep(RECORDING_POLL_INTERVAL);
            if self
                .process
                .try_wait()
                .map_err(RecordingError::Wait)?
                .is_some()
            {
                return Ok(self.settle(RecordingExit::Stopped));
            }
            if self.clock.now() >= deadline {
                break;
            }
        }

        match self.process.kill() {
            Ok(()) => {}
            Err(err) => {
                // The child may have exited between the last poll and the kill.
                if self
                    .process
                    .try_wait()
                    .map_err(RecordingError::Wait)?
                    .is_some()
                {
                    return Ok(self.settle(RecordingExit::Stopped));
                }
                return Err(RecordingError::Wait(err));
            }
        }
        self.process.wait().map_err(RecordingError::Wait)?;
        Ok(self.settle(RecordingExit::Forced))
    }

    fn diagnostics(&self) -> String {
        self.diagnostics.text()
    }
}

impl MacOsActiveRecording {
    /// Kill and reap a child abandoned without `stop`.
    ///
    /// Returns whether the child is gone, so a still-running process never
    /// blocks the diagnostics join in `Drop`.
    fn reap_dropped(&mut self) -> bool {
        match self.process.try_wait() {
            Ok(Some(_)) => true,
            Ok(None) => self.kill_and_reap_dropped(),
            Err(err) => {
                tracing::warn!(
                    error = %err,
                    "a dropped recording process could not be checked"
                );
                self.kill_and_reap_dropped()
            }
        }
    }

    fn kill_and_reap_dropped(&mut self) -> bool {
        match self.process.kill() {
            Ok(()) => match self.process.wait() {
                Ok(_) => true,
                Err(err) => {
                    tracing::warn!(
                        error = %err,
                        "a dropped recording process could not be reaped"
                    );
                    false
                }
            },
            Err(err) => {
                tracing::warn!(
                    error = %err,
                    "a dropped recording process could not be killed"
                );
                // The process may have exited just before the kill.
                matches!(self.process.try_wait(), Ok(Some(_)))
            }
        }
    }
}

impl Drop for MacOsActiveRecording {
    fn drop(&mut self) {
        let reaped = self.settled.is_some() || self.reap_dropped();
        if reaped {
            self.diagnostics.finish();
        } else {
            self.diagnostics.abandon();
        }
    }
}

#[cfg(test)]
#[path = "recording_tests.rs"]
mod tests;
