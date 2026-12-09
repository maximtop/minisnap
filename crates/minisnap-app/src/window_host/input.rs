use winit::event::ElementState;
use winit::keyboard::{Key, KeyCode, PhysicalKey};
use winit::window::WindowId;

use image::RgbaImage;
use minisnap_core::document::DocumentError;

use crate::editor_state::EditorInstanceId;

use super::{WindowContent, WindowHost};

/// Stop a Preferences recorder listening as soon as its window loses focus.
fn disarm_recording_on_focus_loss(content: &mut WindowContent) {
    if let WindowContent::Preferences(state) = content {
        state.recording = None;
    }
}

/// Stop a recorder that lost focus and release every Command press it queued.
///
/// A release that happens in another window never reaches this one, so egui
/// would keep the key down and treat its next press as a repeat. Every
/// outstanding press is released here, so the list is left empty.
pub(super) fn release_command_keys_on_focus_loss(
    content: &mut WindowContent,
    input: &mut egui::RawInput,
    queued: &mut Vec<KeyCode>,
) {
    disarm_recording_on_focus_loss(content);
    for code in queued.drain(..) {
        if let Some(key) = recording_key(code) {
            input.events.push(egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed: false,
                repeat: false,
                modifiers: input.modifiers,
            });
        }
    }
}

/// Whether an editor holds a canvas gesture that a lost release would leave.
///
/// An arrow, highlight, crop drag, annotation drag, size preview, and a pending
/// shape press do not survive a primary release. A primary press while one is
/// still live therefore means the release went to another window or to a modal
/// panel. A text draft and a crop selection with no drag survive a release and
/// are not live.
pub(super) fn has_stale_canvas_gesture(content: &WindowContent) -> bool {
    matches!(
        content,
        WindowContent::Editor(state)
            if state.holds_live_canvas_gesture()
    )
}

/// Button and press state of a queued pointer event.
fn queued_pointer_button(event: &egui::Event) -> Option<(egui::PointerButton, bool)> {
    match event {
        egui::Event::PointerButton {
            button, pressed, ..
        } => Some((*button, *pressed)),
        _ => None,
    }
}

/// Button that ends the gesture a window holds.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ReleaseButton {
    /// Any pointer button ends the gesture.
    Any,
    /// Only the primary button ends the gesture.
    Primary,
}

/// Which queued release ends the live gesture of a window.
///
/// An arrow, highlight, annotation move, size preview, and a primary press that
/// will start a shape end on the primary release. A crop drag accepts any
/// button, and content without a canvas gesture keeps the any-button behavior.
fn live_release_button(content: &WindowContent) -> ReleaseButton {
    match content {
        WindowContent::Editor(state) => {
            if state.primary_release_ends_canvas_gesture() {
                ReleaseButton::Primary
            } else {
                ReleaseButton::Any
            }
        }
        _ => ReleaseButton::Any,
    }
}

/// Whether egui holds a pointer release it has not processed yet.
///
/// egui processes queued input at the next redraw. A release still in the queue
/// ends the gesture there, so interrupting now would drop a finished stroke or
/// crop and hide `drag_stopped` from the editor. The button must be the one that
/// ends the live draft: a secondary release leaves an arrow, highlight, or
/// annotation move running, while a crop drag still accepts any button.
pub(super) fn has_pending_release(events: &[egui::Event], content: &WindowContent) -> bool {
    let release_button = live_release_button(content);
    events
        .iter()
        .any(|event| match queued_pointer_button(event) {
            Some((button, false)) => {
                release_button == ReleaseButton::Any || button == egui::PointerButton::Primary
            }
            _ => false,
        })
}

/// Split the queued input into the pointer-reset frame and the events held back.
///
/// egui clears its click target when the pointer has no position while the
/// button is still down, which is the state a lost release leaves. A press or
/// motion queued with the reset would restore that position and keep the old
/// target, so the rest of the batch waits for the following frame.
pub(super) fn split_pointer_reset_frame(events: &mut Vec<egui::Event>) -> Vec<egui::Event> {
    let held = std::mem::take(events);
    events.push(egui::Event::PointerGone);
    held
}

/// Put the events held by the reset frame at the front of the next queue.
///
/// Returns whether anything was restored; the caller then requests the frame
/// that consumes them.
pub(super) fn restore_held_events(queued: &mut Vec<egui::Event>, held: Vec<egui::Event>) -> bool {
    if held.is_empty() {
        return false;
    }
    let mut events = held;
    events.append(queued);
    *queued = events;
    true
}

/// Drop pointer presses that no release of the same button answers.
///
/// A press that focus loss leaves in the queue would start a draft when the
/// window comes back, with no new press to justify it. The last release of each
/// button is found first, so a press stays only when a release of its own
/// button follows it, and every other event is left alone. A stored release
/// index is its position plus one, so zero means "no release".
fn drop_unanswered_presses(events: &mut Vec<egui::Event>) {
    let mut last_release = [0_usize; egui::NUM_POINTER_BUTTONS];
    for (index, event) in events.iter().enumerate() {
        if let Some((button, false)) = queued_pointer_button(event) {
            last_release[button as usize] = index + 1;
        }
    }

    let mut index = 0;
    events.retain(|event| {
        let keep = match queued_pointer_button(event) {
            Some((button, true)) => last_release[button as usize] > index + 1,
            _ => true,
        };
        index += 1;
        keep
    });
}

/// Prepare the queued input for a window that lost focus.
///
/// Unanswered presses are dropped first, so a press left behind by focus loss
/// cannot start a draft on return. Returns whether the canvas gesture must be
/// interrupted: only when the queued release does not end it.
pub(super) fn settle_queue_on_focus_loss(
    events: &mut Vec<egui::Event>,
    content: &WindowContent,
) -> bool {
    drop_unanswered_presses(events);
    !has_pending_release(events, content)
}

/// End the canvas gesture of a window and mark its next frame as a pointer reset.
///
/// A window that loses focus or opens a modal panel never sees the pointer
/// release, so the next press would keep the old drag. Every content stops egui
/// dragging and asks the next redraw for a reset frame; only an editor also has
/// a draft to drop.
pub(super) fn interrupt_content_gesture(
    content: &mut WindowContent,
    ctx: &egui::Context,
    needs_pointer_reset: &mut bool,
) {
    if let WindowContent::Editor(state) = content {
        state.interrupt_window_canvas_gesture();
    }
    ctx.stop_dragging();
    *needs_pointer_reset = true;
}

/// The egui key one physical key records as a capture shortcut.
///
/// Only the keys the shortcut parser accepts are reported. The numeric keypad
/// aliases match what egui-winit sends for the same positions.
fn recording_key(code: KeyCode) -> Option<egui::Key> {
    Some(match code {
        KeyCode::KeyA => egui::Key::A,
        KeyCode::KeyB => egui::Key::B,
        KeyCode::KeyC => egui::Key::C,
        KeyCode::KeyD => egui::Key::D,
        KeyCode::KeyE => egui::Key::E,
        KeyCode::KeyF => egui::Key::F,
        KeyCode::KeyG => egui::Key::G,
        KeyCode::KeyH => egui::Key::H,
        KeyCode::KeyI => egui::Key::I,
        KeyCode::KeyJ => egui::Key::J,
        KeyCode::KeyK => egui::Key::K,
        KeyCode::KeyL => egui::Key::L,
        KeyCode::KeyM => egui::Key::M,
        KeyCode::KeyN => egui::Key::N,
        KeyCode::KeyO => egui::Key::O,
        KeyCode::KeyP => egui::Key::P,
        KeyCode::KeyQ => egui::Key::Q,
        KeyCode::KeyR => egui::Key::R,
        KeyCode::KeyS => egui::Key::S,
        KeyCode::KeyT => egui::Key::T,
        KeyCode::KeyU => egui::Key::U,
        KeyCode::KeyV => egui::Key::V,
        KeyCode::KeyW => egui::Key::W,
        KeyCode::KeyX => egui::Key::X,
        KeyCode::KeyY => egui::Key::Y,
        KeyCode::KeyZ => egui::Key::Z,
        KeyCode::Digit0 | KeyCode::Numpad0 => egui::Key::Num0,
        KeyCode::Digit1 | KeyCode::Numpad1 => egui::Key::Num1,
        KeyCode::Digit2 | KeyCode::Numpad2 => egui::Key::Num2,
        KeyCode::Digit3 | KeyCode::Numpad3 => egui::Key::Num3,
        KeyCode::Digit4 | KeyCode::Numpad4 => egui::Key::Num4,
        KeyCode::Digit5 | KeyCode::Numpad5 => egui::Key::Num5,
        KeyCode::Digit6 | KeyCode::Numpad6 => egui::Key::Num6,
        KeyCode::Digit7 | KeyCode::Numpad7 => egui::Key::Num7,
        KeyCode::Digit8 | KeyCode::Numpad8 => egui::Key::Num8,
        KeyCode::Digit9 | KeyCode::Numpad9 => egui::Key::Num9,
        KeyCode::F1 => egui::Key::F1,
        KeyCode::F2 => egui::Key::F2,
        KeyCode::F3 => egui::Key::F3,
        KeyCode::F4 => egui::Key::F4,
        KeyCode::F5 => egui::Key::F5,
        KeyCode::F6 => egui::Key::F6,
        KeyCode::F7 => egui::Key::F7,
        KeyCode::F8 => egui::Key::F8,
        KeyCode::F9 => egui::Key::F9,
        KeyCode::F10 => egui::Key::F10,
        KeyCode::F11 => egui::Key::F11,
        KeyCode::F12 => egui::Key::F12,
        KeyCode::Space => egui::Key::Space,
        KeyCode::Enter | KeyCode::NumpadEnter => egui::Key::Enter,
        KeyCode::Escape => egui::Key::Escape,
        _ => return None,
    })
}

/// Queue one keyboard event for a Preferences recorder listening for a Command
/// combination and report whether the event was claimed.
///
/// egui-winit translates Command-C, Command-X and Command-V into clipboard
/// events, and an empty paste yields no event, so the recorder never sees those
/// keys. While a General form is listening, this queues the key press or release
/// itself and asks the caller to keep it away from egui-winit. Native repeats and
/// unsupported Command keys are claimed without queueing anything.
///
/// The press disarms the recorder, so its release would otherwise go through
/// egui-winit with the logical key of the active layout. On a layout where the
/// physical and logical keys differ, egui would keep the pressed key down. The
/// remembered `queued` codes make each release use the same egui key as its
/// press, whether or not a recorder still listens, and forget that press. A
/// native repeat of an outstanding press is claimed without queueing anything,
/// so egui never sees it under the layout's logical key.
pub(super) fn queue_recording_command(
    content: &WindowContent,
    input: &mut egui::RawInput,
    physical: PhysicalKey,
    state: ElementState,
    repeat: bool,
    queued: &mut Vec<KeyCode>,
) -> bool {
    let pressed = state == ElementState::Pressed;

    if let PhysicalKey::Code(code) = physical
        && !pressed
        && queued.contains(&code)
    {
        if let Some(key) = recording_key(code) {
            input.events.push(egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed: false,
                repeat: false,
                modifiers: input.modifiers,
            });
        }
        queued.retain(|queued_code| *queued_code != code);
        return true;
    }

    if pressed
        && repeat
        && let PhysicalKey::Code(code) = physical
        && queued.contains(&code)
    {
        return true;
    }

    let WindowContent::Preferences(prefs) = content else {
        return false;
    };
    if !prefs.is_listening() || !input.modifiers.mac_cmd {
        return false;
    }

    let PhysicalKey::Code(code) = physical else {
        return true;
    };
    let Some(key) = recording_key(code) else {
        return true;
    };
    if repeat && pressed {
        return true;
    }

    input.events.push(egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed,
        repeat: false,
        modifiers: input.modifiers,
    });

    if pressed && !queued.contains(&code) {
        queued.push(code);
    }
    true
}

/// One keyboard event an editor paste check reads.
pub(super) struct PasteKey<'a> {
    /// Logical key resolved by winit.
    pub(super) logical: &'a Key,
    /// Physical key resolved by winit.
    pub(super) physical: PhysicalKey,
    /// Whether the event is a press or a release.
    pub(super) state: ElementState,
    /// Whether the event is a native repeat.
    pub(super) repeat: bool,
    /// Modifiers the event carried.
    pub(super) modifiers: egui::Modifiers,
}

/// Queue an editor `⌘V` as a plain `V` key press and claim the event.
///
/// egui-winit turns `⌘V` into a paste event, which the editor cannot tell from
/// text pasting. Outside a focused text field the editor instead queues the key
/// press its shortcut handler reads, so the clipboard is read on a worker and
/// the image becomes a layer. Inside a text field the event passes through, so
/// the field pastes text. The queued press keeps the event's modifiers, so it
/// still carries Command.
pub(super) fn queue_editor_paste(
    content: &WindowContent,
    ctx: &egui::Context,
    key: PasteKey<'_>,
    input: &mut egui::RawInput,
) -> bool {
    if key.state != ElementState::Pressed || key.repeat {
        return false;
    }
    if !matches!(content, WindowContent::Editor(_)) {
        return false;
    }
    if !(key.modifiers.mac_cmd && !key.modifiers.ctrl && !key.modifiers.alt && !key.modifiers.shift)
    {
        return false;
    }
    // Resolve the logical key first, like egui-winit, and fall back to the
    // physical key only when the layout maps it to no recognised letter.
    let logical = match key.logical {
        Key::Character(text) => egui::Key::from_name(text.as_str()),
        Key::Named(_) | Key::Unidentified(_) | Key::Dead(_) => None,
    };
    let resolved = logical.or_else(|| match key.physical {
        PhysicalKey::Code(code) => recording_key(code),
        PhysicalKey::Unidentified(_) => None,
    });
    if resolved != Some(egui::Key::V) || crate::editor_ui::editor_text_field_has_focus(ctx) {
        return false;
    }

    input.events.push(egui::Event::Key {
        key: egui::Key::V,
        physical_key: Some(egui::Key::V),
        pressed: true,
        repeat: false,
        modifiers: key.modifiers,
    });
    true
}

/// Returns whether this key event requests closing the focused window.
pub(super) fn is_close_shortcut(
    content: &WindowContent,
    logical: &Key,
    physical: PhysicalKey,
    state: ElementState,
    repeat: bool,
    modifiers: egui::Modifiers,
) -> bool {
    // egui-winit resolves the logical key first and falls back to the physical
    // key on layouts without Latin characters. Its `key_from_winit_key` and
    // `key_from_key_code` are private, so reuse their public pieces:
    // `egui::Key::from_name` for a character and `recording_key` for a code.
    let key = match logical {
        Key::Character(text) => egui::Key::from_name(text.as_str()),
        Key::Named(_) | Key::Unidentified(_) | Key::Dead(_) => None,
    }
    .or_else(|| match physical {
        PhysicalKey::Code(code) => recording_key(code),
        PhysicalKey::Unidentified(_) => None,
    });
    let pressed = state == ElementState::Pressed;
    let close = pressed
        && !repeat
        && key == Some(egui::Key::W)
        && modifiers.mac_cmd
        && !modifiers.shift
        && !modifiers.alt
        && !modifiers.ctrl;
    if !close {
        return false;
    }
    // The recorder declines presses on another tab or during an overwrite
    // prompt, so its early return alone cannot protect those states.
    if let WindowContent::Preferences(prefs) = content
        && prefs.recording.is_some()
    {
        return false;
    }
    true
}

impl WindowHost {
    /// Add a pasted clipboard image as a new layer in one editor window.
    ///
    /// A window that closed while the clipboard read ran is ignored.
    pub fn paste_clipboard_image(
        &mut self,
        window_id: WindowId,
        instance_id: EditorInstanceId,
        image: RgbaImage,
    ) -> Result<(), DocumentError> {
        let Some(managed) = self.windows.get_mut(&window_id) else {
            tracing::debug!(
                window_id = ?window_id,
                "a clipboard paste result has no window"
            );
            return Ok(());
        };
        let WindowContent::Editor(state) = &mut managed.content else {
            return Ok(());
        };
        if !state.accepts_paste(instance_id) {
            tracing::debug!(
                window_id = ?window_id,
                "a clipboard paste result belongs to a closed editor"
            );
            return Ok(());
        }
        let result = state.paste_clipboard_image(image);
        managed.window.request_redraw();
        result
    }

    /// End a canvas gesture before a modal panel takes the pointer release.
    ///
    /// Focus loss from a panel can arrive after the next press, so Save ends the
    /// gesture itself. The redraw removes a cleared preview when the panel
    /// closes.
    pub fn interrupt_canvas_gesture(&mut self, window_id: WindowId) {
        let Some(managed) = self.windows.get_mut(&window_id) else {
            return;
        };
        interrupt_content_gesture(
            &mut managed.content,
            &managed.egui_ctx,
            &mut managed.needs_pointer_reset,
        );
        managed.window.request_redraw();
    }
}

#[cfg(test)]
#[path = "input_tests.rs"]
mod tests;
