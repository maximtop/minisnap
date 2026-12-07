use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};

use crate::filename::{DEFAULT_FILENAME_TEMPLATE, FileExtension};

/// Bundle identifier shared by the app bundle, Keychain, and updater.
pub const BUNDLE_ID: &str = "com.maximtop.minisnap";

/// Keychain service every stored secret is filed under.
pub const KEYCHAIN_SERVICE: &str = BUNDLE_ID;

const CONFIG_SUFFIX: &str = "Library/Application Support/minisnap/config.toml";
const DEFAULT_AREA_HOTKEY: &str = "⌥⌘5";
const DEFAULT_FULLSCREEN_HOTKEY: &str = "⌥⌘6";
const DEFAULT_RECORD_AREA_HOTKEY: &str = "⌥⌘7";
const DEFAULT_RECORD_FULLSCREEN_HOTKEY: &str = "⌥⌘8";
const DEFAULT_SFTP_PORT: u16 = 22;

/// GitHub Releases feed minisnap checks for updates.
pub const DEFAULT_UPDATE_FEED_URL: &str = "https://api.github.com/repos/maximtop/minisnap/releases";

/// Which color theme the windows use.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeSetting {
    /// Follow the macOS appearance.
    #[default]
    System,
    /// Always use the light theme.
    Light,
    /// Always use the dark theme.
    Dark,
}

/// Upload destination saved as the startup choice.
///
/// The session starts with [`session_upload_destination`] applied to it, which
/// is SFTP for a saved Drive value without the `gdrive` feature.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UploadDestination {
    /// Upload to the configured SFTP server.
    #[default]
    Sftp,
    /// Upload to the configured Google Drive folder.
    GDrive,
}

/// How far the Screen Recording onboarding has got.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnboardingStage {
    /// The user has not acted on the onboarding window yet; Intro may have
    /// been shown.
    #[default]
    NotStarted,
    /// Access was requested and a relaunch is pending.
    AwaitingRelaunch,
    /// The user saw the onboarding through or closed it; also set when a
    /// launch already had access.
    Completed,
}

/// Container format of an exported recording.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VideoFormat {
    /// An MPEG-4 file.
    #[default]
    Mp4,
    /// A QuickTime file.
    Mov,
}

impl VideoFormat {
    /// Filename extension used for this container.
    pub fn extension(self) -> FileExtension {
        match self {
            Self::Mp4 => FileExtension::Mp4,
            Self::Mov => FileExtension::Mov,
        }
    }
}

/// Resolution and encoder choice of an exported recording.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VideoQuality {
    /// No re-encode, the source is copied as it is.
    Original,
    /// Native size, re-encoded at the highest quality.
    Full,
    /// The `Preset1920x1080` preset, with the aspect kept. A tall source can
    /// exceed 1080 in height, for example 3456x2234 becomes 1920x1240.
    #[default]
    #[serde(rename = "1080p")]
    P1080,
    /// The `Preset1280x720` preset, with the aspect kept. A tall source can
    /// exceed 720 in height, for example 3456x2234 becomes 1280x828.
    #[serde(rename = "720p")]
    P720,
}

/// Export settings remembered between recordings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecordingExport {
    /// Container written by the exporter.
    pub format: VideoFormat,
    /// Resolution and encoder used by the exporter.
    pub quality: VideoQuality,
}

/// Destination the session starts with, given the configured default.
///
/// Without the `gdrive` feature the Drive uploader is absent, so a configuration
/// that names Drive still starts the session on SFTP. The stored value is left
/// untouched, so a build with the feature restores Drive as the default.
pub fn session_upload_destination(configured: UploadDestination) -> UploadDestination {
    match configured {
        UploadDestination::Sftp => UploadDestination::Sftp,
        #[cfg(feature = "gdrive")]
        UploadDestination::GDrive => UploadDestination::GDrive,
        #[cfg(not(feature = "gdrive"))]
        UploadDestination::GDrive => UploadDestination::Sftp,
    }
}

/// Position and size of an editor window in logical points.
///
/// The position is the outer top left corner of the window, and the size is
/// its content area, so restoring the value reproduces the same window frame.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EditorWindowFrame {
    /// Left edge of the window frame in screen points.
    pub x: f32,
    /// Top edge of the window frame in screen points.
    pub y: f32,
    /// Width of the window content in points.
    pub width: f32,
    /// Height of the window content in points.
    pub height: f32,
}

/// Choices for new editor windows. Absent values use the editor's defaults.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolDefaults {
    /// Default arrow stroke width.
    #[serde(
        deserialize_with = "deserialize_tool_size",
        skip_serializing_if = "Option::is_none"
    )]
    pub stroke_width: Option<f32>,
    /// Default rectangle stroke width.
    #[serde(
        deserialize_with = "deserialize_tool_size",
        skip_serializing_if = "Option::is_none"
    )]
    pub rectangle_stroke_width: Option<f32>,
    /// Default ellipse stroke width.
    #[serde(
        deserialize_with = "deserialize_tool_size",
        skip_serializing_if = "Option::is_none"
    )]
    pub ellipse_stroke_width: Option<f32>,
    /// Default highlight width.
    #[serde(
        deserialize_with = "deserialize_tool_size",
        skip_serializing_if = "Option::is_none"
    )]
    pub highlight_width: Option<f32>,
    /// Default text size.
    #[serde(
        deserialize_with = "deserialize_tool_size",
        skip_serializing_if = "Option::is_none"
    )]
    pub font_size: Option<f32>,
    /// Default callout text size.
    #[serde(
        deserialize_with = "deserialize_tool_size",
        skip_serializing_if = "Option::is_none"
    )]
    pub callout_font_size: Option<f32>,
    /// Default blur strength.
    #[serde(
        deserialize_with = "deserialize_tool_size",
        skip_serializing_if = "Option::is_none"
    )]
    pub blur_strength: Option<f32>,
    /// Default color shared by all tools, in RGBA order.
    #[serde(
        deserialize_with = "deserialize_tool_color",
        skip_serializing_if = "Option::is_none"
    )]
    pub active_color: Option<[u8; 4]>,
}

fn deserialize_tool_size<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<f32>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Size {
        Number(f32),
        Other(serde::de::IgnoredAny),
    }

    match Size::deserialize(deserializer)? {
        Size::Number(size) if size.is_finite() && size > 0.0 => Ok(Some(size)),
        Size::Number(_) | Size::Other(_) => Ok(None),
    }
}

fn deserialize_tool_color<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<[u8; 4]>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Color {
        Rgba([u8; 4]),
        Other(serde::de::IgnoredAny),
    }

    match Color::deserialize(deserializer)? {
        Color::Rgba(color) => Ok(Some(color)),
        Color::Other(_) => Ok(None),
    }
}

impl ToolDefaults {
    /// Return the present values that differ from the previous choices.
    pub fn changes_since(self, previous: Self) -> Self {
        fn changed<T: Copy + PartialEq>(current: Option<T>, previous: Option<T>) -> Option<T> {
            current.filter(|value| Some(*value) != previous)
        }

        Self {
            stroke_width: changed(self.stroke_width, previous.stroke_width),
            rectangle_stroke_width: changed(
                self.rectangle_stroke_width,
                previous.rectangle_stroke_width,
            ),
            ellipse_stroke_width: changed(self.ellipse_stroke_width, previous.ellipse_stroke_width),
            highlight_width: changed(self.highlight_width, previous.highlight_width),
            font_size: changed(self.font_size, previous.font_size),
            callout_font_size: changed(self.callout_font_size, previous.callout_font_size),
            blur_strength: changed(self.blur_strength, previous.blur_strength),
            active_color: changed(self.active_color, previous.active_color),
        }
    }

    /// Apply only the fields supplied by an editor.
    pub fn apply_changes(&mut self, changes: Self) {
        self.stroke_width = changes.stroke_width.or(self.stroke_width);
        self.rectangle_stroke_width = changes
            .rectangle_stroke_width
            .or(self.rectangle_stroke_width);
        self.ellipse_stroke_width = changes.ellipse_stroke_width.or(self.ellipse_stroke_width);
        self.highlight_width = changes.highlight_width.or(self.highlight_width);
        self.font_size = changes.font_size.or(self.font_size);
        self.callout_font_size = changes.callout_font_size.or(self.callout_font_size);
        self.blur_strength = changes.blur_strength.or(self.blur_strength);
        self.active_color = changes.active_color.or(self.active_color);
    }
}

/// Which releases the updater accepts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateChannel {
    /// Stable releases only.
    #[default]
    Stable,
    /// Stable releases and nightly prereleases.
    Nightly,
}

/// Non-secret settings persisted to `config.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub filename_template: String,
    pub theme: ThemeSetting,
    /// The saved startup destination. The session starts with
    /// [`session_upload_destination`] of it, and may change it later.
    pub default_upload: UploadDestination,
    /// Whether each new screenshot is copied to the clipboard as captured when
    /// its editor opens.
    pub copy_on_capture: bool,
    /// `None` means the channel follows the running build.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update_channel: Option<UpdateChannel>,
    /// Releases endpoint the updater reads.
    pub update_feed_url: String,
    pub hotkeys: HotkeyConfig,
    pub sftp: SftpConfig,
    pub gdrive: GDriveConfig,
    /// Frame of the last editor window, restored by the next one.
    pub editor_window: Option<EditorWindowFrame>,
    /// Annotation styles remembered between editors.
    pub tool_defaults: ToolDefaults,
    /// Stage of the Screen Recording onboarding.
    pub onboarding_stage: OnboardingStage,
    /// Export settings remembered between recordings.
    pub recording_export: RecordingExport,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            filename_template: DEFAULT_FILENAME_TEMPLATE.to_string(),
            theme: ThemeSetting::default(),
            default_upload: UploadDestination::default(),
            copy_on_capture: false,
            update_channel: None,
            update_feed_url: DEFAULT_UPDATE_FEED_URL.to_string(),
            hotkeys: HotkeyConfig::default(),
            sftp: SftpConfig::default(),
            gdrive: GDriveConfig::default(),
            editor_window: None,
            tool_defaults: ToolDefaults::default(),
            onboarding_stage: OnboardingStage::default(),
            recording_export: RecordingExport::default(),
        }
    }
}

/// Global capture and recording shortcuts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeyConfig {
    pub capture_area: String,
    pub capture_fullscreen: String,
    pub record_area: String,
    pub record_fullscreen: String,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            capture_area: DEFAULT_AREA_HOTKEY.to_string(),
            capture_fullscreen: DEFAULT_FULLSCREEN_HOTKEY.to_string(),
            record_area: DEFAULT_RECORD_AREA_HOTKEY.to_string(),
            record_fullscreen: DEFAULT_RECORD_FULLSCREEN_HOTKEY.to_string(),
        }
    }
}

/// How an SFTP connection authenticates.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub enum SftpAuthMode {
    #[default]
    SshAgent,
    PrivateKeyFile {
        path: PathBuf,
    },
    Password,
}

/// Single SFTP destination settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SftpConfig {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub auth_mode: SftpAuthMode,
    pub remote_dir: String,
    pub public_base_url: String,
}

impl Default for SftpConfig {
    fn default() -> Self {
        Self {
            host: String::new(),
            port: DEFAULT_SFTP_PORT,
            username: String::new(),
            auth_mode: SftpAuthMode::default(),
            remote_dir: String::new(),
            public_base_url: String::new(),
        }
    }
}

/// Google Drive upload settings.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GDriveConfig {
    pub client_id: String,
    pub folder_id: String,
    pub public_by_default: bool,
}

/// Reasons configuration could not be read or written.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("could not access the configuration file: {0}")]
    Io(#[from] std::io::Error),
    /// The configuration could not be parsed or deserialized.
    #[error("could not parse the configuration file: {0}")]
    Parse(#[from] toml_edit::de::Error),
    /// The configuration or a field could not be serialized.
    #[error("could not serialize the configuration: {0}")]
    Serialize(#[from] toml_edit::ser::Error),
}

impl AppConfig {
    /// Read the configuration, returning `None` when the file does not exist.
    pub fn load_existing(path: &Path) -> Result<Option<Self>, ConfigError> {
        match std::fs::read_to_string(path) {
            Ok(contents) => Ok(Some(toml_edit::de::from_str(&contents)?)),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(ConfigError::Io(err)),
        }
    }

    /// Read the configuration, falling back to defaults when the file is absent.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        Ok(Self::load_existing(path)?.unwrap_or_default())
    }

    /// Write the configuration atomically, creating its directory when needed.
    ///
    /// The serialized file is written to a temporary sibling and renamed over
    /// the target, so a crash never leaves a half-written `config.toml`.
    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        let serialized = toml_edit::ser::to_string_pretty(self)?;
        write_config_file(path, serialized.as_bytes())
    }

    /// Write only the editor window frame, keeping the rest of the file as it is.
    ///
    /// An editor closes often, and the in-memory configuration can be older than
    /// a file the user edited by hand. The file is read again here and edited in
    /// place, so comments, key order, and unknown keys survive and omitted
    /// defaults are not added. The file is validated with the same parser as
    /// [`Self::load`] first, so a malformed file is returned as an error and
    /// left byte for byte untouched. A missing file starts from an empty
    /// document.
    pub fn save_editor_window(path: &Path, frame: EditorWindowFrame) -> Result<(), ConfigError> {
        let mut document = read_config_document(path)?;

        let mut table = toml_edit::Table::new();
        table["x"] = toml_edit::value(f64::from(frame.x));
        table["y"] = toml_edit::value(f64::from(frame.y));
        table["width"] = toml_edit::value(f64::from(frame.width));
        table["height"] = toml_edit::value(f64::from(frame.height));
        document["editor_window"] = toml_edit::Item::Table(table);

        write_config_file(path, document.to_string().as_bytes())
    }

    /// Write changed tool defaults and preserve the other entries and comments.
    ///
    /// Like [`Self::save_editor_window`], this validates the file before writing it.
    pub fn save_tool_defaults(path: &Path, changes: ToolDefaults) -> Result<(), ConfigError> {
        let mut document = read_config_document(path)?;
        let patch = toml_edit::ser::to_document(&changes)?;
        let table = document
            .entry("tool_defaults")
            .or_insert(toml_edit::Item::Table(toml_edit::Table::new()))
            .as_table_like_mut()
            .ok_or_else(|| {
                ConfigError::Parse(serde::de::Error::custom("tool_defaults must be a table"))
            })?;

        for (key, item) in patch.iter() {
            if let Some(current) = table.get_mut(key) {
                let mut replacement = item.clone();
                if let (Some(old), Some(new)) = (current.as_value(), replacement.as_value_mut()) {
                    *new.decor_mut() = old.decor().clone();
                }
                *current = replacement;
            } else {
                table.insert(key, item.clone());
            }
        }
        write_config_file(path, document.to_string().as_bytes())
    }

    /// Write only the onboarding stage, keeping the rest of the file as it is.
    ///
    /// Like [`Self::save_editor_window`], the file is read again and validated
    /// first, so comments, key order, and unknown keys survive and a malformed
    /// file is left byte for byte untouched. A missing file starts from an
    /// empty document.
    pub fn save_onboarding_stage(path: &Path, stage: OnboardingStage) -> Result<(), ConfigError> {
        let mut document = read_config_document(path)?;
        let value = stage.serialize(toml_edit::ser::ValueSerializer::new())?;
        document["onboarding_stage"] = toml_edit::Item::Value(value);
        write_config_file(path, document.to_string().as_bytes())
    }

    /// Write only the recording export settings, keeping the rest of the file
    /// as it is.
    ///
    /// Like [`Self::save_editor_window`], the file is read again and validated
    /// first, so comments, key order, and unknown keys survive and a malformed
    /// file is left byte for byte untouched. A missing file starts from an
    /// empty document.
    pub fn save_recording_export(path: &Path, export: RecordingExport) -> Result<(), ConfigError> {
        let mut document = read_config_document(path)?;
        let value = export.serialize(toml_edit::ser::ValueSerializer::new())?;
        document["recording_export"] = toml_edit::Item::Value(value);
        write_config_file(path, document.to_string().as_bytes())
    }
}

/// Read and validate the configuration document for a field-level write.
///
/// A missing file starts from an empty document. A malformed file is returned
/// as an error before anything is written.
fn read_config_document(path: &Path) -> Result<toml_edit::Document, ConfigError> {
    match std::fs::read_to_string(path) {
        Ok(contents) => {
            let _: AppConfig = toml_edit::de::from_str(&contents)?;
            Ok(contents
                .parse::<toml_edit::Document>()
                .map_err(toml_edit::de::Error::from)?)
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(toml_edit::Document::new()),
        Err(err) => Err(ConfigError::Io(err)),
    }
}

/// Write `contents` to the configuration path through a temporary sibling.
///
/// The final target follows a symlink chain, the directory is created when it
/// is missing, and a rename puts the file in place, so a crash never leaves a
/// half-written `config.toml`.
fn write_config_file(path: &Path, contents: &[u8]) -> Result<(), ConfigError> {
    let target = resolve_save_target(path)?;
    let parent = target
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty());
    if let Some(parent) = parent {
        std::fs::create_dir_all(parent)?;
    }
    let directory = parent.unwrap_or_else(|| Path::new("."));

    let (temp_path, mut file) = create_temp_config_file(directory)?;
    let write_result = (|| -> std::io::Result<()> {
        use std::io::Write;
        file.write_all(contents)?;
        file.flush()
    })();

    if let Err(err) = write_result {
        drop(file);
        let _ = std::fs::remove_file(&temp_path);
        return Err(ConfigError::Io(err));
    }
    drop(file);

    match std::fs::rename(&temp_path, &target) {
        Ok(()) => Ok(()),
        Err(err) => {
            let _ = std::fs::remove_file(&temp_path);
            Err(ConfigError::Io(err))
        }
    }
}

/// Follow a symlink chain so an atomic rename updates its final target.
///
/// A missing final path is returned as is, which also covers dangling symlinks.
fn resolve_save_target(path: &Path) -> Result<PathBuf, ConfigError> {
    let mut current = path.to_path_buf();

    for _ in 0..16 {
        match std::fs::symlink_metadata(&current) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(current),
            Err(err) => return Err(ConfigError::Io(err)),
            Ok(metadata) if metadata.file_type().is_symlink() => {
                let link = std::fs::read_link(&current)?;
                current = if link.is_absolute() {
                    link
                } else {
                    current
                        .parent()
                        .unwrap_or_else(|| Path::new("."))
                        .join(link)
                };
            }
            Ok(_) => return Ok(current),
        }
    }

    Err(ConfigError::Io(std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        "the configuration path has too many levels of symbolic links",
    )))
}

/// Create a unique temporary sibling of `config.toml` inside `directory`.
fn create_temp_config_file(directory: &Path) -> Result<(PathBuf, std::fs::File), ConfigError> {
    for _ in 0..8 {
        let candidate = directory.join(format!(".config-{:04x}.tmp", rand::random::<u16>()));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => return Ok((candidate, file)),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(ConfigError::Io(err)),
        }
    }

    Err(ConfigError::Io(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "could not create a unique temporary configuration file",
    )))
}

/// Location of the user configuration file.
pub fn default_config_path() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
        .join(CONFIG_SUFFIX)
}

/// Extract a Drive folder identifier from a URL or a raw identifier.
#[cfg(feature = "gdrive")]
pub fn parse_drive_folder_id(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Some(rest) = trimmed.split("/folders/").nth(1) {
        return sanitize_drive_id(rest.split(['/', '?', '#']).next().unwrap_or_default());
    }

    if let Some((_, query)) = trimmed.split_once('?') {
        for parameter in query.split(['&', '#']) {
            if let Some(value) = parameter.strip_prefix("id=") {
                return sanitize_drive_id(value);
            }
        }
        return None;
    }

    sanitize_drive_id(trimmed)
}

#[cfg(feature = "gdrive")]
fn sanitize_drive_id(candidate: &str) -> Option<String> {
    let candidate = candidate.trim();
    let is_identifier = !candidate.is_empty()
        && candidate.chars().all(|character| {
            character.is_ascii_alphanumeric() || character == '-' || character == '_'
        });

    is_identifier.then(|| candidate.to_string())
}

/// Secrets that live only in the macOS Keychain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SecretKey {
    SftpPassword,
    SshKeyPassphrase,
    GDriveAccessToken,
    GDriveRefreshToken,
    GDriveClientSecret,
}

impl SecretKey {
    /// Keychain account name stored under [`KEYCHAIN_SERVICE`].
    pub fn account_name(&self) -> &'static str {
        match self {
            Self::SftpPassword => "sftp_password",
            Self::SshKeyPassphrase => "ssh_key_passphrase",
            Self::GDriveAccessToken => "gdrive_access_token",
            Self::GDriveRefreshToken => "gdrive_refresh_token",
            Self::GDriveClientSecret => "gdrive_client_secret",
        }
    }
}

/// Reasons a secret could not be read or written.
#[derive(Debug, thiserror::Error)]
pub enum SecretError {
    #[error("secret storage error: {0}")]
    Backend(String),
}

/// Storage for credentials that must never reach a file or a log.
pub trait SecretStore: Send + Sync {
    fn get(&self, key: SecretKey) -> Result<Option<String>, SecretError>;
    fn set(&self, key: SecretKey, value: &str) -> Result<(), SecretError>;
    fn delete(&self, key: SecretKey) -> Result<(), SecretError>;
}

/// macOS Keychain backed secret storage.
pub struct KeychainSecretStore;

impl KeychainSecretStore {
    pub fn new() -> Self {
        Self
    }

    fn entry(key: SecretKey) -> Result<keyring::Entry, SecretError> {
        keyring::Entry::new(KEYCHAIN_SERVICE, key.account_name())
            .map_err(|err| SecretError::Backend(err.to_string()))
    }
}

impl Default for KeychainSecretStore {
    fn default() -> Self {
        Self::new()
    }
}

impl SecretStore for KeychainSecretStore {
    fn get(&self, key: SecretKey) -> Result<Option<String>, SecretError> {
        match Self::entry(key)?.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(SecretError::Backend(err.to_string())),
        }
    }

    fn set(&self, key: SecretKey, value: &str) -> Result<(), SecretError> {
        Self::entry(key)?
            .set_password(value)
            .map_err(|err| SecretError::Backend(err.to_string()))
    }

    fn delete(&self, key: SecretKey) -> Result<(), SecretError> {
        match Self::entry(key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(SecretError::Backend(err.to_string())),
        }
    }
}

/// In-process secret storage for tests and headless runs.
pub struct MemorySecretStore {
    values: Mutex<HashMap<SecretKey, String>>,
}

impl MemorySecretStore {
    pub fn new() -> Self {
        Self {
            values: Mutex::new(HashMap::new()),
        }
    }

    fn values(&self) -> MutexGuard<'_, HashMap<SecretKey, String>> {
        self.values
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Default for MemorySecretStore {
    fn default() -> Self {
        Self::new()
    }
}

impl SecretStore for MemorySecretStore {
    fn get(&self, key: SecretKey) -> Result<Option<String>, SecretError> {
        Ok(self.values().get(&key).cloned())
    }

    fn set(&self, key: SecretKey, value: &str) -> Result<(), SecretError> {
        self.values().insert(key, value.to_string());
        Ok(())
    }

    fn delete(&self, key: SecretKey) -> Result<(), SecretError> {
        self.values().remove(&key);
        Ok(())
    }
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;
