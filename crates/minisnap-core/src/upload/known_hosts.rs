use std::fs;
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use hmac::{Hmac, Mac};
use sha1::Sha1;
use sha2::{Digest, Sha256};

use super::UploadError;

type HmacSha1 = Hmac<Sha1>;

const DEFAULT_PORT: u16 = 22;
const SSH_DIRECTORY: &str = ".ssh";
const KNOWN_HOSTS_FILE: &str = "known_hosts";
const DIRECTORY_MODE: u32 = 0o700;
const FILE_MODE: u32 = 0o600;

/// Result of comparing a server key against the known hosts file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostKeyStatus {
    Matched,
    Unknown {
        host: String,
        key_type: String,
        fingerprint_sha256: String,
    },
    Mismatch {
        host: String,
        key_type: String,
        old_fingerprint: String,
        new_fingerprint: String,
    },
}

/// What the user chose in a host key prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostKeyDecision {
    TrustAndSave,
    ReplaceAndContinue,
    Cancel,
}

/// Asks the user whether an unknown or changed host key may be used.
#[async_trait::async_trait]
pub trait HostKeyPrompter: Send + Sync {
    async fn prompt(&self, status: HostKeyStatus) -> HostKeyDecision;
}

/// Trust-On-First-Use storage backed by an OpenSSH known hosts file.
#[derive(Debug, Clone)]
pub struct KnownHostsStore {
    path: PathBuf,
}

impl KnownHostsStore {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// `~/.ssh/known_hosts` of the current user.
    pub fn default_path() -> PathBuf {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default()
            .join(SSH_DIRECTORY)
            .join(KNOWN_HOSTS_FILE)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Host token used inside the known hosts file.
    pub fn format_openssh_host(host: &str, port: u16) -> String {
        if port == DEFAULT_PORT {
            host.to_string()
        } else {
            format!("[{host}]:{port}")
        }
    }

    /// `SHA256:<base64>` fingerprint of a raw key blob.
    pub fn sha256_fingerprint(key_blob: &[u8]) -> String {
        let digest = Sha256::digest(key_blob);
        format!("SHA256:{}", STANDARD.encode(digest).trim_end_matches('='))
    }

    /// Compare a server key with the stored entry for the same host and type.
    pub fn evaluate_host_key(
        &self,
        host: &str,
        port: u16,
        key_type: &str,
        key_blob: &[u8],
    ) -> Result<HostKeyStatus, UploadError> {
        let token = Self::format_openssh_host(host, port);
        let encoded_blob = STANDARD.encode(key_blob);
        let new_fingerprint = Self::sha256_fingerprint(key_blob);

        let entries: Vec<KnownHostEntry> = self
            .read_lines()?
            .iter()
            .filter_map(|line| parse_entry(line))
            .filter(|entry| entry.is_match_for(&token, key_type))
            .collect();

        if entries
            .iter()
            .any(|entry| entry.revoked && entry.key == encoded_blob)
        {
            return Err(UploadError::HostKeyRejected(format!(
                "the server host key for {host} is revoked"
            )));
        }

        let mut mismatch = None;
        for entry in entries.iter().filter(|entry| !entry.revoked) {
            if entry.key == encoded_blob {
                return Ok(HostKeyStatus::Matched);
            }

            if mismatch.is_none() {
                mismatch = Some(HostKeyStatus::Mismatch {
                    host: host.to_string(),
                    key_type: key_type.to_string(),
                    old_fingerprint: fingerprint_for_entry(entry),
                    new_fingerprint: new_fingerprint.clone(),
                });
            }
        }

        if let Some(status) = mismatch {
            return Ok(status);
        }

        Ok(HostKeyStatus::Unknown {
            host: host.to_string(),
            key_type: key_type.to_string(),
            fingerprint_sha256: new_fingerprint,
        })
    }

    /// Apply a prompt decision and report whether an entry was written.
    pub fn apply_tofu_decision(
        &self,
        host: &str,
        port: u16,
        key_type: &str,
        key_blob: &[u8],
        decision: HostKeyDecision,
    ) -> Result<bool, UploadError> {
        if decision == HostKeyDecision::Cancel {
            return Ok(false);
        }

        let token = Self::format_openssh_host(host, port);
        let encoded_blob = STANDARD.encode(key_blob);
        let entry_line = format!("{token} {key_type} {encoded_blob}");
        let mut output: Vec<String> = Vec::new();
        let mut written = false;

        for line in self.read_lines()? {
            let Some(entry) = parse_entry(&line) else {
                output.push(line);
                continue;
            };

            if !entry.is_match_for(&token, key_type) {
                output.push(line);
                continue;
            }

            if entry.revoked {
                if entry.key == encoded_blob {
                    return Err(UploadError::HostKeyRejected(format!(
                        "the server host key for {host} is revoked"
                    )));
                }
                output.push(line);
                continue;
            }

            if written {
                continue;
            }

            if entry.covers_whole_host_field() {
                output.push(entry_line.clone());
            } else {
                let remaining: Vec<&str> = entry
                    .hosts
                    .split(',')
                    .filter(|candidate| *candidate != token)
                    .collect();
                if !remaining.is_empty() {
                    output.push(format!(
                        "{} {} {}",
                        remaining.join(","),
                        entry.key_type,
                        entry.key
                    ));
                }
                output.push(entry_line.clone());
            }
            written = true;
        }

        if !written {
            output.push(entry_line);
        }

        self.write_lines(&output)?;
        Ok(true)
    }

    fn read_lines(&self) -> Result<Vec<String>, UploadError> {
        match fs::read_to_string(&self.path) {
            Ok(contents) => Ok(contents.lines().map(str::to_string).collect()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(err) => Err(UploadError::Io(format!(
                "could not read {}: {err}",
                self.path.display()
            ))),
        }
    }

    fn write_lines(&self, lines: &[String]) -> Result<(), UploadError> {
        let directory = self
            .path
            .parent()
            .ok_or_else(|| UploadError::Io("the known hosts path has no directory".to_string()))?;

        fs::create_dir_all(directory).map_err(|err| {
            UploadError::Io(format!("could not create {}: {err}", directory.display()))
        })?;
        fs::set_permissions(directory, fs::Permissions::from_mode(DIRECTORY_MODE)).map_err(
            |err| UploadError::Io(format!("could not restrict {}: {err}", directory.display())),
        )?;

        let mut body = lines.join("\n");
        if !lines.is_empty() {
            body.push('\n');
        }

        let temp_path = directory.join(format!(".known_hosts-{:04x}.tmp", rand::random::<u16>()));
        let write_result = (|| -> std::io::Result<()> {
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(FILE_MODE)
                .open(&temp_path)?;
            file.write_all(body.as_bytes())?;
            file.flush()
        })();

        if let Err(err) = write_result {
            let _ = fs::remove_file(&temp_path);
            return Err(UploadError::Io(format!(
                "could not write {}: {err}",
                self.path.display()
            )));
        }

        if let Err(err) = fs::set_permissions(&temp_path, fs::Permissions::from_mode(FILE_MODE)) {
            let _ = fs::remove_file(&temp_path);
            return Err(UploadError::Io(format!(
                "could not restrict {}: {err}",
                self.path.display()
            )));
        }

        match fs::rename(&temp_path, &self.path) {
            Ok(()) => Ok(()),
            Err(err) => {
                let _ = fs::remove_file(&temp_path);
                Err(UploadError::Io(format!(
                    "could not replace {}: {err}",
                    self.path.display()
                )))
            }
        }
    }
}

impl Default for KnownHostsStore {
    fn default() -> Self {
        Self::new(Self::default_path())
    }
}

/// One parsed line of a known hosts file.
struct KnownHostEntry {
    hosts: String,
    key_type: String,
    key: String,
    /// Whether the entry carries the OpenSSH `@revoked` marker.
    revoked: bool,
}

impl KnownHostEntry {
    /// Whether this entry covers the host token and key algorithm.
    fn is_match_for(&self, token: &str, key_type: &str) -> bool {
        self.key_type == key_type && host_field_matches(&self.hosts, token)
    }

    /// Whether replacing this line means dropping every host it names.
    fn covers_whole_host_field(&self) -> bool {
        let mut hosts = self.hosts.split(',');
        matches!((hosts.next(), hosts.next()), (Some(_), None))
            || self.hosts.split(',').any(|token| token.starts_with("|1|"))
    }
}

/// Whether any host token of a comma-separated field matches `token`.
fn host_field_matches(hosts: &str, token: &str) -> bool {
    hosts.split(',').any(|candidate| {
        if candidate.starts_with("|1|") {
            hashed_host_matches(candidate, token)
        } else {
            candidate == token
        }
    })
}

/// Verify an OpenSSH `|1|<base64 salt>|<base64 HMAC-SHA1>` host token.
fn hashed_host_matches(hashed: &str, token: &str) -> bool {
    let mut parts = hashed.split('|');
    if parts.next() != Some("") || parts.next() != Some("1") {
        return false;
    }
    let (Some(salt_b64), Some(hash_b64)) = (parts.next(), parts.next()) else {
        return false;
    };
    if parts.next().is_some() {
        return false;
    }

    let Ok(salt) = STANDARD.decode(salt_b64) else {
        return false;
    };
    let Ok(expected) = STANDARD.decode(hash_b64) else {
        return false;
    };
    let Ok(mut mac) = HmacSha1::new_from_slice(&salt) else {
        return false;
    };
    mac.update(token.as_bytes());
    mac.verify_slice(&expected).is_ok()
}

/// Parse one line, skipping comments and unsupported markers.
fn parse_entry(line: &str) -> Option<KnownHostEntry> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }

    let marker = trimmed.split_whitespace().next()?;
    let (revoked, rest) = if marker.starts_with('@') {
        if marker != "@revoked" {
            return None;
        }
        (true, trimmed[marker.len()..].trim_start())
    } else {
        (false, trimmed)
    };

    let mut fields = rest.split_whitespace();
    let hosts = fields.next()?;
    let key_type = fields.next()?;
    let key = fields.next()?;

    Some(KnownHostEntry {
        hosts: hosts.to_string(),
        key_type: key_type.to_string(),
        key: key.to_string(),
        revoked,
    })
}

fn fingerprint_for_entry(entry: &KnownHostEntry) -> String {
    match STANDARD.decode(&entry.key) {
        Ok(blob) => KnownHostsStore::sha256_fingerprint(&blob),
        Err(_) => "SHA256:invalid".to_string(),
    }
}

#[cfg(test)]
#[path = "known_hosts_tests.rs"]
mod tests;
