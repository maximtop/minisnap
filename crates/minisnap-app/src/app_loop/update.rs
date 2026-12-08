use minisnap_core::update::app_bundle::effective_channel;
use minisnap_core::update::feed::GitHubReleaseFeed;
use minisnap_core::update::install::{PreparedUpdate, SystemInstaller};
use winit::event_loop::ActiveEventLoop;

use crate::macos;
use crate::runtime;
use crate::update_state::{
    self, ActiveCheck, CheckAction, CheckOrigin, CheckOutcome, CheckPhase, HelperOutcome,
    InstallDecision, install_decision,
};

use super::AppState;

impl AppState {
    /// Version text the Preferences window shows for the running build.
    pub(super) fn running_version_label(&self) -> String {
        self.update
            .build
            .as_ref()
            .map(|build| build.version.short_version())
            .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string())
    }

    /// Start an update check, coalescing requests that are already in flight.
    pub(super) fn start_update_check(&mut self, origin: CheckOrigin) {
        let action = update_state::check_action(
            self.is_handing_off(),
            self.update.build.as_ref(),
            self.update.init_error.as_deref(),
            self.update.pending.is_some(),
            self.update.active,
            origin,
        );

        match action {
            CheckAction::Ignore => {}
            CheckAction::ReportFailedDiscovery { error } => {
                if origin == CheckOrigin::Tray {
                    self.notifier.send(
                        runtime::NOTIFICATION_TITLE,
                        &update_state::check_failed_message(&error),
                    );
                }
            }
            CheckAction::ReportUnavailable => {
                if origin == CheckOrigin::Tray {
                    update_state::report_unavailable(self.notifier.as_ref());
                }
            }
            CheckAction::JoinManual { phase } => {
                self.update.mark_manual(origin);
                if origin == CheckOrigin::Tray
                    && let CheckPhase::Preparing { version } = phase
                {
                    self.notifier.send(
                        runtime::NOTIFICATION_TITLE,
                        &update_state::downloading_message(&version),
                    );
                }
            }
            CheckAction::WaitForDiscovery => {
                self.update.manual_after_init = self.update.manual_after_init.max(Some(origin));
            }
            CheckAction::Start => {
                let Some(current) = self.update.build.as_ref().map(|build| build.version) else {
                    return;
                };
                let id = self.update.next_request_id();
                let channel = self.update.channel.unwrap_or_default();
                let url = self.config.update_feed_url.clone();
                self.update.last_check = None;
                self.update.active = Some(ActiveCheck {
                    id,
                    origin,
                    phase: CheckPhase::Checking,
                });
                runtime::spawn_update_check(
                    &self.async_rt,
                    GitHubReleaseFeed::new(url),
                    current,
                    channel,
                    id,
                    self.proxy.clone(),
                );
            }
        }
    }

    /// Handle the tray item: install a waiting update, or check for one.
    pub(super) fn handle_update_menu(&mut self) {
        if self.update.pending.is_some() {
            self.request_install(CheckOrigin::Tray);
        } else {
            self.start_update_check(CheckOrigin::Tray);
        }
    }

    /// Install a verified update, asking first when closing loses something.
    pub(super) fn request_install(&mut self, origin: CheckOrigin) {
        if self.is_handing_off() {
            tracing::debug!(
                ?origin,
                "the install request is ignored while the app hands off"
            );
            return;
        }
        let (Some(_), Some(version)) = (self.update.pending.as_ref(), self.update.pending_version)
        else {
            tracing::debug!(?origin, "no verified update is ready to install");
            return;
        };

        let context = self.window_host.update_window_summary();
        let Some(dialog) =
            update_state::install_dialog(&version.short_version(), &context, &self.busy)
        else {
            self.begin_install_now();
            return;
        };

        macos::activate_app();
        if macos::confirm_install_update(&dialog.title, &dialog.body, dialog.offer_install) {
            self.begin_install_now();
        } else {
            tracing::debug!(?origin, "the install was postponed");
        }
    }

    /// Close every window without a prompt and hand off once the work settles.
    ///
    /// The Server Host Key prompt stays open so an upload that waits on it is
    /// not cancelled.
    fn begin_install_now(&mut self) {
        self.update.installing = true;
        for window_id in self.window_host.window_ids() {
            if self.window_host.is_host_key_prompt(window_id) {
                continue;
            }
            self.close_window_now(window_id);
        }
        self.maybe_install_update();
    }

    /// Apply the startup discovery result.
    pub(super) fn handle_update_initialized(
        &mut self,
        result: Result<minisnap_core::update::app_bundle::RunningBuild, String>,
    ) {
        match result {
            Ok(build) => {
                let version = build.version;
                let enabled = build.updates_enabled;
                let root = build.root.clone();
                self.update.build = Some(build);
                self.update.channel = Some(effective_channel(self.config.update_channel, &version));
                self.update.init_error = None;

                if enabled {
                    runtime::spawn_update_schedule(&self.async_rt, self.proxy.clone());
                } else if let Some(root) = root {
                    tracing::info!(
                        path = %root.display(),
                        "automatic updates are disabled: the app bundle folder is not writable"
                    );
                } else {
                    tracing::debug!(
                        "automatic updates are disabled: minisnap is not running from an app bundle"
                    );
                }

                if let Some(old) = self.updated_from.take() {
                    tracing::info!(
                        from = %old.short_version(),
                        to = %version.short_version(),
                        "the update relaunched the app"
                    );
                    self.notifier.send(
                        runtime::NOTIFICATION_TITLE,
                        &update_state::updated_message(&version),
                    );
                }

                if let Some(origin) = self.update.manual_after_init.take() {
                    self.start_update_check(origin);
                }
            }
            Err(err) => {
                tracing::warn!(error = %err, "the running build could not be identified; updates are disabled");
                self.update.init_error = Some(err.clone());
                if let Some(origin) = self.update.manual_after_init.take()
                    && origin == CheckOrigin::Tray
                {
                    self.notifier.send(
                        runtime::NOTIFICATION_TITLE,
                        &update_state::check_failed_message(&err),
                    );
                }
            }
        }
    }

    /// Store a checked release and start preparing it.
    pub(super) fn handle_update_checked(
        &mut self,
        id: u64,
        result: Result<Option<minisnap_core::update::feed::Release>, String>,
    ) {
        if !self.update.accepts_checked(id) {
            tracing::debug!(id, "a stale update check result was ignored");
            return;
        }
        let origin = self
            .update
            .active
            .map(|active| active.origin)
            .unwrap_or(CheckOrigin::Automatic);
        update_state::report_check_result(origin, &result, self.notifier.as_ref());

        match result {
            Ok(Some(release)) => {
                let version = release.version;
                let Some(app) = self
                    .update
                    .build
                    .as_ref()
                    .and_then(|build| build.root.clone())
                else {
                    tracing::warn!("a release was found but the running app bundle is unknown");
                    self.update.active = None;
                    self.update.last_check = Some(CheckOutcome::Failed(
                        "the app bundle is unknown".to_string(),
                    ));
                    return;
                };

                self.update.active = Some(ActiveCheck {
                    id,
                    origin,
                    phase: CheckPhase::Preparing { version },
                });
                runtime::spawn_update_prepare(
                    &self.async_rt,
                    SystemInstaller::new(),
                    release,
                    app,
                    id,
                    self.proxy.clone(),
                );
            }
            Ok(None) => {
                self.update.active = None;
                self.update.last_check = Some(CheckOutcome::UpToDate);
            }
            Err(err) => {
                self.update.active = None;
                self.update.last_check = Some(CheckOutcome::Failed(err));
            }
        }
    }

    /// Store a verified candidate and act on who asked for it.
    pub(super) fn handle_update_ready(&mut self, id: u64, result: Result<PreparedUpdate, String>) {
        let origin = self
            .update
            .active
            .map(|active| active.origin)
            .unwrap_or(CheckOrigin::Automatic);
        let pending_version = self.update.active.and_then(|active| match active.phase {
            CheckPhase::Preparing { version } => Some(version),
            CheckPhase::Checking => None,
        });
        let Some(result) = self.update.receive_ready(id, result) else {
            tracing::debug!(id, "a stale prepared update was discarded");
            return;
        };

        match result {
            Ok(update) => {
                self.update.pending = Some(update);
                self.update.pending_version = pending_version;
                match origin {
                    CheckOrigin::Tray => self.request_install(CheckOrigin::Tray),
                    CheckOrigin::Preferences | CheckOrigin::Automatic => {
                        self.maybe_install_update()
                    }
                }
            }
            Err(err) => {
                tracing::warn!(error = %err, "the update could not be prepared");
                self.update.last_check = Some(CheckOutcome::Failed(err.clone()));
                if origin == CheckOrigin::Tray {
                    self.notifier.send(
                        runtime::NOTIFICATION_TITLE,
                        &format!("The update could not be prepared: {err}"),
                    );
                }
            }
        }
    }

    /// Install a verified update now that no window is open.
    pub(super) fn maybe_install_update(&mut self) {
        if self.quitting || self.relaunch_in_flight {
            return;
        }
        if install_decision(
            self.update.pending.is_some(),
            self.window_host.update_window_count(),
            self.busy.in_flight(),
        ) != InstallDecision::InstallNow
        {
            return;
        }
        let Some(old) = self.update.build.as_ref().map(|build| build.version) else {
            return;
        };
        let Some(update) = self.update.pending.take() else {
            return;
        };
        let new = self.update.pending_version.take();
        if let Some(new) = new {
            tracing::info!(
                from = %old.short_version(),
                to = %new.short_version(),
                "handing off to the update helper"
            );
        } else {
            tracing::info!(
                from = %old.short_version(),
                "handing off to the update helper"
            );
        }
        self.update.helper_starting = true;
        runtime::spawn_update_helper(SystemInstaller::new(), update, old, self.proxy.clone());
    }

    /// Push the tray label and the Preferences row from the current state.
    pub(super) fn sync_update_ui(&mut self) {
        let ready = self.update.pending.is_some();
        if let Some(tray) = self._tray.as_mut() {
            tray.set_update_ready(ready);
        }
        let row = self.update.row();
        self.window_host.set_update_row(row);
    }

    /// Apply the helper start result: quit on success, keep running on failure.
    pub(super) fn handle_update_helper_started(
        &mut self,
        event_loop: &ActiveEventLoop,
        result: Result<(), String>,
    ) {
        match self
            .update
            .finish_helper_start(result, self.notifier.as_ref())
        {
            HelperOutcome::Exit => event_loop.exit(),
            HelperOutcome::Continue => {}
        }
    }
}
