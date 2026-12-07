use super::*;
use crate::config::SftpConfig;
use crate::upload::known_hosts::{
    HostKeyDecision, HostKeyPrompter, HostKeyStatus, KnownHostsStore,
};
use russh::keys::PrivateKey;
use russh::keys::key::safe_rng;
use russh::keys::ssh_key::certificate::{Builder, CertType};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

fn no_progress(_sent: u64, _total: u64) {}

struct RecordingPrompter {
    decision: HostKeyDecision,
    seen: Mutex<Vec<HostKeyStatus>>,
}

impl RecordingPrompter {
    fn new(decision: HostKeyDecision) -> Self {
        Self {
            decision,
            seen: Mutex::new(Vec::new()),
        }
    }

    fn seen(&self) -> Vec<HostKeyStatus> {
        self.seen
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

#[async_trait::async_trait]
impl HostKeyPrompter for RecordingPrompter {
    async fn prompt(&self, status: HostKeyStatus) -> HostKeyDecision {
        self.seen
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(status);
        self.decision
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
        "minisnap-sftp-{label}-{}-{nanos}-{sequence}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp directory creation succeeds");
    dir
}

fn valid_config() -> SftpConfig {
    SftpConfig {
        host: "files.example.com".to_string(),
        port: 22,
        username: "maxim".to_string(),
        auth_mode: SftpAuthMode::Password,
        remote_dir: "/srv/shots".to_string(),
        public_base_url: "https://cdn.example.com".to_string(),
    }
}

fn sample_key() -> russh::keys::PublicKey {
    PrivateKey::random(&mut safe_rng(), russh::keys::Algorithm::Ed25519)
        .expect("a key is generated")
        .public_key()
        .clone()
}

fn is_config_error(result: Result<(), UploadError>) -> bool {
    matches!(result, Err(UploadError::Config(_)))
}

#[test]
fn test_validate_sftp_config_rejects_missing_fields_and_requires_public_url_when_uploading() {
    let config = valid_config();
    assert!(validate_sftp_config(&config, true).is_ok());
    assert!(validate_sftp_config(&config, false).is_ok());

    let missing_host = SftpConfig {
        host: "  ".to_string(),
        ..valid_config()
    };
    assert!(is_config_error(validate_sftp_config(&missing_host, false)));

    let missing_port = SftpConfig {
        port: 0,
        ..valid_config()
    };
    assert!(is_config_error(validate_sftp_config(&missing_port, false)));

    let missing_username = SftpConfig {
        username: String::new(),
        ..valid_config()
    };
    assert!(is_config_error(validate_sftp_config(
        &missing_username,
        false
    )));

    let missing_remote_dir = SftpConfig {
        remote_dir: String::new(),
        ..valid_config()
    };
    assert!(is_config_error(validate_sftp_config(
        &missing_remote_dir,
        false
    )));

    let missing_public_url = SftpConfig {
        public_base_url: "   ".to_string(),
        ..valid_config()
    };
    assert!(validate_sftp_config(&missing_public_url, false).is_ok());
    assert!(is_config_error(validate_sftp_config(
        &missing_public_url,
        true
    )));
}

#[test]
fn test_join_remote_path_handles_root_trailing_slashes_and_rejects_traversal() {
    assert_eq!(
        join_remote_path("/", "shot.png").expect("the root joins"),
        "/shot.png"
    );
    assert_eq!(
        join_remote_path("/srv/shots/", "shot.png").expect("trailing slashes are trimmed"),
        "/srv/shots/shot.png"
    );
    assert_eq!(
        join_remote_path("/srv/shots", "shot.png").expect("plain paths join"),
        "/srv/shots/shot.png"
    );
    assert_eq!(
        join_remote_path("shots", "shot.png").expect("relative directories join"),
        "shots/shot.png"
    );

    for invalid in ["../shot.png", "nested/shot.png", "/", "..", ""] {
        assert!(
            join_remote_path("/srv/shots", invalid).is_err(),
            "`{invalid}` must be rejected"
        );
    }

    assert!(join_remote_path("", "shot.png").is_err());
}

#[test]
fn test_redact_secrets_scrubs_passwords_and_passphrases() {
    let redact_secrets = crate::upload::redact_secrets;
    assert_eq!(
        redact_secrets(
            "auth failed for maxim with password hunter2 and passphrase correct horse",
            &["hunter2", "correct horse", ""],
        ),
        "auth failed for maxim with password [REDACTED] and passphrase [REDACTED]"
    );
    assert_eq!(redact_secrets("nothing to hide", &[""]), "nothing to hide");
    assert_eq!(
        redact_secrets("hunter2", &["hunter2", "hunter2"]),
        "[REDACTED]"
    );
}

#[test]
fn test_expand_tilde_path_expands_home_and_keeps_other_paths() {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .expect("the tests run with a home directory");

    assert_eq!(expand_tilde_path(Path::new("~")), home);
    assert_eq!(
        expand_tilde_path(Path::new("~/.ssh/id_ed25519")),
        home.join(".ssh/id_ed25519")
    );
    assert_eq!(
        expand_tilde_path(Path::new("/absolute/key")),
        PathBuf::from("/absolute/key")
    );
    assert_eq!(
        expand_tilde_path(Path::new("relative/key")),
        PathBuf::from("relative/key")
    );
}

#[test]
fn test_verify_server_key_handles_matched_unknown_and_mismatch_with_mock_prompter() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("the test runtime starts");

    runtime.block_on(async {
        let key = sample_key();
        let blob = key.to_bytes().expect("the key encodes");
        let algorithm = key.algorithm();
        let key_type = algorithm.as_str();

        let dir = unique_temp_dir("matched");
        let store = KnownHostsStore::new(dir.join("known_hosts"));
        store
            .apply_tofu_decision(
                "files.example.com",
                22,
                key_type,
                &blob,
                HostKeyDecision::TrustAndSave,
            )
            .expect("the key is stored");

        let prompter = RecordingPrompter::new(HostKeyDecision::Cancel);
        assert!(
            verify_server_key(&store, &prompter, "files.example.com", 22, &key)
                .await
                .expect("a matched key is accepted")
        );
        assert!(
            prompter.seen().is_empty(),
            "a matched key must not prompt the user"
        );
        let _ = std::fs::remove_dir_all(&dir);

        let dir = unique_temp_dir("unknown");
        let store = KnownHostsStore::new(dir.join("known_hosts"));
        let prompter = RecordingPrompter::new(HostKeyDecision::TrustAndSave);
        assert!(
            verify_server_key(&store, &prompter, "files.example.com", 22, &key)
                .await
                .expect("an unknown key is accepted after trust")
        );
        match prompter.seen().as_slice() {
            [
                HostKeyStatus::Unknown {
                    host,
                    key_type: seen_type,
                    fingerprint_sha256,
                },
            ] => {
                assert_eq!(host, "files.example.com");
                assert_eq!(seen_type, key_type);
                assert_eq!(
                    fingerprint_sha256,
                    &KnownHostsStore::sha256_fingerprint(&blob)
                );
            }
            other => panic!("expected one unknown status, got {other:?}"),
        }
        assert_eq!(
            store
                .evaluate_host_key("files.example.com", 22, key_type, &blob)
                .expect("the trusted key evaluates"),
            HostKeyStatus::Matched
        );
        let _ = std::fs::remove_dir_all(&dir);

        let dir = unique_temp_dir("mismatch");
        let store = KnownHostsStore::new(dir.join("known_hosts"));
        let replaced = sample_key();
        let replaced_blob = replaced.to_bytes().expect("the key encodes");
        store
            .apply_tofu_decision(
                "files.example.com",
                22,
                replaced.algorithm().as_str(),
                &replaced_blob,
                HostKeyDecision::TrustAndSave,
            )
            .expect("the original key is stored");

        let prompter = RecordingPrompter::new(HostKeyDecision::Cancel);
        assert!(
            !verify_server_key(&store, &prompter, "files.example.com", 22, &key)
                .await
                .expect("a cancelled mismatch is rejected")
        );
        assert_eq!(
            store
                .evaluate_host_key("files.example.com", 22, key_type, &blob)
                .expect("the old key is still stored"),
            HostKeyStatus::Mismatch {
                host: "files.example.com".to_string(),
                key_type: key_type.to_string(),
                old_fingerprint: KnownHostsStore::sha256_fingerprint(&replaced_blob),
                new_fingerprint: KnownHostsStore::sha256_fingerprint(&blob),
            }
        );

        let prompter = RecordingPrompter::new(HostKeyDecision::ReplaceAndContinue);
        assert!(
            verify_server_key(&store, &prompter, "files.example.com", 22, &key)
                .await
                .expect("a replaced mismatch is accepted")
        );
        assert!(matches!(
            prompter.seen().as_slice(),
            [HostKeyStatus::Mismatch { .. }]
        ));
        assert_eq!(
            store
                .evaluate_host_key("files.example.com", 22, key_type, &blob)
                .expect("the replacement evaluates"),
            HostKeyStatus::Matched
        );
        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn test_sftp_client_config_keeps_sha1_macs_as_fallbacks() {
    use russh::mac::{HMAC_SHA1, HMAC_SHA1_ETM};

    let defaults = russh::client::Config::default().preferred.mac;
    let config = sftp_client_config();
    let macs = config.preferred.mac.as_ref();

    assert_eq!(&macs[..defaults.len()], defaults.as_ref());
    assert_eq!(&macs[defaults.len()..], [HMAC_SHA1_ETM, HMAC_SHA1]);
}

fn sample_host_certificate(principal: &str) -> russh::keys::Certificate {
    let ca = PrivateKey::random(&mut safe_rng(), russh::keys::Algorithm::Ed25519)
        .expect("a CA key is generated");
    let mut builder = Builder::new_with_random_nonce(&mut safe_rng(), sample_key(), 0, u64::MAX)
        .expect("the certificate builder accepts the host key");
    builder
        .cert_type(CertType::Host)
        .expect("the certificate type is set")
        .valid_principal(principal)
        .expect("the host is a valid principal");
    builder.sign(&ca).expect("the host certificate is signed")
}

#[test]
fn test_plain_agent_keys_skips_certificates_and_keeps_key_order() {
    let first = sample_key();
    let second = sample_key();
    let identities = vec![
        AgentIdentity::PublicKey {
            key: first.clone(),
            comment: "first".to_string(),
        },
        AgentIdentity::Certificate {
            certificate: sample_host_certificate("example.com"),
            comment: "certificate".to_string(),
        },
        AgentIdentity::PublicKey {
            key: second.clone(),
            comment: "second".to_string(),
        },
    ];

    let keys = plain_agent_keys(identities).expect("plain keys are kept");

    assert_eq!(keys, vec![first, second]);
}

#[test]
fn test_plain_agent_keys_reports_certificate_only_agent_locally() {
    let identities = vec![AgentIdentity::Certificate {
        certificate: sample_host_certificate("example.com"),
        comment: "certificate".to_string(),
    }];

    let err = plain_agent_keys(identities).expect_err("a certificate-only agent is refused");

    assert!(matches!(err, UploadError::Auth(message) if message.contains("only certificates")));
}

#[test]
fn test_plain_agent_keys_reports_empty_agent() {
    let err = plain_agent_keys(Vec::new()).expect_err("an empty agent is refused");

    assert!(matches!(err, UploadError::Auth(message) if message.contains("no identities")));
}

#[tokio::test]
async fn test_check_server_key_rejects_host_certificate_without_prompting() {
    let config = valid_config();
    let certificate = sample_host_certificate(&config.host);

    let dir = unique_temp_dir("host-certificate");
    let known_hosts_path = dir.join("known_hosts");
    let prompter = Arc::new(RecordingPrompter::new(HostKeyDecision::TrustAndSave));
    let mut handler = SftpClientHandler {
        known_hosts: KnownHostsStore::new(known_hosts_path.clone()),
        prompter: prompter.clone(),
        host: config.host,
        port: config.port,
        prompt_active: tokio::sync::watch::channel(false).0,
    };

    let result = russh::client::Handler::check_server_key(&mut handler, &certificate.into()).await;

    assert!(matches!(result, Err(HandlerError::HostKey(_))));
    assert!(prompter.seen().is_empty());
    assert!(!known_hosts_path.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_run_with_pausable_timeout_fails_when_idle_past_deadline() {
    let (_prompt_tx, prompt_rx) = tokio::sync::watch::channel(false);

    let result = run_with_pausable_timeout(
        std::future::pending::<()>(),
        prompt_rx,
        std::time::Duration::from_millis(50),
    )
    .await;

    assert!(
        matches!(result, Err(UploadError::Transport(_))),
        "an idle handshake must time out: {result:?}"
    );
}

#[tokio::test]
async fn test_run_with_pausable_timeout_pauses_while_prompt_is_active() {
    let timeout = std::time::Duration::from_millis(100);

    // A prompt that stays active keeps the handshake alive past the deadline.
    let (prompt_tx, prompt_rx) = tokio::sync::watch::channel(false);
    let trigger = prompt_tx.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        let _ = trigger.send(true);
    });
    let paused = run_with_pausable_timeout(
        async {
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            "connected"
        },
        prompt_rx,
        timeout,
    )
    .await;
    assert_eq!(
        paused.expect("an active prompt pauses the deadline"),
        "connected"
    );
    drop(prompt_tx);

    // Once the prompt is answered, a fresh deadline runs again.
    let (prompt_tx, prompt_rx) = tokio::sync::watch::channel(false);
    let trigger = prompt_tx.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        let _ = trigger.send(true);
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        let _ = trigger.send(false);
    });
    let resumed = run_with_pausable_timeout(
        async {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            "too-late"
        },
        prompt_rx,
        timeout,
    )
    .await;
    assert!(
        matches!(resumed, Err(UploadError::Transport(_))),
        "the deadline must resume after the prompt closes: {resumed:?}"
    );
    drop(prompt_tx);
}

/// What an upload-only server stored and what the client asked of it.
#[derive(Default)]
struct UploadOnlyState {
    /// Published files, keyed by remote path.
    published: HashMap<String, Vec<u8>>,
    /// Users whose password login was accepted.
    logins: Vec<String>,
    /// Number of SFTP sessions the server started.
    sftp_sessions: usize,
    /// Paths the client asked to remove.
    remove_requests: Vec<String>,
    /// Size of the largest write request the client sent.
    largest_write_request: usize,
    /// Makes the server reject every write request.
    rejects_writes: bool,
    /// Path and flags of every open request, in the order received.
    opens: Vec<(String, russh_sftp::protocol::OpenFlags)>,
    /// When set, the status the server answers an open of a free name with.
    refuse_new_files: Option<russh_sftp::protocol::StatusCode>,
}

type UploadOnlyServer = Arc<Mutex<UploadOnlyState>>;

fn server_state(server: &UploadOnlyServer) -> std::sync::MutexGuard<'_, UploadOnlyState> {
    server
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

const UPLOAD_ONLY_PASSWORD: &str = "correct horse";
/// The largest SFTP request the server reads whole.
const UPLOAD_ONLY_MAX_REQUEST: usize = 32 * 1024;
/// The only directory the upload-only server accepts files in.
const UPLOAD_ONLY_DIR: &str = "/srv/shots";

/// SFTP side of an upload-only server: it answers open, write and close, and
/// publishes a file when its handle is closed. Everything else is unsupported,
/// including an open that does not create a file for writing.
///
/// Like OpenSSH, it refuses an open outside an existing directory and an
/// exclusive open of a name that is already published.
///
/// It acknowledges a write request larger than [`UPLOAD_ONLY_MAX_REQUEST`],
/// stores it, and then stops storing the file: the writes after it are lost.
struct UploadOnlySftp {
    server: UploadOnlyServer,
    open_files: HashMap<String, UploadOnlyFile>,
    next_handle: u32,
}

struct UploadOnlyFile {
    name: String,
    content: Vec<u8>,
    stopped_storing: bool,
}

fn ok_status(id: u32) -> russh_sftp::protocol::Status {
    russh_sftp::protocol::Status {
        id,
        status_code: russh_sftp::protocol::StatusCode::Ok,
        error_message: "Ok".to_string(),
        language_tag: "en-US".to_string(),
    }
}

impl russh_sftp::server::Handler for UploadOnlySftp {
    type Error = russh_sftp::protocol::StatusCode;

    fn unimplemented(&self) -> Self::Error {
        russh_sftp::protocol::StatusCode::OpUnsupported
    }

    async fn open(
        &mut self,
        id: u32,
        filename: String,
        pflags: russh_sftp::protocol::OpenFlags,
        _attrs: russh_sftp::protocol::FileAttributes,
    ) -> Result<russh_sftp::protocol::Handle, Self::Error> {
        let mut state = server_state(&self.server);
        state.opens.push((filename.clone(), pflags));
        let upload_flags =
            russh_sftp::protocol::OpenFlags::CREATE | russh_sftp::protocol::OpenFlags::WRITE;
        if !pflags.contains(upload_flags) {
            return Err(russh_sftp::protocol::StatusCode::OpUnsupported);
        }
        if filename.rsplit_once('/').map(|(directory, _)| directory) != Some(UPLOAD_ONLY_DIR) {
            return Err(russh_sftp::protocol::StatusCode::NoSuchFile);
        }
        if state.published.contains_key(&filename) {
            if pflags.contains(russh_sftp::protocol::OpenFlags::EXCLUDE) {
                return Err(russh_sftp::protocol::StatusCode::Failure);
            }
        } else if let Some(status) = state.refuse_new_files {
            return Err(status);
        }
        drop(state);
        let handle = format!("handle-{}", self.next_handle);
        self.next_handle += 1;
        let file = UploadOnlyFile {
            name: filename,
            content: Vec::new(),
            stopped_storing: false,
        };
        self.open_files.insert(handle.clone(), file);
        Ok(russh_sftp::protocol::Handle { id, handle })
    }

    async fn write(
        &mut self,
        id: u32,
        handle: String,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<russh_sftp::protocol::Status, Self::Error> {
        // length(4) + type(1) + id(4) + handle(4 + its length) + offset(8)
        // + data(4 + its length)
        let request_len = 25 + handle.len() + data.len();
        {
            let mut state = server_state(&self.server);
            if state.rejects_writes {
                return Err(russh_sftp::protocol::StatusCode::Failure);
            }
            state.largest_write_request = state.largest_write_request.max(request_len);
        }
        let file = self
            .open_files
            .get_mut(&handle)
            .ok_or(russh_sftp::protocol::StatusCode::Failure)?;
        if !file.stopped_storing {
            let start = usize::try_from(offset).expect("the offset fits in memory");
            let end = start + data.len();
            file.content.resize(file.content.len().max(end), 0);
            file.content[start..end].copy_from_slice(&data);
        }
        if request_len > UPLOAD_ONLY_MAX_REQUEST {
            file.stopped_storing = true;
        }
        Ok(ok_status(id))
    }

    async fn close(
        &mut self,
        id: u32,
        handle: String,
    ) -> Result<russh_sftp::protocol::Status, Self::Error> {
        let file = self
            .open_files
            .remove(&handle)
            .ok_or(russh_sftp::protocol::StatusCode::Failure)?;
        server_state(&self.server)
            .published
            .insert(file.name, file.content);
        Ok(ok_status(id))
    }

    async fn remove(
        &mut self,
        _id: u32,
        filename: String,
    ) -> Result<russh_sftp::protocol::Status, Self::Error> {
        server_state(&self.server).remove_requests.push(filename);
        Err(self.unimplemented())
    }
}

/// SSH side of the upload-only server: password login and the SFTP subsystem.
struct UploadOnlySsh {
    server: UploadOnlyServer,
    channels: HashMap<russh::ChannelId, russh::Channel<russh::server::Msg>>,
}

impl russh::server::Handler for UploadOnlySsh {
    type Error = russh::Error;

    async fn auth_password(
        &mut self,
        user: &str,
        password: &str,
    ) -> Result<russh::server::Auth, Self::Error> {
        if password == UPLOAD_ONLY_PASSWORD {
            server_state(&self.server).logins.push(user.to_string());
            Ok(russh::server::Auth::Accept)
        } else {
            Ok(russh::server::Auth::reject())
        }
    }

    async fn channel_open_session(
        &mut self,
        channel: russh::Channel<russh::server::Msg>,
        reply: russh::server::ChannelOpenHandle,
        _session: &mut russh::server::Session,
    ) -> Result<(), Self::Error> {
        self.channels.insert(channel.id(), channel);
        reply.accept().await;
        Ok(())
    }

    async fn subsystem_request(
        &mut self,
        channel_id: russh::ChannelId,
        name: &str,
        session: &mut russh::server::Session,
    ) -> Result<(), Self::Error> {
        let channel = self.channels.remove(&channel_id);
        match channel {
            Some(channel) if name == "sftp" => {
                session.channel_success(channel_id)?;
                server_state(&self.server).sftp_sessions += 1;
                let sftp = UploadOnlySftp {
                    server: Arc::clone(&self.server),
                    open_files: HashMap::new(),
                    next_handle: 0,
                };
                russh_sftp::server::run(channel.into_stream(), sftp).await;
            }
            _ => session.channel_failure(channel_id)?,
        }
        Ok(())
    }
}

/// Serve one client on a loopback port and return the port with the server's state.
async fn start_upload_only_server() -> (u16, UploadOnlyServer) {
    let server = UploadOnlyServer::default();
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("a loopback port is free");
    let port = listener
        .local_addr()
        .expect("the listener has an address")
        .port();
    let config = Arc::new(russh::server::Config {
        auth_rejection_time: std::time::Duration::ZERO,
        keys: vec![
            PrivateKey::random(&mut safe_rng(), russh::keys::Algorithm::Ed25519)
                .expect("a host key is generated"),
        ],
        ..Default::default()
    });
    let handler = UploadOnlySsh {
        server: Arc::clone(&server),
        channels: HashMap::new(),
    };

    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("the client connects");
        let session = russh::server::run_stream(config, stream, handler)
            .await
            .expect("the SSH handshake starts");
        let _ = session.await;
    });

    (port, server)
}

fn upload_only_uploader(port: u16, dir: &std::path::Path) -> SftpUploader {
    let secrets = crate::config::MemorySecretStore::new();
    secrets
        .set(SecretKey::SftpPassword, UPLOAD_ONLY_PASSWORD)
        .expect("the password is stored");
    let config = SftpConfig {
        host: "127.0.0.1".to_string(),
        port,
        remote_dir: UPLOAD_ONLY_DIR.to_string(),
        ..valid_config()
    };

    SftpUploader::with_known_hosts(
        config,
        Arc::new(secrets),
        KnownHostsStore::new(dir.join("known_hosts")),
        Arc::new(RecordingPrompter::new(HostKeyDecision::TrustAndSave)),
    )
}

fn opened_paths(server: &UploadOnlyServer) -> Vec<String> {
    server_state(server)
        .opens
        .iter()
        .map(|(path, _)| path.clone())
        .collect()
}

#[tokio::test]
async fn test_upload_to_upload_only_server_writes_the_final_name_only() {
    let dir = unique_temp_dir("upload-only-upload");
    let (port, server) = start_upload_only_server().await;
    let uploader = upload_only_uploader(port, &dir);
    // Takes several write requests, and the server keeps them all only when
    // each one is small enough for it.
    let bytes: Vec<u8> = (0..UPLOAD_ONLY_MAX_REQUEST * 3 + 1000)
        .map(|index| (index % 251) as u8)
        .collect();

    let result = uploader
        .upload(
            "shot.png",
            UploadSource::Bytes(&bytes),
            &UploadOptions::default(),
            &no_progress,
        )
        .await
        .expect("an upload-only server accepts the file");

    assert_eq!(result.url, "https://cdn.example.com/shot.png");
    let state = server_state(&server);
    assert!(
        state.largest_write_request <= UPLOAD_ONLY_MAX_REQUEST,
        "a write request of {} bytes is more than the server reads whole",
        state.largest_write_request
    );
    assert_eq!(
        state.published,
        HashMap::from([(format!("{UPLOAD_ONLY_DIR}/shot.png"), bytes)]),
        "only the final file, complete, may reach a server that cannot rename or delete"
    );
    drop(state);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_upload_to_a_taken_name_keeps_the_earlier_file_and_writes_a_suffixed_one() {
    let dir = unique_temp_dir("upload-only-taken");
    let (port, server) = start_upload_only_server().await;
    let taken = format!("{UPLOAD_ONLY_DIR}/shot.png");
    server_state(&server)
        .published
        .insert(taken.clone(), b"earlier".to_vec());
    let uploader = upload_only_uploader(port, &dir);

    let result = uploader
        .upload(
            "shot.png",
            UploadSource::Bytes(b"later"),
            &UploadOptions::default(),
            &no_progress,
        )
        .await
        .expect("a taken name is not an upload failure");

    let written_name = result
        .url
        .strip_prefix("https://cdn.example.com/")
        .expect("the link is under the public base URL");
    let suffix = written_name
        .strip_prefix("shot-")
        .and_then(|rest| rest.strip_suffix(".png"))
        .expect("the suffix goes between the name and the extension");
    assert!(
        suffix.len() == 5
            && suffix
                .chars()
                .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)),
        "`{suffix}` must be five lowercase hex digits"
    );
    let written = format!("{UPLOAD_ONLY_DIR}/{written_name}");
    let state = server_state(&server);
    assert_eq!(
        state.published,
        HashMap::from([
            (taken.clone(), b"earlier".to_vec()),
            (written.clone(), b"later".to_vec()),
        ]),
        "the earlier file may already be shared, so it must stay as it was, \
         next to the file the new link opens"
    );
    assert!(
        state.remove_requests.is_empty(),
        "the earlier file is not ours to remove: {:?}",
        state.remove_requests
    );
    assert!(
        state
            .opens
            .iter()
            .all(|(_, flags)| flags.contains(russh_sftp::protocol::OpenFlags::EXCLUDE)),
        "neither open may replace a file that exists: {:?}",
        state.opens
    );
    drop(state);
    assert_eq!(opened_paths(&server), [taken, written]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_upload_reports_the_first_error_when_the_renamed_file_fails_the_same_way() {
    let dir = unique_temp_dir("upload-only-same-failure");
    let (port, server) = start_upload_only_server().await;
    let taken = format!("{UPLOAD_ONLY_DIR}/shot.png");
    let earlier = HashMap::from([(taken.clone(), b"earlier".to_vec())]);
    {
        let mut state = server_state(&server);
        state.published = earlier.clone();
        state.refuse_new_files = Some(russh_sftp::protocol::StatusCode::Failure);
    }
    let uploader = upload_only_uploader(port, &dir);

    let error = uploader
        .upload(
            "shot.png",
            UploadSource::Bytes(b"later"),
            &UploadOptions::default(),
            &no_progress,
        )
        .await
        .expect_err("the server creates no file");

    assert!(
        matches!(&error, UploadError::Io(message) if message.contains(&taken)),
        "the error must name the file the user asked for: {error:?}"
    );
    assert_eq!(
        opened_paths(&server).len(),
        2,
        "a generic failure gets one attempt under another name"
    );
    assert_eq!(server_state(&server).published, earlier);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_upload_reports_why_the_renamed_file_was_refused() {
    let dir = unique_temp_dir("upload-only-read-only");
    let (port, server) = start_upload_only_server().await;
    {
        let mut state = server_state(&server);
        state
            .published
            .insert(format!("{UPLOAD_ONLY_DIR}/shot.png"), b"earlier".to_vec());
        state.refuse_new_files = Some(russh_sftp::protocol::StatusCode::PermissionDenied);
    }
    let uploader = upload_only_uploader(port, &dir);

    let error = uploader
        .upload(
            "shot.png",
            UploadSource::Bytes(b"later"),
            &UploadOptions::default(),
            &no_progress,
        )
        .await
        .expect_err("a read-only directory takes no new file");

    assert!(
        matches!(&error, UploadError::Io(message) if message.contains("Permission denied")),
        "the specific answer must replace the generic one: {error:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_upload_does_not_try_another_name_when_the_directory_is_missing() {
    let dir = unique_temp_dir("upload-only-missing-dir");
    let (port, server) = start_upload_only_server().await;
    let mut uploader = upload_only_uploader(port, &dir);
    uploader.config.remote_dir = "/missing".to_string();

    let error = uploader
        .upload(
            "shot.png",
            UploadSource::Bytes(b"image"),
            &UploadOptions::default(),
            &no_progress,
        )
        .await
        .expect_err("a missing directory fails the upload");

    assert!(
        matches!(&error, UploadError::Io(message) if message.contains("No such file")),
        "the server's answer must reach the user: {error:?}"
    );
    assert_eq!(opened_paths(&server), ["/missing/shot.png"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_upload_with_a_rejected_write_asks_the_server_to_remove_the_file() {
    let dir = unique_temp_dir("upload-only-rejected-write");
    let (port, server) = start_upload_only_server().await;
    server_state(&server).rejects_writes = true;
    let uploader = upload_only_uploader(port, &dir);

    let result = uploader
        .upload(
            "shot.png",
            UploadSource::Bytes(b"image"),
            &UploadOptions::default(),
            &no_progress,
        )
        .await;

    assert!(
        matches!(result, Err(UploadError::Io(_))),
        "a rejected write must fail the upload: {result:?}"
    );
    assert_eq!(
        server_state(&server).remove_requests,
        vec![format!("{UPLOAD_ONLY_DIR}/shot.png")],
        "a regular server would keep the truncated file otherwise"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_connection_to_upload_only_server_logs_in_and_starts_sftp_without_writing() {
    let dir = unique_temp_dir("upload-only-test");
    let (port, server) = start_upload_only_server().await;
    let uploader = upload_only_uploader(port, &dir);

    uploader
        .test_connection()
        .await
        .expect("the login and the SFTP session are enough");

    let state = server_state(&server);
    assert_eq!(state.logins, vec!["maxim".to_string()]);
    assert_eq!(
        state.sftp_sessions, 1,
        "the server must start an SFTP session"
    );
    assert!(
        state.published.is_empty(),
        "testing the connection must not leave files on the server"
    );
    drop(state);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_file_upload_streams_multiple_chunks() {
    let dir = unique_temp_dir("upload-only-file");
    let (port, server) = start_upload_only_server().await;
    let uploader = upload_only_uploader(port, &dir);
    let contents: Vec<u8> = (0..UPLOAD_ONLY_MAX_REQUEST * 3 + 1234)
        .map(|index| (index % 251) as u8)
        .collect();
    let source_path = dir.join("clip.mp4");
    std::fs::write(&source_path, &contents).expect("the source file is written");
    let reports = Mutex::new(Vec::new());

    let result = uploader
        .upload(
            "clip.mp4",
            UploadSource::File(&source_path),
            &UploadOptions::default(),
            &|sent, total| {
                reports
                    .lock()
                    .expect("the report log is available")
                    .push((sent, total));
            },
        )
        .await
        .expect("an upload-only server accepts the file");

    assert_eq!(result.url, "https://cdn.example.com/clip.mp4");
    let state = server_state(&server);
    assert!(
        state.largest_write_request <= UPLOAD_ONLY_MAX_REQUEST,
        "a file must be sent in bounded chunks, not one request of {} bytes",
        state.largest_write_request
    );
    assert_eq!(
        state.published,
        HashMap::from([(format!("{UPLOAD_ONLY_DIR}/clip.mp4"), contents.clone())]),
        "the whole file must arrive unchanged"
    );
    drop(state);
    let reports = reports.into_inner().expect("the report log is available");
    assert_eq!(
        reports.last().copied(),
        Some((contents.len() as u64, contents.len() as u64)),
        "the last report must name the completed upload"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_file_upload_with_a_rejected_write_asks_the_server_to_remove_the_file() {
    let dir = unique_temp_dir("upload-only-file-rejected");
    let (port, server) = start_upload_only_server().await;
    server_state(&server).rejects_writes = true;
    let uploader = upload_only_uploader(port, &dir);
    let source_path = dir.join("clip.mp4");
    std::fs::write(&source_path, b"movie-bytes").expect("the source file is written");

    let result = uploader
        .upload(
            "clip.mp4",
            UploadSource::File(&source_path),
            &UploadOptions::default(),
            &no_progress,
        )
        .await;

    assert!(
        matches!(result, Err(UploadError::Io(_))),
        "a rejected write must fail the upload: {result:?}"
    );
    assert_eq!(
        server_state(&server).remove_requests,
        vec![format!("{UPLOAD_ONLY_DIR}/clip.mp4")],
        "a regular server would keep the truncated file otherwise"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
