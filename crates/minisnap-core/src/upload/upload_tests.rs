use super::*;

#[test]
fn test_redact_secrets_scrubs_bearer_tokens_case_insensitively_and_secret_values() {
    let message =
        "authorization: bEaReR access-token-123; password hunter2; passphrase correct horse";
    let redacted = redact_secrets(
        message,
        &["access-token-123", "hunter2", "correct horse", ""],
    );

    assert!(!redacted.contains("access-token-123"), "{redacted}");
    assert!(!redacted.contains("hunter2"), "{redacted}");
    assert!(!redacted.contains("correct horse"), "{redacted}");
    assert_eq!(
        redacted,
        "authorization: bEaReR [REDACTED]; password [REDACTED]; passphrase [REDACTED]"
    );

    assert_eq!(
        redact_secrets("Bearer unknown-token", &[]),
        "Bearer [REDACTED]"
    );
    assert_eq!(redact_secrets("nothing to hide", &[""]), "nothing to hide");
    assert_eq!(
        redact_secrets("hunter2 appears twice: hunter2", &["hunter2"]),
        "[REDACTED] appears twice: [REDACTED]"
    );
}

#[test]
fn test_with_redacted_secrets_scrubs_every_error_variant() {
    for error in [
        UploadError::Config("token-one".to_string()),
        UploadError::Auth("token-one".to_string()),
        UploadError::HostKeyRejected("token-one".to_string()),
        UploadError::Transport("token-one".to_string()),
        UploadError::Io("token-one".to_string()),
        UploadError::Secret("token-one".to_string()),
        UploadError::UnsupportedSource("token-one".to_string()),
    ] {
        let redacted = error
            .with_redacted_secrets(&["token-one".to_string()])
            .to_string();
        assert!(!redacted.contains("token-one"), "{redacted}");
    }
}

#[test]
fn test_join_public_url_normalizes_trailing_slash_and_rejects_invalid_inputs() {
    assert_eq!(
        join_public_url(
            "https://cdn.example.com",
            "minisnap-20260309-070504-00ab.png"
        )
        .expect("a plain base URL joins"),
        "https://cdn.example.com/minisnap-20260309-070504-00ab.png"
    );
    assert_eq!(
        join_public_url(
            "https://cdn.example.com/shots//",
            "minisnap-20260309-070504-00ab.png"
        )
        .expect("trailing slashes are trimmed"),
        "https://cdn.example.com/shots/minisnap-20260309-070504-00ab.png"
    );

    for invalid_base in ["", "   "] {
        assert!(
            join_public_url(invalid_base, "shot.png").is_err(),
            "an empty base URL must be rejected: {invalid_base:?}"
        );
    }

    for invalid_filename in ["", "nested/shot.png", "nested\\shot.png"] {
        assert!(
            join_public_url("https://cdn.example.com", invalid_filename).is_err(),
            "a filename with path separators must be rejected: {invalid_filename:?}"
        );
    }
}
