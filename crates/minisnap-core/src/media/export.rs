use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::config::{RecordingExport, VideoQuality};
use crate::diagnostic;

const AVCONVERT_PROGRAM: &str = "/usr/bin/avconvert";
/// Interval between checks while the exporter runs, so cancellation is seen
/// even when the tool prints nothing.
const EXPORT_POLL_INTERVAL: Duration = Duration::from_millis(50);
/// Minimum interval between progress callbacks.
const EXPORT_REPORT_INTERVAL: Duration = Duration::from_millis(100);
/// Longest one progress record may grow before it is dropped.
const MAX_RECORD_BYTES: usize = 1024;
/// Size of one read from an exporter pipe.
const READ_CHUNK_SIZE: usize = 4096;
const PROGRESS_THREAD_NAME: &str = "minisnap-export-progress";
const ERROR_THREAD_NAME: &str = "minisnap-export-errors";

/// Everything that identifies one exported file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportKey {
    /// First kept second of the source.
    pub start: Duration,
    /// First dropped second of the source.
    pub end: Duration,
    /// Container and quality written.
    pub settings: RecordingExport,
}

impl ExportKey {
    /// Length of the exported range.
    pub fn duration(&self) -> Duration {
        self.end.saturating_sub(self.start)
    }
}

/// Reasons an export could not produce a file.
#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error("the exporter could not start: {0}")]
    Start(#[from] std::io::Error),
    #[error("the exporter could not be waited for: {0}")]
    Wait(String),
    #[error("the export was cancelled")]
    Cancelled,
    #[error("the export failed with status {status:?}: {message}")]
    Failed {
        status: Option<i32>,
        message: String,
    },
    #[error("the export produced no file")]
    Empty,
}

/// Exports a trimmed recording with `/usr/bin/avconvert`.
pub trait VideoExporter: Send + Sync {
    /// Export `source` to `out` and report progress as a percentage.
    ///
    /// A cancelled or failed export removes whatever `out` it wrote, so the
    /// caller only ever publishes a complete file.
    fn export(
        &self,
        source: &Path,
        out: &Path,
        key: &ExportKey,
        cancel: &AtomicBool,
        progress: &dyn Fn(f32),
    ) -> Result<(), ExportError>;
}

/// The preset chosen by the remembered export quality.
pub fn export_preset(quality: VideoQuality) -> &'static str {
    match quality {
        VideoQuality::Original => "PresetPassthrough",
        VideoQuality::Full => "PresetHighestQuality",
        VideoQuality::P1080 => "Preset1920x1080",
        VideoQuality::P720 => "Preset1280x720",
    }
}

/// Build the `avconvert` argument list for one export.
pub fn export_args(source: &Path, out: &Path, key: &ExportKey) -> Vec<OsString> {
    let preset = export_preset(key.settings.quality);
    let mut args = vec![
        OsString::from("--source"),
        source.as_os_str().to_os_string(),
        OsString::from("--output"),
        out.as_os_str().to_os_string(),
        OsString::from("--preset"),
        OsString::from(preset),
        OsString::from("--start"),
        OsString::from(seconds_arg(key.start)),
        OsString::from("--duration"),
        OsString::from(seconds_arg(key.duration())),
        OsString::from("--replace"),
        OsString::from("--progress"),
    ];
    args.shrink_to_fit();
    args
}

/// Render a duration in seconds without losing a fractional part.
fn seconds_arg(duration: Duration) -> String {
    let seconds = duration.as_secs_f64();
    let mut text = format!("{seconds:.3}");
    while text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.pop();
    }
    if text.is_empty() {
        "0".to_string()
    } else {
        text
    }
}

/// Parse one `avconvert` progress record and return its percentage.
pub fn parse_progress(record: &[u8]) -> Option<f32> {
    let text = std::str::from_utf8(record).ok()?;
    let marker = "progress:";
    let after = &text[text.find(marker)? + marker.len()..];
    let after = after.trim_start();
    let percent_end = after.find('%')?;
    let value: f32 = after[..percent_end].trim().parse().ok()?;
    value.is_finite().then(|| value.clamp(0.0, 100.0))
}

/// Split a raw pipe chunk into `\r` or `\n` terminated records.
///
/// The tool prints progress with a carriage return and no newline, so a record
/// can span reads. The buffer keeps an unfinished record for the next chunk.
fn feed_records(buffer: &mut Vec<u8>, chunk: &[u8]) -> Vec<Vec<u8>> {
    let mut records = Vec::new();
    for &byte in chunk {
        if byte == b'\r' || byte == b'\n' {
            if !buffer.is_empty() {
                records.push(std::mem::take(buffer));
            }
        } else if buffer.len() < MAX_RECORD_BYTES {
            buffer.push(byte);
        } else {
            buffer.clear();
        }
    }
    records
}

/// Export through the system `avconvert` tool.
pub struct MacOsVideoExporter;

impl MacOsVideoExporter {
    /// Build the real exporter.
    pub fn new() -> Self {
        Self
    }
}

impl Default for MacOsVideoExporter {
    fn default() -> Self {
        Self::new()
    }
}

impl VideoExporter for MacOsVideoExporter {
    fn export(
        &self,
        source: &Path,
        out: &Path,
        key: &ExportKey,
        cancel: &AtomicBool,
        progress: &dyn Fn(f32),
    ) -> Result<(), ExportError> {
        let mut child = Command::new(AVCONVERT_PROGRAM)
            .args(export_args(source, out, key))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let output = PartialOutput::new(out.to_path_buf());

        let (progress_tx, progress_rx) = mpsc::channel::<f32>();
        let progress_reader = child
            .stdout
            .take()
            .and_then(|stdout| spawn_progress_reader(stdout, progress_tx));
        let error_text = diagnostic::new_text();
        let error_reader = child.stderr.take().and_then(|stderr| {
            diagnostic::spawn(stderr, Arc::clone(&error_text), ERROR_THREAD_NAME)
        });

        let mut last_report = Instant::now();
        let status = loop {
            if cancel.load(Ordering::Relaxed) {
                let reaped = terminate_child(&mut child);
                finish_readers(reaped, progress_reader, error_reader);
                return Err(ExportError::Cancelled);
            }

            while let Ok(percent) = progress_rx.try_recv() {
                if last_report.elapsed() >= EXPORT_REPORT_INTERVAL {
                    progress(percent);
                    last_report = Instant::now();
                }
            }

            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => std::thread::sleep(EXPORT_POLL_INTERVAL),
                Err(err) => {
                    let reaped = terminate_child(&mut child);
                    finish_readers(reaped, progress_reader, error_reader);
                    return Err(ExportError::Wait(err.to_string()));
                }
            }
        };

        join_reader(progress_reader, PROGRESS_THREAD_NAME);
        join_reader(error_reader, ERROR_THREAD_NAME);
        while let Ok(percent) = progress_rx.try_recv() {
            progress(percent);
        }

        if !status.success() {
            return Err(ExportError::Failed {
                status: status.code(),
                message: error_message(&error_text),
            });
        }

        match std::fs::metadata(out) {
            Ok(metadata) if metadata.is_file() && metadata.len() > 0 => {
                output.keep();
                Ok(())
            }
            _ => Err(ExportError::Empty),
        }
    }
}

/// Stop and reap an exporter child, reporting whether its pipes are closed.
///
/// A child that cannot be killed is not waited for, so cancellation never
/// blocks on a process that refuses to die.
fn terminate_child(child: &mut Child) -> bool {
    match child.kill() {
        Ok(()) => match child.wait() {
            Ok(_) => true,
            Err(err) => {
                tracing::warn!(error = %err, "the exporter process could not be reaped");
                false
            }
        },
        Err(err) => {
            tracing::warn!(error = %err, "the exporter process could not be killed");
            // The process may have exited just before the kill.
            matches!(child.try_wait(), Ok(Some(_)))
        }
    }
}

/// Join the pipe readers only when the child is gone; otherwise detach them.
fn finish_readers(
    reaped: bool,
    progress: Option<std::thread::JoinHandle<()>>,
    errors: Option<std::thread::JoinHandle<()>>,
) {
    if reaped {
        join_reader(progress, PROGRESS_THREAD_NAME);
        join_reader(errors, ERROR_THREAD_NAME);
    } else {
        // A running child keeps both pipes open, so joining here could block.
        drop(progress);
        drop(errors);
    }
}

/// Read `avconvert` progress records until its standard output closes.
fn spawn_progress_reader(
    stdout: std::process::ChildStdout,
    sender: mpsc::Sender<f32>,
) -> Option<std::thread::JoinHandle<()>> {
    std::thread::Builder::new()
        .name(PROGRESS_THREAD_NAME.to_string())
        .spawn(move || {
            let mut reader = std::io::BufReader::new(stdout);
            let mut buffer = [0u8; READ_CHUNK_SIZE];
            let mut record = Vec::new();
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => {
                        for line in feed_records(&mut record, &buffer[..read]) {
                            if let Some(percent) = parse_progress(&line)
                                && sender.send(percent).is_err()
                            {
                                return;
                            }
                        }
                    }
                }
            }
            if let Some(percent) = parse_progress(&record) {
                let _ = sender.send(percent);
            }
        })
        .ok()
}

fn join_reader(reader: Option<std::thread::JoinHandle<()>>, name: &str) {
    if let Some(reader) = reader
        && reader.join().is_err()
    {
        tracing::debug!(thread = name, "an exporter reader panicked");
    }
}

fn error_message(text: &diagnostic::DiagnosticText) -> String {
    let message = diagnostic::text(text).trim().to_string();
    if message.is_empty() {
        "the exporter printed no diagnostics".to_string()
    } else {
        message
    }
}

/// Removes a partly written export unless it is marked complete.
struct PartialOutput {
    path: PathBuf,
    keep: bool,
}

impl PartialOutput {
    fn new(path: PathBuf) -> Self {
        Self { path, keep: false }
    }

    fn keep(mut self) {
        self.keep = true;
    }
}

impl Drop for PartialOutput {
    fn drop(&mut self) {
        if self.keep {
            return;
        }
        if let Err(err) = std::fs::remove_file(&self.path)
            && err.kind() != std::io::ErrorKind::NotFound
        {
            tracing::debug!(
                error = %err,
                path = %self.path.display(),
                "a partial export could not be removed"
            );
        }
    }
}

#[cfg(test)]
#[path = "export_tests.rs"]
mod tests;
