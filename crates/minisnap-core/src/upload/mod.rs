use std::path::Path;

#[cfg(feature = "gdrive")]
pub mod gdrive;
#[cfg(feature = "gdrive")]
pub mod gdrive_auth;
pub mod known_hosts;
pub mod sftp;

#[cfg(feature = "gdrive")]
pub use gdrive::GoogleDriveUploader;
#[cfg(feature = "gdrive")]
pub use gdrive_auth::disconnect_google_drive;
pub use known_hosts::{HostKeyDecision, HostKeyPrompter, HostKeyStatus, KnownHostsStore};
pub use sftp::SftpUploader;

/// Options that influence one upload.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UploadOptions {
    pub make_public: bool,
}

/// Outcome of a successful upload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadResult {
    pub url: String,
    /// A non-fatal problem, such as a public link that could not be enabled.
    pub warning: Option<String>,
}

const REDACTED: &str = "[REDACTED]";

/// Remove bearer tokens and every non-empty secret from a message.
pub fn redact_secrets(message: &str, secrets: &[&str]) -> String {
    let mut redacted = redact_bearer_sequences(message);
    for secret in secrets {
        if secret.is_empty() {
            continue;
        }
        redacted = redacted.replace(secret, REDACTED);
    }
    redacted
}

fn redact_bearer_sequences(message: &str) -> String {
    const MARKER: &str = "bearer";

    let lower = message.to_ascii_lowercase();
    let mut output = String::with_capacity(message.len());
    let mut cursor = 0;

    while cursor < message.len() {
        let Some(relative) = lower[cursor..].find(MARKER) else {
            break;
        };
        let start = cursor + relative;
        let after = start + MARKER.len();

        let at_word_boundary = start == 0
            || !message[..start]
                .chars()
                .next_back()
                .is_some_and(|character| character.is_ascii_alphanumeric());
        let followed_by_space = message[after..]
            .chars()
            .next()
            .is_some_and(|character| character.is_ascii_whitespace());

        if !at_word_boundary || !followed_by_space {
            output.push_str(&message[cursor..after]);
            cursor = after;
            continue;
        }

        output.push_str(&message[cursor..after]);
        let rest = &message[after..];
        let Some(token_start) = rest
            .char_indices()
            .find(|(_, character)| !character.is_ascii_whitespace())
            .map(|(index, _)| index)
        else {
            output.push_str(rest);
            return output;
        };
        output.push_str(&rest[..token_start]);

        let token_length = rest[token_start..]
            .char_indices()
            .find(|(_, character)| {
                character.is_ascii_whitespace() || matches!(*character, '"' | '\'' | ',' | ';')
            })
            .map(|(index, _)| index)
            .unwrap_or(rest.len() - token_start);
        if token_length > 0 {
            output.push_str(REDACTED);
        }

        cursor = after + token_start + token_length;
    }

    output.push_str(&message[cursor..]);
    output
}

/// Reasons an upload could not be completed.
#[derive(Debug, thiserror::Error)]
pub enum UploadError {
    #[error("the upload settings are incomplete: {0}")]
    Config(String),
    #[error("authentication failed: {0}")]
    Auth(String),
    #[error("the server host key was not trusted: {0}")]
    HostKeyRejected(String),
    #[error("the connection failed: {0}")]
    Transport(String),
    #[error("the file could not be written: {0}")]
    Io(String),
    #[error("a stored secret could not be read: {0}")]
    Secret(String),
    #[error("this destination cannot upload a file: {0}")]
    UnsupportedSource(String),
}

impl UploadError {
    /// Rebuild the error with every secret removed from its message.
    pub(crate) fn with_redacted_secrets(self, secrets: &[String]) -> Self {
        let refs: Vec<&str> = secrets.iter().map(String::as_str).collect();
        let scrub = |message: String| redact_secrets(&message, &refs);

        match self {
            Self::Config(message) => Self::Config(scrub(message)),
            Self::Auth(message) => Self::Auth(scrub(message)),
            Self::HostKeyRejected(message) => Self::HostKeyRejected(scrub(message)),
            Self::Transport(message) => Self::Transport(scrub(message)),
            Self::Io(message) => Self::Io(scrub(message)),
            Self::Secret(message) => Self::Secret(scrub(message)),
            Self::UnsupportedSource(message) => Self::UnsupportedSource(scrub(message)),
        }
    }
}

/// Join the public base URL with a remote filename.
pub fn join_public_url(base_url: &str, filename: &str) -> Result<String, UploadError> {
    let base = base_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err(UploadError::Config(
            "the public base URL is empty".to_string(),
        ));
    }

    if !is_plain_filename(filename) {
        return Err(UploadError::Config(format!(
            "`{filename}` is not a plain filename"
        )));
    }

    Ok(format!("{base}/{filename}"))
}

/// Whether a value is a single path segment without traversal.
pub(crate) fn is_plain_filename(filename: &str) -> bool {
    !filename.is_empty()
        && filename != "."
        && filename != ".."
        && !filename.contains('/')
        && !filename.contains('\\')
}

/// Content of one upload.
pub enum UploadSource<'a> {
    /// An encoded image already held in memory.
    Bytes(&'a [u8]),
    /// A file read and sent in bounded chunks.
    File(&'a Path),
}

/// A backend that stores a file and returns its public URL.
#[async_trait::async_trait]
pub trait Uploader: Send + Sync {
    /// Upload `source` under `filename` and report progress in bytes.
    async fn upload(
        &self,
        filename: &str,
        source: UploadSource<'_>,
        opts: &UploadOptions,
        progress: &(dyn Fn(u64, u64) + Send + Sync),
    ) -> Result<UploadResult, UploadError>;
}

#[cfg(test)]
#[path = "upload_tests.rs"]
mod tests;
