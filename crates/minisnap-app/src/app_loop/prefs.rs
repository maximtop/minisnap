#[cfg(feature = "gdrive")]
use std::path::Path;

use minisnap_core::config::{AppConfig, OnboardingStage, ToolDefaults};
use minisnap_core::update::app_bundle::effective_channel;
use winit::event_loop::ActiveEventLoop;
use winit::window::WindowId;

use crate::events::AppEvent;
use crate::macos;
use crate::prefs_state::{PrefsReloadOutcome, PrefsSaveOutcome, PrefsState};
use crate::prefs_ui::PrefsAction;
use crate::runtime;
use crate::update_state::CheckOrigin;

use super::{AppState, empty_hotkey_bindings};

/// Error text when the file at `path` is malformed, `None` when it is absent
/// or readable.
#[cfg(feature = "gdrive")]
pub(super) fn config_load_error_at(path: &Path) -> Option<String> {
    AppConfig::load_existing(path)
        .err()
        .map(|err| err.to_string())
}

/// Where an applied configuration came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ConfigSource {
    /// Read again from `config.toml`.
    Disk,
    /// A Preferences save that may predate an onboarding transition.
    Preferences,
}

/// The onboarding stage to apply with a configuration.
fn applied_onboarding_stage(
    source: ConfigSource,
    loaded: OnboardingStage,
    live: OnboardingStage,
) -> OnboardingStage {
    match source {
        ConfigSource::Disk => loaded,
        ConfigSource::Preferences => live,
    }
}

/// Return the live tool defaults and their saved baseline for this config source.
fn applied_tool_defaults(
    source: ConfigSource,
    saved_on_disk: ToolDefaults,
    live: ToolDefaults,
    last_saved: ToolDefaults,
) -> (ToolDefaults, ToolDefaults) {
    match source {
        ConfigSource::Disk => {
            let mut merged = saved_on_disk;
            merged.apply_changes(live.changes_since(last_saved));
            (merged, saved_on_disk)
        }
        ConfigSource::Preferences => (live, last_saved),
    }
}

impl AppState {
    pub(super) fn open_preferences(&mut self, event_loop: &ActiveEventLoop) {
        if self.is_handing_off() {
            tracing::debug!("Preferences is deferred while the app hands off");
            return;
        }
        self.refresh_config_load_error();
        if self.window_host.focus_preferences().is_some() {
            macos::activate_app();
            return;
        }

        let warnings = self
            ._hotkeys
            .as_ref()
            .map(|registry| registry.warnings.clone())
            .unwrap_or_default();
        let effective = self
            .update
            .build
            .as_ref()
            .map(|build| effective_channel(self.config.update_channel, &build.version))
            .unwrap_or_default();
        let mut state = PrefsState::from_config_and_secrets(
            &self.config,
            self.secrets.as_ref(),
            warnings,
            self.config_load_error.clone(),
            effective,
        );
        state.running_version = self.running_version_label();
        state.update_row = self.update.row(&self.busy);

        match self.window_host.open_preferences(event_loop, state) {
            Ok(_) => {
                self.sync_dock_icon();
                macos::activate_app();
            }
            Err(err) => tracing::error!(error = %err, "the Preferences window was not created"),
        }
    }

    /// Re-read a previously broken `config.toml` without requiring a restart.
    pub(super) fn refresh_config_load_error(&mut self) {
        if self.config_load_error.is_none() {
            return;
        }

        match AppConfig::load(&self.config_path) {
            Ok(config) => {
                self.config_load_error = None;
                self.apply_config(config, ConfigSource::Disk);
            }
            Err(err) => self.config_load_error = Some(err.to_string()),
        }
    }

    fn save_preferences(&mut self) {
        let editor_window = self.window_host.editor_window_frame();
        self.config.editor_window = editor_window;
        if let Some(state) = self.window_host.prefs_state_mut() {
            state.onboarding_stage = self.config.onboarding_stage;
            state.set_tool_defaults(self.config.tool_defaults);
        }
        let outcome = self.window_host.prefs_state_mut().map(|state| {
            state.request_save(&self.config_path, self.secrets.as_ref(), editor_window)
        });

        match outcome {
            Some(PrefsSaveOutcome::Saved(config)) => {
                self.last_saved_tool_defaults = config.tool_defaults;
                self.config_load_error = None;
                if let Some(state) = self.window_host.prefs_state_mut() {
                    state.note_saved();
                }
                self.window_host.request_prefs_redraw();
                let _ = self.proxy.send_event(AppEvent::ConfigUpdated { config });
            }
            Some(PrefsSaveOutcome::PromptedMalformed(error)) => {
                self.config_load_error = Some(error);
                self.window_host.request_prefs_redraw();
            }
            Some(PrefsSaveOutcome::PromptedRepaired) => {
                self.window_host.request_prefs_redraw();
            }
            Some(PrefsSaveOutcome::Error(_)) => self.window_host.request_prefs_redraw(),
            None => {}
        }
    }

    fn confirm_overwrite_preferences(&mut self) {
        let editor_window = self.window_host.editor_window_frame();
        self.config.editor_window = editor_window;
        if let Some(state) = self.window_host.prefs_state_mut() {
            state.onboarding_stage = self.config.onboarding_stage;
            state.set_tool_defaults(self.config.tool_defaults);
        }
        let result = self.window_host.prefs_state_mut().map(|state| {
            state.confirm_overwrite(&self.config_path, self.secrets.as_ref(), editor_window)
        });

        match result {
            Some(Ok(config)) => {
                self.last_saved_tool_defaults = config.tool_defaults;
                self.config_load_error = None;
                if let Some(state) = self.window_host.prefs_state_mut() {
                    state.note_saved();
                }
                self.window_host.request_prefs_redraw();
                let _ = self.proxy.send_event(AppEvent::ConfigUpdated {
                    config: Box::new(config),
                });
            }
            Some(Err(err)) => self.set_prefs_status(err, true),
            None => {}
        }
    }

    fn reload_preferences(&mut self) {
        let outcome = self
            .window_host
            .prefs_state_mut()
            .map(|state| state.reload_from_disk(&self.config_path, self.secrets.as_ref()));

        match outcome {
            Some(PrefsReloadOutcome::Reloaded(config)) => {
                self.apply_config(*config, ConfigSource::Disk);
                self.window_host.request_prefs_redraw();
            }
            Some(PrefsReloadOutcome::Error(error)) => {
                self.config_load_error = Some(error);
                self.window_host.request_prefs_redraw();
            }
            None => {}
        }
    }

    fn cancel_overwrite_preferences(&mut self) {
        if let Some(state) = self.window_host.prefs_state_mut() {
            state.cancel_overwrite();
        }
        self.window_host.request_prefs_redraw();
    }

    pub(super) fn set_prefs_status(&mut self, message: String, is_error: bool) {
        if let Some(state) = self.window_host.prefs_state_mut() {
            state.status_banner = Some((message, is_error));
        }
        self.window_host.request_prefs_redraw();
    }

    fn test_sftp_connection(&mut self) {
        let prepared = self.window_host.prefs_state_mut().map(|state| {
            match state.build_sftp_config_for_test() {
                Ok(config) => {
                    let secrets = state.build_sftp_test_secrets();
                    state.sftp_test_in_progress = true;
                    state.status_banner = None;
                    Ok((config, secrets))
                }
                Err(err) => Err(err),
            }
        });

        match prepared {
            Some(Ok((config, secrets))) => {
                self.window_host.request_prefs_redraw();
                self.busy.start_sftp_test();
                runtime::spawn_sftp_test(&self.async_rt, config, secrets, self.proxy.clone());
            }
            Some(Err(err)) => self.window_host.update_sftp_test_result(Err(err)),
            None => {}
        }
    }

    pub(super) fn apply_config(&mut self, mut config: AppConfig, source: ConfigSource) {
        let previous_channel = self.update.channel;
        let previous_url = self.config.update_feed_url.clone();
        config.onboarding_stage = applied_onboarding_stage(
            source,
            config.onboarding_stage,
            self.config.onboarding_stage,
        );
        (config.tool_defaults, self.last_saved_tool_defaults) = applied_tool_defaults(
            source,
            config.tool_defaults,
            self.config.tool_defaults,
            self.last_saved_tool_defaults,
        );
        self.config = config;
        if let Some(state) = self.window_host.prefs_state_mut() {
            state.set_tool_defaults(self.config.tool_defaults);
        }
        if self.window_host.editor_window_frame().is_none() {
            self.window_host
                .set_editor_window_frame(self.config.editor_window);
        }
        self.window_host.set_theme(self.config.theme);
        self.window_host
            .set_onboarding_capture_area(&self.config.hotkeys.capture_area);
        self._hotkeys = None;
        self.config_load_error = None;

        if let Some(tray) = &self._tray {
            tray.update_hotkeys(&self.config.hotkeys);
        }

        match macos::register_hotkeys(&self.config.hotkeys) {
            Ok(registry) => {
                let warnings = registry.warnings.clone();
                for warning in &warnings {
                    tracing::warn!("{warning}");
                }
                self.store_hotkey_bindings(&registry.bindings);
                self._hotkeys = Some(registry);
                self.window_host.update_hotkey_warnings(warnings);
            }
            Err(err) => {
                tracing::error!(error = %err, "the global hotkeys were not registered");
                self.store_hotkey_bindings(&empty_hotkey_bindings());
                self.window_host.update_hotkey_warnings(vec![err]);
            }
        }

        self.update.channel = self
            .update
            .build
            .as_ref()
            .map(|build| effective_channel(self.config.update_channel, &build.version));
        if self.update.channel != previous_channel || self.config.update_feed_url != previous_url {
            self.update.invalidate();
            if self
                .update
                .build
                .as_ref()
                .is_some_and(|build| build.updates_enabled)
            {
                self.start_update_check(CheckOrigin::Automatic);
            }
        }
    }

    pub(super) fn handle_prefs_action(&mut self, window_id: WindowId, action: PrefsAction) {
        match action {
            PrefsAction::None => {}
            PrefsAction::Save => self.save_preferences(),
            PrefsAction::TestSftp => self.test_sftp_connection(),
            #[cfg(feature = "gdrive")]
            PrefsAction::ConnectGDrive => self.connect_gdrive(),
            #[cfg(feature = "gdrive")]
            PrefsAction::DisconnectGDrive => self.disconnect_gdrive(),
            PrefsAction::Close => self.close_window(window_id),
            PrefsAction::CheckForUpdates => self.start_update_check(CheckOrigin::Preferences),
            PrefsAction::InstallAndRelaunch => self.request_install(CheckOrigin::Preferences),
            PrefsAction::ConfirmOverwrite => self.confirm_overwrite_preferences(),
            PrefsAction::ReloadConfig => self.reload_preferences(),
            PrefsAction::CancelOverwrite => self.cancel_overwrite_preferences(),
        }
    }
}

#[cfg(test)]
#[path = "prefs_tests.rs"]
mod tests;
