use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use super::*;

fn temporary_tags_file(contents: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("the clock should be after the Unix epoch")
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "xtask-nightly-tags-{}-{nanos}.txt",
        std::process::id()
    ));

    fs::write(&path, contents).expect("the tags file should be written");
    path
}

#[test]
fn test_nightly_version_prints_version_and_bundle_version() {
    let empty = temporary_tags_file("");
    let empty_args = [
        NIGHTLY_VERSION_COMMAND.to_string(),
        BASE_FLAG.to_string(),
        "0.1.0".to_string(),
        DATE_FLAG.to_string(),
        "20261204".to_string(),
        TAGS_FILE_FLAG.to_string(),
        empty.display().to_string(),
    ];
    let output = run(&empty_args).expect("an empty tags file should allocate the first nightly");
    assert_eq!(
        output,
        "version=0.1.0-nightly.20261204.1\n\
         tag=v0.1.0-nightly.20261204.1\n\
         bundle_version=2026120401\n"
    );
    fs::remove_file(&empty).expect("the tags file should be removed");

    let tagged = temporary_tags_file("v0.1.0-nightly.20261204.1\n");
    let tagged_args = [
        NIGHTLY_VERSION_COMMAND.to_string(),
        BASE_FLAG.to_string(),
        "0.1.0".to_string(),
        DATE_FLAG.to_string(),
        "20261204".to_string(),
        TAGS_FILE_FLAG.to_string(),
        tagged.display().to_string(),
    ];
    let output = run(&tagged_args).expect("the existing tag should be counted");
    assert_eq!(
        output,
        "version=0.1.0-nightly.20261204.2\n\
         tag=v0.1.0-nightly.20261204.2\n\
         bundle_version=2026120402\n"
    );
    fs::remove_file(&tagged).expect("the tags file should be removed");
}

#[test]
fn test_parse_args_rejects_missing_base() {
    let args = [
        DATE_FLAG.to_string(),
        "20261204".to_string(),
        TAGS_FILE_FLAG.to_string(),
        "tags.txt".to_string(),
    ];

    let error = parse_nightly_args(&args).expect_err("a missing base must be rejected");
    assert!(error.contains(BASE_FLAG), "the error should name the flag");
}

#[test]
fn test_run_rejects_unknown_subcommand() {
    let args = ["release".to_string()];

    let error = run(&args).expect_err("an unknown command must be rejected");
    assert!(
        error.contains("release"),
        "the error should name the command"
    );
}
