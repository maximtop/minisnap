use super::*;
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};

use toml_edit::{Document, Item};

fn unique_temp_dir(label: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let dir = std::env::temp_dir().join(format!(
        "minisnap-config-{label}-{}-{nanos}-{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("temp directory creation succeeds");
    dir
}

#[test]
fn test_app_config_load_returns_defaults_when_file_missing() {
    let dir = unique_temp_dir("missing");
    let path = dir.join("config.toml");

    let config = AppConfig::load(&path).expect("a missing file yields defaults");

    assert_eq!(config.hotkeys.capture_area, "⌥⌘5");
    assert_eq!(config.hotkeys.capture_fullscreen, "⌥⌘6");
    assert_eq!(config.sftp.port, 22);
    assert!(matches!(config.sftp.auth_mode, SftpAuthMode::SshAgent));
    assert!(!config.gdrive.public_by_default);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_app_config_load_existing_distinguishes_missing_valid_and_malformed_files() {
    let dir = unique_temp_dir("load-existing");
    let path = dir.join("config.toml");

    assert!(
        matches!(AppConfig::load_existing(&path), Ok(None)),
        "a missing file must load as `None`"
    );

    let mut config = AppConfig::default();
    config.sftp.host = "files.example.com".to_string();
    config.save(&path).expect("the config file is written");

    match AppConfig::load_existing(&path) {
        Ok(Some(loaded)) => assert_eq!(loaded, config),
        other => panic!("expected the saved config, got {other:?}"),
    }

    fs::write(&path, "[hotkeys]\ncapture_area = \n").expect("invalid toml is written");

    assert!(
        matches!(AppConfig::load_existing(&path), Err(ConfigError::Parse(_))),
        "a malformed file must not load as `None`"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_app_config_load_fills_filename_template_when_missing() {
    let dir = unique_temp_dir("filename-missing");
    let path = dir.join("config.toml");
    fs::write(
        &path,
        "[hotkeys]\ncapture_area = \"⌥⌘5\"\ncapture_fullscreen = \"⌥⌘6\"\n",
    )
    .expect("an old config is written");

    let config = AppConfig::load(&path).expect("an old config still loads");

    assert_eq!(config.filename_template, DEFAULT_FILENAME_TEMPLATE);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_app_config_save_and_load_preserves_filename_template() {
    let dir = unique_temp_dir("filename-roundtrip");
    let path = dir.join("config.toml");

    let config = AppConfig {
        filename_template: "shot-%Y%m%d-%R".to_string(),
        ..AppConfig::default()
    };
    config.save(&path).expect("the custom template is saved");

    let loaded = AppConfig::load(&path).expect("the saved config loads");
    assert_eq!(loaded.filename_template, "shot-%Y%m%d-%R");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_app_config_load_defaults_theme_to_system_when_field_missing() {
    let dir = unique_temp_dir("theme-missing");
    let path = dir.join("config.toml");
    fs::write(&path, "filename_template = \"shot-%Y%m%d-%R\"\n")
        .expect("a config without a theme is written");

    let config = AppConfig::load(&path).expect("a config without a theme still loads");

    assert_eq!(config.theme, ThemeSetting::System);
    assert_eq!(config.filename_template, "shot-%Y%m%d-%R");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_app_config_save_and_load_round_trips_theme() {
    let dir = unique_temp_dir("theme-roundtrip");
    let path = dir.join("config.toml");

    for theme in [ThemeSetting::Light, ThemeSetting::Dark] {
        let config = AppConfig {
            theme,
            ..AppConfig::default()
        };
        config.save(&path).expect("the theme is saved");

        let loaded = AppConfig::load(&path).expect("the saved config loads");
        assert_eq!(loaded.theme, theme);
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_app_config_load_rejects_unknown_theme_value() {
    let dir = unique_temp_dir("theme-unknown");
    let path = dir.join("config.toml");
    fs::write(&path, "theme = \"sepia\"\n").expect("an unknown theme is written");

    let result = AppConfig::load(&path);

    assert!(
        matches!(result, Err(ConfigError::Parse(_))),
        "an unknown theme must not fall back to the default"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_default_upload_loads_sftp_from_older_settings() {
    let dir = unique_temp_dir("default-upload-missing");
    let path = dir.join("config.toml");
    fs::write(&path, "filename_template = \"shot-%Y%m%d-%R\"\n")
        .expect("a config without a default upload is written");

    let config = AppConfig::load(&path).expect("a config without a default upload still loads");

    assert_eq!(config.default_upload, UploadDestination::Sftp);
    assert_eq!(config.filename_template, "shot-%Y%m%d-%R");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_default_upload_round_trips_both_wire_values() {
    let dir = unique_temp_dir("default-upload-roundtrip");
    let path = dir.join("config.toml");

    for (destination, wire) in [
        (UploadDestination::Sftp, "sftp"),
        (UploadDestination::GDrive, "gdrive"),
    ] {
        let config = AppConfig {
            default_upload: destination,
            ..AppConfig::default()
        };
        config.save(&path).expect("the destination is saved");

        let serialized = fs::read_to_string(&path).expect("the config file is readable");
        let parsed: Document = serialized.parse().expect("the config is valid TOML");
        assert_eq!(
            parsed.get("default_upload").and_then(Item::as_str),
            Some(wire),
            "unexpected wire value for {destination:?}: {serialized}"
        );

        let loaded = AppConfig::load(&path).expect("the saved config loads");
        assert_eq!(loaded.default_upload, destination);
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_default_upload_rejects_an_unknown_destination() {
    let dir = unique_temp_dir("default-upload-unknown");
    let path = dir.join("config.toml");
    fs::write(&path, "default_upload = \"drive\"\n").expect("an unknown destination is written");

    let result = AppConfig::load(&path);

    assert!(
        matches!(result, Err(ConfigError::Parse(_))),
        "an unknown destination must not fall back to the default"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_legacy_config_defaults_update_fields() {
    let dir = unique_temp_dir("update-defaults");
    let path = dir.join("config.toml");
    fs::write(&path, "filename_template = \"shot-%Y%m%d-%R\"\n")
        .expect("a config without update fields is written");

    let config = AppConfig::load(&path).expect("a legacy config still loads");

    assert_eq!(config.update_channel, None);
    assert_eq!(config.update_feed_url, DEFAULT_UPDATE_FEED_URL);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_update_fields_round_trip() {
    let dir = unique_temp_dir("update-roundtrip");
    let path = dir.join("config.toml");

    for channel in [
        None,
        Some(UpdateChannel::Stable),
        Some(UpdateChannel::Nightly),
    ] {
        let config = AppConfig {
            update_channel: channel,
            update_feed_url: "http://127.0.0.1:8080/releases".to_string(),
            ..AppConfig::default()
        };
        config.save(&path).expect("the update settings are saved");

        if channel.is_none() {
            let serialized = fs::read_to_string(&path).expect("the config file is readable");
            assert!(
                !serialized.contains("update_channel"),
                "an unset channel must be omitted: {serialized}"
            );
        }

        let loaded = AppConfig::load(&path).expect("the saved config loads");
        assert_eq!(loaded.update_channel, channel);
        assert_eq!(loaded.update_feed_url, "http://127.0.0.1:8080/releases");
    }

    let config = AppConfig {
        update_channel: Some(UpdateChannel::Nightly),
        ..AppConfig::default()
    };
    config.save(&path).expect("the nightly config is saved");
    let serialized = fs::read_to_string(&path).expect("the config file is readable");
    assert!(
        serialized.contains("update_channel = \"nightly\""),
        "the channel uses its lowercase name: {serialized}"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_app_config_load_rejects_unknown_update_channel() {
    let dir = unique_temp_dir("update-unknown");
    let path = dir.join("config.toml");
    fs::write(&path, "update_channel = \"beta\"\n").expect("an unknown channel is written");

    let result = AppConfig::load(&path);

    assert!(
        matches!(result, Err(ConfigError::Parse(_))),
        "an unknown update channel must not fall back to the default"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_app_config_save_and_load_round_trip_without_secret_fields() {
    let dir = unique_temp_dir("roundtrip");
    let path = dir.join("nested").join("config.toml");

    let mut config = AppConfig::default();
    config.hotkeys.capture_area = "⌃⌥4".to_string();
    config.sftp.host = "files.example.com".to_string();
    config.sftp.port = 2222;
    config.sftp.username = "maxim".to_string();
    config.sftp.remote_dir = "/screens".to_string();
    config.sftp.public_base_url = "https://cdn.example.com".to_string();
    config.gdrive.client_id = "client.apps.googleusercontent.com".to_string();
    config.gdrive.folder_id = "folder-identifier".to_string();
    config.gdrive.public_by_default = true;

    config
        .save(&path)
        .expect("saving creates parent directories");
    assert!(path.exists());

    let serialized = fs::read_to_string(&path).expect("the config file is readable");
    let lowered = serialized.to_lowercase();
    for secret in ["password", "passphrase", "token", "secret"] {
        assert!(
            !lowered.contains(secret),
            "serialized config must not contain `{secret}`: {serialized}"
        );
    }

    let loaded = AppConfig::load(&path).expect("the saved config loads");
    assert_eq!(loaded, config);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_app_config_save_is_atomic_and_leaves_no_temp_files() {
    use std::io::Read;
    use std::os::unix::fs::MetadataExt;

    let dir = unique_temp_dir("atomic");
    let path = dir.join("config.toml");

    let mut config = AppConfig::default();
    config.sftp.host = "first.example.com".to_string();
    config
        .save(&path)
        .expect("the first save creates the config file");
    assert_eq!(
        AppConfig::load(&path)
            .expect("the saved config loads")
            .sftp
            .host,
        "first.example.com"
    );

    let mut opened_before = fs::File::open(&path).expect("the saved config opens");
    let before_ino = fs::metadata(&path)
        .expect("the saved config has metadata")
        .ino();

    config.sftp.host = "second.example.com".to_string();
    config
        .save(&path)
        .expect("overwriting the config file succeeds");

    let after_ino = fs::metadata(&path)
        .expect("the overwritten config has metadata")
        .ino();
    assert_ne!(
        before_ino, after_ino,
        "an atomic save must rename a new inode over the old one"
    );

    let mut previous = String::new();
    opened_before
        .read_to_string(&mut previous)
        .expect("the previously opened handle stays readable");
    assert!(
        previous.contains("first.example.com"),
        "an open handle must keep seeing the old file: {previous}"
    );

    assert_eq!(
        AppConfig::load(&path)
            .expect("the overwritten config loads")
            .sftp
            .host,
        "second.example.com",
        "an overwrite must replace the previous file cleanly"
    );

    let mut entries: Vec<String> = fs::read_dir(&dir)
        .expect("the temp directory is readable")
        .map(|entry| {
            entry
                .expect("the directory entry is readable")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    entries.sort();
    assert_eq!(
        entries,
        vec!["config.toml".to_string()],
        "saving must not leave temporary files behind"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_app_config_save_preserves_symlink_and_updates_target() {
    use std::os::unix::fs::MetadataExt;
    use std::os::unix::fs::symlink;

    let dir = unique_temp_dir("symlink");
    let target = dir.join("target.toml");
    let link = dir.join("config.toml");

    let mut config = AppConfig::default();
    config.sftp.host = "first.example.com".to_string();
    config.save(&target).expect("the target config is created");
    symlink(&target, &link).expect("the symlink is created");
    let before_ino = fs::metadata(&target)
        .expect("the target has metadata")
        .ino();

    config.sftp.host = "second.example.com".to_string();
    config
        .save(&link)
        .expect("saving through a symlink succeeds");

    assert!(
        fs::symlink_metadata(&link)
            .expect("the link exists")
            .file_type()
            .is_symlink(),
        "saving must keep the symlink instead of replacing it with a file"
    );
    let after_ino = fs::metadata(&target)
        .expect("the target has metadata")
        .ino();
    assert_ne!(
        before_ino, after_ino,
        "the symlink target must be replaced atomically"
    );
    assert_eq!(
        AppConfig::load(&target)
            .expect("the target config loads")
            .sftp
            .host,
        "second.example.com"
    );
    assert_eq!(
        AppConfig::load(&link)
            .expect("the linked config loads")
            .sftp
            .host,
        "second.example.com"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_editor_window_loads_as_none_when_missing() {
    let dir = unique_temp_dir("editor-window-missing");
    let path = dir.join("config.toml");
    fs::write(&path, "filename_template = \"shot-%Y%m%d-%R\"\n")
        .expect("a config without an editor window is written");

    let config = AppConfig::load(&path).expect("a config without an editor window still loads");

    assert_eq!(config.editor_window, None);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_editor_window_save_and_load_round_trips() {
    let dir = unique_temp_dir("editor-window-roundtrip");
    let path = dir.join("config.toml");
    let frame = EditorWindowFrame {
        x: 120.0,
        y: 80.0,
        width: 1100.0,
        height: 760.0,
    };
    let config = AppConfig {
        editor_window: Some(frame),
        ..AppConfig::default()
    };
    config
        .save(&path)
        .expect("the editor window frame is saved");

    let loaded = AppConfig::load(&path).expect("the saved config loads");

    assert_eq!(loaded.editor_window, Some(frame));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_save_editor_window_creates_the_file_when_absent() {
    let dir = unique_temp_dir("editor-window-create");
    let path = dir.join("config.toml");
    let frame = EditorWindowFrame {
        x: 40.0,
        y: 30.0,
        width: 900.0,
        height: 700.0,
    };

    AppConfig::save_editor_window(&path, frame).expect("the missing config file is created");

    assert!(path.exists(), "the editor window save must create the file");
    let loaded = AppConfig::load(&path).expect("the created config loads");
    assert_eq!(loaded.editor_window, Some(frame));
    assert_eq!(loaded.filename_template, DEFAULT_FILENAME_TEMPLATE);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_save_editor_window_keeps_the_other_fields_of_the_file() {
    let dir = unique_temp_dir("editor-window-keep");
    let path = dir.join("config.toml");
    let mut config = AppConfig {
        theme: ThemeSetting::Dark,
        ..AppConfig::default()
    };
    config.filename_template = "shot-%Y%m%d-%R".to_string();
    config.sftp.host = "files.example.com".to_string();
    config.save(&path).expect("the base config is saved");
    let frame = EditorWindowFrame {
        x: 15.0,
        y: 25.0,
        width: 800.0,
        height: 600.0,
    };

    AppConfig::save_editor_window(&path, frame).expect("the frame is saved over the file");

    let loaded = AppConfig::load(&path).expect("the saved config loads");
    assert_eq!(loaded.editor_window, Some(frame));
    assert_eq!(loaded.theme, ThemeSetting::Dark);
    assert_eq!(loaded.filename_template, "shot-%Y%m%d-%R");
    assert_eq!(loaded.sftp.host, "files.example.com");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_save_editor_window_keeps_a_comment_and_an_unknown_key() {
    let dir = unique_temp_dir("editor-window-comment-unknown");
    let path = dir.join("config.toml");
    fs::write(
        &path,
        "# keep this comment\nfilename_template = \"shot-%Y%m%d-%R\"\nunknown_key = \"keep me\"\n\n[editor_window]\nx = 1.0\ny = 2.0\nwidth = 800.0\nheight = 600.0\n",
    )
    .expect("a config with a comment and an unknown key is written");
    let frame = EditorWindowFrame {
        x: 60.0,
        y: 45.0,
        width: 1000.0,
        height: 720.0,
    };

    AppConfig::save_editor_window(&path, frame).expect("the frame is saved over the file");

    let saved = fs::read_to_string(&path).expect("the saved config is readable");
    assert!(
        saved.contains("# keep this comment"),
        "the comment must survive the frame save: {saved}"
    );
    assert!(
        saved.contains("unknown_key = \"keep me\""),
        "an unknown key must survive the frame save: {saved}"
    );
    let loaded = AppConfig::load(&path).expect("the saved config loads");
    assert_eq!(loaded.editor_window, Some(frame));
    assert_eq!(loaded.filename_template, "shot-%Y%m%d-%R");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_save_editor_window_replaces_an_existing_table() {
    let dir = unique_temp_dir("editor-window-replace");
    let path = dir.join("config.toml");
    fs::write(
        &path,
        "[editor_window]\nx = 1.0\ny = 2.0\nwidth = 800.0\nheight = 600.0\n",
    )
    .expect("a config with an editor window is written");
    let frame = EditorWindowFrame {
        x: 30.0,
        y: 20.0,
        width: 900.0,
        height: 700.0,
    };

    AppConfig::save_editor_window(&path, frame).expect("the frame is saved over the table");

    let saved = fs::read_to_string(&path).expect("the saved config is readable");
    assert_eq!(
        saved.matches("[editor_window]").count(),
        1,
        "the save must replace the table instead of adding a second one: {saved}"
    );
    let loaded = AppConfig::load(&path).expect("the saved config loads");
    assert_eq!(loaded.editor_window, Some(frame));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_save_editor_window_leaves_a_malformed_file_unchanged() {
    let dir = unique_temp_dir("editor-window-malformed");
    let path = dir.join("config.toml");
    let malformed = "[hotkeys]\ncapture_area = \n";
    fs::write(&path, malformed).expect("a malformed config is written");
    let frame = EditorWindowFrame {
        x: 0.0,
        y: 0.0,
        width: 1100.0,
        height: 760.0,
    };

    let result = AppConfig::save_editor_window(&path, frame);

    assert!(
        matches!(result, Err(ConfigError::Parse(_))),
        "a malformed config must not be overwritten"
    );
    assert_eq!(
        fs::read_to_string(&path).expect("the malformed config is readable"),
        malformed,
        "a malformed config must stay byte-for-byte unchanged"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_invalid_tool_color_loads_without_losing_other_settings() {
    let dir = unique_temp_dir("invalid-tool-color");
    let path = dir.join("config.toml");
    for invalid in [
        "[256, 0, 0, 255]",
        "[12, 0, 255]",
        "[12, 0, 0, 255, 1]",
        "\"blue\"",
    ] {
        fs::write(
            &path,
            format!("filename_template = \"shot-%R\"\n[tool_defaults]\nfont_size = 28\nactive_color = {invalid}\n"),
        )
        .expect("the config with an invalid color is written");

        let config = AppConfig::load(&path).expect("only the invalid color is ignored");
        assert_eq!(config.filename_template, "shot-%R");
        assert_eq!(config.tool_defaults.font_size, Some(28.0));
        assert_eq!(
            config.tool_defaults.active_color, None,
            "invalid color {invalid}"
        );
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_save_tool_defaults_preserves_other_settings_and_comments() {
    let dir = unique_temp_dir("tool-defaults-comments");
    let path = dir.join("config.toml");
    fs::write(
        &path,
        "# config comment\nfilename_template = \"shot-%R\"\nfuture_setting = true\n\n\
         [tool_defaults] # tools comment\nstroke_width = 6.0 # arrow comment\n\
         font_size = 28\nfuture_tool = 12\n",
    )
    .expect("the config with hand edits is written");

    let changes = ToolDefaults {
        stroke_width: Some(11.0),
        active_color: Some([1, 16, 128, 255]),
        ..ToolDefaults::default()
    };
    AppConfig::save_tool_defaults(&path, changes).expect("the tool changes are saved");

    let config = AppConfig::load(&path).expect("the patched config loads");
    assert_eq!(config.filename_template, "shot-%R");
    assert_eq!(config.tool_defaults.stroke_width, changes.stroke_width);
    assert_eq!(config.tool_defaults.active_color, changes.active_color);
    assert_eq!(config.tool_defaults.font_size, Some(28.0));
    let saved = fs::read_to_string(&path).expect("the patched file is readable");
    let document = saved
        .parse::<Document>()
        .expect("the patched TOML is valid");
    assert_eq!(document["future_setting"].as_bool(), Some(true));
    assert_eq!(
        document["tool_defaults"]["future_tool"].as_integer(),
        Some(12)
    );
    for comment in ["# config comment", "# tools comment", "# arrow comment"] {
        assert!(saved.contains(comment), "the save keeps {comment}");
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_save_tool_defaults_updates_an_inline_table() {
    let dir = unique_temp_dir("tool-defaults-inline");
    let path = dir.join("config.toml");
    fs::write(
        &path,
        "tool_defaults = { font_size = 36, future_tool = 12 }\n",
    )
    .expect("the inline settings are written");

    AppConfig::save_tool_defaults(
        &path,
        ToolDefaults {
            font_size: Some(42.0),
            highlight_width: Some(31.0),
            ..ToolDefaults::default()
        },
    )
    .expect("the inline settings are updated");

    let config = AppConfig::load(&path).expect("the patched config loads");
    assert_eq!(config.tool_defaults.font_size, Some(42.0));
    assert_eq!(config.tool_defaults.highlight_width, Some(31.0));
    let saved = fs::read_to_string(&path).expect("the patched file is readable");
    let document = saved
        .parse::<Document>()
        .expect("the patched TOML is valid");
    assert_eq!(
        document["tool_defaults"]["future_tool"].as_integer(),
        Some(12)
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_save_tool_defaults_leaves_malformed_config_untouched() {
    let dir = unique_temp_dir("tool-defaults-malformed");
    let path = dir.join("config.toml");
    for malformed in [
        "[hotkeys]\ncapture_area = \n",
        "theme = 42\n",
        "tool_defaults = false\n",
    ] {
        fs::write(&path, malformed).expect("the malformed config is written");
        let result = AppConfig::save_tool_defaults(
            &path,
            ToolDefaults {
                font_size: Some(32.0),
                ..ToolDefaults::default()
            },
        );
        assert!(matches!(result, Err(ConfigError::Parse(_))));
        assert_eq!(
            fs::read_to_string(&path).expect("the malformed file remains readable"),
            malformed
        );
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_stage_write_replaces_not_started_with_completed() {
    let dir = unique_temp_dir("onboarding-replace");
    let path = dir.join("config.toml");

    AppConfig::save_onboarding_stage(&path, OnboardingStage::NotStarted)
        .expect("the first stage is saved");
    AppConfig::save_onboarding_stage(&path, OnboardingStage::Completed)
        .expect("the second stage is saved");

    let serialized = fs::read_to_string(&path).expect("the config file is readable");
    let parsed: Document = serialized.parse().expect("the config is valid TOML");
    assert_eq!(
        parsed.get("onboarding_stage").and_then(Item::as_str),
        Some("completed"),
        "the second write must replace the first stage: {serialized}"
    );
    assert_eq!(
        AppConfig::load(&path)
            .expect("the saved config loads")
            .onboarding_stage,
        OnboardingStage::Completed
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_legacy_config_defaults_to_not_started() {
    let dir = unique_temp_dir("onboarding-missing");
    let path = dir.join("config.toml");
    fs::write(&path, "filename_template = \"shot-%Y%m%d-%R\"\n")
        .expect("a config without an onboarding stage is written");

    let config = AppConfig::load(&path).expect("a legacy config still loads");

    assert_eq!(config.onboarding_stage, OnboardingStage::NotStarted);
    assert_eq!(config.filename_template, "shot-%Y%m%d-%R");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_onboarding_stage_round_trips_all_values() {
    let dir = unique_temp_dir("onboarding-roundtrip");
    let path = dir.join("config.toml");

    for (stage, wire) in [
        (OnboardingStage::NotStarted, "not_started"),
        (OnboardingStage::AwaitingRelaunch, "awaiting_relaunch"),
        (OnboardingStage::Completed, "completed"),
    ] {
        let config = AppConfig {
            onboarding_stage: stage,
            ..AppConfig::default()
        };
        config.save(&path).expect("the stage is saved");
        let serialized = fs::read_to_string(&path).expect("the config file is readable");
        let parsed: Document = serialized.parse().expect("the config is valid TOML");
        assert_eq!(
            parsed.get("onboarding_stage").and_then(Item::as_str),
            Some(wire),
            "unexpected whole-config wire value for {stage:?}: {serialized}"
        );
        assert_eq!(
            AppConfig::load(&path)
                .expect("the saved config loads")
                .onboarding_stage,
            stage
        );

        AppConfig::save_onboarding_stage(&path, stage).expect("the stage writer saves");
        let serialized = fs::read_to_string(&path).expect("the config file is readable");
        let parsed: Document = serialized.parse().expect("the config is valid TOML");
        assert_eq!(
            parsed.get("onboarding_stage").and_then(Item::as_str),
            Some(wire),
            "unexpected field-writer wire value for {stage:?}: {serialized}"
        );
        assert_eq!(
            AppConfig::load(&path)
                .expect("the saved config loads")
                .onboarding_stage,
            stage
        );
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_stage_write_preserves_hand_edits_and_comments() {
    let dir = unique_temp_dir("onboarding-preserve");
    let path = dir.join("config.toml");
    fs::write(
        &path,
        "# keep this comment\nfilename_template = \"shot-%Y%m%d-%R\"\nunknown_key = \"keep me\"\n",
    )
    .expect("a hand-edited config is written");

    AppConfig::save_onboarding_stage(&path, OnboardingStage::AwaitingRelaunch)
        .expect("the stage is saved over the file");

    let saved = fs::read_to_string(&path).expect("the saved config is readable");
    assert!(
        saved.contains("# keep this comment"),
        "the comment must survive the stage save: {saved}"
    );
    assert!(
        saved.contains("unknown_key = \"keep me\""),
        "an unknown key must survive the stage save: {saved}"
    );
    let loaded = AppConfig::load(&path).expect("the saved config loads");
    assert_eq!(loaded.onboarding_stage, OnboardingStage::AwaitingRelaunch);
    assert_eq!(loaded.filename_template, "shot-%Y%m%d-%R");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_stage_write_leaves_malformed_config_intact() {
    let dir = unique_temp_dir("onboarding-malformed");
    let path = dir.join("config.toml");
    let malformed = "[hotkeys]\ncapture_area = \n";
    fs::write(&path, malformed).expect("a malformed config is written");

    let result = AppConfig::save_onboarding_stage(&path, OnboardingStage::Completed);

    assert!(
        matches!(result, Err(ConfigError::Parse(_))),
        "a malformed config must not be overwritten"
    );
    assert_eq!(
        fs::read_to_string(&path).expect("the malformed config is readable"),
        malformed,
        "a malformed config must stay byte-for-byte unchanged"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_default_config_path_targets_application_support_minisnap() {
    let path = default_config_path();

    assert!(
        path.ends_with("Library/Application Support/minisnap/config.toml"),
        "unexpected config path {}",
        path.display()
    );
    if let Some(home) = std::env::var_os("HOME") {
        assert!(
            path.starts_with(PathBuf::from(home)),
            "config path must live under the home directory: {}",
            path.display()
        );
    }
}

#[cfg(feature = "gdrive")]
#[test]
fn test_parse_drive_folder_id_handles_urls_raw_ids_and_invalid_inputs() {
    assert_eq!(
        parse_drive_folder_id("https://drive.google.com/drive/folders/1AbCdEfGhIjK"),
        Some("1AbCdEfGhIjK".to_string())
    );
    assert_eq!(
        parse_drive_folder_id("https://drive.google.com/drive/u/0/folders/1AbC-d_ef?usp=sharing"),
        Some("1AbC-d_ef".to_string())
    );
    assert_eq!(
        parse_drive_folder_id("https://drive.google.com/open?id=0B123abcXYZ"),
        Some("0B123abcXYZ".to_string())
    );
    assert_eq!(
        parse_drive_folder_id("1AbCdEfGhIjK"),
        Some("1AbCdEfGhIjK".to_string())
    );
    assert_eq!(parse_drive_folder_id(""), None);
    assert_eq!(parse_drive_folder_id("   "), None);
    assert_eq!(
        parse_drive_folder_id("https://example.com/not-a-folder"),
        None
    );
    assert_eq!(parse_drive_folder_id("not a folder!"), None);
    assert_eq!(parse_drive_folder_id("https://example.com/grid=abc"), None);
    assert_eq!(
        parse_drive_folder_id("https://example.com/?query=abc"),
        None
    );
}

#[cfg(not(feature = "gdrive"))]
#[test]
fn test_session_upload_destination_starts_on_sftp_when_gdrive_is_disabled() {
    let config: AppConfig = toml_edit::de::from_str(
        "default_upload = \"gdrive\"\n[gdrive]\nclient_id = \"client\"\nfolder_id = \"folder\"\npublic_by_default = true\n",
    )
    .expect("a stored Drive default parses");

    assert_eq!(config.default_upload, UploadDestination::GDrive);
    assert_eq!(config.gdrive.folder_id, "folder");
    assert_eq!(
        session_upload_destination(config.default_upload),
        UploadDestination::Sftp,
        "without the feature the session must start on SFTP"
    );
    assert_eq!(
        session_upload_destination(UploadDestination::Sftp),
        UploadDestination::Sftp
    );
}

#[cfg(feature = "gdrive")]
#[test]
fn test_session_upload_destination_keeps_the_configured_gdrive() {
    assert_eq!(
        session_upload_destination(UploadDestination::GDrive),
        UploadDestination::GDrive
    );
    assert_eq!(
        session_upload_destination(UploadDestination::Sftp),
        UploadDestination::Sftp
    );
}

#[test]
fn test_app_config_load_rejects_invalid_toml() {
    let dir = unique_temp_dir("invalid");
    let path = dir.join("config.toml");
    fs::write(&path, "[hotkeys]\ncapture_area = \n").expect("invalid toml is written");

    let result = AppConfig::load(&path);

    assert!(
        matches!(result, Err(ConfigError::Parse(_))),
        "invalid TOML must not silently fall back to defaults"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_secret_keys_use_stable_keychain_account_names() {
    assert_eq!(KEYCHAIN_SERVICE, "com.maximtop.minisnap");
    assert_eq!(SecretKey::SftpPassword.account_name(), "sftp_password");
    assert_eq!(
        SecretKey::SshKeyPassphrase.account_name(),
        "ssh_key_passphrase"
    );
    assert_eq!(
        SecretKey::GDriveAccessToken.account_name(),
        "gdrive_access_token"
    );
    assert_eq!(
        SecretKey::GDriveRefreshToken.account_name(),
        "gdrive_refresh_token"
    );
    assert_eq!(
        SecretKey::GDriveClientSecret.account_name(),
        "gdrive_client_secret"
    );
}

#[test]
fn test_memory_secret_store_get_set_delete_lifecycle() {
    let store = MemorySecretStore::new();

    assert_eq!(
        store
            .get(SecretKey::SftpPassword)
            .expect("reading succeeds"),
        None
    );

    store
        .set(SecretKey::SftpPassword, "hunter2")
        .expect("writing succeeds");
    assert_eq!(
        store
            .get(SecretKey::SftpPassword)
            .expect("reading succeeds"),
        Some("hunter2".to_string())
    );

    store
        .set(SecretKey::SftpPassword, "correct horse")
        .expect("overwriting succeeds");
    assert_eq!(
        store
            .get(SecretKey::SftpPassword)
            .expect("reading succeeds"),
        Some("correct horse".to_string())
    );

    store
        .delete(SecretKey::SftpPassword)
        .expect("deleting succeeds");
    assert_eq!(
        store
            .get(SecretKey::SftpPassword)
            .expect("reading succeeds"),
        None
    );
    assert_eq!(
        store
            .get(SecretKey::GDriveRefreshToken)
            .expect("reading succeeds"),
        None
    );
}

#[test]
fn test_old_config_loads_recording_defaults() {
    let dir = unique_temp_dir("recording-defaults");
    let path = dir.join("config.toml");
    fs::write(
        &path,
        "filename_template = \"shot-%R\"\n\n[hotkeys]\ncapture_area = \"⌥⌘5\"\ncapture_fullscreen = \"⌥⌘6\"\n",
    )
    .expect("an old config without recording settings is written");

    let config = AppConfig::load(&path).expect("an old config still loads");

    assert_eq!(config.recording_export.format, VideoFormat::Mp4);
    assert_eq!(config.recording_export.quality, VideoQuality::P1080);
    assert_eq!(config.hotkeys.record_area, "⌥⌘7");
    assert_eq!(config.hotkeys.record_fullscreen, "⌥⌘8");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_partial_recording_tables_keep_the_other_defaults() {
    let dir = unique_temp_dir("recording-partial");
    let path = dir.join("config.toml");
    fs::write(
        &path,
        "[hotkeys]\nrecord_area = \"⌃⌘9\"\n\n[recording_export]\nformat = \"mov\"\n",
    )
    .expect("a partially specified config is written");

    let config = AppConfig::load(&path).expect("a partially specified config loads");

    assert_eq!(config.hotkeys.record_area, "⌃⌘9");
    assert_eq!(config.hotkeys.record_fullscreen, "⌥⌘8");
    assert_eq!(config.recording_export.format, VideoFormat::Mov);
    assert_eq!(config.recording_export.quality, VideoQuality::P1080);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_recording_export_round_trip_preserves_other_fields() {
    let dir = unique_temp_dir("recording-roundtrip");
    let path = dir.join("config.toml");
    let config = AppConfig {
        recording_export: RecordingExport {
            format: VideoFormat::Mov,
            quality: VideoQuality::P720,
        },
        ..AppConfig::default()
    };
    config.save(&path).expect("the config is saved");

    AppConfig::save_recording_export(
        &path,
        RecordingExport {
            format: VideoFormat::Mp4,
            quality: VideoQuality::Full,
        },
    )
    .expect("the export settings are saved over the file");

    let loaded = AppConfig::load(&path).expect("the saved config loads");
    assert_eq!(loaded.recording_export.format, VideoFormat::Mp4);
    assert_eq!(loaded.recording_export.quality, VideoQuality::Full);
    assert_eq!(loaded.filename_template, DEFAULT_FILENAME_TEMPLATE);
    assert_eq!(loaded.hotkeys.capture_area, "⌥⌘5");

    let serialized = fs::read_to_string(&path).expect("the config file is readable");
    let parsed: Document = serialized.parse().expect("the config is valid TOML");
    let export = parsed
        .get("recording_export")
        .expect("the export table is written");
    assert_eq!(export.get("format").and_then(Item::as_str), Some("mp4"));
    assert_eq!(export.get("quality").and_then(Item::as_str), Some("full"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_recording_quality_round_trips_every_wire_value() {
    let dir = unique_temp_dir("recording-quality-wire");
    let path = dir.join("config.toml");

    for (quality, wire) in [
        (VideoQuality::Original, "original"),
        (VideoQuality::Full, "full"),
        (VideoQuality::P1080, "1080p"),
        (VideoQuality::P720, "720p"),
    ] {
        AppConfig::save_recording_export(
            &path,
            RecordingExport {
                format: VideoFormat::Mp4,
                quality,
            },
        )
        .expect("the export settings are saved");
        let serialized = fs::read_to_string(&path).expect("the config file is readable");
        let parsed: Document = serialized.parse().expect("the config is valid TOML");
        assert_eq!(
            parsed
                .get("recording_export")
                .and_then(|export| export.get("quality"))
                .and_then(Item::as_str),
            Some(wire)
        );
        assert_eq!(
            AppConfig::load(&path)
                .expect("the saved config loads")
                .recording_export
                .quality,
            quality
        );
    }

    let _ = fs::remove_dir_all(&dir);
}
