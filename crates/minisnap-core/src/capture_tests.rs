use super::*;
use crate::command::CommandOutput;
use image::{Rgba, RgbaImage};
use std::path::Path;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy)]
enum TestBehavior {
    WritePng,
    WriteNothing,
    Fail,
}

type CallLog = Vec<(String, Vec<String>)>;

#[derive(Clone)]
struct TestRunner {
    behavior: TestBehavior,
    calls: Arc<Mutex<CallLog>>,
}

impl TestRunner {
    fn new(behavior: TestBehavior) -> Self {
        Self {
            behavior,
            calls: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn calls(&self) -> CallLog {
        self.calls
            .lock()
            .expect("the call log is available")
            .clone()
    }
}

impl CommandRunner for TestRunner {
    fn run(&self, program: &str, args: &[&str]) -> Result<CommandOutput, std::io::Error> {
        self.calls.lock().expect("the call log is available").push((
            program.to_string(),
            args.iter().map(|arg| arg.to_string()).collect(),
        ));

        match self.behavior {
            TestBehavior::WritePng => {
                let path = args.last().expect("the capture path is the last argument");
                RgbaImage::from_pixel(3, 2, Rgba([1, 2, 3, 255]))
                    .save(path)
                    .expect("the test png is written");
                Ok(CommandOutput {
                    success: true,
                    exit_code: Some(0),
                    stderr: String::new(),
                })
            }
            TestBehavior::WriteNothing => Ok(CommandOutput {
                success: true,
                exit_code: Some(0),
                stderr: String::new(),
            }),
            TestBehavior::Fail => Ok(CommandOutput {
                success: false,
                exit_code: Some(1),
                stderr: "  screen recording denied\n".to_string(),
            }),
        }
    }
}

fn unique_temp_path(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "minisnap-capture-test-{label}-{}.png",
        std::process::id()
    ))
}

#[test]
fn test_temp_file_guard_deletes_file_on_drop_and_unwind() {
    let normal_path = unique_temp_path("drop");
    std::fs::write(&normal_path, b"data").expect("the temp file is written");
    {
        let guard = TempFileGuard::new(normal_path.clone());
        assert_eq!(guard.path(), normal_path.as_path());
        assert!(normal_path.exists());
    }
    assert!(!normal_path.exists());

    let panic_path = unique_temp_path("unwind");
    std::fs::write(&panic_path, b"data").expect("the temp file is written");
    let result = std::panic::catch_unwind(|| {
        let _guard = TempFileGuard::new(panic_path.clone());
        panic!("simulated capture failure");
    });
    assert!(result.is_err());
    assert!(!panic_path.exists());
}

#[test]
fn test_movie_guard_removes_output() {
    let guard = TempFileGuard::new_unique(FileExtension::Mov);
    let path = guard.path().to_path_buf();
    assert!(
        path.to_string_lossy().ends_with(".mov"),
        "a movie temp file needs the movie suffix: {}",
        path.display()
    );
    assert_ne!(path, TempFileGuard::new_unique(FileExtension::Mov).path());

    std::fs::write(&path, b"movie").expect("the temp movie is written");
    drop(guard);
    assert!(!path.exists(), "the movie must be deleted with its guard");
}

#[test]
fn test_capture_area_returns_permission_denied_when_preflight_fails() {
    let runner = TestRunner::new(TestBehavior::WritePng);
    let backend = MacOsCaptureBackend::with_deps(runner.clone(), || false, || false);

    let result = backend.capture_area();

    assert!(matches!(result, Err(CaptureError::PermissionDenied)));
    assert!(runner.calls().is_empty());
    assert!(!backend.has_permission());
}

#[test]
fn test_capture_area_returns_cancelled_when_screencapture_writes_no_file() {
    let runner = TestRunner::new(TestBehavior::WriteNothing);
    let backend = MacOsCaptureBackend::with_deps(runner.clone(), || true, || true);

    let outcome = backend.capture_area().expect("capture succeeds");

    assert!(matches!(outcome, CaptureOutcome::Cancelled));
    let calls = runner.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "/usr/sbin/screencapture");
    assert_eq!(&calls[0].1[..4], ["-i", "-x", "-t", "png"]);
    let temp_path = calls[0].1.last().expect("a temp path is passed");
    assert!(!Path::new(temp_path).exists());
}

#[test]
fn test_capture_area_decodes_png_and_removes_temp_file() {
    let runner = TestRunner::new(TestBehavior::WritePng);
    let backend = MacOsCaptureBackend::with_deps(runner.clone(), || true, || true);

    let outcome = backend.capture_area().expect("capture succeeds");

    match outcome {
        CaptureOutcome::Captured(image) => {
            assert_eq!(image.dimensions(), (3, 2));
            assert_eq!(image.get_pixel(0, 0).0, [1, 2, 3, 255]);
        }
        CaptureOutcome::Cancelled => panic!("expected a captured image"),
    }

    let calls = runner.calls();
    let temp_path = calls[0].1.last().expect("a temp path is passed");
    assert!(!Path::new(temp_path).exists());
}

#[test]
fn test_capture_fullscreen_passes_expected_flags_and_decodes_png() {
    let runner = TestRunner::new(TestBehavior::WritePng);
    let backend = MacOsCaptureBackend::with_deps(runner.clone(), || true, || true);

    let outcome = backend
        .capture_fullscreen()
        .expect("fullscreen capture succeeds");

    let calls = runner.calls();
    assert_eq!(calls[0].0, "/usr/sbin/screencapture");
    let args = &calls[0].1;
    assert_eq!(&args[..4], ["-x", "-m", "-t", "png"]);

    match outcome {
        CaptureOutcome::Captured(image) => assert_eq!(image.dimensions(), (3, 2)),
        CaptureOutcome::Cancelled => panic!("expected a captured image"),
    }

    let temp_path = args.last().expect("a temp path is passed");
    assert!(!Path::new(temp_path).exists());
}

#[test]
fn test_capture_returns_command_failed_and_cleans_temp_file_on_nonzero_exit() {
    let runner = TestRunner::new(TestBehavior::Fail);
    let backend = MacOsCaptureBackend::with_deps(runner.clone(), || true, || true);

    let result = backend.capture_area();

    match result {
        Err(CaptureError::CommandFailed { status, stderr }) => {
            assert_eq!(status, Some(1));
            assert_eq!(stderr, "screen recording denied");
        }
        other => panic!("expected a command failure, got {other:?}"),
    }

    let calls = runner.calls();
    let temp_path = calls[0].1.last().expect("a temp path is passed");
    assert!(!Path::new(temp_path).exists());
}

#[test]
fn test_request_permission_returns_injected_result_without_preflight() {
    let runner = TestRunner::new(TestBehavior::WriteNothing);
    let backend = MacOsCaptureBackend::with_deps(runner.clone(), || false, || true);

    assert!(
        backend.request_permission(),
        "the request returns the injected request result"
    );
    assert!(
        !backend.has_permission(),
        "the request must not change the independent preflight result"
    );
    assert!(
        runner.calls().is_empty(),
        "requesting access must not run a capture"
    );

    let backend = MacOsCaptureBackend::with_deps(runner, || true, || false);
    assert!(
        !backend.request_permission(),
        "a denied request is returned as false"
    );
    assert!(backend.has_permission());
}
