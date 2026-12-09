mod clip;
mod input;
mod surface;
mod texture;
mod upload;
mod windows;

use std::collections::HashMap;
use std::sync::Arc;

use minisnap_core::config::{EditorWindowFrame, ThemeSetting, UploadDestination};
use winit::keyboard::KeyCode;
use winit::window::{Window, WindowId};

use crate::clip_state::ClipState;
use crate::clip_ui::CLIP_FOOTER_SINGLE_ROW_WIDTH;
use crate::editor_state::EditorState;
use crate::editor_ui::{FOOTER_SINGLE_ROW_WIDTH, TOOLBAR_SINGLE_ROW_WIDTH};
use crate::macos::SurfaceLayer;
use crate::onboarding_state::OnboardingWindowState;
use crate::prefs_state::{HostKeyPromptState, PrefsState};
use crate::recording_panel_state::PanelState;
use crate::selection_ui::SelectionState;

use clip::ClipMedia;
use surface::SharedGpu;
pub(crate) use surface::WindowRedrawAction;
use texture::DocumentTextureState;
#[cfg(doc)]
pub(crate) use texture::texture_size_within_limit;
pub(crate) use texture::{
    LayerTextureConversion, LayerThumbnailConversion, TextureApply, TextureConversion,
};
pub(crate) use windows::DockIconTracker;

/// Narrowest editor window in logical points.
///
/// Fits the wider of the two editor bars on one row, so neither bar wraps.
pub const MIN_WINDOW_WIDTH: f32 = TOOLBAR_SINGLE_ROW_WIDTH.max(FOOTER_SINGLE_ROW_WIDTH);

/// Shortest editor window in logical points.
pub const MIN_WINDOW_HEIGHT: f32 = 360.0;

/// Width a new result window opens at.
pub const CLIP_WINDOW_WIDTH: f32 = 960.0;

/// Height a new result window opens at.
pub const CLIP_WINDOW_HEIGHT: f32 = 720.0;

/// Narrowest result window in logical points.
pub const CLIP_MIN_WIDTH: f32 = MIN_WINDOW_WIDTH.max(CLIP_FOOTER_SINGLE_ROW_WIDTH);

/// Shortest result window in logical points.
pub const CLIP_MIN_HEIGHT: f32 = 420.0;

const PREFERENCES_SIZE: [f32; 2] = [600.0, 660.0];

const HOST_KEY_DIALOG_SIZE: [f32; 2] = [520.0, 280.0];

/// Fixed logical size of the Screen Recording onboarding window.
pub(crate) const ONBOARDING_SIZE: [f32; 2] = [520.0, 288.0];

/// What one managed window shows.
pub enum WindowContent {
    Editor(Box<EditorState>),
    Preferences(Box<PrefsState>),
    HostKeyPrompt(HostKeyPromptState),
    Onboarding(OnboardingWindowState),
    Selection(Box<SelectionState>),
    RecordingPanel(Box<PanelState>),
    Clip(Box<ClipState>),
}

/// One window with its surface, egui state, and content.
pub struct ManagedWindow {
    // Drop the surface before detaching the layer and releasing the window.
    surface: wgpu::Surface<'static>,
    surface_layer: SurfaceLayer,
    pub window: Arc<Window>,
    pub content: WindowContent,
    config: wgpu::SurfaceConfiguration,
    egui_state: egui_winit::State,
    egui_ctx: egui::Context,
    renderer: egui_wgpu::Renderer,
    document_texture: DocumentTextureState,
    clip_media: Option<ClipMedia>,
    next_repaint_at: Option<std::time::Instant>,
    next_video_at: Option<std::time::Instant>,
    /// Physical keys of Command presses this window queued for a recorder.
    recording_command_keys: Vec<KeyCode>,
    /// Whether the next redraw must run an egui pointer reset before its input.
    needs_pointer_reset: bool,
}

/// Owner of the GPU device and every window.
#[derive(Default)]
pub struct WindowHost {
    gpu: Option<SharedGpu>,
    windows: HashMap<WindowId, ManagedWindow>,
    prefs_window_id: Option<WindowId>,
    theme: ThemeSetting,
    upload_destination: UploadDestination,
    /// Frame the next editor window restores. Set when an editor opens, moves,
    /// or resizes; the cascade relies on the value stored at open.
    editor_window: Option<EditorWindowFrame>,
}

impl WindowHost {
    /// Create an empty host that starts editors at the given upload destination.
    pub fn new(default_upload: UploadDestination) -> Self {
        Self {
            upload_destination: default_upload,
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod test_helpers;
