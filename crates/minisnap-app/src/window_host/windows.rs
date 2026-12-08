use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use minisnap_core::capture::TempFileGuard;
use minisnap_core::config::{
    EditorWindowFrame, RecordingExport, ThemeSetting, ToolDefaults, UploadDestination,
};
use minisnap_core::document::ImageDocument;
use minisnap_core::upload::{HostKeyDecision, HostKeyStatus};
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event_loop::ActiveEventLoop;
use winit::monitor::MonitorHandle;
use winit::platform::macos::WindowAttributesExtMacOS;
use winit::window::{Window, WindowId, WindowLevel};

use super::clip::ClipMedia;
use super::surface::{create_titlebar_window, requested_winit_theme, to_egui_theme};
use super::{
    CLIP_MIN_HEIGHT, CLIP_MIN_WIDTH, CLIP_WINDOW_HEIGHT, CLIP_WINDOW_WIDTH, HOST_KEY_DIALOG_SIZE,
    MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH, ManagedWindow, ONBOARDING_SIZE, PREFERENCES_SIZE,
    WindowContent, WindowHost,
};
use crate::clip_state::ClipState;
use crate::document_texture::EditorTextures;
use crate::editor_state::{ActiveDraft, EditorState};
use crate::editor_ui::draw_editor_ui;
use crate::editor_window::{ScreenRect, editor_frame_from_physical, place_editor_window};
use crate::onboarding_state::OnboardingWindowState;
use crate::onboarding_ui::ONBOARDING_TITLE;
use crate::prefs_state::{HostKeyPromptState, PrefsState};
use crate::recording_panel_state::PanelState;
use crate::recording_panel_ui::RECORDING_PANEL_SIZE;
use crate::recording_state::DisplayFrame;
use crate::selection_ui::SelectionState;
use crate::theme;
use crate::update_state::{InstallContext, UpdateRow};

/// Counter behind every result window, so an async reply from a closed clip
/// cannot touch a later window that reused its `WindowId`.
static CLIP_GENERATION: AtomicU64 = AtomicU64::new(0);

/// Whether a window counts toward the Dock icon.
///
/// The selection overlay and the recording panel are not document windows, so
/// neither shows the Dock icon on its own.
pub fn counts_for_dock(content: &WindowContent) -> bool {
    !matches!(
        content,
        WindowContent::Selection(_) | WindowContent::RecordingPanel(_)
    )
}

/// Whether a window keeps a verified update waiting.
///
/// The recording panel does not count: the recording itself holds the update
/// back until its result window opens or the flow returns to idle.
pub fn counts_for_update(content: &WindowContent) -> bool {
    !matches!(content, WindowContent::RecordingPanel(_))
}

/// Count what closing would lose, ignoring the recording panel.
///
/// The recording panel does not count: the recording itself holds the update
/// back until its result window opens or the flow returns to idle.
fn summarize_contents<'a>(contents: impl Iterator<Item = &'a WindowContent>) -> InstallContext {
    let mut context = InstallContext::default();
    for content in contents {
        match content {
            WindowContent::Editor(_) => context.editors += 1,
            WindowContent::Clip(_) => context.clips += 1,
            WindowContent::Preferences(state) => {
                context.preferences_unsaved |= state.has_unsaved_changes();
            }
            WindowContent::RecordingPanel(_) => {}
            _ => context.other_windows += 1,
        }
    }
    context
}

/// Show shortcut conflicts in the Preferences window.
pub fn apply_hotkey_warnings(content: &mut WindowContent, warnings: Vec<String>) {
    if let WindowContent::Preferences(state) = content {
        state.as_mut().set_hotkey_warnings(warnings);
    }
}

fn editor_document_on_close(
    mut state: EditorState,
    ctx: &egui::Context,
    take_pending_input: impl FnOnce() -> Option<egui::RawInput>,
    scale_factor: f32,
    destination: UploadDestination,
) -> (ImageDocument, ToolDefaults, Option<egui::PlatformOutput>) {
    let platform_output = if matches!(state.active_draft, Some(ActiveDraft::Text(_)))
        && let Some(input) = take_pending_input()
    {
        // Consume input through the real text edit. The window is closing, so
        // there is no frame to present or UI action to dispatch.
        let output = ctx.run(input, |ctx| {
            draw_editor_ui(
                ctx,
                &mut state,
                &EditorTextures::placeholder(egui::TextureId::Managed(0)),
                scale_factor,
                destination,
            );
        });
        Some(output.platform_output)
    } else {
        None
    };
    let changes = state.take_tool_default_changes();
    (state.into_reopen_document(), changes, platform_output)
}

/// Window calls needed to show a window in front and paint it.
pub(crate) trait WindowPresentation {
    fn set_minimized(&self, minimized: bool);
    fn focus_window(&self);
    fn request_redraw(&self);
}

impl WindowPresentation for Window {
    fn set_minimized(&self, minimized: bool) {
        Window::set_minimized(self, minimized);
    }

    fn focus_window(&self) {
        Window::focus_window(self);
    }

    fn request_redraw(&self) {
        Window::request_redraw(self);
    }
}

/// Restore, focus, and schedule a redraw for a window.
pub(crate) fn present_window(window: &impl WindowPresentation) {
    window.set_minimized(false);
    window.focus_window();
    window.request_redraw();
}

/// Logical rectangle covered by one monitor.
fn screen_rect(monitor: &MonitorHandle) -> ScreenRect {
    let position = monitor.position();
    let size = monitor.size();
    let frame = editor_frame_from_physical(
        [position.x, position.y],
        [size.width, size.height],
        monitor.scale_factor() as f32,
    );

    ScreenRect {
        x: frame.x,
        y: frame.y,
        width: frame.width,
        height: frame.height,
    }
}

/// Frame in AppKit points of the recording panel centred on a display.
///
/// `display` is the recorded display's AppKit frame and `size` the panel size,
/// both in points. The recorded display is sampled once when the recording
/// starts, so placing the panel never searches the screens again.
pub fn recording_panel_frame(display: [f64; 4], size: [f64; 2]) -> [f64; 4] {
    let [x, y, width, height] = display;
    [
        x + (width - size[0]) / 2.0,
        y + (height - size[1]) / 2.0,
        size[0],
        size[1],
    ]
}

/// Current frame of a window, when the platform reports one.
pub(super) fn editor_frame(window: &Window) -> Option<EditorWindowFrame> {
    let outer = window.outer_position().ok()?;
    let inner = window.inner_size();

    Some(editor_frame_from_physical(
        [outer.x, outer.y],
        [inner.width, inner.height],
        window.scale_factor() as f32,
    ))
}

/// Whether a window's current frame may replace the remembered editor frame.
///
/// A fullscreen window covers the screen and a minimized one has no meaningful
/// frame, so neither may become the frame the next editor restores.
pub(super) fn records_current_frame(window: &Window) -> bool {
    window.fullscreen().is_none() && window.is_minimized() != Some(true)
}

/// Remembers whether the Dock icon is shown, so the activation policy
/// changes only when the first window opens or the last one closes.
#[derive(Debug, Default)]
pub struct DockIconTracker {
    visible: bool,
}

impl DockIconTracker {
    /// Record the current window count and return the new visibility
    /// only when it changed.
    pub fn update(&mut self, window_count: usize) -> Option<bool> {
        let wanted = window_count > 0;
        if wanted == self.visible {
            None
        } else {
            self.visible = wanted;
            Some(wanted)
        }
    }
}

impl WindowHost {
    /// Seed or replace the frame the next editor window restores.
    pub fn set_editor_window_frame(&mut self, frame: Option<EditorWindowFrame>) {
        self.editor_window = frame;
    }

    /// Frame the next editor window restores, if one was recorded.
    pub fn editor_window_frame(&self) -> Option<EditorWindowFrame> {
        self.editor_window
    }

    /// Change the session upload destination and repaint every open editor.
    #[cfg(feature = "gdrive")]
    pub fn set_upload_destination(&mut self, destination: UploadDestination) {
        if self.upload_destination == destination {
            return;
        }
        self.upload_destination = destination;

        for managed in self.windows.values() {
            if matches!(managed.content, WindowContent::Editor(_)) {
                managed.window.request_redraw();
            }
        }
    }

    /// Store the Theme setting and apply it to every open window.
    pub fn set_theme(&mut self, setting: ThemeSetting) {
        self.theme = setting;
        let requested = requested_winit_theme(setting);

        for managed in self.windows.values_mut() {
            theme::apply(&managed.egui_ctx, setting);
            managed.window.set_theme(requested);
            if matches!(
                &managed.content,
                WindowContent::Editor(_)
                    | WindowContent::Preferences(_)
                    | WindowContent::Onboarding(_)
                    | WindowContent::Clip(_)
            ) {
                crate::macos::align_traffic_lights(managed.window.as_ref());
            }
            managed.egui_state.egui_input_mut().system_theme =
                managed.window.theme().map(to_egui_theme);
            managed.window.request_redraw();
        }
    }

    /// Open the document in an editor and return it with any setup error.
    pub fn open_editor(
        &mut self,
        event_loop: &ActiveEventLoop,
        document: ImageDocument,
        defaults: ToolDefaults,
        #[cfg(feature = "gdrive")] gdrive_public_default: bool,
    ) -> Result<WindowId, (String, Box<ImageDocument>)> {
        let screens: Vec<ScreenRect> = event_loop
            .available_monitors()
            .map(|monitor| screen_rect(&monitor))
            .collect();
        let primary = event_loop
            .primary_monitor()
            .map(|monitor| screen_rect(&monitor));
        let occupied: Vec<EditorWindowFrame> = self
            .windows
            .values()
            .filter(|managed| matches!(&managed.content, WindowContent::Editor(_)))
            .filter_map(|managed| editor_frame(managed.window.as_ref()))
            .collect();
        let frame = place_editor_window(self.editor_window, &screens, primary, &occupied);

        let attributes = Window::default_attributes()
            .with_title("minisnap")
            .with_inner_size(winit::dpi::LogicalSize::new(frame.width, frame.height))
            .with_position(LogicalPosition::new(frame.x, frame.y))
            .with_min_inner_size(winit::dpi::LogicalSize::new(
                MIN_WINDOW_WIDTH,
                MIN_WINDOW_HEIGHT,
            ));
        let prepared = create_titlebar_window(event_loop, attributes).and_then(|window| {
            self.open_egui_window(event_loop, &window, false)
                .map(|resources| (window, resources))
        });
        let (window, resources) = match prepared {
            Ok(prepared) => prepared,
            Err(error) => return Err((error, Box::new(document))),
        };

        let window_id = window.id();
        let state = EditorState::new(document, defaults);
        #[cfg(feature = "gdrive")]
        let state = state.with_gdrive_public_link(gdrive_public_default);
        self.windows.insert(
            window_id,
            ManagedWindow::new(
                Arc::clone(&window),
                WindowContent::Editor(Box::new(state)),
                resources,
            ),
        );
        self.editor_window = Some(frame);
        present_window(window.as_ref());

        Ok(window_id)
    }

    /// Focus the open Preferences window if it still exists.
    pub fn focus_preferences(&mut self) -> Option<WindowId> {
        let existing = self.prefs_window_id?;
        match self.windows.get(&existing) {
            Some(managed) => {
                present_window(managed.window.as_ref());
                Some(existing)
            }
            None => {
                self.prefs_window_id = None;
                None
            }
        }
    }

    /// Show the Preferences window, reusing the open one when present.
    pub fn open_preferences(
        &mut self,
        event_loop: &ActiveEventLoop,
        state: PrefsState,
    ) -> Result<WindowId, String> {
        if let Some(existing) = self.focus_preferences() {
            return Ok(existing);
        }

        let attributes = Window::default_attributes()
            .with_title("Preferences")
            .with_inner_size(winit::dpi::LogicalSize::new(
                PREFERENCES_SIZE[0],
                PREFERENCES_SIZE[1],
            ));
        let window = create_titlebar_window(event_loop, attributes)?;

        let resources = self.open_egui_window(event_loop, &window, false)?;
        let window_id = window.id();
        self.windows.insert(
            window_id,
            ManagedWindow::new(
                Arc::clone(&window),
                WindowContent::Preferences(Box::new(state)),
                resources,
            ),
        );
        self.prefs_window_id = Some(window_id);
        present_window(window.as_ref());

        Ok(window_id)
    }

    /// Show the Screen Recording onboarding window, centred on the main screen.
    pub fn open_onboarding(
        &mut self,
        event_loop: &ActiveEventLoop,
        state: OnboardingWindowState,
    ) -> Result<WindowId, String> {
        let mut attributes = Window::default_attributes()
            .with_title(ONBOARDING_TITLE)
            .with_inner_size(winit::dpi::LogicalSize::new(
                ONBOARDING_SIZE[0],
                ONBOARDING_SIZE[1],
            ))
            .with_resizable(false);
        if let Some(monitor) = event_loop.primary_monitor() {
            let screen = screen_rect(&monitor);
            let x = screen.x + (screen.width - ONBOARDING_SIZE[0]) / 2.0;
            let y = screen.y + (screen.height - ONBOARDING_SIZE[1]) / 2.0;
            attributes = attributes.with_position(LogicalPosition::new(x, y));
        }
        let window = create_titlebar_window(event_loop, attributes)?;

        let resources = self.open_egui_window(event_loop, &window, false)?;
        let window_id = window.id();
        self.windows.insert(
            window_id,
            ManagedWindow::new(
                Arc::clone(&window),
                WindowContent::Onboarding(state),
                resources,
            ),
        );
        present_window(window.as_ref());

        Ok(window_id)
    }

    /// Editable state of one onboarding window.
    pub fn onboarding_state_mut(
        &mut self,
        window_id: WindowId,
    ) -> Option<&mut OnboardingWindowState> {
        match self
            .windows
            .get_mut(&window_id)
            .map(|managed| &mut managed.content)
        {
            Some(WindowContent::Onboarding(state)) => Some(state),
            _ => None,
        }
    }

    /// Id of the open onboarding window, when one exists.
    pub fn onboarding_window_id(&self) -> Option<WindowId> {
        self.windows.iter().find_map(|(id, managed)| {
            matches!(&managed.content, WindowContent::Onboarding(_)).then_some(*id)
        })
    }

    /// Schedule a repaint of one onboarding window.
    pub fn request_onboarding_redraw(&self, window_id: WindowId) {
        if let Some(managed) = self.windows.get(&window_id) {
            managed.window.request_redraw();
        }
    }

    /// Bring the onboarding window to the front if it still shows onboarding.
    pub fn focus_onboarding(&mut self, window_id: WindowId) {
        if let Some(managed) = self.windows.get(&window_id)
            && matches!(&managed.content, WindowContent::Onboarding(_))
        {
            present_window(managed.window.as_ref());
        }
    }

    /// Update the shortcut an open onboarding window shows.
    pub fn set_onboarding_capture_area(&mut self, capture_area: &str) {
        for managed in self.windows.values_mut() {
            if let WindowContent::Onboarding(state) = &mut managed.content {
                state.capture_area = capture_area.to_string();
                managed.window.request_redraw();
            }
        }
    }

    /// Show the modal host key prompt and keep the upload paused until it closes.
    pub fn open_host_key_prompt(
        &mut self,
        event_loop: &ActiveEventLoop,
        status: HostKeyStatus,
        reply: tokio::sync::oneshot::Sender<HostKeyDecision>,
    ) -> Result<WindowId, String> {
        let attributes = Window::default_attributes()
            .with_title("Server Host Key")
            .with_inner_size(winit::dpi::LogicalSize::new(
                HOST_KEY_DIALOG_SIZE[0],
                HOST_KEY_DIALOG_SIZE[1],
            ));
        let window = Arc::new(
            event_loop
                .create_window(attributes)
                .map_err(|err| err.to_string())?,
        );

        let resources = self.open_egui_window(event_loop, &window, false)?;
        let window_id = window.id();
        self.windows.insert(
            window_id,
            ManagedWindow::new(
                Arc::clone(&window),
                WindowContent::HostKeyPrompt(HostKeyPromptState::new(status, reply)),
                resources,
            ),
        );
        present_window(window.as_ref());

        Ok(window_id)
    }

    /// Open the transparent overlay that selects a recording area.
    ///
    /// The display is the one sampled when the request started, so the overlay
    /// and the panel of the same recording can never land on different screens.
    pub fn open_selection(
        &mut self,
        event_loop: &ActiveEventLoop,
        display: DisplayFrame,
        pointer: Option<[f64; 2]>,
    ) -> Result<WindowId, String> {
        let attributes = Window::default_attributes()
            .with_title("minisnap")
            .with_decorations(false)
            .with_resizable(false)
            .with_transparent(true)
            .with_accepts_first_mouse(true)
            .with_active(false)
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_inner_size(LogicalSize::new(display.appkit[2], display.appkit[3]))
            .with_position(LogicalPosition::new(
                f64::from(display.capture.x),
                f64::from(display.capture.y),
            ));
        let window = Arc::new(
            event_loop
                .create_window(attributes)
                .map_err(|err| err.to_string())?,
        );
        crate::macos::place_selection_window(window.as_ref(), display.appkit)?;

        let state = SelectionState::new(display.capture, pointer);
        window.set_cursor_visible(!state.pointer_in_display());

        let resources = self.open_egui_window(event_loop, &window, true)?;
        let window_id = window.id();
        self.windows.insert(
            window_id,
            ManagedWindow::new(
                Arc::clone(&window),
                WindowContent::Selection(Box::new(state)),
                resources,
            ),
        );
        window.request_redraw();

        Ok(window_id)
    }

    /// Open the floating panel that shows a running recording.
    ///
    /// The panel is borderless and transparent, sits above normal windows, and
    /// is excluded from screen capture. It opens centred on the recorded
    /// display.
    pub fn open_recording_panel(
        &mut self,
        event_loop: &ActiveEventLoop,
        display: DisplayFrame,
    ) -> Result<WindowId, String> {
        let size = [
            f64::from(RECORDING_PANEL_SIZE[0]),
            f64::from(RECORDING_PANEL_SIZE[1]),
        ];
        let frame = recording_panel_frame(display.appkit, size);

        let attributes = Window::default_attributes()
            .with_title("minisnap")
            .with_decorations(false)
            .with_resizable(false)
            .with_transparent(true)
            .with_accepts_first_mouse(true)
            .with_active(false)
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_inner_size(LogicalSize::new(
                RECORDING_PANEL_SIZE[0],
                RECORDING_PANEL_SIZE[1],
            ))
            .with_position(LogicalPosition::new(
                f64::from(display.capture.x),
                f64::from(display.capture.y),
            ));
        let window = Arc::new(
            event_loop
                .create_window(attributes)
                .map_err(|err| err.to_string())?,
        );
        crate::macos::place_recording_panel(window.as_ref(), frame)?;

        let resources = self.open_egui_window(event_loop, &window, true)?;
        let window_id = window.id();
        self.windows.insert(
            window_id,
            ManagedWindow::new(
                Arc::clone(&window),
                WindowContent::RecordingPanel(Box::new(PanelState::new(std::time::Instant::now()))),
                resources,
            ),
        );
        window.request_redraw();

        Ok(window_id)
    }

    /// Open a result window for a finished recording.
    pub fn open_clip(
        &mut self,
        event_loop: &ActiveEventLoop,
        recording: Arc<TempFileGuard>,
        settings: RecordingExport,
    ) -> Result<WindowId, String> {
        let screen = event_loop
            .primary_monitor()
            .map(|monitor| screen_rect(&monitor))
            .unwrap_or(crate::editor_window::ScreenRect {
                x: 0.0,
                y: 0.0,
                width: crate::editor_window::FALLBACK_SCREEN_SIZE[0],
                height: crate::editor_window::FALLBACK_SCREEN_SIZE[1],
            });
        let frame =
            crate::editor_window::centred_frame(CLIP_WINDOW_WIDTH, CLIP_WINDOW_HEIGHT, screen);

        let attributes = Window::default_attributes()
            .with_title("minisnap")
            .with_inner_size(LogicalSize::new(frame.width, frame.height))
            .with_position(LogicalPosition::new(frame.x, frame.y))
            .with_min_inner_size(LogicalSize::new(CLIP_MIN_WIDTH, CLIP_MIN_HEIGHT));
        let window = create_titlebar_window(event_loop, attributes)?;
        let resources = self.open_egui_window(event_loop, &window, false)?;

        let window_id = window.id();
        let generation = CLIP_GENERATION
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_add(1);
        let mut managed = ManagedWindow::new(
            Arc::clone(&window),
            WindowContent::Clip(Box::new(ClipState::new(settings))),
            resources,
        );
        managed.clip_media = Some(ClipMedia {
            generation,
            _source: recording,
            playback: None,
            thumbnails: Vec::new(),
            video: None,
            export: None,
            failed_upload: None,
        });
        self.windows.insert(window_id, managed);
        present_window(window.as_ref());

        Ok(window_id)
    }

    pub(super) fn update_content(
        &mut self,
        window_id: WindowId,
        update: impl FnOnce(&mut WindowContent),
    ) {
        if let Some(managed) = self.windows.get_mut(&window_id) {
            update(&mut managed.content);
            managed.window.request_redraw();
        }
    }

    /// Show an inline message about work that is not an upload in one editor window.
    ///
    /// Returns whether an editor window took the message.
    pub fn set_status(&mut self, window_id: WindowId, message: String, is_error: bool) -> bool {
        let Some(managed) = self.windows.get_mut(&window_id) else {
            return false;
        };
        let WindowContent::Editor(state) = &mut managed.content else {
            return false;
        };
        state.set_status(message, is_error);
        managed.window.request_redraw();
        true
    }

    /// Collect the style changes from this editor, if it is open.
    pub(crate) fn take_tool_default_changes(&mut self, window_id: WindowId) -> ToolDefaults {
        match self
            .windows
            .get_mut(&window_id)
            .map(|window| &mut window.content)
        {
            Some(WindowContent::Editor(state)) => state.take_tool_default_changes(),
            _ => ToolDefaults::default(),
        }
    }

    /// Editable state of the open Preferences window.
    pub fn prefs_state_mut(&mut self) -> Option<&mut PrefsState> {
        let window_id = self.prefs_window_id?;
        match self
            .windows
            .get_mut(&window_id)
            .map(|managed| &mut managed.content)
        {
            Some(WindowContent::Preferences(state)) => Some(state.as_mut()),
            _ => None,
        }
    }

    /// Schedule a repaint of the Preferences window.
    pub fn request_prefs_redraw(&self) {
        if let Some(window_id) = self.prefs_window_id
            && let Some(managed) = self.windows.get(&window_id)
        {
            managed.window.request_redraw();
        }
    }

    /// Show the current update state in the Preferences window.
    pub fn set_update_row(&mut self, row: UpdateRow) {
        let changed = match self.prefs_state_mut() {
            Some(state) => state.set_update_row(row),
            None => false,
        };
        if changed {
            self.request_prefs_redraw();
        }
    }

    /// Show shortcut conflicts in the Preferences window.
    pub fn update_hotkey_warnings(&mut self, warnings: Vec<String>) {
        if let Some(window_id) = self.prefs_window_id {
            self.update_content(window_id, |content| {
                apply_hotkey_warnings(content, warnings);
            });
        }
    }

    /// Ask one open window to redraw once.
    pub fn request_window_redraw(&self, window_id: WindowId) {
        if let Some(managed) = self.windows.get(&window_id) {
            managed.window.request_redraw();
        }
    }

    /// Request redraws for the windows whose scheduled frame is due.
    ///
    /// Returns the earliest remaining deadline so the event loop can wait until
    /// it, or `None` when no window has a pending frame.
    pub fn request_due_repaints(&mut self, now: std::time::Instant) -> Option<std::time::Instant> {
        let mut earliest: Option<std::time::Instant> = None;

        for managed in self.windows.values_mut() {
            let mut due = false;
            for deadline in [&mut managed.next_repaint_at, &mut managed.next_video_at] {
                match *deadline {
                    Some(at) if at <= now => {
                        *deadline = None;
                        due = true;
                    }
                    Some(at) => {
                        earliest = Some(match earliest {
                            Some(current) => current.min(at),
                            None => at,
                        });
                    }
                    None => {}
                }
            }
            if due {
                managed.window.request_redraw();
            }
        }

        earliest
    }

    /// Remove a window and return its document and style changes if it was an editor.
    pub fn close_window(&mut self, window_id: WindowId) -> Option<(ImageDocument, ToolDefaults)> {
        let removed = self.windows.remove(&window_id);
        let closed = removed.is_some();
        // The rest of the window, its layer included, drops when the closure
        // returns, before the poll below.
        let document = removed.and_then(|mut managed| {
            if let Some(media) = managed.clip_media.take()
                && let Some(video) = media.video
            {
                managed.renderer.free_texture(&video.id);
                video.texture.destroy();
            }
            match managed.content {
                WindowContent::Editor(state) => {
                    let (document, changes, output) = editor_document_on_close(
                        *state,
                        &managed.egui_ctx,
                        || {
                            (!managed.egui_state.egui_input().events.is_empty())
                                .then(|| managed.egui_state.take_egui_input(&managed.window))
                        },
                        managed.window.scale_factor() as f32,
                        self.upload_destination,
                    );
                    if let Some(output) = output {
                        managed
                            .egui_state
                            .handle_platform_output(&managed.window, output);
                    }
                    Some((document, changes))
                }
                _ => None,
            }
        });
        if closed && let Some(gpu) = &self.gpu {
            // Release drawable textures held by completed GPU submissions.
            let _ = gpu.device.poll(wgpu::Maintain::Poll);
        }
        if self.prefs_window_id == Some(window_id) {
            self.prefs_window_id = None;
        }
        document
    }

    pub fn is_empty(&self) -> bool {
        self.windows.is_empty()
    }

    pub fn window_count(&self) -> usize {
        self.windows.len()
    }

    /// Identities of every open window.
    pub fn window_ids(&self) -> Vec<WindowId> {
        self.windows.keys().copied().collect()
    }

    /// Whether the host still owns this window.
    pub fn has_window(&self, window_id: WindowId) -> bool {
        self.windows.contains_key(&window_id)
    }

    /// Whether this window shows the Server Host Key prompt.
    pub fn is_host_key_prompt(&self, window_id: WindowId) -> bool {
        self.windows
            .get(&window_id)
            .is_some_and(|managed| matches!(&managed.content, WindowContent::HostKeyPrompt(_)))
    }

    /// What closing every window for an install would lose.
    pub fn update_window_summary(&self) -> InstallContext {
        summarize_contents(self.windows.values().map(|managed| &managed.content))
    }

    /// Number of windows that should put the app in the Dock.
    pub fn dock_window_count(&self) -> usize {
        self.windows
            .values()
            .filter(|managed| counts_for_dock(&managed.content))
            .count()
    }

    /// Number of windows that keep a verified update waiting.
    pub fn update_window_count(&self) -> usize {
        self.windows
            .values()
            .filter(|managed| counts_for_update(&managed.content))
            .count()
    }
}

#[cfg(test)]
#[path = "windows_tests.rs"]
mod tests;
