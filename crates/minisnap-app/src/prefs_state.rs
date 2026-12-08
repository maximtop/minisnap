use std::path::{Path, PathBuf};
use std::sync::Arc;

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
#[cfg(feature = "gdrive")]
use minisnap_core::config::parse_drive_folder_id;
use minisnap_core::config::{
    AppConfig, EditorWindowFrame, GDriveConfig, HotkeyConfig, MemorySecretStore, OnboardingStage,
    RecordingExport, SecretKey, SecretStore, SftpAuthMode, SftpConfig, ThemeSetting, ToolDefaults,
    UpdateChannel, UploadDestination,
};
use minisnap_core::filename::DEFAULT_FILENAME_TEMPLATE;
#[cfg(feature = "gdrive")]
use minisnap_core::upload::gdrive_auth::has_gdrive_tokens;
use minisnap_core::upload::{HostKeyDecision, HostKeyStatus};

use crate::events::ShortcutKind;
use crate::hotkeys::{parse_hotkey, shortcut_keycaps};
use crate::update_state::UpdateRow;

/// Tabs offered by the Preferences window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PrefsTab {
    #[default]
    GeneralHotkeys,
    Sftp,
    #[cfg(feature = "gdrive")]
    GoogleDrive,
}

/// Authentication methods offered by the SFTP tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SftpAuthKind {
    #[default]
    SshAgent,
    PrivateKeyFile,
    Password,
}

/// Prompt shown before `Save` overwrites a `config.toml` that failed to load earlier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigOverwritePrompt {
    Malformed(String),
    Repaired,
}

/// Outcome of trying to save the Preferences draft.
#[derive(Debug, PartialEq)]
pub enum PrefsSaveOutcome {
    /// The draft was validated and written to `config.toml`.
    Saved(Box<AppConfig>),
    /// `config.toml` on disk could not be read. The overwrite prompt is open.
    PromptedMalformed(String),
    /// `config.toml` was repaired on disk after a load error. The overwrite prompt is open.
    PromptedRepaired,
    /// Validation or persistence failed.
    Error(String),
}

/// What the footer reports about the draft and the last accepted save.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PrefsSaveStatus {
    /// The draft matches the last accepted form.
    NoChanges,
    /// The draft differs from the last accepted form.
    UnsavedChanges,
    /// A full save accepted the draft and nothing changed since.
    Saved,
}

/// Outcome of reloading the Preferences draft from `config.toml`.
#[derive(Debug, PartialEq)]
pub enum PrefsReloadOutcome {
    /// The boxed config keeps the enum small.
    Reloaded(Box<AppConfig>),
    /// `config.toml` could not be read or no longer exists.
    Error(String),
}

/// Editable state of the Preferences window.
pub struct PrefsState {
    pub active_tab: PrefsTab,
    pub capture_area_hotkey: String,
    pub capture_fullscreen_hotkey: String,
    /// Recording shortcut chosen in the form; `Save` writes it to
    /// `config.toml`.
    pub record_area_hotkey: String,
    /// Recording shortcut chosen in the form; `Save` writes it to
    /// `config.toml`.
    pub record_fullscreen_hotkey: String,
    /// Loaded recording export settings kept for the next save.
    pub recording_export: RecordingExport,
    tool_defaults: ToolDefaults,
    pub filename_template: String,
    /// The theme chosen in the form; `Save` writes it to `config.toml`.
    pub theme: ThemeSetting,
    /// The upload destination the app starts with; `Save` persists it as the
    /// startup choice, while the editor keeps its own session selection.
    pub default_upload: UploadDestination,
    /// Whether each new screenshot reaches the clipboard as captured;
    /// `Save` writes it to `config.toml`.
    pub copy_on_capture: bool,
    /// The channel chosen in the form; `None` follows the running build.
    pub update_channel: Option<UpdateChannel>,
    /// Read-only label text for the running build, set when Preferences opens.
    pub running_version: String,
    /// State of the **Software update** row, pushed from the app loop.
    pub update_row: UpdateRow,
    /// Read-only channel the running build and configuration resolve to.
    pub effective_update_channel: UpdateChannel,
    /// Releases endpoint loaded from `config.toml` and preserved on save.
    pub update_feed_url: String,
    /// Onboarding stage loaded from `config.toml` and preserved on save.
    pub onboarding_stage: OnboardingStage,
    pub hotkey_warnings: Vec<String>,
    pub sftp_host: String,
    pub sftp_port: String,
    pub sftp_username: String,
    pub sftp_auth_kind: SftpAuthKind,
    pub sftp_key_path: String,
    pub sftp_passphrase: String,
    pub sftp_password: String,
    pub sftp_remote_dir: String,
    pub sftp_public_base_url: String,
    pub sftp_test_in_progress: bool,
    #[cfg(feature = "gdrive")]
    pub gdrive_client_id: String,
    #[cfg(feature = "gdrive")]
    pub gdrive_client_secret: String,
    #[cfg(feature = "gdrive")]
    pub gdrive_folder_input: String,
    #[cfg(feature = "gdrive")]
    pub gdrive_public_by_default: bool,
    #[cfg(feature = "gdrive")]
    pub gdrive_connected: bool,
    #[cfg(feature = "gdrive")]
    pub gdrive_auth_in_progress: bool,
    /// Loaded Drive settings kept for the next save; not edited without the feature.
    #[cfg(not(feature = "gdrive"))]
    pub(crate) gdrive: GDriveConfig,
    pub status_banner: Option<(String, bool)>,
    /// Why `config.toml` could not be read, when it is malformed.
    pub config_load_error: Option<String>,
    /// Confirmation to show before `Save` overwrites a broken `config.toml`.
    pub pending_overwrite: Option<ConfigOverwritePrompt>,
    /// The shortcut row whose recorder is listening for a combination.
    pub(crate) recording: Option<ShortcutKind>,
    /// The editable form values the draft is compared against.
    saved: SavedPrefs,
    /// Whether a full save accepted the draft and nothing changed since.
    just_saved: bool,
    password_unreadable: bool,
    passphrase_unreadable: bool,
    #[cfg(feature = "gdrive")]
    gdrive_client_secret_unreadable: bool,
}

/// The editable form values as last accepted by the user.
///
/// The strings are owned copies so the baseline stays independent of later
/// edits. It holds the secrets too, so it is never serialized, logged, or
/// printed.
#[derive(Default, PartialEq)]
struct SavedPrefs {
    capture_area_hotkey: String,
    capture_fullscreen_hotkey: String,
    record_area_hotkey: String,
    record_fullscreen_hotkey: String,
    recording_export: RecordingExport,
    filename_template: String,
    theme: ThemeSetting,
    default_upload: UploadDestination,
    copy_on_capture: bool,
    update_channel: Option<UpdateChannel>,
    sftp_host: String,
    sftp_port: String,
    sftp_username: String,
    sftp_auth_kind: SftpAuthKind,
    sftp_key_path: String,
    sftp_passphrase: String,
    sftp_password: String,
    sftp_remote_dir: String,
    sftp_public_base_url: String,
    #[cfg(feature = "gdrive")]
    gdrive_client_id: String,
    #[cfg(feature = "gdrive")]
    gdrive_client_secret: String,
    #[cfg(feature = "gdrive")]
    gdrive_folder_input: String,
    #[cfg(feature = "gdrive")]
    gdrive_public_by_default: bool,
}

impl SavedPrefs {
    /// Copy the currently displayed form values into a new baseline.
    fn from_state(state: &PrefsState) -> Self {
        Self {
            capture_area_hotkey: state.capture_area_hotkey.clone(),
            capture_fullscreen_hotkey: state.capture_fullscreen_hotkey.clone(),
            record_area_hotkey: state.record_area_hotkey.clone(),
            record_fullscreen_hotkey: state.record_fullscreen_hotkey.clone(),
            recording_export: state.recording_export,
            filename_template: state.filename_template.clone(),
            theme: state.theme,
            default_upload: state.default_upload,
            copy_on_capture: state.copy_on_capture,
            update_channel: state.update_channel,
            sftp_host: state.sftp_host.clone(),
            sftp_port: state.sftp_port.clone(),
            sftp_username: state.sftp_username.clone(),
            sftp_auth_kind: state.sftp_auth_kind,
            sftp_key_path: state.sftp_key_path.clone(),
            sftp_passphrase: state.sftp_passphrase.clone(),
            sftp_password: state.sftp_password.clone(),
            sftp_remote_dir: state.sftp_remote_dir.clone(),
            sftp_public_base_url: state.sftp_public_base_url.clone(),
            #[cfg(feature = "gdrive")]
            gdrive_client_id: state.gdrive_client_id.clone(),
            #[cfg(feature = "gdrive")]
            gdrive_client_secret: state.gdrive_client_secret.clone(),
            #[cfg(feature = "gdrive")]
            gdrive_folder_input: state.gdrive_folder_input.clone(),
            #[cfg(feature = "gdrive")]
            gdrive_public_by_default: state.gdrive_public_by_default,
        }
    }
}

impl PrefsState {
    /// Load the editable fields from the saved configuration and the keychain.
    pub fn from_config_and_secrets(
        config: &AppConfig,
        secrets: &dyn SecretStore,
        hotkey_warnings: Vec<String>,
        config_load_error: Option<String>,
        effective_channel: UpdateChannel,
    ) -> Self {
        let read_secret = |key: SecretKey| -> (String, bool) {
            match secrets.get(key) {
                Ok(value) => (value.unwrap_or_default(), false),
                Err(err) => {
                    tracing::warn!(error = %err, "a stored secret could not be read");
                    (String::new(), true)
                }
            }
        };
        let (sftp_passphrase, passphrase_unreadable) = read_secret(SecretKey::SshKeyPassphrase);
        let (sftp_password, password_unreadable) = read_secret(SecretKey::SftpPassword);
        #[cfg(feature = "gdrive")]
        let (gdrive_client_secret, gdrive_client_secret_unreadable) =
            read_secret(SecretKey::GDriveClientSecret);
        #[cfg(feature = "gdrive")]
        let (gdrive_connected, gdrive_token_error) = match has_gdrive_tokens(secrets) {
            Ok(connected) => (connected, None),
            Err(err) => {
                tracing::warn!(error = %err, "the Google Drive token state could not be read");
                (false, Some(err.to_string()))
            }
        };
        let (auth_kind, key_path) = match &config.sftp.auth_mode {
            SftpAuthMode::SshAgent => (SftpAuthKind::SshAgent, String::new()),
            SftpAuthMode::PrivateKeyFile { path } => {
                (SftpAuthKind::PrivateKeyFile, path.display().to_string())
            }
            SftpAuthMode::Password => (SftpAuthKind::Password, String::new()),
        };

        let mut state = Self {
            active_tab: PrefsTab::default(),
            capture_area_hotkey: config.hotkeys.capture_area.clone(),
            capture_fullscreen_hotkey: config.hotkeys.capture_fullscreen.clone(),
            record_area_hotkey: config.hotkeys.record_area.clone(),
            record_fullscreen_hotkey: config.hotkeys.record_fullscreen.clone(),
            recording_export: config.recording_export,
            tool_defaults: config.tool_defaults,
            filename_template: config.filename_template.clone(),
            theme: config.theme,
            default_upload: config.default_upload,
            copy_on_capture: config.copy_on_capture,
            update_channel: config.update_channel,
            running_version: String::new(),
            update_row: UpdateRow::default(),
            effective_update_channel: effective_channel,
            update_feed_url: config.update_feed_url.clone(),
            onboarding_stage: config.onboarding_stage,
            hotkey_warnings,
            sftp_host: config.sftp.host.clone(),
            sftp_port: config.sftp.port.to_string(),
            sftp_username: config.sftp.username.clone(),
            sftp_auth_kind: auth_kind,
            sftp_key_path: key_path,
            sftp_passphrase,
            sftp_password,
            sftp_remote_dir: config.sftp.remote_dir.clone(),
            sftp_public_base_url: config.sftp.public_base_url.clone(),
            sftp_test_in_progress: false,
            #[cfg(feature = "gdrive")]
            gdrive_client_id: config.gdrive.client_id.clone(),
            #[cfg(feature = "gdrive")]
            gdrive_client_secret,
            #[cfg(feature = "gdrive")]
            gdrive_folder_input: config.gdrive.folder_id.clone(),
            #[cfg(feature = "gdrive")]
            gdrive_public_by_default: config.gdrive.public_by_default,
            #[cfg(feature = "gdrive")]
            gdrive_connected,
            #[cfg(feature = "gdrive")]
            gdrive_auth_in_progress: false,
            #[cfg(not(feature = "gdrive"))]
            gdrive: config.gdrive.clone(),
            status_banner: None,
            config_load_error: config_load_error.clone(),
            pending_overwrite: None,
            recording: None,
            saved: SavedPrefs::default(),
            just_saved: false,
            password_unreadable,
            passphrase_unreadable,
            #[cfg(feature = "gdrive")]
            gdrive_client_secret_unreadable,
        };
        state.saved = SavedPrefs::from_state(&state);

        let mut problems = Vec::new();
        if let Some(error) = &config_load_error {
            problems.push(format!(
                "config.toml could not be read. Save will ask before overwriting it: {error}"
            ));
        }
        if password_unreadable || passphrase_unreadable {
            problems
                .push("Stored SFTP credentials could not be read from the keychain".to_string());
        }
        #[cfg(feature = "gdrive")]
        if gdrive_client_secret_unreadable {
            problems.push(
                "The stored Google Drive client secret could not be read from the keychain"
                    .to_string(),
            );
        }
        #[cfg(feature = "gdrive")]
        if let Some(error) = gdrive_token_error {
            problems.push(format!(
                "The Google Drive tokens could not be read: {error}"
            ));
        }
        if !problems.is_empty() {
            state.status_banner = Some((problems.join(". "), true));
        }

        state
    }

    /// Adopt export settings remembered by the last recording export.
    ///
    /// The draft keeps them so a later Preferences Save does not undo the
    /// latest format and quality. The settings are already on disk, so they
    /// also become part of the saved baseline.
    pub fn set_recording_export(&mut self, settings: RecordingExport) {
        self.recording_export = settings;
        self.saved.recording_export = settings;
    }

    /// Keep the current editor defaults for the next Preferences save.
    pub(crate) fn set_tool_defaults(&mut self, defaults: ToolDefaults) {
        self.tool_defaults = defaults;
    }

    /// Replace the **Software update** row and report whether it changed.
    pub(crate) fn set_update_row(&mut self, row: UpdateRow) -> bool {
        if self.update_row == row {
            return false;
        }
        self.update_row = row;
        true
    }

    /// Validate the fields and build the configuration to persist.
    pub fn build_app_config(&self) -> Result<AppConfig, String> {
        let capture_area = self.capture_area_hotkey.trim();
        let capture_fullscreen = self.capture_fullscreen_hotkey.trim();
        let record_area = self.record_area_hotkey.trim();
        let record_fullscreen = self.record_fullscreen_hotkey.trim();

        let area =
            parse_hotkey(capture_area).map_err(|err| format!("Capture Area shortcut: {err}"))?;
        let fullscreen = parse_hotkey(capture_fullscreen)
            .map_err(|err| format!("Capture Fullscreen shortcut: {err}"))?;
        let record_area_binding =
            parse_hotkey(record_area).map_err(|err| format!("Record Area shortcut: {err}"))?;
        let record_fullscreen_binding = parse_hotkey(record_fullscreen)
            .map_err(|err| format!("Record Fullscreen shortcut: {err}"))?;

        let shortcuts = [
            ("Capture Area", area),
            ("Capture Fullscreen", fullscreen),
            ("Record Area", record_area_binding),
            ("Record Fullscreen", record_fullscreen_binding),
        ];
        if area == fullscreen {
            return Err("the capture shortcuts must differ".to_string());
        }
        for (index, (name, binding)) in shortcuts.iter().enumerate() {
            for (other_name, other) in &shortcuts[index + 1..] {
                if binding == other {
                    return Err(format!("{name} and {other_name} shortcuts must differ"));
                }
            }
        }

        let filename_template = self.filename_template.trim();
        let filename_template = if filename_template.is_empty() {
            DEFAULT_FILENAME_TEMPLATE.to_string()
        } else {
            filename_template.to_string()
        };

        Ok(AppConfig {
            filename_template,
            theme: self.theme,
            default_upload: self.default_upload,
            copy_on_capture: self.copy_on_capture,
            update_channel: self.update_channel,
            update_feed_url: self.update_feed_url.clone(),
            hotkeys: HotkeyConfig {
                capture_area: capture_area.to_string(),
                capture_fullscreen: capture_fullscreen.to_string(),
                record_area: record_area.to_string(),
                record_fullscreen: record_fullscreen.to_string(),
            },
            sftp: self.build_sftp_config()?,
            gdrive: self.build_gdrive_config()?,
            editor_window: None,
            tool_defaults: self.tool_defaults,
            onboarding_stage: self.onboarding_stage,
            recording_export: self.recording_export,
        })
    }

    /// Build the Google Drive settings, normalizing a pasted folder URL.
    #[cfg(feature = "gdrive")]
    pub fn build_gdrive_config(&self) -> Result<GDriveConfig, String> {
        let folder_input = self.gdrive_folder_input.trim();
        let folder_id = if folder_input.is_empty() {
            String::new()
        } else {
            parse_drive_folder_id(folder_input)
                .ok_or_else(|| format!("`{folder_input}` is not a Google Drive folder ID or URL"))?
        };

        Ok(GDriveConfig {
            client_id: self.gdrive_client_id.trim().to_string(),
            folder_id,
            public_by_default: self.gdrive_public_by_default,
        })
    }

    /// Write back the stored Google Drive settings without editing them.
    #[cfg(not(feature = "gdrive"))]
    pub fn build_gdrive_config(&self) -> Result<GDriveConfig, String> {
        Ok(self.gdrive.clone())
    }

    /// Build the SFTP settings used by `Test Connection`.
    pub fn build_sftp_config_for_test(&self) -> Result<SftpConfig, String> {
        self.build_sftp_config()
    }

    /// Secrets typed into the window, without waiting for `Save`.
    pub fn build_sftp_test_secrets(&self) -> Arc<dyn SecretStore> {
        let store = MemorySecretStore::new();
        for (key, value) in [
            (SecretKey::SftpPassword, &self.sftp_password),
            (SecretKey::SshKeyPassphrase, &self.sftp_passphrase),
        ] {
            if !value.is_empty() {
                let _ = store.set(key, value);
            }
        }

        Arc::new(store)
    }

    /// Replace the draft fields and keychain status from a repaired `config.toml`.
    pub fn reload_from_config_and_secrets(
        &mut self,
        config: &AppConfig,
        secrets: &dyn SecretStore,
    ) {
        let mut reloaded = Self::from_config_and_secrets(
            config,
            secrets,
            Vec::new(),
            None,
            self.effective_update_channel,
        );
        reloaded.active_tab = self.active_tab;
        reloaded.sftp_test_in_progress = self.sftp_test_in_progress;
        #[cfg(feature = "gdrive")]
        {
            reloaded.gdrive_auth_in_progress = self.gdrive_auth_in_progress;
        }
        reloaded.running_version = self.running_version.clone();
        reloaded.update_row = self.update_row.clone();
        *self = reloaded;

        self.status_banner = match &self.status_banner {
            Some((problems, true)) => Some((
                format!("Reloaded settings from config.toml. {problems}"),
                true,
            )),
            _ => Some(("Reloaded settings from config.toml".to_string(), false)),
        };
    }

    /// Write the keychain secrets first, then `config.toml`.
    ///
    /// Secrets go first so a failed Keychain write leaves the file untouched.
    pub fn save(
        &mut self,
        config_path: &Path,
        secrets: &dyn SecretStore,
        editor_window: Option<EditorWindowFrame>,
    ) -> Result<AppConfig, String> {
        if let Some(error) = &self.config_load_error {
            return Err(format!(
                "Refusing to overwrite malformed config.toml: {error}"
            ));
        }

        self.save_unchecked(config_path, secrets, editor_window)
    }

    /// Save the draft, or ask the user before overwriting a broken `config.toml`.
    pub fn request_save(
        &mut self,
        config_path: &Path,
        secrets: &dyn SecretStore,
        editor_window: Option<EditorWindowFrame>,
    ) -> PrefsSaveOutcome {
        let outcome = match AppConfig::load_existing(config_path) {
            Err(err) => {
                let error = err.to_string();
                self.config_load_error = Some(error.clone());
                self.pending_overwrite = Some(ConfigOverwritePrompt::Malformed(error.clone()));
                PrefsSaveOutcome::PromptedMalformed(error)
            }
            Ok(Some(_)) if self.config_load_error.is_some() => {
                self.pending_overwrite = Some(ConfigOverwritePrompt::Repaired);
                PrefsSaveOutcome::PromptedRepaired
            }
            Ok(Some(_)) => match self.save(config_path, secrets, editor_window) {
                Ok(config) => PrefsSaveOutcome::Saved(Box::new(config)),
                Err(err) => PrefsSaveOutcome::Error(err),
            },
            Ok(None) => match self.confirm_overwrite(config_path, secrets, editor_window) {
                Ok(config) => PrefsSaveOutcome::Saved(Box::new(config)),
                Err(err) => PrefsSaveOutcome::Error(err),
            },
        };

        if let PrefsSaveOutcome::Error(message) = &outcome {
            self.just_saved = false;
            self.status_banner = Some((message.clone(), true));
        }

        outcome
    }

    /// Write the draft over `config.toml` after the user confirmed.
    pub fn confirm_overwrite(
        &mut self,
        config_path: &Path,
        secrets: &dyn SecretStore,
        editor_window: Option<EditorWindowFrame>,
    ) -> Result<AppConfig, String> {
        self.pending_overwrite = None;
        let config = match self.save_unchecked(config_path, secrets, editor_window) {
            Ok(config) => config,
            Err(err) => {
                self.just_saved = false;
                self.status_banner = Some((err.clone(), true));
                return Err(err);
            }
        };
        self.config_load_error = None;
        Ok(config)
    }

    /// Reload the draft from `config.toml` on disk.
    pub fn reload_from_disk(
        &mut self,
        config_path: &Path,
        secrets: &dyn SecretStore,
    ) -> PrefsReloadOutcome {
        self.pending_overwrite = None;

        match AppConfig::load_existing(config_path) {
            Ok(Some(config)) => {
                self.reload_from_config_and_secrets(&config, secrets);
                PrefsReloadOutcome::Reloaded(Box::new(config))
            }
            Ok(None) => {
                let error = "config.toml no longer exists on disk".to_string();
                self.config_load_error = Some(error.clone());
                self.status_banner =
                    Some((format!("config.toml could not be reloaded: {error}"), true));
                PrefsReloadOutcome::Error(error)
            }
            Err(err) => {
                let error = err.to_string();
                self.config_load_error = Some(error.clone());
                self.status_banner =
                    Some((format!("config.toml could not be reloaded: {error}"), true));
                PrefsReloadOutcome::Error(error)
            }
        }
    }

    /// Dismiss the overwrite confirmation without changing anything.
    pub fn cancel_overwrite(&mut self) {
        self.pending_overwrite = None;
    }

    /// Whether the draft differs from the last accepted form.
    pub(crate) fn has_unsaved_changes(&self) -> bool {
        self.saved != SavedPrefs::from_state(self)
    }

    /// Accept the draft as saved and clear the previous operation message.
    pub(crate) fn note_saved(&mut self) {
        self.just_saved = true;
        self.status_banner = None;
    }

    /// What the footer reports for the current draft.
    ///
    /// A difference from the last accepted form always wins and clears the
    /// just-saved flag, so reverting the last edit returns to no changes.
    pub(crate) fn save_status(&mut self) -> PrefsSaveStatus {
        if self.has_unsaved_changes() {
            self.just_saved = false;
            PrefsSaveStatus::UnsavedChanges
        } else if self.just_saved {
            PrefsSaveStatus::Saved
        } else {
            PrefsSaveStatus::NoChanges
        }
    }

    /// Accept the parts a Drive-only write persisted into the baseline.
    ///
    /// `config` is supplied only when the settings were written to
    /// `config.toml`, and `client_secret` only when the Keychain write
    /// succeeded. Neither one sets the just-saved flag.
    #[cfg(feature = "gdrive")]
    pub(crate) fn note_saved_drive(
        &mut self,
        config: Option<&GDriveConfig>,
        client_secret: Option<&str>,
    ) {
        self.just_saved = false;

        if let Some(config) = config {
            self.saved.gdrive_client_id = config.client_id.clone();
            self.saved.gdrive_folder_input = config.folder_id.clone();
            self.saved.gdrive_public_by_default = config.public_by_default;
        }

        if let Some(secret) = client_secret {
            self.saved.gdrive_client_secret = if self.gdrive_client_secret.trim() == secret {
                self.gdrive_client_secret.clone()
            } else {
                secret.to_string()
            };
        }
    }

    fn save_unchecked(
        &mut self,
        config_path: &Path,
        secrets: &dyn SecretStore,
        editor_window: Option<EditorWindowFrame>,
    ) -> Result<AppConfig, String> {
        // Without the feature the Drive settings are not editable, so a file
        // changed since Preferences opened must supply them. A missing or
        // unreadable file leaves the loaded draft values in place.
        #[cfg(not(feature = "gdrive"))]
        let stored = AppConfig::load_existing(config_path).ok().flatten();

        let mut config = self.build_app_config()?;
        config.editor_window = editor_window;
        #[cfg(not(feature = "gdrive"))]
        if let Some(stored) = &stored {
            config.default_upload = stored.default_upload;
            config.gdrive = stored.gdrive.clone();
        }

        if !self.password_unreadable || !self.sftp_password.is_empty() {
            persist_secret(
                secrets,
                SecretKey::SftpPassword,
                self.sftp_password.as_str(),
            )?;
            self.password_unreadable = false;
        }

        if !self.passphrase_unreadable || !self.sftp_passphrase.is_empty() {
            persist_secret(
                secrets,
                SecretKey::SshKeyPassphrase,
                self.sftp_passphrase.as_str(),
            )?;
            self.passphrase_unreadable = false;
        }

        #[cfg(feature = "gdrive")]
        if !self.gdrive_client_secret_unreadable || !self.gdrive_client_secret.is_empty() {
            persist_secret(
                secrets,
                SecretKey::GDriveClientSecret,
                self.gdrive_client_secret.as_str(),
            )?;
            self.gdrive_client_secret_unreadable = false;
        }

        config.save(config_path).map_err(|err| err.to_string())?;
        // Only a written file updates the draft's hidden values, so a failed
        // save leaves an untouched form clean.
        #[cfg(not(feature = "gdrive"))]
        if let Some(stored) = stored {
            self.default_upload = stored.default_upload;
            self.gdrive = stored.gdrive;
        }
        self.saved = SavedPrefs::from_state(self);

        Ok(config)
    }

    /// Validate the Google Drive fields before starting the OAuth flow.
    #[cfg(feature = "gdrive")]
    pub fn build_gdrive_auth_request(&self) -> Result<(GDriveConfig, Option<String>), String> {
        let config = self.build_gdrive_config()?;
        if config.client_id.is_empty() {
            return Err("the OAuth Client ID is missing".to_string());
        }

        let client_secret =
            Some(self.gdrive_client_secret.trim().to_string()).filter(|secret| !secret.is_empty());

        Ok((config, client_secret))
    }

    /// Report a failed Google Drive authorization flow.
    #[cfg(feature = "gdrive")]
    pub fn apply_gdrive_auth_error(&mut self, error: String) {
        self.gdrive_auth_in_progress = false;
        self.status_banner = Some((error, true));
    }

    /// Mark Google Drive as connected and mirror the persisted settings.
    #[cfg(feature = "gdrive")]
    pub fn apply_gdrive_connected(&mut self, config: &GDriveConfig, warning: Option<String>) {
        self.gdrive_auth_in_progress = false;
        self.gdrive_connected = true;
        self.gdrive_client_id = config.client_id.clone();
        self.gdrive_folder_input = config.folder_id.clone();
        self.gdrive_public_by_default = config.public_by_default;
        self.status_banner = Some(match warning {
            Some(warning) => (format!("Google Drive connected, but {warning}"), true),
            None => (
                "Google Drive connected and settings saved".to_string(),
                false,
            ),
        });
    }

    /// Report the outcome of disconnecting the Google Drive account.
    #[cfg(feature = "gdrive")]
    pub fn apply_gdrive_disconnect_result(&mut self, result: Result<(), String>) {
        match result {
            Ok(()) => {
                self.gdrive_connected = false;
                self.status_banner = Some(("Disconnected from Google Drive".to_string(), false));
            }
            Err(err) => {
                self.status_banner = Some((err, true));
            }
        }
    }

    pub fn set_hotkey_warnings(&mut self, warnings: Vec<String>) {
        self.hotkey_warnings = warnings;
    }

    /// Whether a recorder is armed, on the General tab, with no overwrite
    /// prompt open.
    pub(crate) fn is_listening(&self) -> bool {
        self.recording.is_some()
            && self.active_tab == PrefsTab::GeneralHotkeys
            && self.pending_overwrite.is_none()
    }

    /// Offer one key press to the armed recorder.
    ///
    /// A missing or unsupported key, or a combination without Command,
    /// Control or Option, keeps the row listening. Escape cancels, and an
    /// accepted combination is written back as its formatted keycaps.
    pub(crate) fn record_key(&mut self, modifiers: Modifiers, key: Option<&str>) {
        let Some(key) = key else {
            return;
        };
        let Ok(parsed) = parse_hotkey(key) else {
            return;
        };
        if parsed.key == Code::Escape {
            self.recording = None;
            return;
        }
        if !self.is_listening() {
            return;
        }
        let strong = modifiers & (Modifiers::SUPER | Modifiers::CONTROL | Modifiers::ALT);
        if strong.is_empty() {
            return;
        }

        self.accept_recorded_hotkey(HotKey::new(Some(modifiers), parsed.key));
    }

    /// Offer one registered capture or recording shortcut to the armed recorder.
    ///
    /// The incoming kind picks the registered shortcut from `active`, but the
    /// accepted combination goes to the row that is listening. A missing key,
    /// an unsupported key or a chord without Command, Control or Option keeps
    /// the row listening, and a registered Escape combination cancels.
    ///
    /// Returns true when the recorder claims the event, so the caller must not
    /// start a capture or recording.
    pub(crate) fn record_registered_hotkey(
        &mut self,
        kind: ShortcutKind,
        active: &HotkeyConfig,
    ) -> bool {
        if !self.is_listening() {
            return false;
        }

        let spec = match kind {
            ShortcutKind::CaptureArea => &active.capture_area,
            ShortcutKind::CaptureFullscreen => &active.capture_fullscreen,
            ShortcutKind::RecordArea => &active.record_area,
            ShortcutKind::RecordFullscreen => &active.record_fullscreen,
        };
        let Ok(binding) = parse_hotkey(spec) else {
            return true;
        };
        if binding.key == Code::Escape {
            self.recording = None;
            return true;
        }
        let strong = binding.mods & (Modifiers::SUPER | Modifiers::CONTROL | Modifiers::ALT);
        if strong.is_empty() {
            return true;
        }

        self.accept_recorded_hotkey(binding);
        true
    }

    /// Write an accepted combination to the armed row and stop listening.
    fn accept_recorded_hotkey(&mut self, binding: HotKey) {
        let Some(row) = self.recording else {
            return;
        };
        let spec = shortcut_keycaps(binding).join("");
        match row {
            ShortcutKind::CaptureArea => self.capture_area_hotkey = spec,
            ShortcutKind::CaptureFullscreen => self.capture_fullscreen_hotkey = spec,
            ShortcutKind::RecordArea => self.record_area_hotkey = spec,
            ShortcutKind::RecordFullscreen => self.record_fullscreen_hotkey = spec,
        }
        self.recording = None;
    }

    /// Restore one shortcut row to its default and stop listening.
    pub(crate) fn reset_shortcut(&mut self, row: ShortcutKind) {
        let defaults = HotkeyConfig::default();
        match row {
            ShortcutKind::CaptureArea => self.capture_area_hotkey = defaults.capture_area,
            ShortcutKind::CaptureFullscreen => {
                self.capture_fullscreen_hotkey = defaults.capture_fullscreen;
            }
            ShortcutKind::RecordArea => self.record_area_hotkey = defaults.record_area,
            ShortcutKind::RecordFullscreen => {
                self.record_fullscreen_hotkey = defaults.record_fullscreen;
            }
        }
        self.recording = None;
    }

    /// Report the outcome of `Test Connection` in the window.
    pub fn apply_test_result(&mut self, result: Result<(), String>) {
        self.sftp_test_in_progress = false;
        self.status_banner = Some(match result {
            Ok(()) => ("Connection succeeded".to_string(), false),
            Err(err) => (err, true),
        });
    }

    fn build_sftp_config(&self) -> Result<SftpConfig, String> {
        let port = self
            .sftp_port
            .trim()
            .parse::<u16>()
            .map_err(|_| "the SFTP port must be a number".to_string())?;
        if port == 0 {
            return Err("the SFTP port must be between 1 and 65535".to_string());
        }

        let auth_mode = match self.sftp_auth_kind {
            SftpAuthKind::SshAgent => SftpAuthMode::SshAgent,
            SftpAuthKind::PrivateKeyFile => {
                let path = self.sftp_key_path.trim();
                if path.is_empty() {
                    return Err("the private key path is missing".to_string());
                }
                SftpAuthMode::PrivateKeyFile {
                    path: PathBuf::from(path),
                }
            }
            SftpAuthKind::Password => SftpAuthMode::Password,
        };

        Ok(SftpConfig {
            host: self.sftp_host.trim().to_string(),
            port,
            username: self.sftp_username.trim().to_string(),
            auth_mode,
            remote_dir: self.sftp_remote_dir.trim().to_string(),
            public_base_url: self.sftp_public_base_url.trim().to_string(),
        })
    }
}

fn persist_secret(secrets: &dyn SecretStore, key: SecretKey, value: &str) -> Result<(), String> {
    let result = if value.is_empty() {
        secrets.delete(key)
    } else {
        secrets.set(key, value)
    };

    result.map_err(|err| err.to_string())
}

/// Modal state of the SFTP host key prompt.
pub struct HostKeyPromptState {
    pub status: HostKeyStatus,
    reply: Option<tokio::sync::oneshot::Sender<HostKeyDecision>>,
}

impl HostKeyPromptState {
    pub fn new(
        status: HostKeyStatus,
        reply: tokio::sync::oneshot::Sender<HostKeyDecision>,
    ) -> Self {
        Self {
            status,
            reply: Some(reply),
        }
    }

    /// Send the chosen decision to the paused upload.
    pub fn respond(&mut self, decision: HostKeyDecision) {
        if let Some(reply) = self.reply.take() {
            let _ = reply.send(decision);
        }
    }
}

impl Drop for HostKeyPromptState {
    fn drop(&mut self) {
        if let Some(reply) = self.reply.take() {
            let _ = reply.send(HostKeyDecision::Cancel);
        }
    }
}

#[cfg(test)]
#[path = "prefs_state_tests.rs"]
mod tests;
