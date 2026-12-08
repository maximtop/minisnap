use super::*;
use crate::events::ShortcutKind;
use global_hotkey::hotkey::Modifiers;
use minisnap_core::config::{
    AppConfig, DEFAULT_UPDATE_FEED_URL, EditorWindowFrame, GDriveConfig, HotkeyConfig,
    MemorySecretStore, RecordingExport, SecretError, SecretKey, SftpAuthMode, ThemeSetting,
    ToolDefaults, UpdateChannel, UploadDestination, VideoFormat, VideoQuality,
};
use minisnap_core::filename::DEFAULT_FILENAME_TEMPLATE;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::sync::oneshot::error::TryRecvError;

fn unique_temp_dir(label: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let dir = std::env::temp_dir().join(format!(
        "minisnap-prefs-{label}-{}-{nanos}-{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("temp directory creation succeeds");
    dir
}

fn configured_app_config() -> AppConfig {
    let mut config = AppConfig::default();
    config.hotkeys.capture_area = "⌥⌘5".to_string();
    config.hotkeys.capture_fullscreen = "⌥⌘6".to_string();
    config.sftp.host = "files.example.com".to_string();
    config.sftp.port = 2222;
    config.sftp.username = "maxim".to_string();
    config.sftp.auth_mode = SftpAuthMode::Password;
    config.sftp.remote_dir = "/srv/shots".to_string();
    config.sftp.public_base_url = "https://cdn.example.com".to_string();
    config.gdrive = GDriveConfig {
        client_id: "client.apps.googleusercontent.com".to_string(),
        folder_id: "folder-identifier".to_string(),
        public_by_default: true,
    };
    config
}

fn empty_state() -> PrefsState {
    PrefsState::from_config_and_secrets(
        &AppConfig::default(),
        &MemorySecretStore::new(),
        Vec::new(),
        None,
        UpdateChannel::Stable,
    )
}

#[test]
fn test_remembered_export_settings_do_not_mark_the_form_unsaved() {
    let mut state = empty_state();
    let settings = RecordingExport {
        format: VideoFormat::Mov,
        quality: VideoQuality::P720,
    };

    state.set_recording_export(settings);

    assert_eq!(state.recording_export, settings);
    assert!(
        !state.has_unsaved_changes(),
        "an export already written to disk is part of the saved form"
    );
}

struct FailingReadStore {
    inner: MemorySecretStore,
    failing: SecretKey,
    deletes: std::sync::Mutex<Vec<SecretKey>>,
}

impl FailingReadStore {
    fn new(failing: SecretKey) -> Self {
        Self {
            inner: MemorySecretStore::new(),
            failing,
            deletes: std::sync::Mutex::new(Vec::new()),
        }
    }

    fn deletes(&self) -> Vec<SecretKey> {
        self.deletes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

impl SecretStore for FailingReadStore {
    fn get(&self, key: SecretKey) -> Result<Option<String>, SecretError> {
        if key == self.failing {
            return Err(SecretError::Backend("the keychain is locked".to_string()));
        }
        self.inner.get(key)
    }

    fn set(&self, key: SecretKey, value: &str) -> Result<(), SecretError> {
        self.inner.set(key, value)
    }

    fn delete(&self, key: SecretKey) -> Result<(), SecretError> {
        self.deletes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(key);
        self.inner.delete(key)
    }
}

struct FailingWriteStore(MemorySecretStore);

impl SecretStore for FailingWriteStore {
    fn get(&self, key: SecretKey) -> Result<Option<String>, SecretError> {
        self.0.get(key)
    }

    fn set(&self, _key: SecretKey, _value: &str) -> Result<(), SecretError> {
        Err(SecretError::Backend("the keychain is locked".to_string()))
    }

    fn delete(&self, key: SecretKey) -> Result<(), SecretError> {
        self.0.delete(key)
    }
}

/// Secret store whose deletes fail, so a clean form's save stops early.
#[cfg(not(feature = "gdrive"))]
struct FailingDeleteStore(MemorySecretStore);

#[cfg(not(feature = "gdrive"))]
impl SecretStore for FailingDeleteStore {
    fn get(&self, key: SecretKey) -> Result<Option<String>, SecretError> {
        self.0.get(key)
    }

    fn set(&self, key: SecretKey, value: &str) -> Result<(), SecretError> {
        self.0.set(key, value)
    }

    fn delete(&self, _key: SecretKey) -> Result<(), SecretError> {
        Err(SecretError::Backend("the keychain is locked".to_string()))
    }
}

/// Secret store that records every key the draft reads or writes.
#[cfg(not(feature = "gdrive"))]
struct RecordingSecretStore {
    inner: MemorySecretStore,
    touched: std::sync::Mutex<Vec<SecretKey>>,
}

#[cfg(not(feature = "gdrive"))]
impl RecordingSecretStore {
    fn new() -> Self {
        Self {
            inner: MemorySecretStore::new(),
            touched: std::sync::Mutex::new(Vec::new()),
        }
    }

    fn touched(&self) -> Vec<SecretKey> {
        self.touched
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

#[cfg(not(feature = "gdrive"))]
impl SecretStore for RecordingSecretStore {
    fn get(&self, key: SecretKey) -> Result<Option<String>, SecretError> {
        self.touched
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(key);
        self.inner.get(key)
    }

    fn set(&self, key: SecretKey, value: &str) -> Result<(), SecretError> {
        self.touched
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(key);
        self.inner.set(key, value)
    }

    fn delete(&self, key: SecretKey) -> Result<(), SecretError> {
        self.touched
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(key);
        self.inner.delete(key)
    }
}

#[cfg(not(feature = "gdrive"))]
fn is_drive_secret(key: SecretKey) -> bool {
    matches!(
        key,
        SecretKey::GDriveAccessToken
            | SecretKey::GDriveRefreshToken
            | SecretKey::GDriveClientSecret
    )
}

#[cfg(not(feature = "gdrive"))]
#[test]
fn test_preferences_save_without_gdrive_keeps_the_drive_default_and_settings() {
    let dir = unique_temp_dir("gdrive-off-save");
    let config_path = dir.join("config.toml");
    let config = AppConfig {
        default_upload: UploadDestination::GDrive,
        gdrive: GDriveConfig {
            client_id: "client.apps.googleusercontent.com".to_string(),
            folder_id: "stored-folder".to_string(),
            public_by_default: true,
        },
        ..AppConfig::default()
    };
    config
        .save(&config_path)
        .expect("the stored config is written");

    let secrets = RecordingSecretStore::new();
    let mut state = PrefsState::from_config_and_secrets(
        &config,
        &secrets,
        Vec::new(),
        None,
        UpdateChannel::Stable,
    );
    assert_eq!(
        state.default_upload,
        UploadDestination::GDrive,
        "the stored default must load even without the feature"
    );

    state.theme = ThemeSetting::Dark;
    state
        .save(&config_path, &secrets, None)
        .expect("a feature-off save succeeds");

    let saved = AppConfig::load(&config_path).expect("the saved config loads");
    assert_eq!(saved.default_upload, UploadDestination::GDrive);
    assert_eq!(saved.theme, ThemeSetting::Dark);
    assert_eq!(
        saved.gdrive, config.gdrive,
        "the store must write the Drive section back untouched"
    );
    for key in secrets.touched() {
        assert!(
            !is_drive_secret(key),
            "a feature-off save must not touch a Drive secret: {key:?}"
        );
    }

    let _ = fs::remove_dir_all(&dir);
}

#[cfg(not(feature = "gdrive"))]
#[test]
fn test_preferences_save_without_gdrive_takes_the_current_file_drive_settings() {
    let dir = unique_temp_dir("gdrive-off-changed");
    let config_path = dir.join("config.toml");
    let opened = AppConfig {
        default_upload: UploadDestination::Sftp,
        gdrive: GDriveConfig {
            client_id: "client-a".to_string(),
            folder_id: "folder-a".to_string(),
            public_by_default: false,
        },
        ..AppConfig::default()
    };
    opened
        .save(&config_path)
        .expect("the opened config is written");
    let secrets = MemorySecretStore::new();
    let mut state = PrefsState::from_config_and_secrets(
        &opened,
        &secrets,
        Vec::new(),
        None,
        UpdateChannel::Stable,
    );

    let changed = AppConfig {
        default_upload: UploadDestination::GDrive,
        gdrive: GDriveConfig {
            client_id: "client-b".to_string(),
            folder_id: "folder-b".to_string(),
            public_by_default: true,
        },
        ..AppConfig::default()
    };
    changed
        .save(&config_path)
        .expect("the changed config is written");

    state.theme = ThemeSetting::Dark;
    state
        .save(&config_path, &secrets, None)
        .expect("a feature-off save succeeds");

    let saved = AppConfig::load(&config_path).expect("the saved config loads");
    assert_eq!(
        saved.default_upload,
        UploadDestination::GDrive,
        "the changed file's default must be kept"
    );
    assert_eq!(
        saved.gdrive, changed.gdrive,
        "the changed file's Drive section must be kept"
    );
    assert_eq!(saved.theme, ThemeSetting::Dark);
    assert_eq!(state.default_upload, UploadDestination::GDrive);
    assert_eq!(
        state
            .build_gdrive_config()
            .expect("the written Drive settings build")
            .folder_id,
        "folder-b",
        "the draft must follow the values just written"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[cfg(not(feature = "gdrive"))]
#[test]
fn test_preferences_confirm_overwrite_without_gdrive_keeps_the_repaired_drive_settings() {
    let dir = unique_temp_dir("gdrive-off-repaired");
    let config_path = dir.join("config.toml");
    fs::write(&config_path, "not = [valid").expect("the broken config is written");
    let secrets = MemorySecretStore::new();
    let mut state = PrefsState::from_config_and_secrets(
        &AppConfig::default(),
        &secrets,
        Vec::new(),
        Some("could not parse the configuration file".to_string()),
        UpdateChannel::Stable,
    );

    let repaired = AppConfig {
        default_upload: UploadDestination::GDrive,
        gdrive: GDriveConfig {
            client_id: "repaired-client".to_string(),
            folder_id: "repaired-folder".to_string(),
            public_by_default: true,
        },
        ..AppConfig::default()
    };
    repaired
        .save(&config_path)
        .expect("the repaired config is written");

    assert_eq!(
        state.request_save(&config_path, &secrets, None),
        PrefsSaveOutcome::PromptedRepaired
    );
    let saved = state
        .confirm_overwrite(&config_path, &secrets, None)
        .expect("a confirmed overwrite succeeds");

    assert_eq!(saved.default_upload, UploadDestination::GDrive);
    assert_eq!(saved.gdrive, repaired.gdrive);
    assert_eq!(
        state
            .build_gdrive_config()
            .expect("the written Drive settings build")
            .folder_id,
        "repaired-folder"
    );
    let loaded = AppConfig::load(&config_path).expect("the overwritten config loads");
    assert_eq!(loaded.default_upload, UploadDestination::GDrive);
    assert_eq!(loaded.gdrive, repaired.gdrive);

    let _ = fs::remove_dir_all(&dir);
}

#[cfg(not(feature = "gdrive"))]
#[test]
fn test_preferences_failed_save_without_gdrive_keeps_the_draft_drive_settings() {
    let dir = unique_temp_dir("gdrive-off-failed-save");
    let config_path = dir.join("config.toml");
    let opened = AppConfig {
        default_upload: UploadDestination::Sftp,
        gdrive: GDriveConfig {
            client_id: "client-a".to_string(),
            folder_id: "folder-a".to_string(),
            public_by_default: false,
        },
        ..AppConfig::default()
    };
    opened
        .save(&config_path)
        .expect("the opened config is written");
    let secrets = MemorySecretStore::new();
    let mut state = PrefsState::from_config_and_secrets(
        &opened,
        &secrets,
        Vec::new(),
        None,
        UpdateChannel::Stable,
    );
    assert_eq!(state.save_status(), PrefsSaveStatus::NoChanges);

    let changed = AppConfig {
        default_upload: UploadDestination::GDrive,
        gdrive: GDriveConfig {
            client_id: "client-b".to_string(),
            folder_id: "folder-b".to_string(),
            public_by_default: true,
        },
        ..AppConfig::default()
    };
    changed
        .save(&config_path)
        .expect("the changed config is written");

    let failing = FailingDeleteStore(MemorySecretStore::new());
    assert!(
        state.save(&config_path, &failing, None).is_err(),
        "a failed keychain delete must fail the save"
    );

    assert_eq!(
        state.default_upload,
        UploadDestination::Sftp,
        "a failed save must leave the draft's default upload unchanged"
    );
    assert_eq!(
        state.gdrive, opened.gdrive,
        "a failed save must leave the draft's Drive settings unchanged"
    );
    assert_eq!(
        state.save_status(),
        PrefsSaveStatus::NoChanges,
        "a failed save must leave the untouched form clean"
    );
    let on_disk = AppConfig::load(&config_path).expect("the unchanged config loads");
    assert_eq!(on_disk.default_upload, UploadDestination::GDrive);
    assert_eq!(on_disk.gdrive, changed.gdrive);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_preferences_save_keeps_changed_tool_defaults() {
    let dir = unique_temp_dir("tool-defaults");
    let config_path = dir.join("config.toml");
    let secrets = MemorySecretStore::new();
    let mut config = configured_app_config();
    config.tool_defaults.stroke_width = Some(5.0);
    config
        .save(&config_path)
        .expect("the original config is saved");
    let mut state = PrefsState::from_config_and_secrets(
        &config,
        &secrets,
        Vec::new(),
        None,
        UpdateChannel::Stable,
    );

    config.tool_defaults.stroke_width = Some(17.0);
    state.set_tool_defaults(config.tool_defaults);
    assert!(!state.has_unsaved_changes());
    assert!(matches!(
        state.request_save(&config_path, &secrets, None),
        PrefsSaveOutcome::Saved(_)
    ));
    let loaded = AppConfig::load(&config_path).expect("the saved config loads");
    assert_eq!(loaded.tool_defaults, config.tool_defaults);

    fs::write(&config_path, "theme = [").expect("the file becomes malformed");
    assert!(matches!(
        state.request_save(&config_path, &secrets, None),
        PrefsSaveOutcome::PromptedMalformed(_)
    ));
    let updated = ToolDefaults {
        font_size: Some(33.0),
        ..config.tool_defaults
    };
    state.set_tool_defaults(updated);
    state
        .confirm_overwrite(&config_path, &secrets, None)
        .expect("the confirmed overwrite succeeds");
    let loaded = AppConfig::load(&config_path).expect("the replacement config loads");
    assert_eq!(loaded.tool_defaults, updated);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_prefs_save_writes_the_editor_window_frame_it_is_given() {
    let dir = unique_temp_dir("editor-window");
    let config_path = dir.join("config.toml");
    let secrets = MemorySecretStore::new();
    let mut state = PrefsState::from_config_and_secrets(
        &AppConfig::default(),
        &secrets,
        Vec::new(),
        None,
        UpdateChannel::Stable,
    );
    let frame = EditorWindowFrame {
        x: 120.0,
        y: 80.0,
        width: 1000.0,
        height: 700.0,
    };

    state
        .save(&config_path, &secrets, Some(frame))
        .expect("the preferences are saved");

    let loaded = AppConfig::load(&config_path).expect("the saved config loads");
    assert_eq!(loaded.editor_window, Some(frame));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_prefs_state_loads_and_saves_config_and_keychain_secrets_without_leaking_to_toml() {
    let dir = unique_temp_dir("save");
    let config_path = dir.join("config.toml");
    let config = configured_app_config();
    let secrets = MemorySecretStore::new();
    secrets
        .set(SecretKey::SftpPassword, "hunter2")
        .expect("the password is stored");
    secrets
        .set(SecretKey::SshKeyPassphrase, "correct horse")
        .expect("the passphrase is stored");

    let mut state = PrefsState::from_config_and_secrets(
        &config,
        &secrets,
        Vec::new(),
        None,
        UpdateChannel::Stable,
    );

    assert_eq!(state.capture_area_hotkey, "⌥⌘5");
    assert_eq!(state.capture_fullscreen_hotkey, "⌥⌘6");
    assert_eq!(state.sftp_host, "files.example.com");
    assert_eq!(state.sftp_port, "2222");
    assert_eq!(state.sftp_username, "maxim");
    assert_eq!(state.sftp_auth_kind, SftpAuthKind::Password);
    assert_eq!(state.sftp_remote_dir, "/srv/shots");
    assert_eq!(state.sftp_public_base_url, "https://cdn.example.com");
    assert_eq!(state.sftp_password, "hunter2");
    assert_eq!(state.sftp_passphrase, "correct horse");

    state.sftp_host = "uploads.example.com".to_string();
    state.sftp_password = "new-password".to_string();

    let saved = state
        .save(&config_path, &secrets, None)
        .expect("the preferences are saved");

    assert_eq!(saved.sftp.host, "uploads.example.com");
    assert_eq!(saved.gdrive, config.gdrive);
    let loaded = AppConfig::load(&config_path).expect("the saved config loads");
    assert_eq!(loaded.sftp.host, "uploads.example.com");
    assert_eq!(
        loaded.gdrive.folder_id, config.gdrive.folder_id,
        "saving preferences must preserve the Google Drive settings"
    );
    assert_eq!(
        secrets
            .get(SecretKey::SftpPassword)
            .expect("the password is readable"),
        Some("new-password".to_string())
    );

    let serialized = fs::read_to_string(&config_path).expect("the config file is readable");
    for secret in ["new-password", "correct horse", "hunter2"] {
        assert!(
            !serialized.contains(secret),
            "the config file must never contain `{secret}`: {serialized}"
        );
    }

    state.sftp_password = String::new();
    state.sftp_passphrase = String::new();
    state
        .save(&config_path, &secrets, None)
        .expect("clearing the secrets saves");

    assert_eq!(
        secrets
            .get(SecretKey::SftpPassword)
            .expect("the password is readable"),
        None,
        "a cleared password is deleted from the keychain"
    );
    assert_eq!(
        secrets
            .get(SecretKey::SshKeyPassphrase)
            .expect("the passphrase is readable"),
        None,
        "a cleared passphrase is deleted from the keychain"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_prefs_state_build_sftp_test_secrets_populates_unsaved_values() {
    let mut state = empty_state();
    state.sftp_password = "typed-password".to_string();
    state.sftp_passphrase = "typed-passphrase".to_string();

    let secrets = state.build_sftp_test_secrets();

    assert_eq!(
        secrets
            .get(SecretKey::SftpPassword)
            .expect("the password is readable"),
        Some("typed-password".to_string())
    );
    assert_eq!(
        secrets
            .get(SecretKey::SshKeyPassphrase)
            .expect("the passphrase is readable"),
        Some("typed-passphrase".to_string())
    );

    state.sftp_password = String::new();
    state.sftp_passphrase = String::new();
    let cleared = state.build_sftp_test_secrets();
    assert_eq!(
        cleared
            .get(SecretKey::SftpPassword)
            .expect("the password is readable"),
        None
    );
    assert_eq!(
        cleared
            .get(SecretKey::SshKeyPassphrase)
            .expect("the passphrase is readable"),
        None
    );
}

#[test]
fn test_prefs_state_validates_port_hotkeys_and_key_path() {
    let mut state = empty_state();

    state.sftp_port = "0".to_string();
    assert!(state.build_app_config().is_err());

    state.sftp_port = "not-a-number".to_string();
    assert!(state.build_app_config().is_err());

    state.sftp_port = "22".to_string();
    assert!(state.build_app_config().is_ok());

    state.capture_area_hotkey = "Hyper+5".to_string();
    assert!(state.build_app_config().is_err());

    state.capture_area_hotkey = "⌥⌘5".to_string();
    state.capture_fullscreen_hotkey = "⌥⌘5".to_string();
    assert!(
        state.build_app_config().is_err(),
        "duplicate capture hotkeys must be rejected"
    );

    state.capture_fullscreen_hotkey = "⌥⌘6".to_string();
    state.sftp_auth_kind = SftpAuthKind::PrivateKeyFile;
    state.sftp_key_path = "   ".to_string();
    assert!(
        state.build_app_config().is_err(),
        "an empty private key path must be rejected"
    );

    state.sftp_key_path = "~/.ssh/id_ed25519".to_string();
    let config = state.build_app_config().expect("valid settings build");
    assert_eq!(
        config.sftp.auth_mode,
        SftpAuthMode::PrivateKeyFile {
            path: PathBuf::from("~/.ssh/id_ed25519"),
        }
    );
}

#[test]
fn test_prefs_state_apply_test_result_updates_progress_and_banner() {
    let mut state = empty_state();

    state.sftp_test_in_progress = true;
    state.apply_test_result(Ok(()));
    assert!(!state.sftp_test_in_progress);
    assert_eq!(
        state.status_banner,
        Some(("Connection succeeded".to_string(), false))
    );

    state.sftp_test_in_progress = true;
    state.apply_test_result(Err("the server refused the login".to_string()));
    assert!(!state.sftp_test_in_progress);
    assert_eq!(
        state.status_banner,
        Some(("the server refused the login".to_string(), true))
    );
}

#[test]
fn test_prefs_state_save_keeps_unreadable_secrets_and_reports_the_failure() {
    let dir = unique_temp_dir("locked-keychain");
    let config_path = dir.join("config.toml");
    let secrets = FailingReadStore::new(SecretKey::SftpPassword);
    secrets
        .inner
        .set(SecretKey::SftpPassword, "hunter2")
        .expect("the password is stored");

    let mut state = PrefsState::from_config_and_secrets(
        &AppConfig::default(),
        &secrets,
        Vec::new(),
        None,
        UpdateChannel::Stable,
    );

    assert_eq!(state.sftp_password, "");
    assert!(
        state.status_banner.is_some(),
        "a keychain read failure must be shown to the user"
    );

    state
        .save(&config_path, &secrets, None)
        .expect("saving the other settings succeeds");
    assert!(
        !secrets.deletes().contains(&SecretKey::SftpPassword),
        "an unreadable secret must never be deleted"
    );
    assert_eq!(
        secrets
            .inner
            .get(SecretKey::SftpPassword)
            .expect("the password is readable"),
        Some("hunter2".to_string()),
        "the stored password must survive a locked keychain"
    );

    state.sftp_password = "typed-password".to_string();
    state
        .save(&config_path, &secrets, None)
        .expect("typing a new password saves it");
    assert_eq!(
        secrets
            .inner
            .get(SecretKey::SftpPassword)
            .expect("the password is readable"),
        Some("typed-password".to_string())
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_prefs_state_save_writes_secrets_before_config_and_leaves_file_on_secret_failure() {
    let dir = unique_temp_dir("secret-first");
    let config_path = dir.join("config.toml");
    let original = "[hotkeys]\ncapture_area = \"⌥⌘5\"\ncapture_fullscreen = \"⌥⌘6\"\n";
    fs::write(&config_path, original).expect("the config file is written");
    let secrets = FailingWriteStore(MemorySecretStore::new());
    let mut state = PrefsState::from_config_and_secrets(
        &AppConfig::default(),
        &secrets,
        Vec::new(),
        None,
        UpdateChannel::Stable,
    );

    state.sftp_host = "changed.example.com".to_string();
    state.sftp_password = "typed-password".to_string();

    let result = state.save(&config_path, &secrets, None);
    assert!(result.is_err(), "a failed secret write must fail the save");
    assert_eq!(
        fs::read_to_string(&config_path).expect("the config file is readable"),
        original,
        "a failed secret write must leave config.toml untouched"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_prefs_state_refuses_to_save_when_config_toml_could_not_be_read() {
    let dir = unique_temp_dir("malformed");
    let config_path = dir.join("config.toml");
    let original = "[hotkeys]\ncapture_area = \n";
    fs::write(&config_path, original).expect("the malformed config is written");
    let secrets = MemorySecretStore::new();

    let mut state = PrefsState::from_config_and_secrets(
        &AppConfig::default(),
        &secrets,
        Vec::new(),
        Some("could not parse the configuration file".to_string()),
        UpdateChannel::Stable,
    );

    match &state.status_banner {
        Some((message, is_error)) => {
            assert!(*is_error, "the config error must be shown as an error");
            assert!(
                message.contains("config.toml"),
                "the banner must name the file: {message}"
            );
        }
        other => panic!("expected a config error banner, got {other:?}"),
    }

    let error = state
        .save(&config_path, &secrets, None)
        .expect_err("a malformed config must not be overwritten");
    assert!(
        error.contains("Refusing to overwrite malformed config.toml"),
        "unexpected error {error}"
    );
    assert_eq!(
        fs::read_to_string(&config_path).expect("the config file is readable"),
        original,
        "the malformed file must stay intact"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_reload_from_config_and_secrets_replaces_draft_and_clears_error() {
    let dir = unique_temp_dir("reload");
    let config_path = dir.join("config.toml");
    let repaired = configured_app_config();
    repaired
        .save(&config_path)
        .expect("the repaired config is written");
    let secrets = MemorySecretStore::new();

    let mut state = PrefsState::from_config_and_secrets(
        &AppConfig::default(),
        &secrets,
        Vec::new(),
        Some("could not parse the configuration file".to_string()),
        UpdateChannel::Stable,
    );
    state.active_tab = PrefsTab::Sftp;
    state.sftp_test_in_progress = true;
    #[cfg(feature = "gdrive")]
    {
        state.gdrive_auth_in_progress = true;
    }
    state.pending_overwrite = Some(ConfigOverwritePrompt::Repaired);
    assert!(
        state.save(&config_path, &secrets, None).is_err(),
        "a malformed config blocks saving before the reload"
    );

    let loaded = AppConfig::load(&config_path).expect("the repaired config loads");
    state.reload_from_config_and_secrets(&loaded, &secrets);

    assert_eq!(state.config_load_error, None);
    assert_eq!(state.pending_overwrite, None);
    assert_eq!(state.active_tab, PrefsTab::Sftp);
    assert!(state.sftp_test_in_progress);
    #[cfg(feature = "gdrive")]
    {
        assert!(state.gdrive_auth_in_progress);
    }
    assert_eq!(state.sftp_host, "files.example.com");
    assert_eq!(state.sftp_port, "2222");
    assert_eq!(
        state.status_banner,
        Some(("Reloaded settings from config.toml".to_string(), false))
    );

    state
        .save(&config_path, &secrets, None)
        .expect("a repaired config saves again");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_reload_preserves_the_software_update_row() {
    let secrets = MemorySecretStore::new();
    let mut state = empty_state();
    let row = crate::update_state::UpdateRow::Ready("0.2.0".to_string());
    assert!(
        state.set_update_row(row.clone()),
        "a new row changes the state"
    );
    assert!(
        !state.set_update_row(row.clone()),
        "the same row changes nothing"
    );

    state.reload_from_config_and_secrets(&AppConfig::default(), &secrets);

    assert_eq!(
        state.update_row, row,
        "a reload must keep the row the app loop pushed"
    );
}

#[test]
fn test_reload_from_config_and_secrets_keeps_unreadable_secret_protection() {
    let dir = unique_temp_dir("reload-locked");
    let config_path = dir.join("config.toml");
    let secrets = FailingReadStore::new(SecretKey::SftpPassword);
    secrets
        .inner
        .set(SecretKey::SftpPassword, "keep-me")
        .expect("the password is stored");

    let mut state = PrefsState::from_config_and_secrets(
        &AppConfig::default(),
        &secrets,
        Vec::new(),
        Some("could not parse the configuration file".to_string()),
        UpdateChannel::Stable,
    );

    state.reload_from_config_and_secrets(&AppConfig::default(), &secrets);

    assert_eq!(state.config_load_error, None);
    assert_eq!(state.sftp_password, "");
    match &state.status_banner {
        Some((message, is_error)) => {
            assert!(*is_error, "a keychain failure must stay an error");
            assert!(
                message.starts_with("Reloaded settings from config.toml. "),
                "the banner must report the reload: {message}"
            );
            assert!(
                message.contains("keychain"),
                "the banner must keep the keychain problem: {message}"
            );
        }
        other => panic!("expected a reload banner, got {other:?}"),
    }

    state
        .save(&config_path, &secrets, None)
        .expect("saving the other settings succeeds");
    assert!(
        !secrets.deletes().contains(&SecretKey::SftpPassword),
        "an unreadable secret must never be deleted after a reload"
    );
    assert_eq!(
        secrets
            .inner
            .get(SecretKey::SftpPassword)
            .expect("the password is readable"),
        Some("keep-me".to_string()),
        "the stored password must survive a reload with a locked keychain"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_confirm_overwrite_replaces_file_and_clears_error() {
    let dir = unique_temp_dir("overwrite");
    let config_path = dir.join("config.toml");
    let original = "[hotkeys]\ncapture_area = \n";
    fs::write(&config_path, original).expect("the malformed config is written");
    let secrets = MemorySecretStore::new();
    let mut state = PrefsState::from_config_and_secrets(
        &AppConfig::default(),
        &secrets,
        Vec::new(),
        Some("could not parse the configuration file".to_string()),
        UpdateChannel::Stable,
    );
    state.pending_overwrite = Some(ConfigOverwritePrompt::Malformed(
        "could not parse the configuration file".to_string(),
    ));
    state.sftp_host = "uploads.example.com".to_string();

    let saved = state
        .confirm_overwrite(&config_path, &secrets, None)
        .expect("a confirmed overwrite succeeds");

    assert_eq!(saved.sftp.host, "uploads.example.com");
    assert_eq!(state.config_load_error, None);
    assert_eq!(state.pending_overwrite, None);
    let loaded = AppConfig::load(&config_path).expect("the overwritten config loads");
    assert_eq!(loaded.sftp.host, "uploads.example.com");
    assert_ne!(
        fs::read_to_string(&config_path).expect("the config file is readable"),
        original,
        "the malformed file must be replaced"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_confirm_overwrite_keeps_error_when_validation_fails() {
    let dir = unique_temp_dir("overwrite-invalid");
    let config_path = dir.join("config.toml");
    let original = "[hotkeys]\ncapture_area = \n";
    fs::write(&config_path, original).expect("the malformed config is written");
    let secrets = MemorySecretStore::new();
    let mut state = PrefsState::from_config_and_secrets(
        &AppConfig::default(),
        &secrets,
        Vec::new(),
        Some("could not parse the configuration file".to_string()),
        UpdateChannel::Stable,
    );
    state.sftp_port = "0".to_string();

    let error = state
        .confirm_overwrite(&config_path, &secrets, None)
        .expect_err("an invalid port must not overwrite the file");

    assert!(error.contains("port"), "unexpected error {error}");
    assert_eq!(
        state.config_load_error,
        Some("could not parse the configuration file".to_string()),
        "a failed overwrite must keep the load error"
    );
    assert_eq!(
        fs::read_to_string(&config_path).expect("the config file is readable"),
        original,
        "a failed overwrite must leave config.toml untouched"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_request_save_prompts_malformed_and_confirm_overwrite_replaces_file() {
    let dir = unique_temp_dir("request-malformed");
    let config_path = dir.join("config.toml");
    let original = "[hotkeys]\ncapture_area = \n";
    fs::write(&config_path, original).expect("the malformed config is written");
    let secrets = MemorySecretStore::new();
    let mut state = PrefsState::from_config_and_secrets(
        &AppConfig::default(),
        &secrets,
        Vec::new(),
        Some("could not parse the configuration file".to_string()),
        UpdateChannel::Stable,
    );
    state.sftp_host = "uploads.example.com".to_string();

    let outcome = state.request_save(&config_path, &secrets, None);

    match outcome {
        PrefsSaveOutcome::PromptedMalformed(error) => {
            assert!(error.contains("parse"), "unexpected error {error}");
        }
        other => panic!("expected a malformed prompt, got {other:?}"),
    }
    assert!(matches!(
        state.pending_overwrite,
        Some(ConfigOverwritePrompt::Malformed(_))
    ));
    assert!(state.config_load_error.is_some());
    assert_eq!(
        fs::read_to_string(&config_path).expect("the config file is readable"),
        original,
        "the prompt must leave the malformed file untouched"
    );

    state.cancel_overwrite();

    assert_eq!(state.pending_overwrite, None);
    assert!(
        state.config_load_error.is_some(),
        "Cancel must keep the load error"
    );
    assert_eq!(
        fs::read_to_string(&config_path).expect("the config file is readable"),
        original,
        "Cancel must leave the malformed file untouched"
    );

    let saved = state
        .confirm_overwrite(&config_path, &secrets, None)
        .expect("a confirmed overwrite succeeds");

    assert_eq!(saved.sftp.host, "uploads.example.com");
    assert_eq!(state.config_load_error, None);
    assert_eq!(state.pending_overwrite, None);
    let loaded = AppConfig::load(&config_path).expect("the overwritten config loads");
    assert_eq!(loaded.sftp.host, "uploads.example.com");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_request_save_prompts_malformed_when_file_breaks_after_a_clean_open() {
    let dir = unique_temp_dir("broken-after-open");
    let config_path = dir.join("config.toml");
    let secrets = MemorySecretStore::new();
    let mut state = PrefsState::from_config_and_secrets(
        &AppConfig::default(),
        &secrets,
        Vec::new(),
        None,
        UpdateChannel::Stable,
    );
    state.sftp_host = "uploads.example.com".to_string();
    let broken = "[hotkeys]\ncapture_area = \n";
    fs::write(&config_path, broken).expect("the broken config is written");

    let outcome = state.request_save(&config_path, &secrets, None);

    assert!(
        matches!(outcome, PrefsSaveOutcome::PromptedMalformed(_)),
        "a file that broke after a clean open must prompt"
    );
    assert!(matches!(
        state.pending_overwrite,
        Some(ConfigOverwritePrompt::Malformed(_))
    ));
    assert!(state.config_load_error.is_some());
    assert_eq!(
        fs::read_to_string(&config_path).expect("the config file is readable"),
        broken,
        "the broken file must stay untouched"
    );

    let saved = state
        .confirm_overwrite(&config_path, &secrets, None)
        .expect("a confirmed overwrite succeeds");

    assert_eq!(saved.sftp.host, "uploads.example.com");
    assert_eq!(state.config_load_error, None);
    let loaded = AppConfig::load(&config_path).expect("the overwritten config loads");
    assert_eq!(loaded.sftp.host, "uploads.example.com");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_request_save_writes_directly_when_malformed_file_was_deleted() {
    let dir = unique_temp_dir("deleted-after-malformed");
    let config_path = dir.join("config.toml");
    fs::write(&config_path, "[hotkeys]\ncapture_area = \n")
        .expect("the malformed config is written");
    let secrets = MemorySecretStore::new();
    let mut state = PrefsState::from_config_and_secrets(
        &AppConfig::default(),
        &secrets,
        Vec::new(),
        Some("could not parse the configuration file".to_string()),
        UpdateChannel::Stable,
    );
    state.sftp_host = "uploads.example.com".to_string();
    fs::remove_file(&config_path).expect("the malformed config is deleted");

    let outcome = state.request_save(&config_path, &secrets, None);

    match outcome {
        PrefsSaveOutcome::Saved(config) => assert_eq!(config.sftp.host, "uploads.example.com"),
        other => panic!("expected a direct save, got {other:?}"),
    }
    assert_eq!(
        state.pending_overwrite, None,
        "a deleted file has nothing to overwrite"
    );
    assert_eq!(state.config_load_error, None);
    let loaded = AppConfig::load(&config_path).expect("the new config loads");
    assert_eq!(loaded.sftp.host, "uploads.example.com");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_request_save_prompts_repaired_then_reload_loads_disk_values() {
    let dir = unique_temp_dir("request-repaired");
    let config_path = dir.join("config.toml");
    let mut repaired = AppConfig::default();
    repaired.sftp.host = "repaired.example.com".to_string();
    repaired.sftp.port = 2222;
    repaired.gdrive.folder_id = "repaired-folder".to_string();
    repaired.default_upload = UploadDestination::GDrive;
    repaired
        .save(&config_path)
        .expect("the repaired config is written");
    let secrets = MemorySecretStore::new();
    let mut state = PrefsState::from_config_and_secrets(
        &AppConfig::default(),
        &secrets,
        Vec::new(),
        Some("could not parse the configuration file".to_string()),
        UpdateChannel::Stable,
    );

    let outcome = state.request_save(&config_path, &secrets, None);

    assert_eq!(outcome, PrefsSaveOutcome::PromptedRepaired);
    assert_eq!(
        state.pending_overwrite,
        Some(ConfigOverwritePrompt::Repaired)
    );
    assert_eq!(
        AppConfig::load(&config_path).expect("the config file loads"),
        repaired,
        "the prompt must leave the repaired file untouched"
    );

    let outcome = state.reload_from_disk(&config_path, &secrets);

    match outcome {
        PrefsReloadOutcome::Reloaded(config) => assert_eq!(*config, repaired),
        other => panic!("expected a reload, got {other:?}"),
    }
    assert_eq!(state.config_load_error, None);
    assert_eq!(state.pending_overwrite, None);
    assert_eq!(state.sftp_host, "repaired.example.com");
    assert_eq!(state.sftp_port, "2222");
    #[cfg(feature = "gdrive")]
    assert_eq!(
        state.gdrive_folder_input, "repaired-folder",
        "the reloaded draft must hold the stored Drive folder text"
    );
    #[cfg(not(feature = "gdrive"))]
    assert_eq!(
        state.gdrive.folder_id, "repaired-folder",
        "the reloaded draft must hold the stored Drive folder text"
    );
    assert_eq!(state.default_upload, UploadDestination::GDrive);

    match state.request_save(&config_path, &secrets, None) {
        PrefsSaveOutcome::Saved(_) => {}
        other => panic!("expected a clean save, got {other:?}"),
    }

    let saved = AppConfig::load(&config_path).expect("the saved config loads");
    assert_eq!(saved.sftp.host, "repaired.example.com");
    assert_eq!(saved.default_upload, UploadDestination::GDrive);
    assert_eq!(
        saved.gdrive, repaired.gdrive,
        "a save after the reload must keep the repaired Drive section on disk"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_confirm_overwrite_replaces_repaired_file_with_open_form_values() {
    let dir = unique_temp_dir("confirm-repaired");
    let config_path = dir.join("config.toml");
    let mut repaired = AppConfig::default();
    repaired.sftp.host = "repaired.example.com".to_string();
    repaired
        .save(&config_path)
        .expect("the repaired config is written");
    let secrets = MemorySecretStore::new();
    let mut state = PrefsState::from_config_and_secrets(
        &AppConfig::default(),
        &secrets,
        Vec::new(),
        Some("could not parse the configuration file".to_string()),
        UpdateChannel::Stable,
    );
    state.sftp_host = "draft.example.com".to_string();

    let outcome = state.request_save(&config_path, &secrets, None);
    assert_eq!(outcome, PrefsSaveOutcome::PromptedRepaired);
    assert_eq!(
        state.pending_overwrite,
        Some(ConfigOverwritePrompt::Repaired)
    );
    assert_eq!(
        AppConfig::load(&config_path).expect("the config file loads"),
        repaired
    );

    let saved = state
        .confirm_overwrite(&config_path, &secrets, None)
        .expect("a confirmed overwrite succeeds");

    assert_eq!(saved.sftp.host, "draft.example.com");
    assert_eq!(state.config_load_error, None);
    assert_eq!(state.pending_overwrite, None);
    let loaded = AppConfig::load(&config_path).expect("the overwritten config loads");
    assert_eq!(
        loaded.sftp.host, "draft.example.com",
        "Overwrite must replace the repaired file with the open form values"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_reload_from_disk_reports_error_when_file_is_malformed_again() {
    let dir = unique_temp_dir("reload-malformed");
    let config_path = dir.join("config.toml");
    fs::write(&config_path, "[hotkeys]\ncapture_area = \n")
        .expect("the malformed config is written");
    let secrets = MemorySecretStore::new();
    let mut state = PrefsState::from_config_and_secrets(
        &AppConfig::default(),
        &secrets,
        Vec::new(),
        Some("could not parse the configuration file".to_string()),
        UpdateChannel::Stable,
    );
    state.pending_overwrite = Some(ConfigOverwritePrompt::Repaired);

    let outcome = state.reload_from_disk(&config_path, &secrets);

    match outcome {
        PrefsReloadOutcome::Error(error) => {
            assert!(error.contains("parse"), "unexpected error {error}");
        }
        other => panic!("expected a reload error, got {other:?}"),
    }
    assert!(state.config_load_error.is_some());
    assert_eq!(state.pending_overwrite, None);
    match &state.status_banner {
        Some((message, is_error)) => {
            assert!(*is_error, "a failed reload must be an error");
            assert!(
                message.starts_with("config.toml could not be reloaded: "),
                "unexpected banner {message}"
            );
        }
        other => panic!("expected an error banner, got {other:?}"),
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_reload_from_disk_reports_error_when_file_was_deleted() {
    let dir = unique_temp_dir("reload-deleted");
    let config_path = dir.join("config.toml");
    fs::write(&config_path, "[hotkeys]\ncapture_area = \n")
        .expect("the malformed config is written");
    let secrets = MemorySecretStore::new();
    let mut state = PrefsState::from_config_and_secrets(
        &AppConfig::default(),
        &secrets,
        Vec::new(),
        Some("could not parse the configuration file".to_string()),
        UpdateChannel::Stable,
    );
    fs::remove_file(&config_path).expect("the malformed config is deleted");

    let outcome = state.reload_from_disk(&config_path, &secrets);

    match outcome {
        PrefsReloadOutcome::Error(error) => {
            assert!(
                error.contains("no longer exists"),
                "unexpected error {error}"
            );
        }
        other => panic!("expected a reload error, got {other:?}"),
    }
    assert!(state.config_load_error.is_some());
    assert_eq!(state.pending_overwrite, None);
    match &state.status_banner {
        Some((message, is_error)) => {
            assert!(*is_error, "a failed reload must be an error");
            assert!(
                message.starts_with("config.toml could not be reloaded: "),
                "unexpected banner {message}"
            );
        }
        other => panic!("expected an error banner, got {other:?}"),
    }

    let _ = fs::remove_dir_all(&dir);
}

#[cfg(feature = "gdrive")]
#[test]
fn test_prefs_state_apply_gdrive_connected_syncs_settings_and_banner() {
    let mut state = empty_state();
    state.gdrive_auth_in_progress = true;
    let config = GDriveConfig {
        client_id: "client.apps.googleusercontent.com".to_string(),
        folder_id: "folder-identifier".to_string(),
        public_by_default: true,
    };

    state.apply_gdrive_connected(&config, None);

    assert!(!state.gdrive_auth_in_progress);
    assert!(state.gdrive_connected);
    assert_eq!(state.gdrive_client_id, config.client_id);
    assert_eq!(state.gdrive_folder_input, config.folder_id);
    assert!(state.gdrive_public_by_default);
    assert_eq!(
        state.status_banner,
        Some((
            "Google Drive connected and settings saved".to_string(),
            false
        ))
    );

    state.apply_gdrive_connected(
        &config,
        Some("config.toml could not be written".to_string()),
    );
    assert_eq!(
        state.status_banner,
        Some((
            "Google Drive connected, but config.toml could not be written".to_string(),
            true
        ))
    );
}

#[test]
fn test_host_key_prompt_state_sends_decision_and_cancels_on_drop() {
    let status = HostKeyStatus::Matched;

    let (reply, mut receiver) = tokio::sync::oneshot::channel();
    let mut prompt = HostKeyPromptState::new(status.clone(), reply);
    assert_eq!(prompt.status, status);

    prompt.respond(HostKeyDecision::TrustAndSave);
    assert_eq!(receiver.try_recv(), Ok(HostKeyDecision::TrustAndSave));

    prompt.respond(HostKeyDecision::ReplaceAndContinue);
    assert_eq!(
        receiver.try_recv(),
        Err(TryRecvError::Closed),
        "a prompt answers only once"
    );

    let (reply, mut receiver) = tokio::sync::oneshot::channel();
    drop(HostKeyPromptState::new(status, reply));
    assert_eq!(
        receiver.try_recv(),
        Ok(HostKeyDecision::Cancel),
        "closing the prompt cancels the paused upload"
    );
}

#[cfg(feature = "gdrive")]
#[test]
fn test_prefs_state_loads_saves_and_normalizes_gdrive_settings_and_secret() {
    let dir = unique_temp_dir("gdrive-save");
    let config_path = dir.join("config.toml");

    let mut config = configured_app_config();
    config.gdrive.folder_id =
        "https://drive.google.com/drive/folders/1AbC-d_ef?usp=sharing".to_string();
    let secrets = MemorySecretStore::new();
    secrets
        .set(SecretKey::GDriveClientSecret, "stored-client-secret")
        .expect("the client secret is stored");
    secrets
        .set(SecretKey::GDriveRefreshToken, "refresh-token")
        .expect("the refresh token is stored");

    let mut state = PrefsState::from_config_and_secrets(
        &config,
        &secrets,
        Vec::new(),
        None,
        UpdateChannel::Stable,
    );

    assert_eq!(state.gdrive_client_id, config.gdrive.client_id);
    assert_eq!(state.gdrive_client_secret, "stored-client-secret");
    assert_eq!(state.gdrive_folder_input, config.gdrive.folder_id);
    assert!(state.gdrive_public_by_default);
    assert!(
        state.gdrive_connected,
        "stored tokens mean the account is connected"
    );
    assert!(!state.gdrive_auth_in_progress);

    state.gdrive_client_secret = "new-client-secret".to_string();
    state.gdrive_folder_input = "https://drive.google.com/open?id=1AbC-d_ef".to_string();
    let saved = state
        .save(&config_path, &secrets, None)
        .expect("the Google Drive settings are saved");

    assert_eq!(
        saved.gdrive.folder_id, "1AbC-d_ef",
        "a pasted folder URL must be normalized to its ID"
    );
    assert_eq!(
        secrets
            .get(SecretKey::GDriveClientSecret)
            .expect("the client secret reads"),
        Some("new-client-secret".to_string())
    );
    let serialized = fs::read_to_string(&config_path).expect("the config file is readable");
    assert!(
        !serialized.contains("new-client-secret"),
        "the client secret must never reach config.toml: {serialized}"
    );

    state.gdrive_folder_input = "https://example.com/not-a-folder".to_string();
    assert!(
        state.build_app_config().is_err(),
        "an invalid folder must be rejected"
    );

    let locked = FailingReadStore::new(SecretKey::GDriveClientSecret);
    locked
        .inner
        .set(SecretKey::GDriveClientSecret, "keep-me")
        .expect("the client secret is stored");
    let mut state = PrefsState::from_config_and_secrets(
        &AppConfig::default(),
        &locked,
        Vec::new(),
        None,
        UpdateChannel::Stable,
    );

    assert_eq!(state.gdrive_client_secret, "");
    assert!(
        state.status_banner.is_some(),
        "an unreadable client secret must be reported"
    );
    state
        .save(&config_path, &locked, None)
        .expect("saving the other settings succeeds");
    assert!(
        !locked.deletes().contains(&SecretKey::GDriveClientSecret),
        "an unreadable client secret must never be deleted"
    );
    assert_eq!(
        locked
            .inner
            .get(SecretKey::GDriveClientSecret)
            .expect("the client secret reads"),
        Some("keep-me".to_string()),
        "the stored client secret must survive a locked keychain"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_prefs_state_loads_filename_template_from_config() {
    let mut config = configured_app_config();
    config.filename_template = "shot-%Y%m%d-%R".to_string();

    let state = PrefsState::from_config_and_secrets(
        &config,
        &MemorySecretStore::new(),
        Vec::new(),
        None,
        UpdateChannel::Stable,
    );

    assert_eq!(state.filename_template, "shot-%Y%m%d-%R");
}

#[test]
fn test_prefs_state_loads_theme_from_config_and_writes_it_back() {
    let config = AppConfig {
        theme: ThemeSetting::Dark,
        ..AppConfig::default()
    };
    let mut state = PrefsState::from_config_and_secrets(
        &config,
        &MemorySecretStore::new(),
        Vec::new(),
        None,
        UpdateChannel::Stable,
    );

    assert_eq!(
        state.theme,
        ThemeSetting::Dark,
        "the form must start on the saved theme"
    );

    state.theme = ThemeSetting::Light;
    let built = state.build_app_config().expect("valid settings build");

    assert_eq!(
        built.theme,
        ThemeSetting::Light,
        "building the config must keep the chosen theme"
    );
}

#[test]
fn test_prefs_state_copy_on_capture_round_trips_through_save() {
    let dir = unique_temp_dir("copy-on-capture-save");
    let config_path = dir.join("config.toml");
    let secrets = MemorySecretStore::new();
    let mut state = empty_state();

    assert!(
        !state.copy_on_capture,
        "a fresh form must start with the copy after capture off"
    );
    assert!(
        !state.has_unsaved_changes(),
        "the loaded value is already part of the saved form"
    );

    state.copy_on_capture = true;
    assert!(
        state.has_unsaved_changes(),
        "turning the switch on makes the form dirty"
    );

    let built = state.build_app_config().expect("valid settings build");
    assert!(
        built.copy_on_capture,
        "building the config must keep the switch on"
    );

    state
        .save(&config_path, &secrets, None)
        .expect("the settings are saved");
    let saved = AppConfig::load(&config_path).expect("the saved config loads");
    assert!(
        saved.copy_on_capture,
        "the switch value must reach config.toml"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_preferences_save_preserves_the_stored_upload_destination() {
    let dir = unique_temp_dir("upload-destination-save");
    let config_path = dir.join("config.toml");
    let mut config = configured_app_config();
    config.default_upload = UploadDestination::GDrive;
    config.save(&config_path).expect("the config is written");
    let secrets = MemorySecretStore::new();

    let mut state = PrefsState::from_config_and_secrets(
        &config,
        &secrets,
        Vec::new(),
        None,
        UpdateChannel::Stable,
    );
    assert_eq!(
        state.default_upload,
        UploadDestination::GDrive,
        "the form must start on the stored destination"
    );

    state.theme = ThemeSetting::Dark;
    match state.request_save(&config_path, &secrets, None) {
        PrefsSaveOutcome::Saved(config) => {
            assert_eq!(config.default_upload, UploadDestination::GDrive);
            assert_eq!(config.theme, ThemeSetting::Dark);
        }
        other => panic!("expected a save, got {other:?}"),
    }

    let reloaded = AppConfig::load(&config_path).expect("the saved config loads");
    assert_eq!(reloaded.default_upload, UploadDestination::GDrive);
    assert_eq!(reloaded.theme, ThemeSetting::Dark);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_prefs_state_normalizes_filename_template_on_build() {
    let mut state = empty_state();
    state.filename_template = "  shot-%R  ".to_string();
    let config = state.build_app_config().expect("a padded template builds");
    assert_eq!(config.filename_template, "shot-%R");

    state.filename_template = "   ".to_string();
    let config = state.build_app_config().expect("a blank template builds");
    assert_eq!(config.filename_template, DEFAULT_FILENAME_TEMPLATE);
}

#[test]
fn test_prefs_state_save_writes_filename_template() {
    let dir = unique_temp_dir("filename-save");
    let config_path = dir.join("config.toml");
    let secrets = MemorySecretStore::new();
    let mut state = PrefsState::from_config_and_secrets(
        &AppConfig::default(),
        &secrets,
        Vec::new(),
        None,
        UpdateChannel::Stable,
    );
    state.filename_template = "shot-%Y%m%d-%R".to_string();

    state
        .save(&config_path, &secrets, None)
        .expect("the template is saved");

    let loaded = AppConfig::load(&config_path).expect("the saved config loads");
    assert_eq!(loaded.filename_template, "shot-%Y%m%d-%R");

    let _ = fs::remove_dir_all(&dir);
}

#[cfg(feature = "gdrive")]
#[test]
fn test_prefs_state_gdrive_auth_request_and_result_transitions() {
    let mut state = empty_state();
    state.gdrive_client_id = "   ".to_string();
    state.gdrive_folder_input = "1AbC-d_ef".to_string();
    assert!(
        state.build_gdrive_auth_request().is_err(),
        "a blank client ID must be rejected"
    );

    state.gdrive_client_id = "client.apps.googleusercontent.com".to_string();
    state.gdrive_folder_input =
        "https://drive.google.com/drive/folders/1AbC-d_ef?usp=sharing".to_string();
    state.gdrive_client_secret = "typed-secret".to_string();

    let (config, secret) = state
        .build_gdrive_auth_request()
        .expect("valid Google Drive settings build");
    assert_eq!(config.client_id, "client.apps.googleusercontent.com");
    assert_eq!(config.folder_id, "1AbC-d_ef");
    assert_eq!(secret.as_deref(), Some("typed-secret"));

    state.gdrive_client_secret = "   ".to_string();
    let (_, secret) = state
        .build_gdrive_auth_request()
        .expect("an empty client secret is optional");
    assert_eq!(secret, None);

    state.gdrive_auth_in_progress = true;
    state.apply_gdrive_auth_error("access denied".to_string());
    assert!(!state.gdrive_auth_in_progress);
    assert!(!state.gdrive_connected);
    assert_eq!(
        state.status_banner,
        Some(("access denied".to_string(), true))
    );

    state.apply_gdrive_disconnect_result(Ok(()));
    assert!(!state.gdrive_connected);
    assert_eq!(
        state.status_banner,
        Some(("Disconnected from Google Drive".to_string(), false))
    );

    state.apply_gdrive_disconnect_result(Err("the keychain is locked".to_string()));
    assert_eq!(
        state.status_banner,
        Some(("the keychain is locked".to_string(), true))
    );
}

#[test]
fn test_recording_changes_only_the_listening_row_and_escape_keeps_the_old_value() {
    let mut state = empty_state();
    state.capture_area_hotkey = "⌥⌘5".to_string();
    state.capture_fullscreen_hotkey = "⌥⌘6".to_string();
    state.recording = Some(ShortcutKind::CaptureArea);

    for (modifiers, key) in [
        (Modifiers::empty(), Some("A")),
        (Modifiers::CONTROL, None),
        (Modifiers::SHIFT, Some("A")),
        (Modifiers::SHIFT, Some("Enter")),
        (Modifiers::CONTROL, Some("Left")),
    ] {
        state.record_key(modifiers, key);
        assert_eq!(
            state.capture_area_hotkey, "⌥⌘5",
            "a rejected {modifiers:?} key must not change the listening row"
        );
        assert_eq!(
            state.capture_fullscreen_hotkey, "⌥⌘6",
            "a rejected {modifiers:?} key must not change the other row"
        );
        assert_eq!(
            state.recording,
            Some(ShortcutKind::CaptureArea),
            "a rejected {modifiers:?} key must leave the recorder listening"
        );
    }

    state.record_key(Modifiers::CONTROL | Modifiers::ALT, Some("A"));
    assert_eq!(state.capture_area_hotkey, "⌃⌥A");
    assert_eq!(state.capture_fullscreen_hotkey, "⌥⌘6");
    assert_eq!(
        state.recording, None,
        "accepting a shortcut stops listening"
    );

    for (modifiers, key, expected) in [
        (Modifiers::CONTROL | Modifiers::SHIFT, "Enter", "⌃⇧Enter"),
        (Modifiers::SUPER, "F12", "⌘F12"),
        (Modifiers::ALT, "Space", "⌥Space"),
    ] {
        state.recording = Some(ShortcutKind::CaptureArea);
        state.record_key(modifiers, Some(key));
        assert_eq!(state.capture_area_hotkey, expected);
        assert_eq!(state.recording, None);
    }

    state.capture_fullscreen_hotkey = "⌘F12".to_string();
    state.recording = Some(ShortcutKind::CaptureFullscreen);
    state.record_key(Modifiers::empty(), Some("Escape"));
    assert_eq!(
        state.capture_fullscreen_hotkey, "⌘F12",
        "Escape keeps the previous shortcut"
    );
    assert_eq!(state.recording, None, "Escape stops listening");

    state.capture_area_hotkey = "⌃⌥A".to_string();
    state.capture_fullscreen_hotkey = "⌥Space".to_string();
    state.recording = Some(ShortcutKind::CaptureArea);
    state.reset_shortcut(ShortcutKind::CaptureArea);
    assert_eq!(state.capture_area_hotkey, "⌥⌘5");
    assert_eq!(
        state.capture_fullscreen_hotkey, "⌥Space",
        "resetting one row keeps the other row"
    );
    assert_eq!(state.recording, None, "reset stops listening");

    state.recording = Some(ShortcutKind::CaptureArea);
    state.reset_shortcut(ShortcutKind::CaptureFullscreen);
    assert_eq!(state.capture_fullscreen_hotkey, "⌥⌘6");
    assert_eq!(
        state.capture_area_hotkey, "⌥⌘5",
        "resetting fullscreen keeps the area row"
    );
    assert_eq!(state.recording, None);
}

#[test]
fn test_duplicate_recorded_and_typed_shortcuts_refuse_save_before_any_write() {
    let dir = unique_temp_dir("duplicate-recorded");
    let config_path = dir.join("config.toml");
    AppConfig::default()
        .save(&config_path)
        .expect("the temporary config is written");
    let original = fs::read(&config_path).expect("the config file is readable");
    let secrets = MemorySecretStore::new();
    secrets
        .set(SecretKey::SftpPassword, "hunter2")
        .expect("the password is stored");
    let mut state = PrefsState::from_config_and_secrets(
        &AppConfig::default(),
        &secrets,
        Vec::new(),
        None,
        UpdateChannel::Stable,
    );

    state.recording = Some(ShortcutKind::CaptureArea);
    state.record_key(Modifiers::CONTROL | Modifiers::ALT, Some("A"));
    assert_eq!(state.capture_area_hotkey, "⌃⌥A");
    state.capture_fullscreen_hotkey = "Alt+Ctrl+a".to_string();
    state.sftp_password = "changed-password".to_string();

    match state.request_save(&config_path, &secrets, None) {
        PrefsSaveOutcome::Error(message) => {
            assert_eq!(message, "the capture shortcuts must differ")
        }
        other => panic!("Save must reject the duplicate shortcuts, got {other:?}"),
    }
    assert_eq!(
        fs::read(&config_path).expect("the config file is readable"),
        original,
        "a duplicate must be rejected before config.toml is written"
    );
    assert_eq!(
        secrets
            .get(SecretKey::SftpPassword)
            .expect("the password is readable"),
        Some("hunter2".to_string()),
        "a duplicate must be rejected before the keychain is written"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_typed_shortcuts_save_and_reload_their_original_spelling() {
    let dir = unique_temp_dir("typed-shortcuts");
    let config_path = dir.join("config.toml");
    let secrets = MemorySecretStore::new();
    let mut state = PrefsState::from_config_and_secrets(
        &AppConfig::default(),
        &secrets,
        Vec::new(),
        None,
        UpdateChannel::Stable,
    );
    state.capture_area_hotkey = "A".to_string();
    state.capture_fullscreen_hotkey = "Shift+Return".to_string();

    state
        .save(&config_path, &secrets, None)
        .expect("distinct typed shortcuts save");

    let reloaded = AppConfig::load(&config_path).expect("the saved config loads");
    assert_eq!(reloaded.hotkeys.capture_area, "A");
    assert_eq!(reloaded.hotkeys.capture_fullscreen, "Shift+Return");

    let reopened = PrefsState::from_config_and_secrets(
        &reloaded,
        &secrets,
        Vec::new(),
        None,
        UpdateChannel::Stable,
    );
    assert_eq!(reopened.capture_area_hotkey, "A");
    assert_eq!(reopened.capture_fullscreen_hotkey, "Shift+Return");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_registered_capture_shortcuts_swap_using_the_active_bindings() {
    let mut state = empty_state();
    let active = HotkeyConfig {
        capture_area: "Alt+Cmd+5".to_string(),
        capture_fullscreen: "Alt+Cmd+6".to_string(),
        ..HotkeyConfig::default()
    };

    state.recording = Some(ShortcutKind::CaptureArea);
    assert!(
        state.record_registered_hotkey(ShortcutKind::CaptureFullscreen, &active),
        "a registered event must be consumed by the armed row"
    );
    assert_eq!(
        state.capture_area_hotkey, "⌥⌘6",
        "the armed area row takes the registered fullscreen shortcut"
    );
    assert_eq!(
        state.recording, None,
        "an accepted registered shortcut stops listening"
    );

    state.recording = Some(ShortcutKind::CaptureFullscreen);
    assert!(state.record_registered_hotkey(ShortcutKind::CaptureArea, &active));
    assert_eq!(state.capture_area_hotkey, "⌥⌘6");
    assert_eq!(
        state.capture_fullscreen_hotkey, "⌥⌘5",
        "the armed fullscreen row takes the registered area shortcut"
    );
    assert_eq!(state.recording, None);
    assert_eq!(active.capture_area, "Alt+Cmd+5");
    assert_eq!(
        active.capture_fullscreen, "Alt+Cmd+6",
        "the applied shortcuts must not change"
    );

    assert!(
        !state.record_registered_hotkey(ShortcutKind::CaptureArea, &active),
        "a registered event is not consumed when no row listens"
    );
    assert_eq!(state.capture_area_hotkey, "⌥⌘6");
    assert_eq!(state.capture_fullscreen_hotkey, "⌥⌘5");

    let legacy = HotkeyConfig {
        capture_area: "A".to_string(),
        capture_fullscreen: "Shift+Return".to_string(),
        ..HotkeyConfig::default()
    };
    state.recording = Some(ShortcutKind::CaptureArea);
    assert!(
        state.record_registered_hotkey(ShortcutKind::CaptureArea, &legacy),
        "a legacy bare key is still claimed while listening"
    );
    assert_eq!(state.capture_area_hotkey, "⌥⌘6");
    assert_eq!(state.capture_fullscreen_hotkey, "⌥⌘5");
    assert_eq!(
        state.recording,
        Some(ShortcutKind::CaptureArea),
        "a bare key keeps the recorder listening"
    );
    assert!(state.record_registered_hotkey(ShortcutKind::CaptureFullscreen, &legacy));
    assert_eq!(state.capture_area_hotkey, "⌥⌘6");
    assert_eq!(state.capture_fullscreen_hotkey, "⌥⌘5");
    assert_eq!(
        state.recording,
        Some(ShortcutKind::CaptureArea),
        "a Shift-only key keeps the recorder listening"
    );

    let invalid = HotkeyConfig {
        capture_area: "Alt+Cmd+5".to_string(),
        capture_fullscreen: "Hyper+5".to_string(),
        ..HotkeyConfig::default()
    };
    state.recording = Some(ShortcutKind::CaptureArea);
    assert!(
        state.record_registered_hotkey(ShortcutKind::CaptureFullscreen, &invalid),
        "an unparsable registered shortcut is still claimed"
    );
    assert_eq!(state.capture_area_hotkey, "⌥⌘6");
    assert_eq!(state.capture_fullscreen_hotkey, "⌥⌘5");
    assert_eq!(state.recording, Some(ShortcutKind::CaptureArea));

    let escape = HotkeyConfig {
        capture_area: "Ctrl+Esc".to_string(),
        capture_fullscreen: "Alt+Cmd+6".to_string(),
        ..HotkeyConfig::default()
    };
    state.recording = Some(ShortcutKind::CaptureArea);
    assert!(
        state.record_registered_hotkey(ShortcutKind::CaptureArea, &escape),
        "a registered Escape combination must be consumed"
    );
    assert_eq!(state.capture_area_hotkey, "⌥⌘6");
    assert_eq!(
        state.recording, None,
        "a registered Escape combination cancels the recorder"
    );

    state.recording = Some(ShortcutKind::CaptureArea);
    state.active_tab = PrefsTab::Sftp;
    assert!(
        !state.record_registered_hotkey(ShortcutKind::CaptureFullscreen, &active),
        "the recorder only claims events on the General tab"
    );
    assert_eq!(state.capture_area_hotkey, "⌥⌘6");
    assert_eq!(state.capture_fullscreen_hotkey, "⌥⌘5");
    assert_eq!(state.recording, Some(ShortcutKind::CaptureArea));

    state.active_tab = PrefsTab::GeneralHotkeys;
    state.pending_overwrite = Some(ConfigOverwritePrompt::Repaired);
    assert!(
        !state.record_registered_hotkey(ShortcutKind::CaptureFullscreen, &active),
        "an open overwrite prompt must not consume registered events"
    );
    assert_eq!(state.capture_area_hotkey, "⌥⌘6");
    assert_eq!(state.capture_fullscreen_hotkey, "⌥⌘5");
    assert_eq!(state.recording, Some(ShortcutKind::CaptureArea));
}

#[test]
fn test_save_status_tracks_editable_values_across_validation_save_and_reload() {
    let dir = unique_temp_dir("save-status");
    let config_path = dir.join("config.toml");
    AppConfig::default()
        .save(&config_path)
        .expect("the temporary config is written");
    let secrets = MemorySecretStore::new();
    let mut state = PrefsState::from_config_and_secrets(
        &AppConfig::default(),
        &secrets,
        Vec::new(),
        None,
        UpdateChannel::Stable,
    );

    assert_eq!(
        state.save_status(),
        PrefsSaveStatus::NoChanges,
        "a freshly loaded form has no changes"
    );

    state.capture_area_hotkey = "⌃⌥A".to_string();
    assert_eq!(state.save_status(), PrefsSaveStatus::UnsavedChanges);
    state.capture_area_hotkey = HotkeyConfig::default().capture_area;
    assert_eq!(state.save_status(), PrefsSaveStatus::NoChanges);

    state.filename_template = "shot-%R".to_string();
    assert_eq!(state.save_status(), PrefsSaveStatus::UnsavedChanges);
    state.filename_template = DEFAULT_FILENAME_TEMPLATE.to_string();
    assert_eq!(state.save_status(), PrefsSaveStatus::NoChanges);

    state.theme = ThemeSetting::Dark;
    assert_eq!(state.save_status(), PrefsSaveStatus::UnsavedChanges);
    state.theme = ThemeSetting::System;
    assert_eq!(state.save_status(), PrefsSaveStatus::NoChanges);

    state.default_upload = UploadDestination::GDrive;
    assert_eq!(state.save_status(), PrefsSaveStatus::UnsavedChanges);
    state.default_upload = UploadDestination::Sftp;
    assert_eq!(state.save_status(), PrefsSaveStatus::NoChanges);

    state.sftp_host = "files.example.com".to_string();
    assert_eq!(state.save_status(), PrefsSaveStatus::UnsavedChanges);
    state.sftp_host.clear();
    assert_eq!(state.save_status(), PrefsSaveStatus::NoChanges);

    state.sftp_port = "2222".to_string();
    assert_eq!(state.save_status(), PrefsSaveStatus::UnsavedChanges);
    state.sftp_port = "22".to_string();
    assert_eq!(state.save_status(), PrefsSaveStatus::NoChanges);

    state.sftp_username = "maxim".to_string();
    assert_eq!(state.save_status(), PrefsSaveStatus::UnsavedChanges);
    state.sftp_username.clear();
    assert_eq!(state.save_status(), PrefsSaveStatus::NoChanges);

    state.sftp_auth_kind = SftpAuthKind::Password;
    assert_eq!(state.save_status(), PrefsSaveStatus::UnsavedChanges);
    state.sftp_auth_kind = SftpAuthKind::SshAgent;
    assert_eq!(state.save_status(), PrefsSaveStatus::NoChanges);

    state.sftp_key_path = "~/.ssh/id_ed25519".to_string();
    assert_eq!(state.save_status(), PrefsSaveStatus::UnsavedChanges);
    state.sftp_key_path.clear();
    assert_eq!(state.save_status(), PrefsSaveStatus::NoChanges);

    state.sftp_passphrase = "correct horse".to_string();
    assert_eq!(state.save_status(), PrefsSaveStatus::UnsavedChanges);
    state.sftp_passphrase.clear();
    assert_eq!(state.save_status(), PrefsSaveStatus::NoChanges);

    state.sftp_password = "hunter2".to_string();
    assert_eq!(state.save_status(), PrefsSaveStatus::UnsavedChanges);
    state.sftp_password.clear();
    assert_eq!(state.save_status(), PrefsSaveStatus::NoChanges);

    state.sftp_remote_dir = "/srv/shots".to_string();
    assert_eq!(state.save_status(), PrefsSaveStatus::UnsavedChanges);
    state.sftp_remote_dir.clear();
    assert_eq!(state.save_status(), PrefsSaveStatus::NoChanges);

    state.sftp_public_base_url = "https://cdn.example.com".to_string();
    assert_eq!(state.save_status(), PrefsSaveStatus::UnsavedChanges);
    state.sftp_public_base_url.clear();
    assert_eq!(state.save_status(), PrefsSaveStatus::NoChanges);

    #[cfg(feature = "gdrive")]
    {
        state.gdrive_client_id = "client.apps.googleusercontent.com".to_string();
        assert_eq!(state.save_status(), PrefsSaveStatus::UnsavedChanges);
        state.gdrive_client_id.clear();
        assert_eq!(state.save_status(), PrefsSaveStatus::NoChanges);

        state.gdrive_client_secret = "stored-secret".to_string();
        assert_eq!(state.save_status(), PrefsSaveStatus::UnsavedChanges);
        state.gdrive_client_secret.clear();
        assert_eq!(state.save_status(), PrefsSaveStatus::NoChanges);

        state.gdrive_folder_input = "folder-identifier".to_string();
        assert_eq!(state.save_status(), PrefsSaveStatus::UnsavedChanges);
        state.gdrive_folder_input.clear();
        assert_eq!(state.save_status(), PrefsSaveStatus::NoChanges);

        state.gdrive_public_by_default = true;
        assert_eq!(state.save_status(), PrefsSaveStatus::UnsavedChanges);
        state.gdrive_public_by_default = false;
        assert_eq!(state.save_status(), PrefsSaveStatus::NoChanges);
    }

    state.active_tab = PrefsTab::Sftp;
    assert_eq!(
        state.save_status(),
        PrefsSaveStatus::NoChanges,
        "switching tabs is not an edit"
    );
    state.active_tab = PrefsTab::GeneralHotkeys;

    state.sftp_port = "0".to_string();
    assert_eq!(state.save_status(), PrefsSaveStatus::UnsavedChanges);
    match state.request_save(&config_path, &secrets, None) {
        PrefsSaveOutcome::Error(message) => {
            assert_eq!(message, "the SFTP port must be between 1 and 65535")
        }
        other => panic!("a failed validation must not save, got {other:?}"),
    }
    assert_eq!(
        state.save_status(),
        PrefsSaveStatus::UnsavedChanges,
        "a failed validation leaves the edit dirty"
    );
    state.sftp_port = "22".to_string();
    assert_eq!(state.save_status(), PrefsSaveStatus::NoChanges);

    fs::write(&config_path, "[hotkeys]\ncapture_area = \n")
        .expect("the malformed config is written");
    state.sftp_username = "maxim".to_string();
    assert_eq!(state.save_status(), PrefsSaveStatus::UnsavedChanges);
    assert!(
        matches!(
            state.request_save(&config_path, &secrets, None),
            PrefsSaveOutcome::PromptedMalformed(_)
        ),
        "a malformed file must prompt before overwriting"
    );
    assert_eq!(state.save_status(), PrefsSaveStatus::UnsavedChanges);
    state.cancel_overwrite();
    assert_eq!(
        state.save_status(),
        PrefsSaveStatus::UnsavedChanges,
        "Cancel does not accept the draft"
    );

    fs::remove_file(&config_path).expect("the malformed config is deleted");
    match state.request_save(&config_path, &secrets, None) {
        PrefsSaveOutcome::Saved(config) => assert_eq!(config.sftp.username, "maxim"),
        other => panic!("a deleted file must allow a validated write, got {other:?}"),
    }
    state.note_saved();
    assert_eq!(state.save_status(), PrefsSaveStatus::Saved);
    assert_eq!(
        state.save_status(),
        PrefsSaveStatus::Saved,
        "the accepted save stays reported until the next edit"
    );

    state.theme = ThemeSetting::Dark;
    assert_eq!(state.save_status(), PrefsSaveStatus::UnsavedChanges);
    let mut repaired = AppConfig {
        theme: ThemeSetting::Light,
        ..AppConfig::default()
    };
    repaired.sftp.username = "repaired".to_string();
    repaired
        .save(&config_path)
        .expect("the repaired config is written");
    assert!(matches!(
        state.reload_from_disk(&config_path, &secrets),
        PrefsReloadOutcome::Reloaded(_)
    ));
    assert_eq!(
        state.save_status(),
        PrefsSaveStatus::NoChanges,
        "a reload accepts the disk values as the last accepted form"
    );
    assert!(!state.has_unsaved_changes());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_failed_save_clears_the_saved_status() {
    let dir = unique_temp_dir("failed-save-status");
    let config_path = dir.join("config.toml");
    let secrets = MemorySecretStore::new();
    let mut state = PrefsState::from_config_and_secrets(
        &AppConfig::default(),
        &secrets,
        Vec::new(),
        None,
        UpdateChannel::Stable,
    );
    state.sftp_password = "typed-password".to_string();

    match state.request_save(&config_path, &secrets, None) {
        PrefsSaveOutcome::Saved(_) => {}
        other => panic!("a clean form saves, got {other:?}"),
    }
    state.note_saved();
    assert_eq!(state.save_status(), PrefsSaveStatus::Saved);

    let failing = FailingWriteStore(MemorySecretStore::new());
    match state.request_save(&config_path, &failing, None) {
        PrefsSaveOutcome::Error(_) => {}
        other => panic!("a failed keychain write must fail the save, got {other:?}"),
    }
    assert_eq!(
        state.save_status(),
        PrefsSaveStatus::NoChanges,
        "a failed full save must clear the saved flag"
    );
    assert!(
        state
            .status_banner
            .as_ref()
            .is_some_and(|(_, is_error)| *is_error),
        "the failed save must keep its error banner"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_failed_confirmed_overwrite_clears_the_saved_status() {
    let dir = unique_temp_dir("failed-overwrite-status");
    let config_path = dir.join("config.toml");
    let secrets = MemorySecretStore::new();
    let mut state = PrefsState::from_config_and_secrets(
        &AppConfig::default(),
        &secrets,
        Vec::new(),
        None,
        UpdateChannel::Stable,
    );
    state.sftp_password = "typed-password".to_string();

    match state.request_save(&config_path, &secrets, None) {
        PrefsSaveOutcome::Saved(_) => {}
        other => panic!("a clean form saves, got {other:?}"),
    }
    state.note_saved();
    assert_eq!(state.save_status(), PrefsSaveStatus::Saved);

    fs::write(&config_path, "[hotkeys]\ncapture_area = \n")
        .expect("the malformed config is written");
    match state.request_save(&config_path, &secrets, None) {
        PrefsSaveOutcome::PromptedMalformed(_) => {}
        other => panic!("a malformed file must ask before overwriting, got {other:?}"),
    }

    let failing = FailingWriteStore(MemorySecretStore::new());
    let error = state
        .confirm_overwrite(&config_path, &failing, None)
        .expect_err("a failed secret write must fail the confirmed overwrite");
    assert_eq!(
        state.save_status(),
        PrefsSaveStatus::NoChanges,
        "a failed confirmed overwrite must clear the saved flag"
    );
    match state.status_banner.as_ref() {
        Some((message, true)) => assert_eq!(message, &error),
        other => panic!("the banner must hold the overwrite error, got {other:?}"),
    }

    let _ = fs::remove_dir_all(&dir);
}

#[cfg(feature = "gdrive")]
#[test]
fn test_drive_connection_updates_only_the_saved_drive_values() {
    let mut state = empty_state();

    state.capture_area_hotkey = "⌃⌥A".to_string();
    assert_eq!(state.save_status(), PrefsSaveStatus::UnsavedChanges);

    let connected = GDriveConfig {
        client_id: "client.apps.googleusercontent.com".to_string(),
        folder_id: "folder-identifier".to_string(),
        public_by_default: true,
    };
    state.apply_gdrive_connected(&connected, None);
    state.note_saved_drive(Some(&connected), None);
    assert!(
        state.has_unsaved_changes(),
        "an unrelated shortcut edit stays dirty after a Drive-only write"
    );
    assert_eq!(state.save_status(), PrefsSaveStatus::UnsavedChanges);

    state.capture_area_hotkey = HotkeyConfig::default().capture_area;
    assert_eq!(
        state.save_status(),
        PrefsSaveStatus::NoChanges,
        "reverting the last difference cleans the form"
    );

    state.gdrive_folder_input = "another-folder".to_string();
    assert_eq!(state.save_status(), PrefsSaveStatus::UnsavedChanges);
    let submitted = GDriveConfig {
        client_id: "client.apps.googleusercontent.com".to_string(),
        folder_id: "another-folder".to_string(),
        public_by_default: true,
    };
    state.apply_gdrive_connected(&submitted, None);
    state.note_saved_drive(None, None);
    assert_eq!(
        state.save_status(),
        PrefsSaveStatus::UnsavedChanges,
        "a failed config write leaves the Drive edit dirty"
    );
    state.note_saved_drive(Some(&submitted), None);
    assert_eq!(state.save_status(), PrefsSaveStatus::NoChanges);

    let secrets = MemorySecretStore::new();
    secrets
        .set(SecretKey::GDriveClientSecret, "stored-secret")
        .expect("the client secret is stored");
    let mut locked = PrefsState::from_config_and_secrets(
        &AppConfig::default(),
        &secrets,
        Vec::new(),
        None,
        UpdateChannel::Stable,
    );
    locked.gdrive_client_secret = "typed-secret".to_string();
    assert_eq!(locked.save_status(), PrefsSaveStatus::UnsavedChanges);
    locked.note_saved_drive(None, None);
    assert_eq!(
        locked.save_status(),
        PrefsSaveStatus::UnsavedChanges,
        "a failed secret write leaves the typed secret dirty"
    );
    locked.note_saved_drive(None, Some("typed-secret"));
    assert_eq!(locked.save_status(), PrefsSaveStatus::NoChanges);

    locked.gdrive_client_secret = String::new();
    assert_eq!(locked.save_status(), PrefsSaveStatus::UnsavedChanges);
    locked.note_saved_drive(None, None);
    assert_eq!(
        locked.save_status(),
        PrefsSaveStatus::UnsavedChanges,
        "an absent OAuth client secret does not mark a pending deletion as saved"
    );

    let dir = unique_temp_dir("drive-saved");
    let config_path = dir.join("config.toml");
    let secrets = MemorySecretStore::new();
    let mut clean = PrefsState::from_config_and_secrets(
        &AppConfig::default(),
        &secrets,
        Vec::new(),
        None,
        UpdateChannel::Stable,
    );
    match clean.request_save(&config_path, &secrets, None) {
        PrefsSaveOutcome::Saved(_) => {}
        other => panic!("a clean form saves, got {other:?}"),
    }
    clean.note_saved();
    assert_eq!(clean.save_status(), PrefsSaveStatus::Saved);

    let visible = clean
        .build_gdrive_config()
        .expect("the displayed Drive values build");
    clean.apply_gdrive_connected(&visible, None);
    clean.note_saved_drive(Some(&visible), None);
    assert_eq!(
        clean.save_status(),
        PrefsSaveStatus::NoChanges,
        "a Drive-only write accepts the displayed values and clears the save flag"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_preferences_channel_round_trip_preserves_unset_and_explicit_values() {
    let secrets = MemorySecretStore::new();
    let config = AppConfig {
        update_channel: None,
        update_feed_url: "http://127.0.0.1:8080/releases".to_string(),
        ..AppConfig::default()
    };
    let mut state = PrefsState::from_config_and_secrets(
        &config,
        &secrets,
        Vec::new(),
        None,
        UpdateChannel::Stable,
    );

    assert_eq!(state.update_channel, None);
    assert_eq!(state.update_feed_url, "http://127.0.0.1:8080/releases");
    let built = state.build_app_config().expect("the draft builds");
    assert_eq!(built.update_channel, None);
    assert_eq!(
        built.update_feed_url, "http://127.0.0.1:8080/releases",
        "an untouched picker must preserve the configured feed URL"
    );

    state.update_channel = Some(UpdateChannel::Nightly);
    let built = state.build_app_config().expect("the draft builds");
    assert_eq!(built.update_channel, Some(UpdateChannel::Nightly));

    let reopened = PrefsState::from_config_and_secrets(
        &built,
        &secrets,
        Vec::new(),
        None,
        UpdateChannel::Stable,
    );
    assert_eq!(reopened.update_channel, Some(UpdateChannel::Nightly));
    assert_eq!(reopened.update_feed_url, "http://127.0.0.1:8080/releases");

    let defaults = PrefsState::from_config_and_secrets(
        &AppConfig::default(),
        &secrets,
        Vec::new(),
        None,
        UpdateChannel::Stable,
    );
    assert_eq!(defaults.update_feed_url, DEFAULT_UPDATE_FEED_URL);
}

#[test]
fn test_four_shortcuts_reject_equivalent_bindings() {
    let mut state = empty_state();
    state.record_area_hotkey = state.capture_area_hotkey.clone();
    assert_eq!(
        state
            .build_app_config()
            .expect_err("equal bindings are refused"),
        "Capture Area and Record Area shortcuts must differ"
    );

    let mut state = empty_state();
    state.record_fullscreen_hotkey = state.capture_fullscreen_hotkey.clone();
    assert_eq!(
        state
            .build_app_config()
            .expect_err("equal bindings are refused"),
        "Capture Fullscreen and Record Fullscreen shortcuts must differ"
    );

    let mut state = empty_state();
    state.record_fullscreen_hotkey = state.record_area_hotkey.clone();
    assert_eq!(
        state
            .build_app_config()
            .expect_err("equal bindings are refused"),
        "Record Area and Record Fullscreen shortcuts must differ"
    );
}

#[test]
fn test_record_rows_reset_to_defaults() {
    let mut state = empty_state();
    state.record_area_hotkey = "⌃⌥A".to_string();
    state.record_fullscreen_hotkey = "⌘F12".to_string();
    state.recording = Some(ShortcutKind::RecordArea);

    state.reset_shortcut(ShortcutKind::RecordArea);
    assert_eq!(
        state.record_area_hotkey,
        HotkeyConfig::default().record_area
    );
    assert_eq!(state.record_fullscreen_hotkey, "⌘F12");
    assert_eq!(state.recording, None);

    state.reset_shortcut(ShortcutKind::RecordFullscreen);
    assert_eq!(
        state.record_fullscreen_hotkey,
        HotkeyConfig::default().record_fullscreen
    );
}

#[test]
fn test_registered_capture_binds_listening_record_row() {
    let active = AppConfig::default().hotkeys;
    let mut state = empty_state();
    state.recording = Some(ShortcutKind::RecordArea);

    assert!(state.record_registered_hotkey(ShortcutKind::CaptureArea, &active));
    assert_eq!(state.record_area_hotkey, active.capture_area);
    assert_eq!(
        state.capture_area_hotkey,
        AppConfig::default().hotkeys.capture_area
    );
    assert_eq!(state.recording, None);
}
