use super::*;

#[cfg(feature = "gdrive")]
#[test]
fn test_config_load_error_at_reports_only_a_malformed_file() {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let dir =
        std::env::temp_dir().join(format!("minisnap-app-loop-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("the temp directory is created");

    let malformed = dir.join("malformed.toml");
    std::fs::write(&malformed, "answer = [").expect("the malformed file is written");
    assert!(
        config_load_error_at(&malformed).is_some(),
        "a malformed file must report its error"
    );

    let valid = dir.join("valid.toml");
    std::fs::write(&valid, "").expect("the valid file is written");
    assert_eq!(
        config_load_error_at(&valid),
        None,
        "a readable file must report no error"
    );

    assert_eq!(
        config_load_error_at(&dir.join("missing.toml")),
        None,
        "a missing file must report no error"
    );

    std::fs::remove_dir_all(&dir).expect("the temp directory is removed");
}

#[test]
fn test_disk_config_takes_the_file_onboarding_stage() {
    let live = OnboardingStage::AwaitingRelaunch;

    assert_eq!(
        applied_onboarding_stage(ConfigSource::Disk, OnboardingStage::Completed, live),
        OnboardingStage::Completed,
        "a reload from disk must take the stage from the file"
    );
}

#[test]
fn test_preferences_config_keeps_the_live_onboarding_stage() {
    let live = OnboardingStage::AwaitingRelaunch;

    assert_eq!(
        applied_onboarding_stage(ConfigSource::Preferences, OnboardingStage::NotStarted, live),
        live,
        "a queued Preferences snapshot must not undo an onboarding transition"
    );
}

#[test]
fn test_preferences_config_keeps_newer_tool_defaults() {
    let queued = ToolDefaults {
        stroke_width: Some(8.0),
        ..ToolDefaults::default()
    };
    let saved = ToolDefaults {
        stroke_width: Some(13.0),
        ..queued
    };
    let live = ToolDefaults {
        font_size: Some(31.0),
        ..saved
    };

    assert_eq!(
        applied_tool_defaults(ConfigSource::Preferences, queued, live, saved),
        (live, saved),
        "a delayed save event must preserve both newer live values and the write baseline"
    );
}

#[test]
fn test_disk_config_keeps_unsaved_tool_defaults_by_field() {
    let saved = ToolDefaults {
        stroke_width: Some(8.0),
        font_size: Some(24.0),
        highlight_width: Some(34.0),
        ..ToolDefaults::default()
    };
    let live = ToolDefaults {
        stroke_width: Some(13.0),
        ..saved
    };
    let disk = ToolDefaults {
        stroke_width: Some(11.0),
        font_size: Some(28.0),
        ..ToolDefaults::default()
    };

    let (applied, baseline) = applied_tool_defaults(ConfigSource::Disk, disk, live, saved);
    assert_eq!(
        applied,
        ToolDefaults {
            stroke_width: live.stroke_width,
            ..disk
        }
    );
    assert_eq!(baseline, disk);
}
