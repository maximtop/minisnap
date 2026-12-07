use std::ffi::OsString;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::command::{CommandRunner, SystemCommandRunner};
use crate::config::BUNDLE_ID;
use crate::update::app_bundle::{BUNDLE_ID_KEY, PlistReader, SHORT_VERSION_KEY, SystemPlistReader};
use crate::update::feed::Release;
use crate::update::version::AppVersion;
use crate::update::{UPDATED_FROM_FLAG, UpdateError};

/// Team identifier the downloaded app must be signed by.
pub const SIGNING_TEAM_ID: &str = "WF967PV46P";

/// Longest a bundle download may take.
pub const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// Prefix of every directory the updater creates.
const UPDATE_DIR_PREFIX: &str = ".minisnap-update";

/// Name of the bundle inside the release zip.
const STAGED_BUNDLE_NAME: &str = "minisnap.app";

/// Program that unpacks the release zip.
const DITTO_PROGRAM: &str = "/usr/bin/ditto";

/// Program that verifies the code signature.
const CODESIGN_PROGRAM: &str = "/usr/bin/codesign";

/// Program that checks notarization.
const SPCTL_PROGRAM: &str = "/usr/sbin/spctl";

/// Program that runs the detached install helper.
const SHELL_PROGRAM: &str = "/bin/sh";

/// Program that checks whether a pid is still alive.
const KILL_PROGRAM: &str = "/bin/kill";

/// Log the detached helper appends to, under `$HOME`.
const HELPER_LOG_PATH: &str = "Library/Logs/minisnap/update-helper.log";

/// `$0` value of the detached helper.
const HELPER_NAME: &str = "minisnap-update";

/// Third argument that tells the helper to relaunch instead of swapping.
const RELAUNCH_FLAG: &str = "--relaunch";

/// Prefix of a sha256 digest.
const SHA256_PREFIX: &str = "sha256:";

/// Hex digits in a sha256 digest.
const SHA256_HEX_LENGTH: usize = 64;

/// A private directory removed on drop unless it is handed to the helper.
#[derive(Debug)]
struct StagingDir {
    path: PathBuf,
    keep: bool,
}

impl StagingDir {
    /// Create a unique private directory inside `parent`.
    fn create(parent: &Path, label: &str) -> Result<Self, UpdateError> {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);

        let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default();
        let name = format!(
            "{UPDATE_DIR_PREFIX}-{label}-{}-{nanos}-{sequence}",
            std::process::id()
        );
        let path = parent.join(name);
        std::fs::create_dir(&path).map_err(|err| UpdateError::Io(err.to_string()))?;

        Ok(Self { path, keep: false })
    }

    fn path(&self) -> &Path {
        &self.path
    }

    /// Leave the directory for the install helper to remove.
    fn disarm(&mut self) {
        self.keep = true;
    }
}

impl Drop for StagingDir {
    fn drop(&mut self) {
        if self.keep {
            return;
        }
        if let Err(err) = std::fs::remove_dir_all(&self.path)
            && err.kind() != std::io::ErrorKind::NotFound
        {
            tracing::debug!(error = %err, path = %self.path.display(), "an update staging directory was not removed");
        }
    }
}

/// Whether a pid is still running.
pub fn pid_is_alive(pid: u32) -> bool {
    Command::new(KILL_PROGRAM)
        .args(["-0", &pid.to_string()])
        .status()
        .is_ok_and(|status| status.success())
}

/// Remove updater staging directories whose process is gone.
///
/// A directory that still holds `previous-minisnap.app` is a rollback backup
/// and is never removed automatically.
pub fn sweep_stale_staging(parent: &Path, is_alive: impl Fn(u32) -> bool) {
    let entries = match std::fs::read_dir(parent) {
        Ok(entries) => entries,
        Err(err) => {
            tracing::warn!(
                error = %err,
                path = %parent.display(),
                "the update staging directory sweep could not read the app folder"
            );
            return;
        }
    };

    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(err) => {
                tracing::warn!(error = %err, "an update staging entry could not be read");
                continue;
            }
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(pid) = staging_pid(&name) else {
            continue;
        };
        if is_alive(pid) {
            continue;
        }
        let path = entry.path();
        if !path.is_dir() || path.join("previous-minisnap.app").exists() {
            continue;
        }
        match std::fs::remove_dir_all(&path) {
            Ok(()) => {
                tracing::info!(path = %path.display(), "removed a stale update staging directory")
            }
            Err(err) => tracing::warn!(
                error = %err,
                path = %path.display(),
                "a stale update staging directory could not be removed"
            ),
        }
    }
}

/// Extract the pid embedded in a staging directory name.
fn staging_pid(name: &str) -> Option<u32> {
    let rest = name.strip_prefix(UPDATE_DIR_PREFIX)?.strip_prefix('-')?;
    let mut parts = rest.rsplitn(4, '-');
    let _sequence = parts.next()?;
    let _nanos = parts.next()?;
    let pid = parts.next()?.parse().ok()?;
    let _label = parts.next()?;
    Some(pid)
}

/// A downloaded, verified update waiting for the app to exit.
#[derive(Debug)]
pub struct PreparedUpdate {
    destination: PathBuf,
    staged_app: PathBuf,
    staging: StagingDir,
}

impl PreparedUpdate {
    /// Path of the installed app this update replaces.
    pub fn destination(&self) -> &Path {
        &self.destination
    }

    /// Path of the verified app inside the staging directory.
    pub fn staged_app(&self) -> &Path {
        &self.staged_app
    }

    /// Create a prepared update from an app staged for a test, without
    /// verifying it.
    ///
    /// `stage_dir` is removed when this update leaves scope unless it is
    /// handed to the install helper.
    #[cfg(any(test, feature = "test-util"))]
    pub fn from_staged(destination: PathBuf, staged_app: PathBuf, stage_dir: PathBuf) -> Self {
        Self {
            destination,
            staged_app,
            staging: StagingDir {
                path: stage_dir,
                keep: false,
            },
        }
    }

    fn stage_dir(&self) -> &Path {
        self.staging.path()
    }

    /// Stop owning the staging directory; the install helper now owns it.
    ///
    /// The path is disarmed instead of dropped, because dropping the guard
    /// would delete the staged app before the detached helper could move it.
    fn hand_off(&mut self) {
        self.staging.disarm();
    }
}

/// Downloads, verifies, and hands off an update.
pub trait Installer: Send + Sync {
    /// Download and verify `release` for the app at `app`.
    fn prepare(
        &self,
        release: &Release,
        app: &Path,
    ) -> impl Future<Output = Result<PreparedUpdate, UpdateError>> + Send;

    /// Start the detached helper that swaps the bundle after this process exits.
    fn launch_helper(
        &self,
        update: PreparedUpdate,
        pid: u32,
        old: &AppVersion,
    ) -> Result<(), UpdateError>;
}

/// Installer backed by `ditto`, `codesign`, and `spctl`.
pub struct SystemInstaller {
    runner: Arc<dyn CommandRunner>,
    plist: Arc<dyn PlistReader>,
    download_timeout: Duration,
}

impl SystemInstaller {
    /// Build the installer with the system tools.
    pub fn new() -> Self {
        Self {
            runner: Arc::new(SystemCommandRunner),
            plist: Arc::new(SystemPlistReader),
            download_timeout: DOWNLOAD_TIMEOUT,
        }
    }

    /// Build an installer with injected tools and a custom timeout for tests.
    #[cfg(any(test, feature = "test-util"))]
    pub fn with_deps(
        runner: Arc<dyn CommandRunner>,
        plist: Arc<dyn PlistReader>,
        download_timeout: Duration,
    ) -> Self {
        Self {
            runner,
            plist,
            download_timeout,
        }
    }
}

impl Default for SystemInstaller {
    fn default() -> Self {
        Self::new()
    }
}

impl Installer for SystemInstaller {
    fn prepare(
        &self,
        release: &Release,
        app: &Path,
    ) -> impl Future<Output = Result<PreparedUpdate, UpdateError>> + Send {
        let release = release.clone();
        let app = app.to_path_buf();
        let runner = Arc::clone(&self.runner);
        let plist = Arc::clone(&self.plist);
        let timeout = self.download_timeout;

        async move {
            let expected = parse_sha256(release.asset.digest.as_deref())?;
            let bytes = download(&release.asset.url, timeout).await?;
            let actual = Sha256::digest(bytes.as_ref());
            if actual.as_slice() != expected.as_slice() {
                return Err(UpdateError::DigestMismatch);
            }

            tokio::task::spawn_blocking(move || {
                stage_and_verify(
                    runner.as_ref(),
                    plist.as_ref(),
                    &release,
                    bytes.as_ref(),
                    &app,
                )
            })
            .await
            .map_err(|err| UpdateError::Io(format!("the update staging task stopped: {err}")))?
        }
    }

    fn launch_helper(
        &self,
        update: PreparedUpdate,
        pid: u32,
        old: &AppVersion,
    ) -> Result<(), UpdateError> {
        let installed = update.destination().to_path_buf();
        let staged = update.staged_app().to_path_buf();
        let stage = update.stage_dir().to_path_buf();
        let old_version = old.short_version();
        let (program, args) = update_command(pid, &installed, &staged, &stage, &old_version);

        finish_spawn(update, spawn_helper(program, &args))
    }
}

/// Build the common arguments of the detached helper.
///
/// The script receives its own name as `$0`, the pid as `$1`, and the bundle
/// path as `$2`. Native path bytes are preserved, so a bundle path with spaces
/// stays one argument.
fn helper_command(pid: u32, bundle: &Path) -> (&'static str, Vec<OsString>) {
    let args = vec![
        OsString::from("-c"),
        OsString::from(INSTALL_HELPER),
        OsString::from(HELPER_NAME),
        OsString::from(pid.to_string()),
        bundle.as_os_str().to_os_string(),
    ];
    (SHELL_PROGRAM, args)
}

/// Build the detached command that reopens the bundle after the app exits.
fn relaunch_command(pid: u32, bundle: &Path) -> (&'static str, Vec<OsString>) {
    let (program, mut args) = helper_command(pid, bundle);
    args.push(OsString::from(RELAUNCH_FLAG));
    (program, args)
}

/// Build the detached command that swaps the bundle and reopens it.
fn update_command(
    pid: u32,
    installed: &Path,
    staged: &Path,
    stage: &Path,
    old_version: &str,
) -> (&'static str, Vec<OsString>) {
    let (program, mut args) = helper_command(pid, installed);
    args.push(staged.as_os_str().to_os_string());
    args.push(stage.as_os_str().to_os_string());
    args.push(OsString::from(old_version));
    args.push(OsString::from(UPDATED_FROM_FLAG));
    (program, args)
}

/// Start the detached helper with its output kept out of the app.
fn spawn_helper(program: &str, args: &[OsString]) -> std::io::Result<()> {
    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(open_helper_log())
        .spawn()
        .map(|_child| ())
}

/// Starts the detached helper that reopens the bundle after this process exits.
///
/// The updater and the Screen Recording onboarding share the script; only the
/// updater passes the staging and version arguments, and the relaunch mode is
/// selected by the `--relaunch` argument.
pub trait RelaunchLauncher: Send + Sync {
    /// Launch the helper for `pid` and the bundle at `bundle`.
    fn launch(&self, pid: u32, bundle: &Path) -> std::io::Result<()>;
}

/// Launcher backed by the detached install helper's relaunch mode.
pub struct SystemRelaunchLauncher;

impl RelaunchLauncher for SystemRelaunchLauncher {
    fn launch(&self, pid: u32, bundle: &Path) -> std::io::Result<()> {
        let (program, args) = relaunch_command(pid, bundle);
        spawn_helper(program, &args)
    }
}

/// Finish the detached spawn: hand the stage off only when the child exists.
fn finish_spawn(
    mut update: PreparedUpdate,
    result: Result<(), std::io::Error>,
) -> Result<(), UpdateError> {
    match result {
        Ok(()) => {
            update.hand_off();
            Ok(())
        }
        Err(err) => Err(UpdateError::HelperSpawn(err.to_string())),
    }
}

/// The single `codesign -R` requirement a downloaded app must satisfy.
pub fn codesign_requirement() -> String {
    format!("anchor apple generic and certificate leaf[subject.OU] = \"{SIGNING_TEAM_ID}\"")
}

/// Open the persistent log the detached helper appends its steps to.
fn open_helper_log() -> Stdio {
    let Some(home) = std::env::var_os("HOME") else {
        tracing::warn!("HOME is unset; the update helper will run without a log file");
        return Stdio::null();
    };
    let path = PathBuf::from(home).join(HELPER_LOG_PATH);
    if let Some(parent) = path.parent()
        && let Err(err) = std::fs::create_dir_all(parent)
    {
        tracing::warn!(
            error = %err,
            path = %parent.display(),
            "the update helper log directory could not be created"
        );
        return Stdio::null();
    }

    match std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        Ok(file) => Stdio::from(file),
        Err(err) => {
            tracing::warn!(
                error = %err,
                path = %path.display(),
                "the update helper log could not be opened"
            );
            Stdio::null()
        }
    }
}

/// Detached shell text that waits for the app to exit, then swaps the bundle
/// or, in its `--relaunch` mode, reopens it.
pub const INSTALL_HELPER: &str = include_str!("../../../../scripts/install-helper.sh");

/// Parse `sha256:<64 hex digits>` into its 32 bytes.
fn parse_sha256(digest: Option<&str>) -> Result<[u8; 32], UpdateError> {
    let Some(value) = digest else {
        return Err(UpdateError::MissingDigest);
    };
    let Some(hex) = value.strip_prefix(SHA256_PREFIX) else {
        return Err(UpdateError::InvalidDigest);
    };
    if hex.len() != SHA256_HEX_LENGTH || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(UpdateError::InvalidDigest);
    }

    let mut bytes = [0u8; 32];
    for (index, pair) in hex.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        let high = nibble(pair[0]).ok_or(UpdateError::InvalidDigest)?;
        let low = nibble(pair[1]).ok_or(UpdateError::InvalidDigest)?;
        bytes[index] = (high << 4) | low;
    }

    Ok(bytes)
}

fn nibble(byte: u8) -> Option<u8> {
    (byte as char).to_digit(16).map(|value| value as u8)
}

async fn download(
    url: &str,
    timeout: Duration,
) -> Result<impl AsRef<[u8]> + Send + 'static, UpdateError> {
    let client = crate::update::http::client(timeout)?;

    let response = client
        .get(url)
        .send()
        .await
        .map_err(|err| crate::update::http::error(err, "the update download failed"))?;

    crate::update::http::check_status(&response)?;

    response
        .bytes()
        .await
        .map_err(|err| crate::update::http::error(err, "the update download failed"))
}

fn stage_and_verify(
    runner: &dyn CommandRunner,
    plist: &dyn PlistReader,
    release: &Release,
    bytes: &[u8],
    app: &Path,
) -> Result<PreparedUpdate, UpdateError> {
    let zip_dir = StagingDir::create(&std::env::temp_dir(), "download")?;
    let zip_path = zip_dir.path().join("update.zip");
    std::fs::write(&zip_path, bytes).map_err(|err| UpdateError::Io(err.to_string()))?;

    let parent = app
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .ok_or_else(|| UpdateError::Io("the installed app has no parent directory".to_string()))?;
    let staging = StagingDir::create(parent, "stage")?;
    let stage = staging.path().to_path_buf();

    let zip_arg = zip_path.to_string_lossy().into_owned();
    let stage_arg = stage.to_string_lossy().into_owned();
    run_tool(runner, DITTO_PROGRAM, &["-x", "-k", &zip_arg, &stage_arg])?;

    let staged_app = stage.join(STAGED_BUNDLE_NAME);
    if !staged_app.is_dir() {
        return Err(UpdateError::InvalidBundle(format!(
            "`{STAGED_BUNDLE_NAME}` is missing from the update"
        )));
    }

    let candidate = staged_app.to_string_lossy().into_owned();
    let requirement = codesign_requirement();
    let requirement_argument = format!("-R={requirement}");
    run_tool(
        runner,
        CODESIGN_PROGRAM,
        &[
            "--verify",
            "--deep",
            "--strict",
            requirement_argument.as_str(),
            candidate.as_str(),
        ],
    )?;
    run_tool(
        runner,
        SPCTL_PROGRAM,
        &["--assess", "--type", "execute", candidate.as_str()],
    )?;

    let plist_path = staged_app.join("Contents/Info.plist");
    let bundle_id = plist.read(&plist_path, BUNDLE_ID_KEY)?;
    if bundle_id.trim() != BUNDLE_ID {
        return Err(UpdateError::InvalidBundle(format!(
            "the update has bundle identifier `{bundle_id}`, expected `{BUNDLE_ID}`"
        )));
    }

    let version = plist.read(&plist_path, SHORT_VERSION_KEY)?;
    if version.trim() != release.version.short_version() {
        return Err(UpdateError::InvalidBundle(format!(
            "the update has version `{version}`, expected `{}`",
            release.version.short_version()
        )));
    }

    Ok(PreparedUpdate {
        destination: app.to_path_buf(),
        staged_app,
        staging,
    })
}

fn run_tool(
    runner: &dyn CommandRunner,
    program: &'static str,
    args: &[&str],
) -> Result<(), UpdateError> {
    let output = runner
        .run(program, args)
        .map_err(|err| UpdateError::ToolFailed {
            tool: program,
            detail: err.to_string(),
        })?;

    if output.success {
        return Ok(());
    }

    Err(UpdateError::ToolFailed {
        tool: program,
        detail: format!(
            "exit status {:?}: {}",
            output.exit_code,
            output.stderr.trim()
        ),
    })
}

#[cfg(test)]
#[path = "install_tests.rs"]
mod tests;
