use std::sync::Arc;

use minisnap_core::config::{AppConfig, OnboardingStage};
use winit::event_loop::ActiveEventLoop;
use winit::window::WindowId;

use crate::macos;
use crate::onboarding_state::{self, Effect, LaunchDecision, OnboardingWindowState};
use crate::onboarding_ui::OnboardingAction;
use crate::runtime;

use super::AppState;

/// What a denied capture does while the onboarding window is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DeniedCaptureAction {
    /// Bring this onboarding window to the front.
    FocusOnboarding(WindowId),
    /// Show the permission dialog.
    ShowAlert,
}

/// Pick the denied-capture route for the open onboarding window.
fn denied_capture_action(onboarding_window: Option<WindowId>) -> DeniedCaptureAction {
    match onboarding_window {
        Some(window_id) => DeniedCaptureAction::FocusOnboarding(window_id),
        None => DeniedCaptureAction::ShowAlert,
    }
}

impl AppState {
    /// Act on the startup onboarding decision exactly once.
    pub(super) fn start_pending_onboarding(&mut self, event_loop: &ActiveEventLoop) {
        let Some(decision) = self.pending_onboarding.take() else {
            return;
        };

        match decision {
            LaunchDecision::Skip => {}
            LaunchDecision::Complete => {
                self.persist_onboarding_stage(OnboardingStage::Completed);
            }
            LaunchDecision::Open(screen) => self.open_onboarding_window(event_loop, screen),
        }
    }

    /// Open the onboarding window on one screen.
    fn open_onboarding_window(
        &mut self,
        event_loop: &ActiveEventLoop,
        screen: onboarding_state::OnboardingScreen,
    ) {
        if self.is_handing_off() {
            tracing::debug!("the onboarding window is deferred while the app hands off");
            return;
        }

        let state = OnboardingWindowState::new(screen, self.config.hotkeys.capture_area.clone());
        match self.window_host.open_onboarding(event_loop, state) {
            Ok(_) => {
                self.sync_dock_icon();
                macos::activate_app();
            }
            Err(err) => tracing::error!(error = %err, "the onboarding window was not created"),
        }
    }

    /// Save the onboarding stage and update the in-memory copy.
    fn persist_onboarding_stage(&mut self, stage: OnboardingStage) {
        self.config.onboarding_stage = stage;

        if let Err(err) = AppConfig::save_onboarding_stage(&self.config_path, stage) {
            tracing::warn!(
                error = %err,
                stage = ?stage,
                "the onboarding stage could not be saved"
            );
        }
    }

    /// Apply one onboarding action and carry out its effects in order.
    pub(super) fn handle_onboarding_action(
        &mut self,
        window_id: WindowId,
        action: OnboardingAction,
    ) {
        let Some(state) = self.window_host.onboarding_state_mut(window_id) else {
            tracing::debug!(
                window_id = ?window_id,
                "an onboarding action arrived for a closed window"
            );
            return;
        };
        onboarding_state::clear_helper_error(state, action);

        let (next, effects) = onboarding_state::transition(state.screen, action);
        if let Some(next) = next {
            state.screen = next;
        }
        let closes = next.is_none();

        for effect in effects {
            self.run_onboarding_effect(window_id, effect);
        }

        if closes {
            self.close_window(window_id);
        } else {
            self.window_host.request_onboarding_redraw(window_id);
        }
    }

    /// Carry out one effect of an onboarding transition.
    fn run_onboarding_effect(&mut self, window_id: WindowId, effect: Effect) {
        match effect {
            Effect::RequestAccess => {
                let granted = self.capture.request_permission();
                tracing::info!(granted, "screen recording access was requested");
            }
            Effect::OpenSettings => {
                if let Err(err) = macos::open_screen_recording_settings() {
                    tracing::warn!(error = %err, "Screen Recording settings were not opened");
                }
            }
            Effect::PersistStage(stage) => self.persist_onboarding_stage(stage),
            Effect::Relaunch => self.start_relaunch(window_id),
        }
    }

    /// Start the detached helper that reopens minisnap after this process exits.
    fn start_relaunch(&mut self, window_id: WindowId) {
        if self.relaunch_in_flight {
            tracing::debug!(
                window_id = ?window_id,
                "a relaunch is already in flight"
            );
            return;
        }
        if self.update.helper_starting {
            tracing::debug!(
                window_id = ?window_id,
                "the relaunch is deferred while the update helper starts"
            );
            return;
        }

        self.relaunch_in_flight = true;
        runtime::spawn_relaunch_helper(
            Arc::clone(&self.relaunch_launcher),
            window_id,
            self.proxy.clone(),
        );
    }

    /// Apply the result of starting the relaunch helper.
    pub(super) fn handle_relaunch_helper_started(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        result: Result<(), String>,
    ) {
        let outcome = onboarding_state::finish_relaunch(&mut self.relaunch_in_flight, result);
        match outcome {
            onboarding_state::RelaunchOutcome::Exit => {
                tracing::info!("handing off to the relaunch helper");
                event_loop.exit();
            }
            onboarding_state::RelaunchOutcome::Failed(error) => {
                tracing::warn!(
                    error = %error,
                    window_id = ?window_id,
                    "the relaunch helper did not start"
                );
                if let Some(state) = self.window_host.onboarding_state_mut(window_id) {
                    state.helper_error = Some(error);
                    self.window_host.request_onboarding_redraw(window_id);
                }
                self.maybe_install_update();
            }
        }
    }

    /// Focus the onboarding window or show the permission dialog.
    pub(super) fn report_denied_capture(&mut self) {
        match denied_capture_action(self.window_host.onboarding_window_id()) {
            DeniedCaptureAction::FocusOnboarding(window_id) => {
                self.window_host.focus_onboarding(window_id);
                macos::activate_app();
            }
            DeniedCaptureAction::ShowAlert => {
                runtime::show_permission_alert(self.capture.as_ref());
            }
        }
    }
}

#[cfg(test)]
#[path = "onboarding_tests.rs"]
mod tests;
