use super::*;

#[test]
fn test_default_log_path_targets_library_logs_minisnap() {
    let path = default_log_path();

    assert!(
        path.ends_with("Library/Logs/minisnap/minisnap.log"),
        "unexpected log path {}",
        path.display()
    );
    if let Some(home) = std::env::var_os("HOME") {
        assert!(
            path.starts_with(PathBuf::from(home)),
            "the log path must live under the home directory: {}",
            path.display()
        );
    }
}

#[test]
fn test_updated_from_parses_old_version() {
    let args = vec![
        "minisnap".to_string(),
        UPDATED_FROM_FLAG.to_string(),
        "0.1.0".to_string(),
    ];
    assert_eq!(
        parse_updated_from(&args),
        Ok(Some(
            AppVersion::parse("0.1.0").expect("the stable version parses")
        ))
    );

    let args = vec![
        "minisnap".to_string(),
        UPDATED_FROM_FLAG.to_string(),
        "0.1.0-nightly.20261204.1".to_string(),
    ];
    assert_eq!(
        parse_updated_from(&args),
        Ok(Some(
            AppVersion::parse("0.1.0-nightly.20261204.1").expect("the nightly version parses")
        ))
    );

    assert_eq!(
        parse_updated_from(&["minisnap".to_string()]),
        Ok(None),
        "an ordinary launch carries no update flag"
    );
    assert!(
        parse_updated_from(&["minisnap".to_string(), UPDATED_FROM_FLAG.to_string()]).is_err(),
        "a flag without a version is a mistake"
    );
    assert!(
        parse_updated_from(&[
            "minisnap".to_string(),
            UPDATED_FROM_FLAG.to_string(),
            "not-a-version".to_string()
        ])
        .is_err(),
        "a malformed version is a mistake"
    );
}
