/// Resolves the running build's bundle and version.
pub mod app_bundle;
/// Selects a release from a feed.
pub mod feed;
/// Shared HTTP client, timeout mapping, and status check.
pub(crate) mod http;
/// Downloads, verifies, and hands off an update.
pub mod install;
/// Version parsing, ordering, and nightly allocation.
pub mod version;

pub use app_bundle::{
    PlistReader, RunningBuild, SystemPlistReader, app_bundle_root, discover_running_build,
    effective_channel, running_version, updates_enabled,
};
pub use feed::{GitHubReleaseFeed, Release, ReleaseAsset, ReleaseFeed, select_release};
pub use install::{
    Installer, PreparedUpdate, RelaunchLauncher, SystemInstaller, SystemRelaunchLauncher,
};
pub use version::{AppVersion, NightlyDate, ReleaseVersion, VersionError};

/// Flag the install helper passes to the relaunched app.
pub const UPDATED_FROM_FLAG: &str = "--updated-from";

/// Reasons an update check, download, or installation could not finish.
#[derive(Debug, Clone, thiserror::Error)]
pub enum UpdateError {
    /// A network request did not complete.
    #[error("the update server could not be reached: {0}")]
    Transport(String),
    /// A network request did not finish before its timeout.
    #[error("the update request timed out")]
    Timeout,
    /// The server answered with an unexpected status.
    #[error("the update server answered with HTTP status {0}")]
    HttpStatus(u16),
    /// The release feed did not have the expected shape.
    #[error("the release feed could not be read: {0}")]
    InvalidFeed(String),
    /// The selected release has no sha256 digest.
    #[error("the update has no sha256 digest")]
    MissingDigest,
    /// The digest is not `sha256:` followed by 64 hex digits.
    #[error("the update digest is not a sha256 value")]
    InvalidDigest,
    /// The downloaded bytes do not match the release digest.
    #[error("the update download does not match its sha256 digest")]
    DigestMismatch,
    /// A file or directory operation failed.
    #[error("the update hit a file error: {0}")]
    Io(String),
    /// An external verification or extraction tool failed.
    #[error("{tool} failed: {detail}")]
    ToolFailed {
        /// Program that failed.
        tool: &'static str,
        /// Captured error output.
        detail: String,
    },
    /// The downloaded bundle is not the expected minisnap app.
    #[error("the downloaded bundle is not valid: {0}")]
    InvalidBundle(String),
    /// The detached install helper could not start.
    #[error("the update helper could not start: {0}")]
    HelperSpawn(String),
}
