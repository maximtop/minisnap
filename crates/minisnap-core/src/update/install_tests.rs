use super::*;
use crate::command::CommandOutput;
use crate::config::BUNDLE_ID;
use crate::update::app_bundle::{BUNDLE_ID_KEY, SHORT_VERSION_KEY};
use crate::update::feed::ReleaseAsset;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
struct RecordedCall {
    program: String,
    args: Vec<String>,
}

#[derive(Clone)]
struct RecordingCommandRunner {
    fail: Option<&'static str>,
    calls: Arc<Mutex<Vec<RecordedCall>>>,
}

impl RecordingCommandRunner {
    fn succeeding() -> Self {
        Self {
            fail: None,
            calls: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn failing(program: &'static str) -> Self {
        Self {
            fail: Some(program),
            calls: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn calls(&self) -> Vec<RecordedCall> {
        self.calls
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

impl CommandRunner for RecordingCommandRunner {
    fn run(&self, program: &str, args: &[&str]) -> Result<CommandOutput, std::io::Error> {
        self.calls
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(RecordedCall {
                program: program.to_string(),
                args: args.iter().map(|arg| arg.to_string()).collect(),
            });

        if self.fail == Some(program) {
            return Ok(CommandOutput {
                success: false,
                exit_code: Some(1),
                stderr: "signature broken".to_string(),
            });
        }

        if program == DITTO_PROGRAM {
            let stage = args.last().expect("ditto receives a stage directory");
            let candidate = Path::new(stage).join(STAGED_BUNDLE_NAME);
            std::fs::create_dir_all(candidate.join("Contents"))
                .expect("the fake ditto creates the app");
        }

        Ok(CommandOutput {
            success: true,
            exit_code: Some(0),
            stderr: String::new(),
        })
    }
}

struct FakePlist {
    bundle_id: String,
    version: String,
    seen: Arc<Mutex<Vec<PathBuf>>>,
}

impl FakePlist {
    fn matching(version: &str) -> Self {
        Self {
            bundle_id: BUNDLE_ID.to_string(),
            version: version.to_string(),
            seen: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

impl PlistReader for FakePlist {
    fn read(&self, plist: &Path, key: &str) -> Result<String, UpdateError> {
        self.seen
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(plist.to_path_buf());
        match key {
            BUNDLE_ID_KEY => Ok(self.bundle_id.clone()),
            SHORT_VERSION_KEY => Ok(self.version.clone()),
            other => Err(UpdateError::InvalidBundle(format!(
                "unexpected plist key `{other}`"
            ))),
        }
    }
}

fn unique_temp_dir(label: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let dir = std::env::temp_dir().join(format!(
        "minisnap-install-{label}-{}-{nanos}-{sequence}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("the temp directory is created");
    dir
}

fn app_path(label: &str) -> (PathBuf, PathBuf) {
    let root = unique_temp_dir(label);
    let apps = root.join("Applications");
    std::fs::create_dir_all(&apps).expect("the app directory is created");
    (root, apps.join(STAGED_BUNDLE_NAME))
}

fn hex_digest(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{SHA256_PREFIX}{hex}")
}

fn test_release(version: &str, url: String, digest: Option<String>) -> Release {
    Release {
        version: AppVersion::parse(version).expect("the release version parses"),
        asset: ReleaseAsset { url, digest },
    }
}

fn start_server(status: u16, body: Vec<u8>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("the mock server binds");
    let address = listener.local_addr().expect("the server has an address");

    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else {
                break;
            };
            let mut chunk = [0u8; 4096];
            let _ = stream.read(&mut chunk);
            let response = format!(
                "HTTP/1.1 {status} Status\r\nContent-Type: application/zip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.write_all(&body);
            let _ = stream.flush();
        }
    });

    format!("http://{address}/minisnap.app.zip")
}

fn start_slow_server(delay: std::time::Duration) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("the mock server binds");
    let address = listener.local_addr().expect("the server has an address");

    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else {
                break;
            };
            let mut chunk = [0u8; 4096];
            let _ = stream.read(&mut chunk);
            std::thread::sleep(delay);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
        }
    });

    format!("http://{address}/minisnap.app.zip")
}

fn installer(
    runner: RecordingCommandRunner,
    plist: FakePlist,
    timeout: std::time::Duration,
) -> (SystemInstaller, RecordingCommandRunner) {
    let recorder = runner.clone();
    (
        SystemInstaller::with_deps(Arc::new(runner), Arc::new(plist), timeout),
        recorder,
    )
}

fn staged_update(label: &str) -> (PathBuf, PreparedUpdate) {
    let root = unique_temp_dir(label);
    let stage = root.join("stage");
    let staged_app = stage.join(STAGED_BUNDLE_NAME);
    std::fs::create_dir_all(&staged_app).expect("the fake staged app is created");
    let update = PreparedUpdate::from_staged(root.join("minisnap.app"), staged_app, stage);
    (root, update)
}

#[test]
fn test_hand_off_keeps_staging_for_the_helper() {
    let (root, mut update) = staged_update("handoff");
    let stage = root.join("stage");
    let staged_app = stage.join(STAGED_BUNDLE_NAME);

    update.hand_off();
    drop(update);

    assert!(
        stage.exists(),
        "hand-off must leave the staging directory for the helper"
    );
    assert!(
        staged_app.exists(),
        "hand-off must leave the staged app for the helper"
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn test_drop_without_hand_off_removes_staging() {
    let (root, update) = staged_update("no-handoff");
    let stage = root.join("stage");
    let staged_app = stage.join(STAGED_BUNDLE_NAME);

    drop(update);

    assert!(
        !stage.exists(),
        "dropping without hand-off must remove the staging directory"
    );
    assert!(
        !staged_app.exists(),
        "dropping without hand-off must remove the staged app"
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn test_finish_spawn_keeps_stage_only_on_success() {
    let (root, update) = staged_update("spawn-success");
    let stage = root.join("stage");
    let staged_app = stage.join(STAGED_BUNDLE_NAME);

    finish_spawn(update, Ok(())).expect("a spawned helper accepts the hand-off");
    assert!(
        stage.exists() && staged_app.exists(),
        "a successful spawn must leave the stage for the helper"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn test_finish_spawn_removes_stage_on_failure() {
    let (root, update) = staged_update("spawn-failure");
    let stage = root.join("stage");
    let staged_app = stage.join(STAGED_BUNDLE_NAME);

    let result = finish_spawn(update, Err(std::io::Error::other("spawn failed")));
    assert!(
        matches!(result, Err(UpdateError::HelperSpawn(_))),
        "a failed spawn must report the helper error: {result:?}"
    );
    assert!(
        !stage.exists() && !staged_app.exists(),
        "a failed spawn must clean the stage"
    );
    let _ = std::fs::remove_dir_all(&root);
}

fn directory_is_empty(path: &Path) -> bool {
    std::fs::read_dir(path)
        .expect("the directory is readable")
        .next()
        .is_none()
}

#[tokio::test]
async fn test_download_matching_sha_reaches_verification() {
    let bytes = b"the update zip bytes".to_vec();
    let url = start_server(200, bytes.clone());
    let (root, app) = app_path("matching");
    let apps = app.parent().expect("the app has a parent").to_path_buf();
    let release = test_release("0.2.0", url, Some(hex_digest(&bytes)));
    let plist = FakePlist::matching("0.2.0");
    let seen = Arc::clone(&plist.seen);
    let (installer, runner) = installer(
        RecordingCommandRunner::succeeding(),
        plist,
        std::time::Duration::from_secs(5),
    );

    let update = installer
        .prepare(&release, &app)
        .await
        .expect("the matching update is prepared");

    assert_eq!(update.destination(), app);
    assert!(update.staged_app().is_dir(), "the candidate is staged");
    let candidate_path = update.staged_app().to_path_buf();
    let candidate = candidate_path.to_string_lossy().into_owned();

    let calls = runner.calls();
    let programs: Vec<&str> = calls.iter().map(|call| call.program.as_str()).collect();
    assert_eq!(
        programs,
        vec![DITTO_PROGRAM, CODESIGN_PROGRAM, SPCTL_PROGRAM],
        "the digest must pass before extraction and verification"
    );
    assert_eq!(calls[0].args[..2], ["-x", "-k"]);
    let requirement = format!("-R={}", codesign_requirement());
    assert_eq!(
        &calls[1].args[..3],
        ["--verify", "--deep", "--strict"],
        "codesign receives the verification flags"
    );
    assert_eq!(
        calls[1].args[3], requirement,
        "codesign must receive the inline requirement in one `-R=` argument: {:?}",
        calls[1].args
    );
    assert_eq!(
        calls[1].args[4], candidate,
        "codesign receives the full staged candidate path"
    );
    assert!(
        !calls[1].args.iter().any(|arg| arg == "-R"),
        "a bare `-R` makes codesign read the requirement as a file: {:?}",
        calls[1].args
    );
    assert_eq!(calls[2].args[..3], ["--assess", "--type", "execute"]);
    assert_eq!(
        calls[2].args[3], candidate,
        "spctl receives the full staged candidate path"
    );
    let plist_paths = seen
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    assert!(
        !plist_paths.is_empty()
            && plist_paths
                .iter()
                .all(|path| path == &candidate_path.join("Contents/Info.plist")),
        "the plist checks read the staged bundle, not the installed bundle: {plist_paths:?}"
    );
    assert_ne!(
        plist_paths[0],
        app.join("Contents/Info.plist"),
        "verifying the installed bundle would accept the old app"
    );

    drop(update);
    assert!(
        directory_is_empty(&apps),
        "dropping a prepared update must remove its staging directory"
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn test_sha_mismatch_stops_before_extraction() {
    let bytes = b"the update zip bytes".to_vec();
    let url = start_server(200, bytes.clone());
    let (root, app) = app_path("mismatch");
    let apps = app.parent().expect("the app has a parent").to_path_buf();
    let release = test_release("0.2.0", url, Some(hex_digest(b"different bytes")));
    let (installer, runner) = installer(
        RecordingCommandRunner::succeeding(),
        FakePlist::matching("0.2.0"),
        std::time::Duration::from_secs(5),
    );

    let result = installer.prepare(&release, &app).await;

    assert!(
        matches!(result, Err(UpdateError::DigestMismatch)),
        "a mismatched digest must stop the update: {result:?}"
    );
    assert!(
        runner.calls().is_empty(),
        "nothing may be extracted before the digest matches"
    );
    assert!(directory_is_empty(&apps));

    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn test_missing_digest_rejects_update() {
    let bytes = b"the update zip bytes".to_vec();
    let url = start_server(200, bytes);
    let (root, app) = app_path("missing-digest");
    let release = test_release("0.2.0", url, None);
    let (installer, runner) = installer(
        RecordingCommandRunner::succeeding(),
        FakePlist::matching("0.2.0"),
        std::time::Duration::from_secs(5),
    );

    let result = installer.prepare(&release, &app).await;

    assert!(
        matches!(result, Err(UpdateError::MissingDigest)),
        "a release without a digest must be rejected: {result:?}"
    );
    assert!(runner.calls().is_empty());

    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn test_invalid_digest_rejects_update() {
    let bytes = b"the update zip bytes".to_vec();
    let url = start_server(200, bytes);
    let (root, app) = app_path("invalid-digest");
    let release = test_release("0.2.0", url, Some("sha256:not-hex".to_string()));
    let (installer, runner) = installer(
        RecordingCommandRunner::succeeding(),
        FakePlist::matching("0.2.0"),
        std::time::Duration::from_secs(5),
    );

    let result = installer.prepare(&release, &app).await;

    assert!(matches!(result, Err(UpdateError::InvalidDigest)));
    assert!(runner.calls().is_empty());

    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn test_download_http_error_cleans_staging() {
    let url = start_server(404, Vec::new());
    let (root, app) = app_path("http-error");
    let apps = app.parent().expect("the app has a parent").to_path_buf();
    let release = test_release("0.2.0", url, Some(hex_digest(b"anything")));
    let (installer, runner) = installer(
        RecordingCommandRunner::succeeding(),
        FakePlist::matching("0.2.0"),
        std::time::Duration::from_secs(5),
    );

    let result = installer.prepare(&release, &app).await;

    assert!(
        matches!(result, Err(UpdateError::HttpStatus(404))),
        "a failed download must be reported: {result:?}"
    );
    assert!(runner.calls().is_empty());
    assert!(directory_is_empty(&apps));

    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn test_download_timeout_cleans_staging() {
    let url = start_slow_server(std::time::Duration::from_secs(2));
    let (root, app) = app_path("timeout");
    let apps = app.parent().expect("the app has a parent").to_path_buf();
    let release = test_release("0.2.0", url, Some(hex_digest(b"late bytes")));
    let (installer, runner) = installer(
        RecordingCommandRunner::succeeding(),
        FakePlist::matching("0.2.0"),
        std::time::Duration::from_millis(100),
    );

    let result = installer.prepare(&release, &app).await;

    assert!(
        matches!(result, Err(UpdateError::Timeout)),
        "a download that never finishes must time out: {result:?}"
    );
    assert!(runner.calls().is_empty());
    assert!(directory_is_empty(&apps));

    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn test_failed_bundle_check_prevents_handoff() {
    let bytes = b"the update zip bytes".to_vec();
    let url = start_server(200, bytes.clone());
    let (root, app) = app_path("bad-signature");
    let apps = app.parent().expect("the app has a parent").to_path_buf();
    let release = test_release("0.2.0", url, Some(hex_digest(&bytes)));
    let (installer, runner) = installer(
        RecordingCommandRunner::failing(CODESIGN_PROGRAM),
        FakePlist::matching("0.2.0"),
        std::time::Duration::from_secs(5),
    );

    let result = installer.prepare(&release, &app).await;

    match result {
        Err(UpdateError::ToolFailed { tool, .. }) => assert_eq!(tool, CODESIGN_PROGRAM),
        other => panic!("a broken signature must reject the update: {other:?}"),
    }
    let programs: Vec<String> = runner
        .calls()
        .into_iter()
        .map(|call| call.program)
        .collect();
    assert_eq!(
        programs,
        vec![DITTO_PROGRAM, CODESIGN_PROGRAM],
        "a failed signature check must not reach the assessment"
    );
    assert!(directory_is_empty(&apps));

    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn test_spctl_failure_rejects_candidate() {
    let bytes = b"the update zip bytes".to_vec();
    let url = start_server(200, bytes.clone());
    let (root, app) = app_path("bad-assessment");
    let release = test_release("0.2.0", url, Some(hex_digest(&bytes)));
    let (installer, _runner) = installer(
        RecordingCommandRunner::failing(SPCTL_PROGRAM),
        FakePlist::matching("0.2.0"),
        std::time::Duration::from_secs(5),
    );

    let result = installer.prepare(&release, &app).await;

    match result {
        Err(UpdateError::ToolFailed { tool, .. }) => assert_eq!(tool, SPCTL_PROGRAM),
        other => panic!("a failed assessment must reject the update: {other:?}"),
    }

    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn test_bundle_id_mismatch_rejects_candidate() {
    let bytes = b"the update zip bytes".to_vec();
    let url = start_server(200, bytes.clone());
    let (root, app) = app_path("bad-id");
    let release = test_release("0.2.0", url, Some(hex_digest(&bytes)));
    let (installer, _runner) = installer(
        RecordingCommandRunner::succeeding(),
        FakePlist {
            bundle_id: "com.example.other".to_string(),
            ..FakePlist::matching("0.2.0")
        },
        std::time::Duration::from_secs(5),
    );

    let result = installer.prepare(&release, &app).await;

    assert!(
        matches!(result, Err(UpdateError::InvalidBundle(_))),
        "an unexpected bundle identifier must reject the update: {result:?}"
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn test_version_mismatch_rejects_candidate() {
    let bytes = b"the update zip bytes".to_vec();
    let url = start_server(200, bytes.clone());
    let (root, app) = app_path("bad-version");
    let release = test_release("0.2.0", url, Some(hex_digest(&bytes)));
    let (installer, _runner) = installer(
        RecordingCommandRunner::succeeding(),
        FakePlist::matching("0.1.9"),
        std::time::Duration::from_secs(5),
    );

    let result = installer.prepare(&release, &app).await;

    assert!(
        matches!(result, Err(UpdateError::InvalidBundle(_))),
        "an unexpected bundle version must reject the update: {result:?}"
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn test_sweep_stale_staging_keeps_live_and_backup_dirs() {
    let root = unique_temp_dir("sweep");
    let stale = root.join(".minisnap-update-stage-999999-1-1");
    let live = root.join(".minisnap-update-stage-4242-1-1");
    let backup = root.join(".minisnap-update-stage-888888-1-1");
    let unrelated = root.join("other");
    for dir in [&stale, &live, &backup, &unrelated] {
        std::fs::create_dir_all(dir).expect("the test directory is created");
    }
    std::fs::write(backup.join("previous-minisnap.app"), b"rollback backup")
        .expect("the rollback backup is written");

    sweep_stale_staging(&root, |pid| pid == 4242);

    assert!(
        !stale.exists(),
        "a dead process staging directory is removed"
    );
    assert!(live.exists(), "a live process staging directory is kept");
    assert!(
        backup.exists(),
        "a rollback backup is never removed automatically"
    );
    assert!(unrelated.exists(), "unrelated app-folder entries are kept");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn test_staging_pid_reads_the_process_from_the_name() {
    assert_eq!(staging_pid(".minisnap-update-stage-4242-123-7"), Some(4242));
    assert_eq!(staging_pid(".minisnap-update-download-1-2-3"), Some(1));
    assert_eq!(staging_pid("minisnap-update-stage-1-2-3"), None);
    assert_eq!(staging_pid(".minisnap-update-stage-nope-2-3"), None);
}

#[test]
fn test_relaunch_command_preserves_bundle_as_one_argument() {
    let bundle = Path::new("/Applications/Mini Snap.app");

    let (program, args) = relaunch_command(4242, bundle);

    assert_eq!(program, SHELL_PROGRAM);
    assert_eq!(
        args.len(),
        6,
        "the relaunch helper takes the script, name, pid, bundle, and flag"
    );
    assert_eq!(args[0], OsString::from("-c"));
    assert_eq!(args[1], OsString::from(INSTALL_HELPER));
    assert_eq!(args[2], OsString::from(HELPER_NAME));
    assert_eq!(args[3], OsString::from("4242"));
    assert_eq!(
        args[4].as_os_str(),
        bundle.as_os_str(),
        "the bundle path must stay one native argument"
    );
    assert_eq!(args[5], OsString::from("--relaunch"));
}

#[test]
fn test_update_command_keeps_existing_argument_order() {
    let installed = Path::new("/Applications/minisnap.app");
    let staged = Path::new("/Applications/.minisnap-update-stage-7-1-2/minisnap.app");
    let stage = Path::new("/Applications/.minisnap-update-stage-7-1-2");

    let (program, args) = update_command(4242, installed, staged, stage, "1.2.3");

    assert_eq!(program, SHELL_PROGRAM);
    assert_eq!(
        args.len(),
        9,
        "the update helper keeps the six script arguments"
    );
    assert_eq!(args[0], OsString::from("-c"));
    assert_eq!(args[1], OsString::from(INSTALL_HELPER));
    assert_eq!(args[2], OsString::from(HELPER_NAME));
    assert_eq!(args[3], OsString::from("4242"));
    assert_eq!(args[4].as_os_str(), installed.as_os_str());
    assert_eq!(args[5].as_os_str(), staged.as_os_str());
    assert_eq!(args[6].as_os_str(), stage.as_os_str());
    assert_eq!(args[7], OsString::from("1.2.3"));
    assert_eq!(args[8], OsString::from(UPDATED_FROM_FLAG));
    assert_ne!(
        args[5], args[6],
        "the staged app and its staging directory are separate arguments"
    );
}
