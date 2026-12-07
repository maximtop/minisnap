use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::config::UpdateChannel;
use crate::update::UpdateError;
use crate::update::version::AppVersion;

/// Plist key that holds the short version string.
pub const SHORT_VERSION_KEY: &str = "CFBundleShortVersionString";

/// Plist key that holds the bundle identifier.
pub const BUNDLE_ID_KEY: &str = "CFBundleIdentifier";

/// Program that reads plist values.
const PLUTIL_PROGRAM: &str = "/usr/bin/plutil";

/// Reads one top-level string from an `Info.plist`.
pub trait PlistReader: Send + Sync {
    /// Read `key` from `plist` as a raw string.
    fn read(&self, plist: &Path, key: &str) -> Result<String, UpdateError>;
}

/// Reads plist values through `/usr/bin/plutil`.
pub struct SystemPlistReader;

impl PlistReader for SystemPlistReader {
    fn read(&self, plist: &Path, key: &str) -> Result<String, UpdateError> {
        let output = Command::new(PLUTIL_PROGRAM)
            .args(["-extract", key, "raw", "-o", "-"])
            .arg(plist)
            .output()
            .map_err(|err| UpdateError::ToolFailed {
                tool: "plutil",
                detail: err.to_string(),
            })?;

        if !output.status.success() {
            return Err(UpdateError::ToolFailed {
                tool: "plutil",
                detail: String::from_utf8_lossy(&output.stderr).trim().to_string(),
            });
        }

        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }
}

/// The running build as the updater sees it.
#[derive(Debug, Clone)]
pub struct RunningBuild {
    /// Version stamped into the bundle, or the crate version when unbundled.
    pub version: AppVersion,
    /// Root of the `.app` containing the executable; `None` for `cargo run`.
    pub root: Option<PathBuf>,
    /// Whether this build may replace itself in place.
    pub updates_enabled: bool,
}

/// Root of the `.app` containing `executable`, or `None` outside a bundle.
///
/// Walks the executable's ancestors and returns the first directory with an
/// `.app` extension that holds `Contents/Info.plist`. It never assumes
/// `/Applications`, so a bundle built into `target/bundle` also resolves.
pub fn app_bundle_root(executable: &Path) -> Option<PathBuf> {
    executable
        .ancestors()
        .skip(1)
        .find(|ancestor| {
            ancestor
                .extension()
                .is_some_and(|extension| extension == "app")
                && ancestor.join("Contents/Info.plist").is_file()
        })
        .map(Path::to_path_buf)
}

/// Read the version of the running build.
///
/// A bundled build reads `CFBundleShortVersionString` from its own plist. An
/// unbundled build (`cargo run`, `cargo test`) falls back to `fallback`.
pub fn running_version(
    root: Option<&Path>,
    fallback: &str,
    reader: &impl PlistReader,
) -> Result<AppVersion, UpdateError> {
    let source = match root {
        Some(root) => {
            let plist = root.join("Contents/Info.plist");
            reader.read(&plist, SHORT_VERSION_KEY)?
        }
        None => fallback.to_string(),
    };

    AppVersion::parse(&source).map_err(|err| UpdateError::InvalidBundle(err.to_string()))
}

/// Channel to use: an explicit configuration value wins, otherwise the build
/// decides.
pub fn effective_channel(configured: Option<UpdateChannel>, current: &AppVersion) -> UpdateChannel {
    match configured {
        Some(channel) => channel,
        None if current.is_nightly() => UpdateChannel::Nightly,
        None => UpdateChannel::Stable,
    }
}

/// Whether a build may replace its own bundle.
///
/// Requires a real `.app` bundle and a writable parent directory, checked by
/// creating and removing a private directory beside the app.
pub fn updates_enabled(root: Option<&Path>) -> bool {
    let Some(root) = root else {
        return false;
    };
    if !root.is_dir() {
        return false;
    }
    let Some(parent) = root.parent() else {
        return false;
    };

    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let probe = parent.join(format!(
        ".minisnap-write-test-{}-{sequence}",
        std::process::id()
    ));
    match std::fs::create_dir(&probe) {
        Ok(()) => std::fs::remove_dir(&probe).is_ok(),
        Err(_) => false,
    }
}

/// Resolve the running build and whether it may install updates.
pub fn discover_running_build(
    executable: &Path,
    fallback: &str,
    reader: &impl PlistReader,
) -> Result<RunningBuild, UpdateError> {
    let root = app_bundle_root(executable);
    let version = running_version(root.as_deref(), fallback, reader)?;
    let enabled = updates_enabled(root.as_deref());

    Ok(RunningBuild {
        version,
        root,
        updates_enabled: enabled,
    })
}

#[cfg(test)]
#[path = "app_bundle_tests.rs"]
mod tests;
