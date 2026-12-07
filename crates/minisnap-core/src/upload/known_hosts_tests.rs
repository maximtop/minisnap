use super::*;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

fn unique_temp_dir(label: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let dir = std::env::temp_dir().join(format!(
        "minisnap-known-hosts-{label}-{}-{nanos}-{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("temp directory creation succeeds");
    dir
}

fn encode(blob: &[u8]) -> String {
    STANDARD.encode(blob)
}

/// Build the OpenSSH hashed host token for `host` with a fixed salt.
fn hashed_host(host: &str, salt: &[u8]) -> String {
    let mut mac = HmacSha1::new_from_slice(salt).expect("the HMAC key accepts any salt");
    mac.update(host.as_bytes());
    format!(
        "|1|{}|{}",
        STANDARD.encode(salt),
        STANDARD.encode(mac.finalize().into_bytes())
    )
}

fn sample_known_hosts() -> String {
    format!(
        "# known hosts written by another tool\n\
             @cert-authority *.example.com ssh-ed25519 {}\n\
             |1|hashedsalt|hashedhost ssh-ed25519 {}\n\
             files.example.com,10.0.0.5 ssh-ed25519 {}\n\
             [files.example.com]:2222 ssh-ed25519 {}\n\
             other.example.com ssh-rsa {}\n",
        encode(b"cert-authority-key"),
        encode(b"first-key"),
        encode(b"first-key"),
        encode(b"port-key"),
        encode(b"other-key"),
    )
}

#[test]
fn test_format_openssh_host_and_sha256_fingerprint() {
    assert_eq!(
        KnownHostsStore::format_openssh_host("files.example.com", 22),
        "files.example.com"
    );
    assert_eq!(
        KnownHostsStore::format_openssh_host("files.example.com", 2222),
        "[files.example.com]:2222"
    );

    assert_eq!(
        KnownHostsStore::sha256_fingerprint(b"minisnap-test-host-key"),
        "SHA256:C5+QriG3HpI2QV5d0bE9MO9O8hKp+PMTSuY51oVenc8"
    );
    assert_eq!(
        KnownHostsStore::sha256_fingerprint(b"first-key"),
        "SHA256:niS1U1bvKhIatf0aPuijyRkeg384U+OZo2npBE/xg/c"
    );
}

#[test]
fn test_evaluate_host_key_returns_unknown_matched_and_mismatch() {
    let dir = unique_temp_dir("evaluate");
    let path = dir.join("known_hosts");
    fs::write(&path, sample_known_hosts()).expect("the known hosts fixture is written");
    let store = KnownHostsStore::new(path.clone());

    assert_eq!(
        store
            .evaluate_host_key("files.example.com", 22, "ssh-ed25519", b"first-key")
            .expect("evaluating a known host succeeds"),
        HostKeyStatus::Matched
    );
    assert_eq!(
        store
            .evaluate_host_key("10.0.0.5", 22, "ssh-ed25519", b"first-key")
            .expect("comma separated host tokens match"),
        HostKeyStatus::Matched
    );
    assert_eq!(
        store
            .evaluate_host_key("files.example.com", 2222, "ssh-ed25519", b"port-key")
            .expect("a bracketed host matches its port"),
        HostKeyStatus::Matched
    );

    assert_eq!(
        store
            .evaluate_host_key("secure.example.com", 22, "ssh-ed25519", b"first-key")
            .expect("evaluating an unseen host succeeds"),
        HostKeyStatus::Unknown {
            host: "secure.example.com".to_string(),
            key_type: "ssh-ed25519".to_string(),
            fingerprint_sha256: KnownHostsStore::sha256_fingerprint(b"first-key"),
        }
    );

    assert_eq!(
        store
            .evaluate_host_key("files.example.com", 22, "ssh-ed25519", b"second-key")
            .expect("evaluating a changed key succeeds"),
        HostKeyStatus::Mismatch {
            host: "files.example.com".to_string(),
            key_type: "ssh-ed25519".to_string(),
            old_fingerprint: KnownHostsStore::sha256_fingerprint(b"first-key"),
            new_fingerprint: KnownHostsStore::sha256_fingerprint(b"second-key"),
        }
    );

    let missing = KnownHostsStore::new(dir.join("absent_known_hosts"));
    assert!(matches!(
        missing
            .evaluate_host_key("files.example.com", 22, "ssh-ed25519", b"first-key")
            .expect("a missing known hosts file yields an unknown host"),
        HostKeyStatus::Unknown { .. }
    ));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_evaluate_host_key_accepts_any_matching_entry_for_a_host() {
    let dir = unique_temp_dir("multiple-keys");
    let path = dir.join("known_hosts");
    let fixture = format!(
        "files.example.com ssh-ed25519 {}\n\
             files.example.com ssh-ed25519 {}\n",
        encode(b"first-key"),
        encode(b"second-key"),
    );
    fs::write(&path, fixture).expect("the known hosts fixture is written");
    let store = KnownHostsStore::new(path);

    assert_eq!(
        store
            .evaluate_host_key("files.example.com", 22, "ssh-ed25519", b"second-key")
            .expect("evaluating a host with several keys succeeds"),
        HostKeyStatus::Matched,
        "a later matching entry must be accepted instead of reporting a mismatch"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_evaluate_host_key_supports_hashed_hostnames() {
    let dir = unique_temp_dir("hashed");
    let path = dir.join("known_hosts");
    let fixture = format!(
        "{} ssh-ed25519 {}\n{} ssh-ed25519 {}\n",
        hashed_host("files.example.com", b"salt-one"),
        encode(b"first-key"),
        hashed_host("[files.example.com]:2222", b"salt-two"),
        encode(b"port-key"),
    );
    fs::write(&path, fixture).expect("the hashed fixture is written");
    let store = KnownHostsStore::new(path);

    assert_eq!(
        store
            .evaluate_host_key("files.example.com", 22, "ssh-ed25519", b"first-key")
            .expect("a hashed host evaluates"),
        HostKeyStatus::Matched
    );
    assert_eq!(
        store
            .evaluate_host_key("files.example.com", 2222, "ssh-ed25519", b"port-key")
            .expect("a hashed bracketed host evaluates"),
        HostKeyStatus::Matched
    );
    assert_eq!(
        store
            .evaluate_host_key("files.example.com", 22, "ssh-ed25519", b"other-key")
            .expect("a changed key evaluates"),
        HostKeyStatus::Mismatch {
            host: "files.example.com".to_string(),
            key_type: "ssh-ed25519".to_string(),
            old_fingerprint: KnownHostsStore::sha256_fingerprint(b"first-key"),
            new_fingerprint: KnownHostsStore::sha256_fingerprint(b"other-key"),
        }
    );
    assert!(matches!(
        store
            .evaluate_host_key("secure.example.com", 22, "ssh-ed25519", b"first-key")
            .expect("an unseen host evaluates"),
        HostKeyStatus::Unknown { .. }
    ));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_apply_tofu_decision_replaces_a_matching_hashed_entry_without_duplicating() {
    let dir = unique_temp_dir("hashed-replace");
    let path = dir.join("known_hosts");
    let fixture = format!(
        "{} ssh-ed25519 {}\n",
        hashed_host("files.example.com", b"salt-one"),
        encode(b"first-key"),
    );
    fs::write(&path, fixture).expect("the hashed fixture is written");
    let store = KnownHostsStore::new(path.clone());

    store
        .apply_tofu_decision(
            "files.example.com",
            22,
            "ssh-ed25519",
            b"second-key",
            HostKeyDecision::ReplaceAndContinue,
        )
        .expect("replacing a hashed entry succeeds");

    let contents = fs::read_to_string(&path).expect("the known hosts file is readable");
    assert!(
        contents.contains(&format!(
            "files.example.com ssh-ed25519 {}",
            encode(b"second-key")
        )),
        "the hashed line must be replaced by a plaintext one: {contents}"
    );
    assert!(
        !contents.contains("|1|"),
        "the stale hashed line must be removed: {contents}"
    );
    assert!(
        !contents.contains(&encode(b"first-key")),
        "the stale key must be removed: {contents}"
    );
    assert_eq!(
        contents.lines().count(),
        1,
        "replacing must not duplicate the entry: {contents}"
    );
    assert_eq!(
        store
            .evaluate_host_key("files.example.com", 22, "ssh-ed25519", b"second-key")
            .expect("the replacement evaluates"),
        HostKeyStatus::Matched
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_revoked_entries_reject_matching_keys_before_trusting_them() {
    let dir = unique_temp_dir("revoked");
    let path = dir.join("known_hosts");
    let fixture = format!(
        "files.example.com ssh-ed25519 {}\n\
             @revoked files.example.com ssh-ed25519 {}\n\
             @revoked {} ssh-ed25519 {}\n",
        encode(b"first-key"),
        encode(b"first-key"),
        hashed_host("files.example.com", b"salt-one"),
        encode(b"first-key"),
    );
    fs::write(&path, fixture).expect("the revoked fixture is written");
    let store = KnownHostsStore::new(path.clone());

    let plain = store.evaluate_host_key("files.example.com", 22, "ssh-ed25519", b"first-key");
    assert!(
        matches!(plain, Err(UploadError::HostKeyRejected(_))),
        "a revoked key must never be trusted, even when it also has a trusted line: {plain:?}"
    );

    let hashed_fixture = format!(
        "@revoked {} ssh-ed25519 {}\n",
        hashed_host("files.example.com", b"salt-two"),
        encode(b"second-key")
    );
    fs::write(&path, hashed_fixture).expect("the hashed revoked fixture is written");
    let hashed = store.evaluate_host_key("files.example.com", 22, "ssh-ed25519", b"second-key");
    assert!(
        matches!(hashed, Err(UploadError::HostKeyRejected(_))),
        "a revoked key behind a hashed host must be rejected: {hashed:?}"
    );

    let saved = store.apply_tofu_decision(
        "files.example.com",
        22,
        "ssh-ed25519",
        b"second-key",
        HostKeyDecision::TrustAndSave,
    );
    assert!(
        matches!(saved, Err(UploadError::HostKeyRejected(_))),
        "a revoked key must not be written: {saved:?}"
    );
    let contents = fs::read_to_string(&path).expect("the known hosts file is readable");
    assert!(
        !contents.contains(&format!(
            "files.example.com ssh-ed25519 {}",
            encode(b"second-key")
        )),
        "a revoked key must not be persisted: {contents}"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_apply_tofu_decision_preserves_unrelated_lines_and_shared_host_tokens() {
    let dir = unique_temp_dir("preserve");
    let path = dir.join("known_hosts");
    fs::write(&path, sample_known_hosts()).expect("the known hosts fixture is written");
    let store = KnownHostsStore::new(path.clone());

    store
        .apply_tofu_decision(
            "secure.example.com",
            22,
            "ssh-ed25519",
            b"new-key",
            HostKeyDecision::TrustAndSave,
        )
        .expect("trusting a new host succeeds");

    let contents = fs::read_to_string(&path).expect("the known hosts file is readable");
    for preserved in [
        "# known hosts written by another tool",
        "@cert-authority *.example.com",
        "|1|hashedsalt|hashedhost",
        "files.example.com,10.0.0.5",
        "[files.example.com]:2222",
        "other.example.com ssh-rsa",
    ] {
        assert!(
            contents.contains(preserved),
            "`{preserved}` must survive a trusted entry: {contents}"
        );
    }
    assert_eq!(
        store
            .evaluate_host_key("secure.example.com", 22, "ssh-ed25519", b"new-key")
            .expect("the trusted key evaluates"),
        HostKeyStatus::Matched
    );

    store
        .apply_tofu_decision(
            "files.example.com",
            22,
            "ssh-ed25519",
            b"second-key",
            HostKeyDecision::ReplaceAndContinue,
        )
        .expect("replacing a shared host token succeeds");

    let contents = fs::read_to_string(&path).expect("the known hosts file is readable");
    assert!(
        contents.contains(&format!("10.0.0.5 ssh-ed25519 {}", encode(b"first-key"))),
        "the other host on a shared line must keep the old key: {contents}"
    );
    assert_eq!(
        store
            .evaluate_host_key("10.0.0.5", 22, "ssh-ed25519", b"first-key")
            .expect("the untouched host still matches"),
        HostKeyStatus::Matched
    );
    assert_eq!(
        store
            .evaluate_host_key("files.example.com", 22, "ssh-ed25519", b"second-key")
            .expect("the replaced host matches the new key"),
        HostKeyStatus::Matched
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_apply_tofu_decision_writes_entry_with_secure_permissions_and_replaces_mismatch() {
    let dir = unique_temp_dir("apply");
    let ssh_dir = dir.join(".ssh");
    let path = ssh_dir.join("known_hosts");
    let store = KnownHostsStore::new(path.clone());

    assert!(
        !store
            .apply_tofu_decision(
                "files.example.com",
                22,
                "ssh-ed25519",
                b"first-key",
                HostKeyDecision::Cancel,
            )
            .expect("cancelling succeeds")
    );
    assert!(
        !path.exists(),
        "cancelling must not create the known hosts file"
    );

    assert!(
        store
            .apply_tofu_decision(
                "files.example.com",
                22,
                "ssh-ed25519",
                b"first-key",
                HostKeyDecision::TrustAndSave,
            )
            .expect("trusting a host succeeds")
    );

    let directory_mode = fs::metadata(&ssh_dir)
        .expect("the .ssh directory exists")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(directory_mode, 0o700);
    let file_mode = fs::metadata(&path)
        .expect("the known hosts file exists")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(file_mode, 0o600);
    assert_eq!(
        store
            .evaluate_host_key("files.example.com", 22, "ssh-ed25519", b"first-key")
            .expect("the saved key evaluates"),
        HostKeyStatus::Matched
    );

    let contents = fs::read_to_string(&path).expect("the known hosts file is readable");
    assert!(
        contents.starts_with("files.example.com ssh-ed25519 "),
        "the entry must use the OpenSSH layout: {contents}"
    );

    assert!(
        store
            .apply_tofu_decision(
                "files.example.com",
                22,
                "ssh-ed25519",
                b"second-key",
                HostKeyDecision::ReplaceAndContinue,
            )
            .expect("replacing a key succeeds")
    );

    let contents = fs::read_to_string(&path).expect("the known hosts file is readable");
    assert!(
        !contents.contains(&encode(b"first-key")),
        "the replaced key must be removed: {contents}"
    );
    assert_eq!(
        store
            .evaluate_host_key("files.example.com", 22, "ssh-ed25519", b"second-key")
            .expect("the replacement evaluates"),
        HostKeyStatus::Matched
    );

    let _ = fs::remove_dir_all(&dir);
}
