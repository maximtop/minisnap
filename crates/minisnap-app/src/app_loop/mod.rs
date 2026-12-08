mod clip;
mod dispatch;
mod onboarding;
mod prefs;
mod recording;
mod update;
mod upload;
mod windows;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use global_hotkey::{GlobalHotKeyEvent, HotKeyState};
use minisnap_core::capture::{CaptureBackend, MacOsCaptureBackend, TempFileGuard};
use minisnap_core::clipboard::{ArboardClipboard, ClipboardBackend};
use minisnap_core::config::{
    AppConfig, KeychainSecretStore, OnboardingStage, SecretStore, ToolDefaults,
    default_config_path, session_upload_destination,
};
use minisnap_core::media::export::MacOsVideoExporter;
use minisnap_core::media::{MacOsThumbnailer, Thumbnailer, VideoExporter};
use minisnap_core::notify::{
    MacOsNotifier, NotificationDelegate, Notifier, UserNotificationsNotifier,
    install_notification_delegate,
};
use minisnap_core::recording::{MacOsRecordingBackend, RecordingBackend};
use minisnap_core::update::app_bundle::app_bundle_root;
use minisnap_core::update::install::{RelaunchLauncher, SystemRelaunchLauncher};
use minisnap_core::update::version::AppVersion;
use objc2::rc::Retained;
use tray_icon::menu::{Menu, MenuEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
use winit::window::WindowId;

use crate::clip_state::ClipJobId;
use crate::editor_state::LastImage;
#[cfg(doc)]
use crate::editor_state::UploadId;
use crate::events::{AppEvent, CaptureKind};
use crate::macos::{
    self, HotkeyBindings, HotkeyRegistry, MenuIds, SharedHotkeyBindings, TrayController,
};
use crate::onboarding_state::{self, LaunchDecision};
use crate::recording_state::{RecordingEvent, RecordingSessionId, RecordingState};
use crate::runtime::{
    self, AsyncRuntime, CopyOrder, CopySequence, ExportControl, RecordingControl, SaveQueue,
};
use crate::update_state::{BusyWork, UpdateState};
use crate::window_host::{DockIconTracker, WindowHost};

use clip::delete_temp_files;

fn empty_hotkey_bindings() -> HotkeyBindings {
    HotkeyBindings {
        capture_area_id: 0,
        capture_fullscreen_id: 0,
        record_area_id: 0,
        record_fullscreen_id: 0,
        warnings: Vec::new(),
    }
}

/// Whether minisnap is handing off to a detached helper.
fn handing_off(helper_starting: bool, relaunch_in_flight: bool, installing: bool) -> bool {
    helper_starting || relaunch_in_flight || installing
}

/// Pick the notifier of this process and install its delegate.
///
/// Only a bundled process may touch the notification center: without a bundle
/// proxy it raises, so `cargo run` and tests keep `osascript`. Runs on the main
/// thread before the event loop starts, which is where the delegate belongs.
fn notification_setup() -> (Arc<dyn Notifier>, Option<Retained<NotificationDelegate>>) {
    let bundled = std::env::current_exe()
        .ok()
        .as_deref()
        .and_then(app_bundle_root)
        .is_some();

    if bundled {
        (
            Arc::new(UserNotificationsNotifier::new()),
            Some(install_notification_delegate()),
        )
    } else {
        (Arc::new(MacOsNotifier::new()), None)
    }
}

/// Accessory application state driven by the winit event loop.
pub struct AppState {
    proxy: EventLoopProxy<AppEvent>,
    window_host: WindowHost,
    last_image: LastImage,
    dock_icon: DockIconTracker,
    _tray: Option<TrayController>,
    _app_menu: Option<Menu>,
    _hotkeys: Option<HotkeyRegistry>,
    capture: Arc<dyn CaptureBackend>,
    clipboard: Arc<dyn ClipboardBackend>,
    notifier: Arc<dyn Notifier>,
    /// Delegate that keeps notifications visible while minisnap is frontmost.
    /// The center holds it weakly, so this field owns it for the process.
    _notification_delegate: Option<Retained<NotificationDelegate>>,
    config: AppConfig,
    last_saved_tool_defaults: ToolDefaults,
    config_path: PathBuf,
    config_load_error: Option<String>,
    secrets: Arc<dyn SecretStore>,
    async_rt: AsyncRuntime,
    save_queue: SaveQueue,
    hotkey_bindings: SharedHotkeyBindings,
    initialized: bool,
    /// Captures, clipboard reads, recordings, exports, and uploads that must
    /// finish before install.
    busy: BusyWork,
    /// Next number a copy request takes at the pasteboard.
    copy_sequence: CopySequence,
    /// Turn order every copy worker shares.
    copy_order: Arc<CopyOrder>,
    /// Where the recording flow stands.
    recording_state: RecordingState,
    /// Counter behind every [`RecordingSessionId`] this process hands out.
    recording_counter: u64,
    /// Worker of the running recording, when one runs.
    recording: Option<RecordingControl>,
    /// Overlay window of the area selection, while it is open.
    selection_window: Option<WindowId>,
    /// Floating panel of the running recording, while it is open.
    recording_panel: Option<WindowId>,
    /// Movie a settled recording worker left for its result window.
    pending_recording: Option<(RecordingSessionId, Arc<TempFileGuard>)>,
    /// Backend that starts `screencapture` recordings.
    recording_backend: Arc<dyn RecordingBackend>,
    /// Generator of result window thumbnail strips.
    thumbnailer: Arc<dyn Thumbnailer>,
    /// Exporter of trimmed recordings.
    exporter: Arc<dyn VideoExporter>,
    /// Counter behind every [`ClipJobId`] this process hands out.
    last_clip_job_id: u64,
    /// Export workers still running or waiting to be reaped.
    exports: HashMap<ClipJobId, ExportControl>,
    /// Counter behind every [`UploadId`] this process hands out.
    last_upload_id: u64,
    /// Update discovery, check, and install state.
    update: UpdateState,
    /// Version the app was relaunched from after an update.
    updated_from: Option<AppVersion>,
    /// Onboarding window the app still has to act on after startup.
    pending_onboarding: Option<LaunchDecision>,
    /// Whether the relaunch helper is starting and new work must wait.
    relaunch_in_flight: bool,
    /// Launcher for the detached helper that reopens minisnap.
    relaunch_launcher: Arc<dyn RelaunchLauncher>,
    /// Whether the user asked the app to quit.
    quitting: bool,
    /// Whether the recording flow already received its Quit event.
    quit_handled: bool,
    /// Save destinations reserved by a result window before its export runs.
    reserved_clip_saves: HashMap<WindowId, PathBuf>,
    /// Temporary recordings and exports the session created.
    clip_temp_files: HashSet<PathBuf>,
}

impl AppState {
    fn new(
        proxy: EventLoopProxy<AppEvent>,
        updated_from: Option<AppVersion>,
    ) -> Result<Self, String> {
        let config_path = default_config_path();
        let (config, config_load_error) = match AppConfig::load(&config_path) {
            Ok(config) => (config, None),
            Err(err) => {
                tracing::error!(error = %err, "the configuration could not be read; using defaults");
                (AppConfig::default(), Some(err.to_string()))
            }
        };

        let mut window_host = WindowHost::new(session_upload_destination(config.default_upload));
        window_host.set_theme(config.theme);
        window_host.set_editor_window_frame(config.editor_window);
        let (notifier, notification_delegate) = notification_setup();
        let save_sender: Arc<dyn runtime::EventSender> = Arc::new(proxy.clone());
        let save_queue = SaveQueue::new(save_sender, Arc::clone(&notifier))?;
        let capture: Arc<dyn CaptureBackend> = Arc::new(MacOsCaptureBackend::new());
        let granted =
            config.onboarding_stage != OnboardingStage::Completed && capture.has_permission();
        let pending_onboarding = Some(onboarding_state::launch_decision(
            config.onboarding_stage,
            granted,
        ));

        let state = Self {
            proxy,
            window_host,
            last_image: LastImage::default(),
            dock_icon: DockIconTracker::default(),
            _tray: None,
            _app_menu: None,
            _hotkeys: None,
            capture,
            clipboard: Arc::new(ArboardClipboard::new()),
            notifier,
            _notification_delegate: notification_delegate,
            last_saved_tool_defaults: config.tool_defaults,
            config,
            config_path,
            config_load_error,
            secrets: Arc::new(KeychainSecretStore::new()),
            async_rt: AsyncRuntime::new()?,
            save_queue,
            hotkey_bindings: Arc::new(Mutex::new(empty_hotkey_bindings())),
            initialized: false,
            busy: BusyWork::default(),
            copy_sequence: CopySequence::FIRST,
            copy_order: Arc::new(CopyOrder::new()),
            recording_state: RecordingState::Idle,
            recording_counter: 0,
            recording: None,
            selection_window: None,
            recording_panel: None,
            pending_recording: None,
            recording_backend: Arc::new(MacOsRecordingBackend::new()),
            thumbnailer: Arc::new(MacOsThumbnailer::new()),
            exporter: Arc::new(MacOsVideoExporter::new()),
            last_clip_job_id: 0,
            exports: HashMap::new(),
            last_upload_id: 0,
            update: UpdateState::default(),
            updated_from,
            pending_onboarding,
            relaunch_in_flight: false,
            relaunch_launcher: Arc::new(SystemRelaunchLauncher),
            quitting: false,
            quit_handled: false,
            reserved_clip_saves: HashMap::new(),
            clip_temp_files: HashSet::new(),
        };

        runtime::spawn_update_init(state.proxy.clone());

        Ok(state)
    }

    /// Install the application menu, the menu bar icon, hotkeys, and their
    /// bridge threads exactly once.
    fn ensure_initialized(&mut self) {
        if self.initialized {
            return;
        }
        self.initialized = true;

        if let Some(error) = &self.config_load_error {
            self.notifier.send(
                runtime::NOTIFICATION_TITLE,
                &format!("config.toml could not be read; using defaults: {error}"),
            );
        }

        let ids = MenuIds::standard();
        let bridge_ids = ids.clone();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            while let Ok(event) = MenuEvent::receiver().recv() {
                if let Some(action) = bridge_ids.action_for(&event.id) {
                    let _ = proxy.send_event(AppEvent::Menu(action));
                }
            }
        });

        match macos::create_application_menu(&ids) {
            Ok(menu) => {
                menu.init_for_nsapp();
                self._app_menu = Some(menu);
            }
            Err(err) => tracing::error!(error = %err, "the application menu was not created"),
        }

        match macos::create_tray_icon(&self.config.hotkeys, &ids) {
            Ok(tray) => self._tray = Some(tray),
            Err(err) => tracing::error!(error = %err, "the menu bar icon was not created"),
        }
        self.sync_open_last_image_item();

        match macos::register_hotkeys(&self.config.hotkeys) {
            Ok(registry) => {
                self.store_hotkey_bindings(&registry.bindings);
                self.spawn_hotkey_listener();
                self._hotkeys = Some(registry);
            }
            Err(err) => tracing::error!(error = %err, "the global hotkeys were not registered"),
        }
    }

    fn store_hotkey_bindings(&self, bindings: &HotkeyBindings) {
        let mut guard = self
            .hotkey_bindings
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = bindings.clone();
    }

    fn spawn_hotkey_listener(&self) {
        let bindings = Arc::clone(&self.hotkey_bindings);
        let proxy = self.proxy.clone();

        std::thread::spawn(move || {
            {
                let guard = bindings
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                for warning in &guard.warnings {
                    tracing::warn!("{warning}");
                }
            }

            while let Ok(event) = GlobalHotKeyEvent::receiver().recv() {
                if event.state != HotKeyState::Pressed {
                    continue;
                }

                let kind = {
                    let guard = bindings
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    guard.kind_for(event.id)
                };

                if let Some(kind) = kind {
                    let _ = proxy.send_event(AppEvent::Hotkey(kind));
                }
            }
        });
    }

    /// Whether minisnap is handing off to a detached helper.
    fn is_handing_off(&self) -> bool {
        handing_off(
            self.update.helper_starting,
            self.relaunch_in_flight,
            self.update.installing,
        )
    }

    fn request_capture(&mut self, kind: CaptureKind) {
        if self.is_handing_off() {
            tracing::debug!("the capture is deferred while the app hands off");
            return;
        }
        if self.busy.has_capture() {
            tracing::debug!("a capture is already running");
            return;
        }
        self.busy.start_capture();

        runtime::spawn_capture(
            kind,
            self.capture.clone(),
            self.notifier.clone(),
            self.proxy.clone(),
        );
    }

    /// Mark the app as quitting and stop a running recording.
    ///
    /// The tray item and the application menu both reach this, so a quit from
    /// either path stops the recording and never starts an update helper.
    fn begin_quit(&mut self, event_loop: &ActiveEventLoop) {
        if self.quit_handled {
            return;
        }
        self.quitting = true;
        self.quit_handled = true;
        self.handle_recording_event(event_loop, RecordingEvent::Quit);
    }

    /// Delete every temporary recording and export the app still knows.
    ///
    /// Quit through the application menu exits without dropping `AppState`, so
    /// the guards in the result windows cannot delete their files.
    fn delete_known_temp_files(&mut self) {
        let mut paths = self.window_host.clip_temp_paths();
        if let Some(recording) = self.recording.take() {
            paths.push(recording.output_path().to_path_buf());
        }
        for (_, control) in self.exports.drain() {
            paths.push(control.output_path().to_path_buf());
        }
        if let Some((_, guard)) = &self.pending_recording {
            paths.push(guard.path().to_path_buf());
        }
        self.pending_recording = None;
        paths.extend(self.clip_temp_files.drain());

        delete_temp_files(paths);
    }

    /// Cancel and reap every recording and export worker before the event loop exits.
    fn stop_workers_on_exit(&mut self) {
        if let Some(control) = self.recording.as_mut() {
            control.request_stop();
        }
        for control in self.exports.values() {
            control.cancel();
        }

        let deadline = Instant::now() + runtime::RECORDING_SHUTDOWN_TIMEOUT;
        if let Some(control) = self.recording.as_mut() {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if !control.wait_for_finish(remaining) {
                tracing::warn!("a recording worker did not finish before the app exited");
            }
        }
        for (job_id, control) in self.exports.iter_mut() {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if !control.wait_for_finish(remaining) {
                tracing::warn!(job_id = ?job_id, "an export worker did not finish before the app exited");
            }
        }
    }
}

/// Start the accessory application event loop.
pub fn run(updated_from: Option<AppVersion>) -> Result<(), String> {
    let mut builder = EventLoop::<AppEvent>::with_user_event();
    builder.with_activation_policy(ActivationPolicy::Accessory);
    builder.with_default_menu(false);
    let event_loop = builder.build().map_err(|err| err.to_string())?;

    let proxy = event_loop.create_proxy();
    let mut app = AppState::new(proxy, updated_from)?;

    event_loop.run_app(&mut app).map_err(|err| err.to_string())
}

#[cfg(test)]
#[path = "app_loop_tests.rs"]
mod tests;
