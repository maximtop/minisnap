use std::sync::Arc;

use winit::event_loop::ActiveEventLoop;
use winit::window::WindowId;

use crate::macos;
use crate::recording_panel_ui::PanelAction;
use crate::recording_state::{
    self, DisplayFrame, RecordKind, RecordingEffect, RecordingEvent, RecordingOutcome,
    RecordingSessionId, RecordingState,
};
use crate::runtime;
use crate::selection_ui::SelectionAction;

use super::AppState;

/// The display a recording covers and where its panel opens.
///
/// An area recording uses the display under the pointer, which is where the
/// selection overlay opens; a fullscreen recording uses the main display, as
/// `screencapture -D 1` does. The display is sampled once, here, and its AppKit
/// frame travels with the recording, so the overlay and the panel cannot land
/// on different screens. The second value is the pointer on that display in its
/// local points, which seeds the overlay's reticle, and `None` when the pointer
/// was unknown.
fn recording_display(kind: RecordKind) -> Option<(DisplayFrame, Option<[f64; 2]>)> {
    let (display, pointer) = match kind {
        RecordKind::Area => match macos::cursor_display() {
            Some(display) => (Some(display), display.pointer),
            None => (macos::main_display(), None),
        },
        RecordKind::Fullscreen => (macos::main_display(), None),
    };
    display.map(|display| {
        (
            DisplayFrame {
                capture: display.capture_frame,
                appkit: display.appkit_frame,
            },
            pointer,
        )
    })
}

impl AppState {
    /// Start a recording request, or open the overlay that chooses its area.
    pub(super) fn request_recording(&mut self, event_loop: &ActiveEventLoop, kind: RecordKind) {
        match recording_state::recording_gate(
            self.recording_state,
            self.is_handing_off(),
            self.capture.has_permission(),
        ) {
            recording_state::RecordingGate::Start => {}
            recording_state::RecordingGate::Deferred => {
                tracing::debug!("the recording request is deferred while the app hands off");
                return;
            }
            recording_state::RecordingGate::Busy => {
                tracing::debug!("a recording flow is already running");
                return;
            }
            recording_state::RecordingGate::PermissionDenied => {
                tracing::debug!("the recording request has no Screen Recording access");
                self.report_denied_capture();
                return;
            }
        }

        let Some((display, pointer)) = recording_display(kind) else {
            tracing::warn!("no display was found for the recording");
            return;
        };

        self.busy.start_recording();
        let id = RecordingSessionId::next(&mut self.recording_counter);
        self.handle_recording_event(
            event_loop,
            RecordingEvent::Request {
                id,
                kind,
                display,
                pointer,
            },
        );
    }

    /// Stop an active recording when the user asks for it again.
    pub(super) fn stop_recording(&mut self, event_loop: &ActiveEventLoop) {
        match self.recording_state {
            RecordingState::Recording { id } => {
                self.handle_recording_event(event_loop, RecordingEvent::Stop { id });
            }
            RecordingState::Stopping { .. } => {
                tracing::debug!("the recording is already stopping");
            }
            RecordingState::Selecting { .. } => {
                tracing::debug!("the area selection is not a running recording");
            }
            RecordingState::Idle => tracing::debug!("no recording is running"),
        }
    }

    /// Apply one recording event and carry out its effects in order.
    pub(super) fn handle_recording_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        event: RecordingEvent,
    ) {
        let previous = self.recording_state;
        let (next, effects) = recording_state::transition(previous, event.clone());
        let changed = next != previous;
        self.recording_state = next;

        let settled = match &event {
            RecordingEvent::WorkerFinished { .. } | RecordingEvent::SelectionCancelled { .. } => {
                true
            }
            RecordingEvent::Quit => next == RecordingState::Idle,
            _ => false,
        };
        if changed && settled {
            self.busy.finish_recording();
        }

        for effect in effects {
            self.run_recording_effect(event_loop, effect);
        }
        self.maybe_install_update();
    }

    /// Carry out one effect of a recording transition.
    fn run_recording_effect(&mut self, event_loop: &ActiveEventLoop, effect: RecordingEffect) {
        match effect {
            RecordingEffect::OpenOverlay { pointer } => {
                let RecordingState::Selecting { display, .. } = self.recording_state else {
                    tracing::warn!("the selection overlay has no display to open on");
                    return;
                };
                match self
                    .window_host
                    .open_selection(event_loop, display, pointer)
                {
                    Ok(window_id) => {
                        self.selection_window = Some(window_id);
                        self.sync_dock_icon();
                        match self.window_host.window_for(window_id) {
                            Some(window) => macos::activate_overlay(window.as_ref()),
                            None => tracing::warn!(
                                window = ?window_id,
                                "the selection overlay has no window to activate"
                            ),
                        }
                    }
                    Err(err) => {
                        tracing::error!(error = %err, "the selection overlay was not created");
                        let RecordingState::Selecting { id, .. } = self.recording_state else {
                            return;
                        };
                        self.notifier.send(
                            runtime::NOTIFICATION_TITLE,
                            "The recording area could not be selected",
                        );
                        self.handle_recording_event(
                            event_loop,
                            RecordingEvent::SelectionCancelled { id },
                        );
                    }
                }
            }
            RecordingEffect::CloseOverlay => {
                if let Some(window_id) = self.selection_window.take() {
                    self.close_window(window_id);
                }
            }
            RecordingEffect::OpenPanel { id, display } => {
                match self.window_host.open_recording_panel(event_loop, display) {
                    Ok(window_id) => self.recording_panel = Some(window_id),
                    Err(err) => {
                        tracing::error!(
                            error = %err,
                            session = id.0,
                            "the recording panel was not created"
                        );
                        self.notifier.send(
                            runtime::NOTIFICATION_TITLE,
                            &format!("The recording panel could not open: {err}"),
                        );
                    }
                }
            }
            RecordingEffect::ClosePanel => {
                // The panel counts for neither the Dock icon nor the updater, so
                // closing it must not recheck for an update here: every batch is
                // checked once at its end, after the tray is restored and
                // `OpenResult` or the failure notification has run. A check here
                // would run while the tray still shows the stop glyph and, on a
                // failed exit, before the user is told the recording failed.
                if let Some(window_id) = self.recording_panel.take() {
                    drop(self.window_host.close_window(window_id));
                }
            }
            RecordingEffect::StartWorker { id, target } => {
                let sender: Arc<dyn runtime::EventSender> = Arc::new(self.proxy.clone());
                match runtime::spawn_recording(
                    id,
                    target,
                    Arc::clone(&self.recording_backend),
                    sender,
                ) {
                    Ok(control) => self.recording = Some(control),
                    Err(err) => {
                        tracing::warn!(
                            error = %err,
                            session = id.0,
                            "the recording worker could not start"
                        );
                        self.handle_recording_event(
                            event_loop,
                            RecordingEvent::WorkerFinished {
                                id,
                                outcome: RecordingOutcome::Failed(err),
                            },
                        );
                    }
                }
            }
            RecordingEffect::StopWorker { id } => {
                if let Some(control) = self.recording.as_mut() {
                    control.request_stop();
                } else {
                    tracing::warn!(session = id.0, "the recording worker is gone");
                    self.handle_recording_event(
                        event_loop,
                        RecordingEvent::WorkerFinished {
                            id,
                            outcome: RecordingOutcome::Failed(
                                "the recording process was not running".to_string(),
                            ),
                        },
                    );
                }
            }
            RecordingEffect::SetTrayRecording(active) => {
                if let Some(tray) = self._tray.as_mut()
                    && let Err(err) = tray.set_recording(active)
                {
                    tracing::warn!(error = %err, "the tray recording state could not change");
                }
            }
            RecordingEffect::OpenResult { id } => self.open_recording_result(event_loop, id),
            RecordingEffect::Notify { message } => {
                self.notifier.send(runtime::NOTIFICATION_TITLE, &message);
            }
            RecordingEffect::DiscardResult { id } => {
                tracing::info!(session = id.0, "the recording result was discarded");
                self.pending_recording = None;
            }
        }
    }

    /// Open the result window of a settled recording and start its media work.
    fn open_recording_result(&mut self, event_loop: &ActiveEventLoop, id: RecordingSessionId) {
        let Some((session, guard)) = self.pending_recording.take() else {
            tracing::warn!(session = id.0, "the recording result is gone");
            return;
        };
        if session != id {
            tracing::warn!(
                session = id.0,
                result_session = session.0,
                "the recording result belongs to another session"
            );
            return;
        }

        self.clip_temp_files.insert(guard.path().to_path_buf());
        let source = Arc::clone(&guard);
        let settings = self.config.recording_export;
        match self.window_host.open_clip(event_loop, guard, settings) {
            Ok(window_id) => {
                let Some(generation) = self.window_host.clip_generation(window_id) else {
                    tracing::warn!(?window_id, "the new result window has no generation");
                    return;
                };
                self.sync_dock_icon();
                macos::activate_app();
                let sender: Arc<dyn runtime::EventSender> = Arc::new(self.proxy.clone());
                if let Err(err) = runtime::spawn_clip_probe(window_id, generation, source, sender) {
                    tracing::warn!(error = %err, "the media probe could not start");
                    self.window_host
                        .set_clip_player_error(window_id, err.to_string());
                }
            }
            Err(err) => {
                tracing::error!(error = %err, "the result window was not created");
                self.notifier.send(
                    runtime::NOTIFICATION_TITLE,
                    &format!("The recording window could not open: {err}"),
                );
            }
        }
    }

    /// Close the selection overlay and report what the drag chose.
    pub(super) fn handle_selection_action(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        action: SelectionAction,
    ) {
        if matches!(action, SelectionAction::None) {
            return;
        }
        let id = match self.recording_state {
            RecordingState::Selecting { id, .. } => id,
            _ => {
                self.close_selection_window(window_id);
                return;
            }
        };
        self.close_selection_window(window_id);
        let event = match action {
            SelectionAction::Selected(rect) => RecordingEvent::SelectionChosen { id, rect },
            SelectionAction::Cancel => RecordingEvent::SelectionCancelled { id },
            SelectionAction::None => return,
        };
        self.handle_recording_event(event_loop, event);
    }

    /// Close the area overlay and forget it before its worker starts.
    fn close_selection_window(&mut self, window_id: WindowId) {
        if self.selection_window == Some(window_id) {
            self.selection_window = None;
        }
        self.close_window(window_id);
    }

    /// Carry out a Stop or Discard pressed on the recording panel.
    pub(super) fn handle_panel_action(
        &mut self,
        event_loop: &ActiveEventLoop,
        action: PanelAction,
    ) {
        let RecordingState::Recording { id } = self.recording_state else {
            tracing::debug!("the recording panel acted after the recording ended");
            return;
        };
        let event = match action {
            PanelAction::Stop => RecordingEvent::Stop { id },
            PanelAction::Discard => RecordingEvent::Discard { id },
        };
        self.handle_recording_event(event_loop, event);
    }
}

#[cfg(test)]
#[path = "recording_tests.rs"]
mod tests;
