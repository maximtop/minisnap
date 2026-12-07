use super::*;
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn success_status() -> ExitStatus {
    ExitStatus::from_raw(0)
}

fn failure_status(code: i32) -> ExitStatus {
    ExitStatus::from_raw(code << 8)
}

struct FakeClock {
    now: Instant,
    sleeps: usize,
}

impl FakeClock {
    fn new() -> Self {
        Self {
            now: Instant::now(),
            sleeps: 0,
        }
    }
}

impl RecordingClock for FakeClock {
    fn now(&self) -> Instant {
        self.now
    }

    fn sleep(&mut self, duration: Duration) {
        self.now += duration;
        self.sleeps += 1;
    }
}

#[derive(Default)]
struct FakeProcess {
    calls: Arc<Mutex<Vec<&'static str>>>,
    exit_status: Option<ExitStatus>,
    exit_on_signal: bool,
    signal_error: Option<String>,
    exit_after_signal_error: bool,
    signal_sent: bool,
    signal_failed: bool,
}

impl FakeProcess {
    fn calls(&self) -> Arc<Mutex<Vec<&'static str>>> {
        Arc::clone(&self.calls)
    }
}

impl ChildProcess for FakeProcess {
    fn id(&self) -> u32 {
        4242
    }

    fn try_wait(&mut self) -> std::io::Result<Option<ExitStatus>> {
        self.calls
            .lock()
            .expect("the call log is available")
            .push("try_wait");
        if let Some(status) = self.exit_status.take() {
            return Ok(Some(status));
        }
        if self.signal_sent && self.exit_on_signal {
            return Ok(Some(success_status()));
        }
        if self.signal_failed && self.exit_after_signal_error {
            self.exit_after_signal_error = false;
            return Ok(Some(success_status()));
        }
        Ok(None)
    }

    fn signal_interrupt(&mut self) -> Result<(), String> {
        self.calls
            .lock()
            .expect("the call log is available")
            .push("signal");
        if let Some(error) = &self.signal_error {
            self.signal_failed = true;
            return Err(error.clone());
        }
        self.signal_sent = true;
        Ok(())
    }

    fn kill(&mut self) -> std::io::Result<()> {
        self.calls
            .lock()
            .expect("the call log is available")
            .push("kill");
        Ok(())
    }

    fn wait(&mut self) -> std::io::Result<ExitStatus> {
        self.calls
            .lock()
            .expect("the call log is available")
            .push("wait");
        Ok(success_status())
    }
}

fn active(process: FakeProcess) -> MacOsActiveRecording {
    MacOsActiveRecording::new(
        Box::new(process),
        Box::new(FakeClock::new()),
        DiagnosticDrain::empty(),
    )
}

#[test]
fn test_area_args_use_signed_global_points() {
    let args = recording_args(
        RecordTarget::Area(ScreenRect {
            x: -100,
            y: 50,
            width: 640,
            height: 360,
        }),
        Path::new("/tmp/clip.mov"),
    );

    assert_eq!(
        args,
        [
            OsString::from("-v"),
            OsString::from("-x"),
            OsString::from("-R"),
            OsString::from("-100,50,640,360"),
            OsString::from("/tmp/clip.mov"),
        ]
    );
}

#[test]
fn test_main_display_args_use_display_one() {
    let args = recording_args(RecordTarget::MainDisplay, Path::new("/tmp/clip.mov"));

    assert_eq!(
        args,
        [
            OsString::from("-v"),
            OsString::from("-x"),
            OsString::from("-D"),
            OsString::from("1"),
            OsString::from("/tmp/clip.mov"),
        ]
    );
}

#[test]
fn test_recording_args_preserve_a_non_utf8_path() {
    use std::os::unix::ffi::OsStrExt;

    let raw = PathBuf::from(std::ffi::OsStr::from_bytes(b"/tmp/clip-\xff.mov"));
    let args = recording_args(RecordTarget::MainDisplay, &raw);

    assert_eq!(args.last().map(OsString::as_os_str), Some(raw.as_os_str()));
}

#[test]
fn test_spontaneous_exit_is_reported_once() {
    let process = FakeProcess {
        exit_status: Some(failure_status(1)),
        ..FakeProcess::default()
    };
    let calls = process.calls();
    let mut recording = active(process);

    let first = recording.try_exit().expect("the exit is readable");
    let second = recording.try_exit().expect("the settled exit is readable");

    assert_eq!(first, Some(RecordingExit::Natural { status: Some(1) }));
    assert_eq!(second, first, "a terminal result must not change");
    assert_eq!(
        calls
            .lock()
            .expect("the call log is available")
            .iter()
            .filter(|call| **call == "try_wait")
            .count(),
        1,
        "a settled recording must not reap the child again"
    );
}

#[test]
fn test_stop_racing_exit_reports_natural_once() {
    let process = FakeProcess {
        exit_status: Some(success_status()),
        ..FakeProcess::default()
    };
    let calls = process.calls();
    let mut recording = active(process);

    let first = recording.stop().expect("stopping reports the exit");
    let second = recording
        .stop()
        .expect("a second stop reports the same exit");
    let third = recording.try_exit().expect("the settled exit is readable");

    assert_eq!(first, RecordingExit::Natural { status: Some(0) });
    assert_eq!(second, first);
    assert_eq!(third, Some(first));
    let calls = calls.lock().expect("the call log is available");
    assert!(
        !calls.contains(&"signal"),
        "an already exited process must not be signalled: {calls:?}"
    );
    assert!(
        !calls.contains(&"wait"),
        "an already reaped process must not be waited for again: {calls:?}"
    );
}

#[test]
fn test_stop_after_signal_reports_stopped() {
    let process = FakeProcess {
        exit_on_signal: true,
        ..FakeProcess::default()
    };
    let calls = process.calls();
    let mut recording = active(process);

    let exit = recording.stop().expect("the interrupt stops the recording");

    assert_eq!(exit, RecordingExit::Stopped);
    let calls = calls.lock().expect("the call log is available");
    assert_eq!(
        calls.iter().filter(|call| **call == "signal").count(),
        1,
        "the child is interrupted exactly once: {calls:?}"
    );
    assert!(
        !calls.contains(&"kill"),
        "a child that stops on SIGINT is not killed: {calls:?}"
    );
}

#[test]
fn test_stop_timeout_kills_and_reaps() {
    let process = FakeProcess::default();
    let calls = process.calls();
    let mut recording = active(process);

    let exit = recording.stop().expect("the timeout falls back to a kill");

    assert_eq!(exit, RecordingExit::Forced);
    let calls = calls.lock().expect("the call log is available");
    assert_eq!(
        calls.iter().filter(|call| **call == "signal").count(),
        1,
        "the child is interrupted before the kill: {calls:?}"
    );
    assert_eq!(
        calls.iter().filter(|call| **call == "kill").count(),
        1,
        "the child is killed once: {calls:?}"
    );
    assert_eq!(
        calls.iter().filter(|call| **call == "wait").count(),
        1,
        "the killed child is reaped: {calls:?}"
    );
}

#[test]
fn test_signal_race_after_error_reports_natural_exit() {
    let process = FakeProcess {
        signal_error: Some("no such process".to_string()),
        exit_after_signal_error: true,
        ..FakeProcess::default()
    };
    let calls = process.calls();
    let mut recording = active(process);

    let exit = recording
        .stop()
        .expect("an exit observed after a failed signal is natural");

    assert_eq!(exit, RecordingExit::Natural { status: Some(0) });
    let calls = calls.lock().expect("the call log is available");
    assert!(
        !calls.contains(&"kill"),
        "a process that already exited is not killed: {calls:?}"
    );
}

#[test]
fn test_signal_failure_returns_an_error_when_the_process_still_runs() {
    let process = FakeProcess {
        signal_error: Some("not permitted".to_string()),
        ..FakeProcess::default()
    };
    let mut recording = active(process);

    let error = recording
        .stop()
        .expect_err("a failed signal leaves the process running");

    assert!(
        matches!(error, RecordingError::Signal(ref message) if message == "not permitted"),
        "the signal error reaches the caller: {error:?}"
    );
}

#[test]
fn test_recording_output_rejects_missing_and_empty_files() {
    let dir = std::env::temp_dir().join(format!(
        "minisnap-recording-output-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default()
    ));
    std::fs::create_dir_all(&dir).expect("the test directory is created");
    let missing = dir.join("missing.mov");
    let empty = dir.join("empty.mov");
    let movie = dir.join("movie.mov");
    std::fs::write(&empty, b"").expect("the empty file is written");
    std::fs::write(&movie, b"movie").expect("the movie is written");

    assert!(!recording_output_is_usable(&missing));
    assert!(!recording_output_is_usable(&empty));
    assert!(recording_output_is_usable(&movie));

    let _ = std::fs::remove_dir_all(&dir);
}
