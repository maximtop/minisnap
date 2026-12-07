use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use image::RgbaImage;

use crate::command::{CommandRunner, SystemCommandRunner};
use crate::filename::FileExtension;

const SCREENCAPTURE_PROGRAM: &str = "/usr/sbin/screencapture";
const AREA_CAPTURE_FLAGS: &[&str] = &["-i", "-x", "-t", "png"];
const FULLSCREEN_CAPTURE_FLAGS: &[&str] = &["-x", "-m", "-t", "png"];

/// Result of an attempted screen capture.
#[derive(Debug)]
pub enum CaptureOutcome {
    Captured(RgbaImage),
    Cancelled,
}

/// Reasons a screen capture could not produce an image.
#[derive(Debug, thiserror::Error)]
pub enum CaptureError {
    #[error("screen recording permission is not granted")]
    PermissionDenied,
    #[error("screencapture failed with status {status:?}: {stderr}")]
    CommandFailed { status: Option<i32>, stderr: String },
    #[error("screen capture io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("screen capture image could not be decoded: {0}")]
    ImageDecode(String),
}

/// Capture the screen and report whether screen recording is allowed.
pub trait CaptureBackend: Send + Sync {
    fn capture_area(&self) -> Result<CaptureOutcome, CaptureError>;
    fn capture_fullscreen(&self) -> Result<CaptureOutcome, CaptureError>;
    fn has_permission(&self) -> bool;
    /// Ask macOS for Screen Recording access and report whether it is granted.
    fn request_permission(&self) -> bool;
}

/// Deletes a temporary file when it leaves scope.
#[derive(Debug)]
pub struct TempFileGuard {
    path: PathBuf,
}

impl TempFileGuard {
    /// Guard the file at `path`, which need not exist yet.
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// Build a path for a temporary file that does not exist on disk yet.
    pub fn new_unique(ext: FileExtension) -> Self {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);

        let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default();
        let name = format!(
            "minisnap-temp-{}-{nanos}-{sequence}.{}",
            std::process::id(),
            ext.as_str()
        );
        Self::new(std::env::temp_dir().join(name))
    }

    /// Path of the guarded file.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        // Cleanup is best effort: a capture that already deleted its file is expected,
        // and a failed delete must not abort unwinding.
        if let Err(err) = std::fs::remove_file(&self.path)
            && err.kind() != std::io::ErrorKind::NotFound
        {
            tracing::debug!(error = %err, "temporary file was not deleted");
        }
    }
}

#[cfg(target_os = "macos")]
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
}

fn system_permission_check() -> bool {
    #[cfg(target_os = "macos")]
    {
        // SAFETY: the preflight query takes no arguments and only reports TCC state.
        unsafe { CGPreflightScreenCaptureAccess() }
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

fn system_permission_request() -> bool {
    #[cfg(target_os = "macos")]
    {
        // SAFETY: the request takes no arguments and only asks macOS for TCC access.
        unsafe { CGRequestScreenCaptureAccess() }
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

type PermissionCheck = dyn Fn() -> bool + Send + Sync;

/// Screen capture on macOS through `/usr/sbin/screencapture`.
pub struct MacOsCaptureBackend {
    runner: Box<dyn CommandRunner>,
    permission_check: Box<PermissionCheck>,
    permission_request: Box<PermissionCheck>,
}

impl MacOsCaptureBackend {
    /// Build a backend that runs `screencapture` and checks the system Screen
    /// Recording permission.
    pub fn new() -> Self {
        Self {
            runner: Box::new(SystemCommandRunner),
            permission_check: Box::new(system_permission_check),
            permission_request: Box::new(system_permission_request),
        }
    }

    /// Build a backend with injected dependencies for headless tests.
    #[cfg(any(test, feature = "test-util"))]
    pub fn with_deps(
        runner: impl CommandRunner + 'static,
        permission_check: impl Fn() -> bool + Send + Sync + 'static,
        permission_request: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            runner: Box::new(runner),
            permission_check: Box::new(permission_check),
            permission_request: Box::new(permission_request),
        }
    }

    fn run_capture(&self, flags: &[&str]) -> Result<CaptureOutcome, CaptureError> {
        if !self.has_permission() {
            return Err(CaptureError::PermissionDenied);
        }

        let temp_file = TempFileGuard::new_unique(FileExtension::Png);
        let temp_path = temp_file.path().to_string_lossy().into_owned();

        let mut args: Vec<&str> = flags.to_vec();
        args.push(&temp_path);

        let output = self.runner.run(SCREENCAPTURE_PROGRAM, &args)?;
        if !output.success {
            return Err(CaptureError::CommandFailed {
                status: output.exit_code,
                stderr: output.stderr.trim().to_string(),
            });
        }

        if !temp_file.path().exists() {
            return Ok(CaptureOutcome::Cancelled);
        }

        let decoded = image::open(temp_file.path())
            .map_err(|err| CaptureError::ImageDecode(err.to_string()))?;
        Ok(CaptureOutcome::Captured(decoded.to_rgba8()))
    }
}

impl Default for MacOsCaptureBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl CaptureBackend for MacOsCaptureBackend {
    fn capture_area(&self) -> Result<CaptureOutcome, CaptureError> {
        self.run_capture(AREA_CAPTURE_FLAGS)
    }

    fn capture_fullscreen(&self) -> Result<CaptureOutcome, CaptureError> {
        self.run_capture(FULLSCREEN_CAPTURE_FLAGS)
    }

    fn has_permission(&self) -> bool {
        (self.permission_check)()
    }

    fn request_permission(&self) -> bool {
        (self.permission_request)()
    }
}

#[cfg(test)]
#[path = "capture_tests.rs"]
mod tests;
