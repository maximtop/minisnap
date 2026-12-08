use std::path::Path;
use std::process::Command;

use global_hotkey::{GlobalHotKeyManager, hotkey::Code};
use minisnap_core::config::HotkeyConfig;
use minisnap_core::recording::ScreenRect;
use objc2::rc::Retained;
use objc2::{MainThreadMarker, msg_send};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAlertStyle, NSApplication, NSApplicationActivationOptions,
    NSApplicationActivationPolicy, NSEvent, NSRunningApplication, NSScreen, NSStatusWindowLevel,
    NSView, NSWindow, NSWindowButton, NSWindowCollectionBehavior, NSWindowSharingType,
    NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{NSArray, NSBundle, NSPoint, NSRect, NSSize, NSString, NSURL};
use objc2_quartz_core::{CAAutoresizingMask, CAMetalLayer};
use tray_icon::menu::accelerator::{Accelerator, Modifiers};
use tray_icon::menu::{IsMenuItem, Menu, MenuId, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder, TrayIconEvent};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

use crate::events::{MenuAction, ShortcutKind};
use crate::hotkeys::parse_hotkey;
use crate::update_state::update_menu_label;
use crate::{theme, traffic_lights};

/// Deep link that opens the Screen Recording pane of System Settings.
pub const SCREEN_RECORDING_SETTINGS_URL: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture";

/// Accelerator of **Preferences...** in the application menu: ⌘,.
const PREFERENCES_SHORTCUT: (Modifiers, Code) = (Modifiers::SUPER, Code::Comma);

/// Tooltip of the menu bar icon. It names the icon for accessibility
/// clients, since the icon has no visible title.
const TRAY_TOOLTIP: &str = "Minisnap";

/// Stop tray-icon from queueing pointer events that nobody reads.
///
/// Without a handler tray-icon pushes every pointer event over the icon into
/// a process-wide unbounded channel, and the app only drains menu events. The
/// handler goes in before the tray exists: tray-icon keeps it in a
/// `OnceCell`, so this first call wins and every later install is ignored.
fn discard_tray_events() {
    TrayIconEvent::set_event_handler(Some(|_| {}));
}

/// Ask whether to install a verified update and relaunch minisnap now.
///
/// rfd shows an unparented message dialog as a system user notification with
/// the generic caution icon, so this alert is a plain `NSAlert` that carries
/// the running bundle's icon. `offer_install` is false while a recording runs;
/// the alert then explains that the update installs once minisnap is idle and
/// offers only **Later**.
pub fn confirm_install_update(title: &str, body: &str, offer_install: bool) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        tracing::error!("the install alert was not opened on the main thread");
        return false;
    };

    let alert = NSAlert::new(mtm);
    alert.setAlertStyle(NSAlertStyle::Informational);
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(body));
    let later = if offer_install {
        alert.addButtonWithTitle(&NSString::from_str("Install Now"));
        alert.addButtonWithTitle(&NSString::from_str("Later"))
    } else {
        alert.addButtonWithTitle(&NSString::from_str("Later"))
    };
    later.setKeyEquivalent(&NSString::from_str("\u{1b}"));

    let bundle_path = NSBundle::mainBundle().bundlePath();
    let icon = NSWorkspace::sharedWorkspace().iconForFile(&bundle_path);
    // SAFETY: `iconForFile` returns a retained, non-null NSImage, so `setIcon`
    // always receives `Some`. It retains the image for the alert's lifetime,
    // and the alert runs modally on the main thread.
    unsafe { alert.setIcon(Some(&icon)) };

    let response = alert.runModal();
    offer_install && response == NSAlertFirstButtonReturn
}

/// Return the activation policy a visibility needs, or `None` when the app
/// already uses it.
///
/// `setActivationPolicy` returns `false` when the requested policy equals the
/// current one, so comparing first keeps a redundant request from looking
/// like a failure.
fn policy_change(
    visible: bool,
    current: NSApplicationActivationPolicy,
) -> Option<NSApplicationActivationPolicy> {
    let policy = if visible {
        NSApplicationActivationPolicy::Regular
    } else {
        NSApplicationActivationPolicy::Accessory
    };
    (policy != current).then_some(policy)
}

/// Show or hide the Dock icon by switching the activation policy.
///
/// `Regular` puts the app in the Dock and the ⌘Tab switcher; `Accessory`
/// returns it to menu bar only mode. The switch is skipped when the app
/// already uses the wanted policy.
pub fn set_dock_icon_visible(visible: bool) {
    let Some(mtm) = MainThreadMarker::new() else {
        tracing::warn!("activation policy must be set on the main thread");
        return;
    };

    let application = NSApplication::sharedApplication(mtm);
    let Some(policy) = policy_change(visible, application.activationPolicy()) else {
        return;
    };
    if !application.setActivationPolicy(policy) {
        tracing::warn!(visible, "the activation policy was not changed");
    }
}

/// Borrow the view behind a winit window on the main thread.
///
/// Fails off the main thread or when the winit window has no AppKit view.
fn ns_view(window: &Window) -> Result<&NSView, String> {
    if MainThreadMarker::new().is_none() {
        return Err("the window must be used on the main thread".to_string());
    }
    let handle = window
        .window_handle()
        .map_err(|err| format!("the window has no raw window handle: {err}"))?;
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
        return Err("the window is not backed by an AppKit view".to_string());
    };

    // SAFETY: `MainThreadMarker` proved this is the main thread, so AppKit is
    // not changing the window concurrently. The handle borrows `window`, and
    // its `ns_view` stays alive while the window does.
    Ok(unsafe { appkit.ns_view.cast::<NSView>().as_ref() })
}

/// Return the AppKit window that owns a winit window.
fn ns_window(window: &Window) -> Result<Retained<NSWindow>, String> {
    ns_view(window)?
        .window()
        .ok_or_else(|| "the AppKit view has no window".to_string())
}

/// Own the Metal layer and detach it when the window closes.
pub(crate) struct SurfaceLayer {
    layer: Retained<CAMetalLayer>,
}

impl SurfaceLayer {
    /// Match the layer's contents scale to the window's scale factor.
    pub(crate) fn set_contents_scale(&self, scale_factor: f64) {
        // SAFETY: The layer is retained and stays on the main thread.
        // setContentsScale: takes a CGFloat, which is f64 on macOS.
        unsafe { msg_send![&*self.layer, setContentsScale: scale_factor] }
    }
}

impl Drop for SurfaceLayer {
    fn drop(&mut self) {
        self.layer.removeFromSuperlayer();
    }
}

/// Attach an app-owned Metal layer and create its wgpu surface on the main thread.
pub(crate) fn create_window_surface(
    instance: &wgpu::Instance,
    window: &Window,
) -> Result<(SurfaceLayer, wgpu::Surface<'static>), String> {
    let view = ns_view(window)?;
    view.setWantsLayer(true);
    let root_layer = view
        .layer()
        .ok_or_else(|| "the AppKit view has no backing layer".to_string())?;

    let surface_layer = SurfaceLayer {
        layer: CAMetalLayer::new(),
    };
    let layer = &*surface_layer.layer;
    // SAFETY: Both layers are retained and used on the main thread. NSRect
    // is CGRect, and contentsScale returns a CGFloat (f64 on macOS).
    let contents_scale = unsafe {
        let bounds: NSRect = msg_send![&*root_layer, bounds];
        let (): () = msg_send![layer, setFrame: bounds];
        msg_send![&*root_layer, contentsScale]
    };
    surface_layer.set_contents_scale(contents_scale);
    layer.setAutoresizingMask(
        CAAutoresizingMask::LayerWidthSizable | CAAutoresizingMask::LayerHeightSizable,
    );
    root_layer.addSublayer(layer);

    let layer_ptr = Retained::as_ptr(&surface_layer.layer).cast_mut().cast();
    // SAFETY: The pointer comes from a retained CAMetalLayer. The Metal
    // backend retains the layer for the lifetime of the surface.
    let surface = unsafe {
        instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(layer_ptr))
    }
    .map_err(|err| err.to_string())?;
    Ok((surface_layer, surface))
}

/// Center the native window buttons on the first toolbar row.
///
/// The window must use a full size content view and hide its title. Any
/// missing AppKit object or invalid frame leaves the buttons unchanged.
pub(crate) fn align_traffic_lights(window: &Window) {
    let window_id = window.id();
    let ns_window = match ns_window(window) {
        Ok(ns_window) => ns_window,
        Err(err) => {
            tracing::warn!(
                window = ?window_id,
                error = %err,
                "the traffic lights could not be aligned"
            );
            return;
        }
    };
    if ns_window
        .styleMask()
        .contains(NSWindowStyleMask::FullScreen)
    {
        return;
    }

    let (Some(close), Some(minimize), Some(zoom)) = (
        ns_window.standardWindowButton(NSWindowButton::CloseButton),
        ns_window.standardWindowButton(NSWindowButton::MiniaturizeButton),
        ns_window.standardWindowButton(NSWindowButton::ZoomButton),
    ) else {
        tracing::warn!(
            window = ?window_id,
            "the window has no standard traffic light buttons"
        );
        return;
    };

    // SAFETY: this runs on the main thread. The three buttons are `Retained`,
    // so they stay alive for the call, and the hierarchy is read only here,
    // not held across the rebuild that a style-mask change causes.
    let (Some(parent), Some(minimize_parent), Some(zoom_parent)) =
        (unsafe { (close.superview(), minimize.superview(), zoom.superview()) })
    else {
        tracing::warn!(window = ?window_id, "a traffic light button has no superview");
        return;
    };
    if !std::ptr::eq(&*parent, &*minimize_parent) || !std::ptr::eq(&*parent, &*zoom_parent) {
        tracing::warn!(
            window = ?window_id,
            "the traffic lights do not share a parent view"
        );
        return;
    }

    // SAFETY: this runs on the main thread. `parent` is retained, so it stays
    // alive, and its superview is read synchronously for this call only.
    let Some(container) = (unsafe { parent.superview() }) else {
        tracing::warn!(
            window = ?window_id,
            "the traffic light row has no container view"
        );
        return;
    };

    let close_frame = close.frame();
    let button_size = [close_frame.size.width, close_frame.size.height];
    let step = minimize.frame().origin.x - close_frame.origin.x;
    if !(button_size[0] > 0.0
        && button_size[1] > 0.0
        && step > 0.0
        && button_size[0].is_finite()
        && button_size[1].is_finite()
        && step.is_finite())
    {
        tracing::warn!(
            window = ?window_id,
            width = button_size[0],
            height = button_size[1],
            step,
            "the traffic light geometry is invalid"
        );
        return;
    }

    let layout = traffic_lights::layout(
        f64::from(theme::BAR_HEIGHT),
        button_size[1],
        step,
        f64::from(theme::TRAFFIC_LIGHTS_LEADING_MARGIN),
    );

    let old_container_frame = container.frame();
    let mut container_frame = old_container_frame;
    container_frame.origin.y =
        old_container_frame.origin.y + old_container_frame.size.height - layout.container_height;
    container_frame.size.height = layout.container_height;
    if container_frame != old_container_frame {
        container.setFrame(container_frame);
    }

    for (button, origin) in [&close, &minimize, &zoom].into_iter().zip(layout.origins) {
        let mut point = close_frame.origin;
        point.x = origin[0];
        point.y = origin[1];
        let target = parent.convertPoint_fromView(point, Some(&container));
        if button.frame().origin != target {
            button.setFrameOrigin(target);
        }
    }
}

/// Activate this process, raising every minisnap window only when asked.
///
/// On macOS 27.2.1 `ActivateIgnoringOtherApps` is what lets the call succeed
/// over another app; `ActivateAllWindows` is what raises minisnap's other
/// windows, so the caller chooses it.
fn activate_running_app(all_windows: bool) -> bool {
    let application = NSRunningApplication::currentApplication();
    #[allow(deprecated)]
    let options = if all_windows {
        NSApplicationActivationOptions::ActivateAllWindows
            | NSApplicationActivationOptions::ActivateIgnoringOtherApps
    } else {
        NSApplicationActivationOptions::ActivateIgnoringOtherApps
    };
    application.activateWithOptions(options)
}

/// Bring the app and its windows to the front.
pub fn activate_app() {
    activate_running_app(true);

    if let Some(mtm) = MainThreadMarker::new() {
        #[allow(deprecated)]
        NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
    }
}

/// Bring only the selection overlay to the front.
///
/// The overlay becomes the key and main window, and the app is activated so
/// the overlay receives key events and applies its cursor. `ActivateAllWindows`
/// stays out, so editors, Preferences, and result windows keep their place
/// behind other apps.
pub fn activate_overlay(window: &Window) {
    let ns_window = match ns_window(window) {
        Ok(ns_window) => ns_window,
        Err(err) => {
            tracing::warn!(
                error = %err,
                "the selection overlay could not be brought to the front"
            );
            return;
        }
    };
    ns_window.makeKeyAndOrderFront(None);
    ns_window.makeMainWindow();

    if !activate_running_app(false) {
        tracing::warn!("the selection overlay could not activate the app");
    }
}

/// Message for a saved file that is no longer on disk, or `None` when it is.
fn missing_reveal_target(path: &Path) -> Option<String> {
    if path.exists() {
        None
    } else {
        Some(format!("{} no longer exists", path.display()))
    }
}

/// Show a saved file in a Finder window.
pub fn reveal_in_finder(path: &Path) -> Result<(), String> {
    if MainThreadMarker::new().is_none() {
        return Err("Finder must be shown from the main thread".to_string());
    }
    if let Some(message) = missing_reveal_target(path) {
        return Err(message);
    }
    let url =
        NSURL::fileURLWithPath_isDirectory(&NSString::from_str(&path.to_string_lossy()), false);
    let urls: Retained<NSArray<NSURL>> = NSArray::from_slice(&[&url]);
    NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&urls);
    Ok(())
}

/// Open the Screen Recording pane of System Settings.
pub fn open_screen_recording_settings() -> Result<(), std::io::Error> {
    let status = Command::new("/usr/bin/open")
        .arg(SCREEN_RECORDING_SETTINGS_URL)
        .status()?;

    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "open exited with {status} while opening Screen Recording settings"
        )))
    }
}

/// The display under the pointer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CursorDisplay {
    /// Display rectangle in global capture points, top-left origin.
    pub capture_frame: ScreenRect,
    /// Display rectangle in AppKit points, bottom-left origin.
    pub appkit_frame: [f64; 4],
    /// Pointer position relative to the display's top-left corner, when the
    /// display was the one under the pointer.
    pub pointer: Option<[f64; 2]>,
}

/// Find the display under the pointer and convert it to capture points.
///
/// `mouse` and `main_height` are AppKit global points and the main display's
/// height. Each screen frame is `[x, y, width, height]` in AppKit points. The
/// capture space starts at the main display's top-left corner and grows down,
/// so a frame's top edge is `main_height - (y + height)`.
pub fn cursor_display_from(
    mouse: [f64; 2],
    main_height: f64,
    screens: &[[f64; 4]],
) -> Option<CursorDisplay> {
    let frame = *screens.iter().find(|frame| {
        mouse[0] >= frame[0]
            && mouse[0] < frame[0] + frame[2]
            && mouse[1] >= frame[1]
            && mouse[1] < frame[1] + frame[3]
    })?;

    let mut display = display_from_frame(frame, main_height);
    display.pointer = Some([mouse[0] - frame[0], frame[1] + frame[3] - mouse[1]]);
    Some(display)
}

/// Convert one AppKit screen frame into its capture and AppKit rectangles.
fn display_from_frame(frame: [f64; 4], main_height: f64) -> CursorDisplay {
    let [x, y, width, height] = frame;
    let top = main_height - (y + height);
    CursorDisplay {
        capture_frame: ScreenRect {
            x: x.round() as i32,
            y: top.round() as i32,
            width: width.round().max(1.0) as u32,
            height: height.round().max(1.0) as u32,
        },
        appkit_frame: frame,
        pointer: None,
    }
}

/// Every display frame in AppKit points and the main display's height.
///
/// The main display is the first screen, the one whose top-left corner is the
/// origin of the capture space `screencapture -R` uses.
pub(crate) fn appkit_screens() -> Option<(f64, Vec<[f64; 4]>)> {
    let mtm = MainThreadMarker::new()?;
    let screens = NSScreen::screens(mtm);
    let main = screens.iter().next()?;
    let frames = screens
        .iter()
        .map(|screen| {
            let frame = screen.frame();
            [
                frame.origin.x,
                frame.origin.y,
                frame.size.width,
                frame.size.height,
            ]
        })
        .collect();
    Some((main.frame().size.height, frames))
}

/// The main display, in capture and AppKit points.
pub fn main_display() -> Option<CursorDisplay> {
    let (main_height, screens) = appkit_screens()?;
    Some(display_from_frame(*screens.first()?, main_height))
}

/// The display under the pointer, read from AppKit.
pub fn cursor_display() -> Option<CursorDisplay> {
    let (main_height, screens) = appkit_screens()?;
    let mouse = NSEvent::mouseLocation();
    cursor_display_from([mouse.x, mouse.y], main_height, &screens)
}

/// Place the selection overlay on its display, above the menu bar and Dock.
///
/// The frame is AppKit points, so a mixed-scale setup never divides a global
/// origin by the local Retina scale. The window joins every space and does not
/// take part in the window cycle.
pub(crate) fn place_selection_window(window: &Window, frame: [f64; 4]) -> Result<(), String> {
    let ns_window = ns_window(window)?;
    ns_window.setLevel(NSStatusWindowLevel);
    ns_window.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::IgnoresCycle,
    );
    ns_window.setFrame_display(
        NSRect {
            origin: NSPoint {
                x: frame[0],
                y: frame[1],
            },
            size: NSSize {
                width: frame[2],
                height: frame[3],
            },
        },
        true,
    );
    Ok(())
}

/// Place the floating recording panel above normal windows and outside capture.
///
/// The window is excluded from every screen capture, so it never appears in the
/// recording it controls. The frame is AppKit points, and the panel joins every
/// space, including full-screen spaces, without taking part in the window
/// cycle. AppKit's own drag is off: egui owns dragging through
/// `ViewportCommand::StartDrag`.
pub(crate) fn place_recording_panel(window: &Window, frame: [f64; 4]) -> Result<(), String> {
    let ns_window = ns_window(window)?;
    ns_window.setSharingType(NSWindowSharingType::None);
    ns_window.setLevel(NSStatusWindowLevel);
    ns_window.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::IgnoresCycle,
    );
    ns_window.setMovable(false);
    ns_window.setFrame_display(
        NSRect {
            origin: NSPoint {
                x: frame[0],
                y: frame[1],
            },
            size: NSSize {
                width: frame[2],
                height: frame[3],
            },
        },
        true,
    );
    Ok(())
}

/// Stop AppKit from dragging a window when a press lands in the transparent
/// title-bar strip.
///
/// egui owns dragging through `ViewportCommand::StartDrag`; without this,
/// AppKit would also start its own drag on a control that sits in the strip.
pub(crate) fn disable_native_titlebar_drag(window: &Window) -> Result<(), String> {
    ns_window(window)?.setMovable(false);
    Ok(())
}

/// Menu identifiers of the tray menu and the application menu entries.
#[derive(Debug, Clone)]
pub struct MenuIds {
    capture_area: MenuId,
    capture_fullscreen: MenuId,
    record_area: MenuId,
    record_fullscreen: MenuId,
    stop_recording: MenuId,
    open_clipboard: MenuId,
    open_last_image: MenuId,
    check_for_updates: MenuId,
    preferences: MenuId,
    /// Identifier of **Preferences...** in the application menu.
    app_preferences: MenuId,
    quit: MenuId,
}

impl MenuIds {
    /// Identifiers used by the menu bar menu and the application menu.
    pub fn standard() -> Self {
        Self {
            capture_area: MenuId::new("capture-area"),
            capture_fullscreen: MenuId::new("capture-fullscreen"),
            record_area: MenuId::new("record-area"),
            record_fullscreen: MenuId::new("record-fullscreen"),
            stop_recording: MenuId::new("stop-recording"),
            open_clipboard: MenuId::new("open-from-clipboard"),
            open_last_image: MenuId::new("open-last-image"),
            check_for_updates: MenuId::new("check-for-updates"),
            preferences: MenuId::new("preferences"),
            app_preferences: MenuId::new("app-preferences"),
            quit: MenuId::new("quit"),
        }
    }

    /// Resolve a clicked menu entry to its action.
    pub fn action_for(&self, id: &MenuId) -> Option<MenuAction> {
        if id == &self.capture_area {
            Some(MenuAction::CaptureArea)
        } else if id == &self.capture_fullscreen {
            Some(MenuAction::CaptureFullscreen)
        } else if id == &self.record_area {
            Some(MenuAction::RecordArea)
        } else if id == &self.record_fullscreen {
            Some(MenuAction::RecordFullscreen)
        } else if id == &self.stop_recording {
            Some(MenuAction::StopRecording)
        } else if id == &self.open_clipboard {
            Some(MenuAction::OpenClipboard)
        } else if id == &self.open_last_image {
            Some(MenuAction::OpenLastImage)
        } else if id == &self.check_for_updates {
            Some(MenuAction::CheckForUpdates)
        } else if id == &self.preferences || id == &self.app_preferences {
            Some(MenuAction::Preferences)
        } else if id == &self.quit {
            Some(MenuAction::Quit)
        } else {
            None
        }
    }
}

/// Convert a stored hotkey specification into a menu accelerator.
pub fn hotkey_to_accelerator(spec: &str) -> Option<Accelerator> {
    let hotkey = parse_hotkey(spec).ok()?;
    Some(Accelerator::new(
        (!hotkey.mods.is_empty()).then_some(hotkey.mods),
        hotkey.key,
    ))
}

/// Live tray icon and its configurable menu items.
pub struct TrayController {
    _tray: TrayIcon,
    menu: Menu,
    capture_area_item: MenuItem,
    capture_fullscreen_item: MenuItem,
    record_area_item: MenuItem,
    record_fullscreen_item: MenuItem,
    stop_recording_item: MenuItem,
    open_last_image_item: MenuItem,
    check_for_updates_item: MenuItem,
    recording: bool,
    update_ready: bool,
}

impl TrayController {
    /// Reflect whether there is an editor document to reopen.
    pub fn set_open_last_image_enabled(&self, enabled: bool) {
        self.open_last_image_item.set_enabled(enabled);
    }

    /// Retitle the update item while a verified update waits.
    ///
    /// Calling this with the current state changes nothing.
    pub fn set_update_ready(&mut self, ready: bool) {
        if self.update_ready == ready {
            return;
        }
        self.update_ready = ready;
        self.check_for_updates_item
            .set_text(update_menu_label(ready));
    }

    /// Reflect the configured shortcuts in the menu bar.
    pub fn update_hotkeys(&self, hotkeys: &HotkeyConfig) {
        for (item, spec) in [
            (&self.capture_area_item, &hotkeys.capture_area),
            (&self.capture_fullscreen_item, &hotkeys.capture_fullscreen),
            (&self.record_area_item, &hotkeys.record_area),
            (&self.record_fullscreen_item, &hotkeys.record_fullscreen),
        ] {
            match hotkey_to_accelerator(spec) {
                Some(accelerator) => {
                    if let Err(err) = item.set_accelerator(Some(accelerator)) {
                        tracing::warn!(error = %err, "a menu accelerator could not be updated");
                    }
                }
                None => self.clear_accelerator(item),
            }
        }
    }

    /// Show or hide the recording state in the menu bar.
    ///
    /// While a recording runs, **Stop Recording** is the first item, the
    /// Capture and Record items are disabled, and the menu bar shows the stop
    /// glyph. Calling this with the current state changes nothing.
    pub fn set_recording(&mut self, active: bool) -> Result<(), String> {
        if self.recording == active {
            return Ok(());
        }

        // Load the glyph before the menu changes, so a decode failure leaves the
        // tray exactly as it was.
        let image = if active {
            crate::icons::tray_stop_icon_rgba()?
        } else {
            crate::icons::tray_icon_rgba()?
        };
        let (width, height) = (image.width(), image.height());
        let icon =
            Icon::from_rgba(image.into_raw(), width, height).map_err(|err| err.to_string())?;

        if active {
            self.menu
                .insert(&self.stop_recording_item, 0)
                .map_err(|err| err.to_string())?;
        } else if let Err(err) = self.menu.remove(&self.stop_recording_item) {
            tracing::warn!(error = %err, "the stop item could not be removed");
        }
        self.set_capture_items_enabled(!active);

        if let Err(err) = self._tray.set_icon_with_as_template(Some(icon), true) {
            // Put the menu back the way it was; the state stays unchanged.
            if active {
                let _ = self.menu.remove(&self.stop_recording_item);
            } else {
                let _ = self.menu.insert(&self.stop_recording_item, 0);
            }
            self.set_capture_items_enabled(self.recording);
            return Err(err.to_string());
        }

        self.recording = active;
        Ok(())
    }

    /// Enable or disable the Capture and Record items.
    fn set_capture_items_enabled(&self, enabled: bool) {
        for item in [
            &self.capture_area_item,
            &self.capture_fullscreen_item,
            &self.record_area_item,
            &self.record_fullscreen_item,
        ] {
            item.set_enabled(enabled);
        }
    }

    /// Remove the shortcut of an item through a fresh `NSMenuItem`.
    ///
    /// muda 0.17.2 stores `None` but writes the key equivalent only for a
    /// `Some` accelerator, so the live `NSMenuItem` keeps its old shortcut.
    /// Removing the item and inserting it back at the same position builds a
    /// fresh `NSMenuItem` from the stored `None` and keeps the `MenuId`.
    fn clear_accelerator(&self, item: &MenuItem) {
        if let Err(err) = item.set_accelerator(None) {
            tracing::warn!(error = %err, "a menu accelerator could not be cleared");
            return;
        }

        let position = self
            .menu
            .items()
            .iter()
            .position(|kind| kind.id() == item.id());
        let Some(position) = position else {
            tracing::warn!(item = ?item.id(), "a menu item is missing from the tray menu");
            return;
        };
        if let Err(err) = self.menu.remove(item) {
            tracing::warn!(item = ?item.id(), error = %err, "a menu item could not be removed");
            return;
        }
        if let Err(err) = self.menu.insert(item, position) {
            tracing::warn!(item = ?item.id(), error = %err, "a menu item could not be inserted");
        }
    }
}

/// Build the menu bar icon and its menu.
pub fn create_tray_icon(hotkeys: &HotkeyConfig, ids: &MenuIds) -> Result<TrayController, String> {
    discard_tray_events();

    let menu = Menu::new();

    let capture_area = MenuItem::with_id(
        ids.capture_area.clone(),
        "Capture Area",
        true,
        hotkey_to_accelerator(&hotkeys.capture_area),
    );
    let capture_fullscreen = MenuItem::with_id(
        ids.capture_fullscreen.clone(),
        "Capture Fullscreen",
        true,
        hotkey_to_accelerator(&hotkeys.capture_fullscreen),
    );
    let record_area = MenuItem::with_id(
        ids.record_area.clone(),
        "Record Area",
        true,
        hotkey_to_accelerator(&hotkeys.record_area),
    );
    let record_fullscreen = MenuItem::with_id(
        ids.record_fullscreen.clone(),
        "Record Fullscreen",
        true,
        hotkey_to_accelerator(&hotkeys.record_fullscreen),
    );
    let stop_recording =
        MenuItem::with_id(ids.stop_recording.clone(), "Stop Recording", true, None);
    let open_clipboard = MenuItem::with_id(
        ids.open_clipboard.clone(),
        "Open from clipboard",
        true,
        None,
    );
    let open_last_image =
        MenuItem::with_id(ids.open_last_image.clone(), "Open Last Image", false, None);
    let preferences = MenuItem::with_id(ids.preferences.clone(), "Preferences...", true, None);
    let check_for_updates = MenuItem::with_id(
        ids.check_for_updates.clone(),
        update_menu_label(false),
        true,
        None,
    );
    let quit = MenuItem::with_id(
        ids.quit.clone(),
        "Quit",
        true,
        Some(Accelerator::new(Some(Modifiers::SUPER), Code::KeyQ)),
    );
    let first_separator = PredefinedMenuItem::separator();
    let second_separator = PredefinedMenuItem::separator();

    let items: [&dyn IsMenuItem; 11] = [
        &capture_area,
        &capture_fullscreen,
        &record_area,
        &record_fullscreen,
        &open_clipboard,
        &open_last_image,
        &first_separator,
        &check_for_updates,
        &preferences,
        &second_separator,
        &quit,
    ];
    menu.append_items(&items).map_err(|err| err.to_string())?;

    let image = crate::icons::tray_icon_rgba()?;
    let (width, height) = (image.width(), image.height());
    let icon = Icon::from_rgba(image.into_raw(), width, height).map_err(|err| err.to_string())?;

    let tray = TrayIconBuilder::new()
        .with_icon(icon)
        .with_icon_as_template(true)
        .with_tooltip(TRAY_TOOLTIP)
        .with_menu(Box::new(menu.clone()))
        .build()
        .map_err(|err| err.to_string())?;

    Ok(TrayController {
        _tray: tray,
        menu,
        capture_area_item: capture_area,
        capture_fullscreen_item: capture_fullscreen,
        record_area_item: record_area,
        record_fullscreen_item: record_fullscreen,
        stop_recording_item: stop_recording,
        open_last_image_item: open_last_image,
        check_for_updates_item: check_for_updates,
        recording: false,
        update_ready: false,
    })
}

/// Build the macOS application menu shown while minisnap is active.
///
/// The menu replaces winit's default one so that it carries a
/// **Preferences...** item next to the predefined About, Services, Hide,
/// and Quit entries. The caller installs it with [`Menu::init_for_nsapp`]
/// and keeps it alive for as long as the app runs.
pub fn create_application_menu(ids: &MenuIds) -> Result<Menu, String> {
    let (mods, key) = PREFERENCES_SHORTCUT;
    let about = PredefinedMenuItem::about(Some("About"), None);
    let first_separator = PredefinedMenuItem::separator();
    let preferences = MenuItem::with_id(
        ids.app_preferences.clone(),
        "Preferences...",
        true,
        Some(Accelerator::new(Some(mods), key)),
    );
    let second_separator = PredefinedMenuItem::separator();
    let services = PredefinedMenuItem::services(None);
    let third_separator = PredefinedMenuItem::separator();
    let hide = PredefinedMenuItem::hide(Some("Hide"));
    let hide_others = PredefinedMenuItem::hide_others(None);
    let show_all = PredefinedMenuItem::show_all(None);
    let fourth_separator = PredefinedMenuItem::separator();
    let quit = PredefinedMenuItem::quit(Some("Quit"));

    let items: &[&dyn IsMenuItem] = &[
        &about,
        &first_separator,
        &preferences,
        &second_separator,
        &services,
        &third_separator,
        &hide,
        &hide_others,
        &show_all,
        &fourth_separator,
        &quit,
    ];
    let submenu = Submenu::with_items("Minisnap", true, items).map_err(|err| err.to_string())?;

    Menu::with_items(&[&submenu]).map_err(|err| err.to_string())
}

/// Identifiers of the registered global hotkeys.
#[derive(Debug, Clone)]
pub struct HotkeyBindings {
    pub capture_area_id: u32,
    pub capture_fullscreen_id: u32,
    pub record_area_id: u32,
    pub record_fullscreen_id: u32,
    pub warnings: Vec<String>,
}

/// Hotkey bindings shared with the listener thread so a reload takes effect.
pub type SharedHotkeyBindings = std::sync::Arc<std::sync::Mutex<HotkeyBindings>>;

impl HotkeyBindings {
    /// Resolve a pressed hotkey id to the shortcut it requests.
    pub fn kind_for(&self, id: u32) -> Option<ShortcutKind> {
        if id == self.capture_area_id {
            Some(ShortcutKind::CaptureArea)
        } else if id == self.capture_fullscreen_id {
            Some(ShortcutKind::CaptureFullscreen)
        } else if id == self.record_area_id {
            Some(ShortcutKind::RecordArea)
        } else if id == self.record_fullscreen_id {
            Some(ShortcutKind::RecordFullscreen)
        } else {
            None
        }
    }
}

/// Registered global hotkeys plus the manager that owns them.
pub struct HotkeyRegistry {
    _manager: GlobalHotKeyManager,
    pub bindings: HotkeyBindings,
    pub warnings: Vec<String>,
}

/// Register the configured capture and recording hotkeys, recording failures
/// instead of aborting.
pub fn register_hotkeys(config: &HotkeyConfig) -> Result<HotkeyRegistry, String> {
    let manager = GlobalHotKeyManager::new().map_err(|err| err.to_string())?;

    let mut warnings = Vec::new();
    let mut ids = [0_u32; 4];

    for (index, spec) in [
        &config.capture_area,
        &config.capture_fullscreen,
        &config.record_area,
        &config.record_fullscreen,
    ]
    .into_iter()
    .enumerate()
    {
        match parse_hotkey(spec) {
            Ok(hotkey) => {
                ids[index] = hotkey.id();
                if let Err(err) = manager.register(hotkey) {
                    warnings.push(format!("Could not register {spec}: {err}"));
                }
            }
            Err(err) => warnings.push(format!("Could not parse {spec}: {err}")),
        }
    }

    Ok(HotkeyRegistry {
        _manager: manager,
        bindings: HotkeyBindings {
            capture_area_id: ids[0],
            capture_fullscreen_id: ids[1],
            record_area_id: ids[2],
            record_fullscreen_id: ids[3],
            warnings: warnings.clone(),
        },
        warnings,
    })
}

#[cfg(test)]
#[path = "macos_tests.rs"]
mod tests;
