use std::path::PathBuf;
use std::sync::Arc;

use image::RgbaImage;
use minisnap_core::capture::TempFileGuard;
#[cfg(feature = "gdrive")]
use minisnap_core::config::GDriveConfig;
use minisnap_core::config::{AppConfig, UploadDestination};
use minisnap_core::document::LayerId;
use minisnap_core::media::MediaInfo;
use minisnap_core::update::app_bundle::RunningBuild;
use minisnap_core::update::feed::Release;
use minisnap_core::update::install::PreparedUpdate;
use minisnap_core::upload::{HostKeyDecision, HostKeyStatus};
use winit::window::WindowId;

use crate::clip_state::ClipJobId;
use crate::document_texture::TextureJobId;
use crate::editor_state::{EditorInstanceId, TextureKey, UploadId};
use crate::recording_state::RecordingSessionId;

/// Which capture trigger a hotkey or menu item requests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureKind {
    Area,
    Fullscreen,
}

/// Which shortcut fired, and so what it starts or stops.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutKind {
    /// Capture a selected area.
    CaptureArea,
    /// Capture the main display.
    CaptureFullscreen,
    /// Record a selected area.
    RecordArea,
    /// Record the main display.
    RecordFullscreen,
}

impl ShortcutKind {
    /// The capture this shortcut requests, when it is a capture.
    pub fn capture_kind(self) -> Option<CaptureKind> {
        match self {
            Self::CaptureArea => Some(CaptureKind::Area),
            Self::CaptureFullscreen => Some(CaptureKind::Fullscreen),
            Self::RecordArea | Self::RecordFullscreen => None,
        }
    }

    /// The recording this shortcut requests, when it is a recording.
    pub fn record_kind(self) -> Option<crate::recording_state::RecordKind> {
        match self {
            Self::CaptureArea | Self::CaptureFullscreen => None,
            Self::RecordArea => Some(crate::recording_state::RecordKind::Area),
            Self::RecordFullscreen => Some(crate::recording_state::RecordKind::Fullscreen),
        }
    }
}

/// User actions offered by the menu bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuAction {
    CaptureArea,
    CaptureFullscreen,
    RecordArea,
    RecordFullscreen,
    StopRecording,
    OpenClipboard,
    /// Reopen the most recently closed editor's document.
    OpenLastImage,
    CheckForUpdates,
    Preferences,
    Quit,
}

/// How a finished upload ended from the user's point of view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UploadOutcome {
    Copied {
        url: String,
        warning: Option<String>,
    },
    ClipboardFailed {
        url: String,
        warning: Option<String>,
        error: String,
    },
    Failed {
        error: String,
    },
}

/// Result of one screen capture attempt.
#[derive(Debug)]
pub enum CaptureResult {
    Captured(RgbaImage),
    Cancelled,
    PermissionDenied,
    Failed(String),
}

/// How one copy request ended.
#[derive(Debug)]
pub enum CopyOutcome {
    /// The document reached the clipboard.
    Copied,
    /// The copy failed, with the reason to show in the editor.
    Failed(String),
    /// A newer copy took its turn at the pasteboard first.
    Superseded,
}

/// Result of a recording worker that left a file worth showing.
#[derive(Debug)]
pub struct FinishedRecording {
    /// Temporary movie the result window keeps alive.
    pub guard: Arc<TempFileGuard>,
}

/// Messages delivered to the event loop from the menu bar, hotkeys, and background work.
#[derive(Debug)]
pub enum AppEvent {
    Menu(MenuAction),
    Hotkey(ShortcutKind),
    CaptureFinished(CaptureResult),
    ClipboardReadFinished {
        image: Option<RgbaImage>,
    },
    /// A `⌘V` clipboard read for one editor window finished.
    ///
    /// `image` is `None` when the clipboard held no image or could not be read;
    /// the document then stays unchanged and no notice is shown.
    ClipboardPasteFinished {
        /// Editor window that asked for the paste.
        window_id: WindowId,
        /// Editor instance that asked for the paste.
        instance_id: EditorInstanceId,
        /// The image to add, if the clipboard held one.
        image: Option<RgbaImage>,
    },
    StatusMessage {
        window_id: WindowId,
        message: String,
        is_error: bool,
    },
    /// A Copy finished; its outcome goes to the editor, and it ends the Copy
    /// that holds back an update install.
    CopyFinished {
        window_id: WindowId,
        outcome: CopyOutcome,
    },
    DocumentTextureFinished {
        window_id: WindowId,
        job_id: TextureJobId,
        key: TextureKey,
        color_image: egui::ColorImage,
    },
    /// One image layer's GPU texture finished converting on a worker.
    LayerTextureFinished {
        /// Editor window the layer belongs to.
        window_id: WindowId,
        /// Layer the converted pixels belong to.
        layer_id: LayerId,
        /// Conversion job that finished.
        job_id: TextureJobId,
        /// Converted pixels for the layer texture.
        color_image: egui::ColorImage,
    },
    /// One image layer's `Layers` panel thumbnail finished converting on a worker.
    LayerThumbnailFinished {
        /// Editor window the layer belongs to.
        window_id: WindowId,
        /// Layer the converted pixels belong to.
        layer_id: LayerId,
        /// Conversion job that finished.
        job_id: TextureJobId,
        /// Converted pixels for the panel thumbnail.
        color_image: egui::ColorImage,
    },
    UploadFinished {
        window_id: WindowId,
        upload_id: UploadId,
        target: UploadDestination,
        outcome: UploadOutcome,
    },
    /// One recording worker settled its process and its leave-behind file.
    RecordingFinished {
        /// Session the worker belongs to.
        id: RecordingSessionId,
        /// The completed movie, or why the recording failed.
        result: Result<FinishedRecording, String>,
    },
    /// The metadata probe of a result window finished.
    ClipMetadataReady {
        /// Result window the metadata belongs to.
        window_id: WindowId,
        /// Clip generation the probe started for.
        generation: u64,
        /// Length, size, and frame interval of the recording.
        info: MediaInfo,
    },
    /// The player of a result window has a new frame to draw.
    ClipFrameReady {
        /// Result window that should redraw.
        window_id: WindowId,
        /// Clip generation the player belongs to.
        generation: u64,
    },
    /// The player of a result window could not open the recording.
    ClipPlayerFailed {
        /// Result window that cannot play its recording.
        window_id: WindowId,
        /// Clip generation the probe started for.
        generation: u64,
        /// Why the recording could not be opened.
        error: String,
    },
    /// The thumbnail strip of a result window finished.
    ClipThumbnailsReady {
        /// Result window that asked for the strip.
        window_id: WindowId,
        /// Clip generation the strip was built for.
        generation: u64,
        /// Frames in order, or why they could not be generated.
        result: Result<Vec<RgbaImage>, String>,
    },
    /// One export reported its completion percentage.
    ClipExportProgress {
        /// Result window that started the export.
        window_id: WindowId,
        /// Export job the progress belongs to.
        job_id: ClipJobId,
        /// Completion percentage from the exporter.
        progress: f32,
    },
    /// One export settled.
    ClipExportFinished {
        /// Result window that started the export.
        window_id: WindowId,
        /// Export job that settled.
        job_id: ClipJobId,
        /// The complete guarded file, or why the export failed.
        result: Result<Arc<TempFileGuard>, String>,
    },
    /// One video upload reported the bytes it has sent.
    ClipUploadProgress {
        /// Result window that started the upload.
        window_id: WindowId,
        /// Upload the progress belongs to.
        upload_id: UploadId,
        /// Bytes sent so far.
        sent: u64,
        /// Total bytes of the exported file.
        total: u64,
    },
    /// One Save of a cached export settled.
    ClipSaveFinished {
        /// Result window that asked for the Save.
        window_id: WindowId,
        /// Clip generation that asked for the Save.
        generation: u64,
        /// The destination, or why the file could not be written.
        result: Result<PathBuf, String>,
    },
    SftpTestFinished {
        result: Result<(), String>,
    },
    #[cfg(feature = "gdrive")]
    GDriveAuthFinished {
        result: Result<(GDriveConfig, Option<String>), String>,
    },
    HostKeyPromptRequested {
        status: HostKeyStatus,
        reply: tokio::sync::oneshot::Sender<HostKeyDecision>,
    },
    ConfigUpdated {
        config: Box<AppConfig>,
    },
    UpdateInitialized(Result<RunningBuild, String>),
    UpdateCheckDue,
    UpdateChecked {
        id: u64,
        result: Result<Option<Release>, String>,
    },
    UpdateReady {
        id: u64,
        result: Result<PreparedUpdate, String>,
    },
    /// Reports only whether the helper process spawned. The bundle swap and
    /// relaunch happen after this app exits.
    UpdateHelperStarted(Result<(), String>),
    /// Whether the relaunch helper of one onboarding window started.
    RelaunchHelperStarted {
        window_id: WindowId,
        result: Result<(), String>,
    },
}
