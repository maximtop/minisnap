use std::path::{Path, PathBuf};
use std::sync::Arc;

use russh::client::AuthResult;
use russh::keys::agent::AgentIdentity;
use russh::keys::agent::client::AgentClient;
use russh::keys::{PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh_sftp::client::SftpSession;
use russh_sftp::protocol::{OpenFlags, StatusCode};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::config::{SecretKey, SecretStore, SftpAuthMode, SftpConfig};
use crate::upload::known_hosts::{
    HostKeyDecision, HostKeyPrompter, HostKeyStatus, KnownHostsStore,
};
use crate::upload::{
    UploadError, UploadOptions, UploadResult, UploadSource, Uploader, is_plain_filename,
    join_public_url,
};

/// Check the settings needed to reach the server and publish the uploaded file.
pub fn validate_sftp_config(
    config: &SftpConfig,
    require_public_url: bool,
) -> Result<(), UploadError> {
    if config.host.trim().is_empty() {
        return Err(UploadError::Config("the SFTP host is missing".to_string()));
    }
    if config.port == 0 {
        return Err(UploadError::Config(
            "the SFTP port must be between 1 and 65535".to_string(),
        ));
    }
    if config.username.trim().is_empty() {
        return Err(UploadError::Config(
            "the SFTP username is missing".to_string(),
        ));
    }
    if config.remote_dir.trim().is_empty() {
        return Err(UploadError::Config(
            "the remote directory is missing".to_string(),
        ));
    }
    if let SftpAuthMode::PrivateKeyFile { path } = &config.auth_mode
        && path.as_os_str().is_empty()
    {
        return Err(UploadError::Config(
            "the private key path is missing".to_string(),
        ));
    }
    if require_public_url && config.public_base_url.trim().is_empty() {
        return Err(UploadError::Config(
            "the public base URL is missing".to_string(),
        ));
    }

    Ok(())
}

/// Join a remote directory with a single filename.
pub fn join_remote_path(remote_dir: &str, filename: &str) -> Result<String, UploadError> {
    let directory = remote_dir.trim();
    if directory.is_empty() {
        return Err(UploadError::Config(
            "the remote directory is missing".to_string(),
        ));
    }
    if !is_plain_filename(filename) {
        return Err(UploadError::Config(format!(
            "`{filename}` is not a plain filename"
        )));
    }

    Ok(format!("{}/{}", directory.trim_end_matches('/'), filename))
}

/// Timeout applied to one network or SFTP operation.
pub const SFTP_OP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// Compare the server key with the known hosts file and apply a prompt decision.
pub(crate) async fn verify_server_key(
    known_hosts: &KnownHostsStore,
    prompter: &dyn HostKeyPrompter,
    host: &str,
    port: u16,
    server_public_key: &russh::keys::PublicKey,
) -> Result<bool, String> {
    let blob = server_public_key
        .to_bytes()
        .map_err(|err| format!("the server host key could not be encoded: {err}"))?;
    let key_type = server_public_key.algorithm().as_str().to_string();

    let status = known_hosts
        .evaluate_host_key(host, port, &key_type, &blob)
        .map_err(|err| err.to_string())?;

    let decision = match &status {
        HostKeyStatus::Matched => return Ok(true),
        HostKeyStatus::Unknown { .. } | HostKeyStatus::Mismatch { .. } => {
            prompter.prompt(status).await
        }
    };

    let accepted = match decision {
        HostKeyDecision::TrustAndSave | HostKeyDecision::ReplaceAndContinue => decision,
        HostKeyDecision::Cancel => return Ok(false),
    };

    known_hosts
        .apply_tofu_decision(host, port, &key_type, &blob, accepted)
        .map_err(|err| err.to_string())
}

/// Reasons the SSH handshake failed.
#[derive(Debug, thiserror::Error)]
enum HandlerError {
    #[error("{0}")]
    Ssh(#[from] russh::Error),
    #[error("{0}")]
    HostKey(String),
}

/// Client handler that runs the host key check before authentication.
struct SftpClientHandler {
    known_hosts: KnownHostsStore,
    prompter: Arc<dyn HostKeyPrompter>,
    host: String,
    port: u16,
    prompt_active: tokio::sync::watch::Sender<bool>,
}

impl russh::client::Handler for SftpClientHandler {
    type Error = HandlerError;

    async fn check_server_key(
        &mut self,
        server_host_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let PublicKeyOrCertificate::PublicKey { key, .. } = server_host_key else {
            return Err(HandlerError::HostKey(
                "server host certificates are not supported".to_string(),
            ));
        };

        let _ = self.prompt_active.send(true);
        let _pause = PromptActiveGuard {
            sender: self.prompt_active.clone(),
        };

        verify_server_key(
            &self.known_hosts,
            self.prompter.as_ref(),
            &self.host,
            self.port,
            key,
        )
        .await
        .map_err(HandlerError::HostKey)
    }
}

/// Unpauses the handshake deadline even when the prompt panics or is cancelled.
struct PromptActiveGuard {
    sender: tokio::sync::watch::Sender<bool>,
}

impl Drop for PromptActiveGuard {
    fn drop(&mut self) {
        let _ = self.sender.send(false);
    }
}

/// Credentials loaded from the secret store for one connection.
struct SecretValues {
    password: Option<String>,
    passphrase: Option<String>,
}

impl SecretValues {
    /// Every non-empty secret, used to scrub error messages.
    fn redaction_list(&self) -> Vec<String> {
        [self.password.as_deref(), self.passphrase.as_deref()]
            .into_iter()
            .flatten()
            .filter(|secret| !secret.is_empty())
            .map(str::to_string)
            .collect()
    }
}

/// Uploads screenshot bytes or exported recording files over SFTP and verifies server host keys.
pub struct SftpUploader {
    config: SftpConfig,
    secrets: Arc<dyn SecretStore>,
    known_hosts: KnownHostsStore,
    prompter: Arc<dyn HostKeyPrompter>,
}

impl SftpUploader {
    /// Create an uploader that uses the user's known hosts file.
    pub fn new(
        config: SftpConfig,
        secrets: Arc<dyn SecretStore>,
        prompter: Arc<dyn HostKeyPrompter>,
    ) -> Self {
        Self::with_known_hosts(config, secrets, KnownHostsStore::default(), prompter)
    }

    /// Create an uploader that uses the supplied known hosts store.
    pub fn with_known_hosts(
        config: SftpConfig,
        secrets: Arc<dyn SecretStore>,
        known_hosts: KnownHostsStore,
        prompter: Arc<dyn HostKeyPrompter>,
    ) -> Self {
        Self {
            config,
            secrets,
            known_hosts,
            prompter,
        }
    }

    /// Verify the host key, the login, and that the server starts an SFTP session.
    ///
    /// Nothing is written: an upload-only server publishes every file it
    /// receives and cannot delete it, so a probe file would stay there for good.
    pub async fn test_connection(&self) -> Result<(), UploadError> {
        validate_sftp_config(&self.config, false)?;

        let secrets = self.secret_values()?;
        let redactions = secrets.redaction_list();
        let sftp = self
            .connect(&secrets)
            .await
            .map_err(|err| err.with_redacted_secrets(&redactions))?;

        let _ = cleanup_timeout(sftp.close()).await;
        Ok(())
    }

    fn secret_values(&self) -> Result<SecretValues, UploadError> {
        Ok(SecretValues {
            password: self
                .secrets
                .get(SecretKey::SftpPassword)
                .map_err(|err| UploadError::Secret(err.to_string()))?,
            passphrase: self
                .secrets
                .get(SecretKey::SshKeyPassphrase)
                .map_err(|err| UploadError::Secret(err.to_string()))?,
        })
    }

    /// Write the file straight to its final name.
    ///
    /// The upload itself needs only open, write and close, because upload-only
    /// servers answer nothing else: a temporary file could be neither renamed
    /// nor removed there.
    ///
    /// The file is opened exclusively, so a name that is already taken does not
    /// replace a file whose link may already be shared: the upload goes to a
    /// name with a random suffix instead, and the returned URL points at the
    /// name that was written.
    async fn run_upload(
        &self,
        filename: &str,
        source: UploadSource<'_>,
        secrets: &SecretValues,
        progress: &(dyn Fn(u64, u64) + Send + Sync),
    ) -> Result<UploadResult, UploadError> {
        let sftp = self.connect(secrets).await?;

        let (mut file, written_name, written_path) =
            create_under_free_name(&sftp, &self.config.remote_dir, filename).await?;
        let written_bytes = match write_source(&mut file, &written_path, source, progress).await {
            Ok(written_bytes) => written_bytes,
            Err(err) => {
                // A regular server keeps the partly written file, so try to take it
                // back. An upload-only server publishes it once the handle is
                // closed and cannot remove it, so the log names the file left
                // behind.
                drop(file);
                let removed = cleanup_timeout(sftp.remove_file(written_path.as_str())).await;
                if !matches!(removed, Some(Ok(()))) {
                    tracing::warn!(
                        path = %written_path,
                        "the truncated file could not be removed and may stay on the server"
                    );
                }
                return Err(err);
            }
        };

        let _ = cleanup_timeout(sftp.close()).await;
        tracing::info!(
            path = %written_path,
            bytes = written_bytes,
            "file uploaded over SFTP"
        );

        Ok(UploadResult {
            url: join_public_url(&self.config.public_base_url, &written_name)?,
            warning: None,
        })
    }

    async fn connect(&self, secrets: &SecretValues) -> Result<SftpSession, UploadError> {
        let (prompt_tx, prompt_rx) = tokio::sync::watch::channel(false);
        let handler = SftpClientHandler {
            known_hosts: self.known_hosts.clone(),
            prompter: Arc::clone(&self.prompter),
            host: self.config.host.clone(),
            port: self.config.port,
            prompt_active: prompt_tx,
        };
        let connect_config = Arc::new(sftp_client_config());
        let address = (self.config.host.as_str(), self.config.port);
        // Only the TCP connect is timed out outright: the SSH handshake may wait
        // for the user to answer the host key dialog, which pauses its deadline.
        let stream = op_timeout(tokio::net::TcpStream::connect(address))
            .await?
            .map_err(|err| {
                UploadError::Transport(format!(
                    "could not connect to {}:{}: {err}",
                    self.config.host, self.config.port
                ))
            })?;
        let mut handle = run_with_pausable_timeout(
            russh::client::connect_stream(connect_config, stream, handler),
            prompt_rx,
            SFTP_OP_TIMEOUT,
        )
        .await?
        .map_err(map_connect_error)?;

        op_timeout(authenticate(&mut handle, &self.config, secrets)).await??;

        let channel = op_timeout(handle.channel_open_session())
            .await?
            .map_err(|err| UploadError::Transport(err.to_string()))?;
        op_timeout(channel.request_subsystem(true, "sftp"))
            .await?
            .map_err(|err| UploadError::Transport(err.to_string()))?;

        op_timeout(SftpSession::new(channel.into_stream()))
            .await?
            .map_err(|err| UploadError::Transport(err.to_string()))
    }
}

fn sftp_client_config() -> russh::client::Config {
    let mut config = russh::client::Config::default();
    // Keep the russh 0.54 fallbacks for servers that require HMAC-SHA1.
    config
        .preferred
        .mac
        .to_mut()
        .extend([russh::mac::HMAC_SHA1_ETM, russh::mac::HMAC_SHA1]);
    config
}

/// Timeout applied to one best-effort teardown operation.
const CLEANUP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
/// Data sent in one write request.
///
/// The whole request must stay under 32 KiB: some servers acknowledge a larger
/// one and then keep only the first write of the file. 30000 is what libssh2 sends.
const WRITE_CHUNK_SIZE: usize = 30000;
/// Minimum interval between progress reports while a file is streamed.
const PROGRESS_REPORT_INTERVAL: std::time::Duration = std::time::Duration::from_millis(100);

/// Run one operation under [`SFTP_OP_TIMEOUT`].
async fn op_timeout<T>(future: impl std::future::Future<Output = T>) -> Result<T, UploadError> {
    tokio::time::timeout(SFTP_OP_TIMEOUT, future)
        .await
        .map_err(|_| {
            UploadError::Transport(format!(
                "the SFTP operation timed out after {} seconds",
                SFTP_OP_TIMEOUT.as_secs()
            ))
        })
}

/// Run one best-effort teardown operation, ignoring slow or failed cleanups.
async fn cleanup_timeout<T>(future: impl std::future::Future<Output = T>) -> Option<T> {
    tokio::time::timeout(CLEANUP_TIMEOUT, future).await.ok()
}

/// Run `future` with a deadline that pauses while a prompt is active.
///
/// While the user answers the host key dialog the deadline does not run, so a
/// silent banner or handshake hang is still caught without aborting the prompt.
async fn run_with_pausable_timeout<T, Fut>(
    future: Fut,
    mut prompt_active: tokio::sync::watch::Receiver<bool>,
    timeout: std::time::Duration,
) -> Result<T, UploadError>
where
    Fut: std::future::Future<Output = T>,
{
    tokio::pin!(future);

    loop {
        if *prompt_active.borrow_and_update() {
            tokio::select! {
                result = &mut future => return Ok(result),
                changed = prompt_active.changed() => {
                    if changed.is_err() {
                        return Ok(future.await);
                    }
                }
            }
        } else {
            tokio::select! {
                result = &mut future => return Ok(result),
                _ = tokio::time::sleep(timeout) => {
                    return Err(UploadError::Transport(format!(
                        "the SSH handshake timed out after {} seconds",
                        timeout.as_secs()
                    )));
                }
                changed = prompt_active.changed() => {
                    if changed.is_err() {
                        return Ok(future.await);
                    }
                }
            }
        }
    }
}

#[async_trait::async_trait]
impl Uploader for SftpUploader {
    async fn upload(
        &self,
        filename: &str,
        source: UploadSource<'_>,
        _opts: &UploadOptions,
        progress: &(dyn Fn(u64, u64) + Send + Sync),
    ) -> Result<UploadResult, UploadError> {
        validate_sftp_config(&self.config, true)?;

        let secrets = self.secret_values()?;
        let redactions = secrets.redaction_list();
        self.run_upload(filename, source, &secrets, progress)
            .await
            .map_err(|err| err.with_redacted_secrets(&redactions))
    }
}

/// What the server or the SFTP session answered a request with.
type SftpError = russh_sftp::client::error::Error;

/// Create `filename` in `remote_dir`, or a file with a suffixed name when
/// that name is taken. Returns the file with the name and path it got.
async fn create_under_free_name(
    sftp: &SftpSession,
    remote_dir: &str,
    filename: &str,
) -> Result<(russh_sftp::client::fs::File, String, String), UploadError> {
    let requested_path = join_remote_path(remote_dir, filename)?;
    let first_error = match create_new(sftp, &requested_path).await? {
        Ok(file) => return Ok((file, filename.to_string(), requested_path)),
        // SFTP has no status for a taken name, so servers answer the generic
        // one. Only that answer is worth another name.
        Err(err) if is_generic_failure(&err) => err,
        Err(err) => return Err(create_error(&requested_path, &err)),
    };

    let renamed = add_random_suffix(filename);
    let renamed_path = join_remote_path(remote_dir, &renamed)?;
    match create_new(sftp, &renamed_path).await? {
        Ok(file) => Ok((file, renamed, renamed_path)),
        // The same answer for a free name: the name was not the reason.
        Err(err) if is_generic_failure(&err) => Err(create_error(&requested_path, &first_error)),
        // A specific answer says why no file can be created here.
        Err(err) => Err(create_error(&renamed_path, &err)),
    }
}

/// Open a new remote file for writing; the server refuses a taken name.
///
/// The outer error is our own timeout, the inner one is the server's answer.
async fn create_new(
    sftp: &SftpSession,
    path: &str,
) -> Result<Result<russh_sftp::client::fs::File, SftpError>, UploadError> {
    op_timeout(sftp.open_with_flags(
        path,
        OpenFlags::CREATE | OpenFlags::EXCLUDE | OpenFlags::WRITE,
    ))
    .await
}

fn is_generic_failure(err: &SftpError) -> bool {
    matches!(err, SftpError::Status(status) if status.status_code == StatusCode::Failure)
}

fn create_error(path: &str, err: &SftpError) -> UploadError {
    UploadError::Io(format!("could not create {path}: {err}"))
}

/// Insert `-` and five random hex digits before the extension: `shot.png`
/// becomes `shot-a3f9c.png`.
fn add_random_suffix(filename: &str) -> String {
    let suffix = rand::random::<u32>() & 0xF_FFFF;
    match filename.rsplit_once('.') {
        Some((stem, extension)) => format!("{stem}-{suffix:05x}.{extension}"),
        None => format!("{filename}-{suffix:05x}"),
    }
}

/// Upload bytes or a file over the open session in bounded chunks.
///
/// Every remote write, the flush, and the shutdown have their own timeout, so a
/// stalled server fails the upload instead of hanging it. A file is read one
/// chunk at a time into a reused buffer, so a long recording never has to fit in
/// memory.
async fn write_source(
    file: &mut russh_sftp::client::fs::File,
    path: &str,
    source: UploadSource<'_>,
    progress: &(dyn Fn(u64, u64) + Send + Sync),
) -> Result<u64, UploadError> {
    let total = match &source {
        UploadSource::Bytes(bytes) => bytes.len() as u64,
        UploadSource::File(source_path) => {
            let metadata = tokio::fs::metadata(source_path).await.map_err(|err| {
                UploadError::Io(format!("could not read {}: {err}", source_path.display()))
            })?;
            metadata.len()
        }
    };
    let mut reporter = ProgressReporter::new(progress, total);

    match source {
        UploadSource::Bytes(bytes) => {
            for chunk in bytes.chunks(WRITE_CHUNK_SIZE) {
                write_chunk(file, path, chunk).await?;
                reporter.advance(chunk.len() as u64);
            }
        }
        UploadSource::File(source_path) => {
            let mut reader = tokio::fs::File::open(source_path).await.map_err(|err| {
                UploadError::Io(format!("could not read {}: {err}", source_path.display()))
            })?;
            let mut buffer = vec![0u8; WRITE_CHUNK_SIZE];
            loop {
                let read = reader.read(&mut buffer).await.map_err(|err| {
                    UploadError::Io(format!("could not read {}: {err}", source_path.display()))
                })?;
                if read == 0 {
                    break;
                }
                write_chunk(file, path, &buffer[..read]).await?;
                reporter.advance(read as u64);
            }
        }
    }

    // `write_all` only queues the requests; the server's answers arrive here.
    op_timeout(file.flush())
        .await?
        .map_err(|err| UploadError::Io(format!("could not finish writing {path}: {err}")))?;
    op_timeout(file.shutdown())
        .await?
        .map_err(|err| UploadError::Io(format!("could not close {path}: {err}")))?;
    reporter.finish();
    Ok(reporter.sent())
}

/// Write one bounded chunk to the remote file.
async fn write_chunk(
    file: &mut russh_sftp::client::fs::File,
    path: &str,
    chunk: &[u8],
) -> Result<(), UploadError> {
    op_timeout(file.write_all(chunk))
        .await?
        .map_err(|err| UploadError::Io(format!("could not write {path}: {err}")))
}

/// Throttled progress reporting for one upload.
struct ProgressReporter<'a> {
    progress: &'a (dyn Fn(u64, u64) + Send + Sync),
    total: u64,
    sent: u64,
    last_report: std::time::Instant,
}

impl<'a> ProgressReporter<'a> {
    fn new(progress: &'a (dyn Fn(u64, u64) + Send + Sync), total: u64) -> Self {
        Self {
            progress,
            total,
            sent: 0,
            last_report: std::time::Instant::now(),
        }
    }

    fn sent(&self) -> u64 {
        self.sent
    }

    fn advance(&mut self, bytes: u64) {
        self.sent += bytes;
        if self.last_report.elapsed() >= PROGRESS_REPORT_INTERVAL {
            self.report();
        }
    }

    fn finish(&mut self) {
        self.report();
    }

    fn report(&mut self) {
        (self.progress)(self.sent, self.total);
        self.last_report = std::time::Instant::now();
    }
}

async fn authenticate(
    handle: &mut russh::client::Handle<SftpClientHandler>,
    config: &SftpConfig,
    secrets: &SecretValues,
) -> Result<(), UploadError> {
    let username = config.username.clone();
    let outcome = match &config.auth_mode {
        SftpAuthMode::SshAgent => authenticate_with_agent(handle, &username).await?,
        SftpAuthMode::PrivateKeyFile { path } => {
            authenticate_with_key_file(handle, &username, path, secrets.passphrase.as_deref())
                .await?
        }
        SftpAuthMode::Password => {
            let password = secrets.password.clone().ok_or_else(|| {
                UploadError::Auth("the SFTP password is missing from the keychain".to_string())
            })?;
            handle
                .authenticate_password(username, password)
                .await
                .map_err(|err| UploadError::Transport(err.to_string()))?
        }
    };

    if outcome == AuthResult::Success {
        Ok(())
    } else {
        Err(UploadError::Auth(
            "the SFTP server rejected the credentials".to_string(),
        ))
    }
}

async fn authenticate_with_agent(
    handle: &mut russh::client::Handle<SftpClientHandler>,
    username: &str,
) -> Result<AuthResult, UploadError> {
    let mut agent = AgentClient::connect_env()
        .await
        .map_err(|err| UploadError::Auth(format!("the SSH agent is unavailable: {err}")))?;
    let identities = agent
        .request_identities()
        .await
        .map_err(|err| UploadError::Auth(format!("the SSH agent could not list keys: {err}")))?;

    let keys = plain_agent_keys(identities)?;

    let mut last = AuthResult::Failure {
        remaining_methods: russh::MethodSet::empty(),
        partial_success: false,
    };
    let hash_alg = handle
        .best_supported_rsa_hash()
        .await
        .map_err(|err| UploadError::Transport(err.to_string()))?
        .flatten();

    for key in keys {
        last = handle
            .authenticate_publickey_with(username.to_string(), key, hash_alg, &mut agent)
            .await
            .map_err(|err| UploadError::Auth(format!("the SSH agent failed to sign: {err}")))?;
        if last == AuthResult::Success {
            break;
        }
    }

    Ok(last)
}

/// Keep the agent's plain public keys; minisnap does not authenticate with certificates.
fn plain_agent_keys(
    identities: Vec<AgentIdentity>,
) -> Result<Vec<russh::keys::PublicKey>, UploadError> {
    if identities.is_empty() {
        return Err(UploadError::Auth(
            "the SSH agent holds no identities".to_string(),
        ));
    }

    let keys: Vec<_> = identities
        .into_iter()
        .filter_map(|identity| match identity {
            AgentIdentity::PublicKey { key, .. } => Some(key),
            AgentIdentity::Certificate { .. } => None,
        })
        .collect();
    if keys.is_empty() {
        return Err(UploadError::Auth(
            "the SSH agent holds only certificates, which minisnap does not use".to_string(),
        ));
    }

    Ok(keys)
}

/// Expand a leading `~` or `~/` using the current user's home directory.
pub(crate) fn expand_tilde_path(path: &Path) -> PathBuf {
    let Some(text) = path.to_str() else {
        return path.to_path_buf();
    };
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return path.to_path_buf();
    };

    if text == "~" {
        return home;
    }
    if let Some(rest) = text.strip_prefix("~/") {
        return home.join(rest);
    }

    path.to_path_buf()
}

async fn authenticate_with_key_file(
    handle: &mut russh::client::Handle<SftpClientHandler>,
    username: &str,
    path: &Path,
    passphrase: Option<&str>,
) -> Result<AuthResult, UploadError> {
    let path = expand_tilde_path(path);
    let key = russh::keys::load_secret_key(&path, passphrase).map_err(|err| {
        UploadError::Auth(format!(
            "the private key {} could not be loaded: {err}",
            path.display()
        ))
    })?;
    let hash_alg = handle
        .best_supported_rsa_hash()
        .await
        .map_err(|err| UploadError::Transport(err.to_string()))?
        .flatten();

    handle
        .authenticate_publickey(
            username.to_string(),
            PrivateKeyWithHashAlg::new(Arc::new(key), hash_alg),
        )
        .await
        .map_err(|err| UploadError::Transport(err.to_string()))
}

fn map_connect_error(err: HandlerError) -> UploadError {
    match err {
        HandlerError::HostKey(reason) => UploadError::HostKeyRejected(reason),
        HandlerError::Ssh(russh::Error::UnknownKey) => {
            UploadError::HostKeyRejected("the server host key was not trusted".to_string())
        }
        HandlerError::Ssh(err) => UploadError::Transport(err.to_string()),
    }
}

#[cfg(test)]
#[path = "sftp_tests.rs"]
mod tests;
