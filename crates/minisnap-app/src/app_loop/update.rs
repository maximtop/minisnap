use minisnap_core::update::app_bundle::effective_channel;
use minisnap_core::update::feed::GitHubReleaseFeed;
use minisnap_core::update::install::{PreparedUpdate, SystemInstaller};
use winit::event_loop::ActiveEventLoop;

use crate::runtime;
use crate::update_state::{
    self, ActiveCheck, CheckAction, CheckPhase, HelperOutcome, InstallDecision, install_decision,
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
    pub(super) fn start_update_check(&mut self, manual: bool) {
        let action = update_state::check_action(
            self.is_handing_off(),
            self.update.build.as_ref(),
            self.update.init_error.as_deref(),
            self.update.pending.is_some(),
            self.update.active,
            manual,
        );

        match action {
            CheckAction::Ignore => {}
            CheckAction::ReportFailedDiscovery { error } => self.notifier.send(
                runtime::NOTIFICATION_TITLE,
                &update_state::check_failed_message(&error),
            ),
            CheckAction::ReportUnavailable => {
                update_state::report_unavailable(self.notifier.as_ref());
            }
            CheckAction::ReportPending => self.notifier.send(
                runtime::NOTIFICATION_TITLE,
                update_state::UPDATE_READY_MESSAGE,
            ),
            CheckAction::JoinManual { phase } => {
                self.update.mark_manual();
                if let CheckPhase::Preparing { version } = phase {
                    self.notifier.send(
                        runtime::NOTIFICATION_TITLE,
                        &update_state::downloading_message(&version),
                    );
                }
            }
            CheckAction::WaitForDiscovery => self.update.manual_after_init = true,
            CheckAction::Start => {
                let Some(current) = self.update.build.as_ref().map(|build| build.version) else {
                    return;
                };
                let id = self.update.next_request_id();
                let channel = self.update.channel.unwrap_or_default();
                let url = self.config.update_feed_url.clone();
                self.update.active = Some(ActiveCheck {
                    id,
                    manual,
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

                if self.update.manual_after_init {
                    self.update.manual_after_init = false;
                    self.start_update_check(true);
                }
            }
            Err(err) => {
                tracing::warn!(error = %err, "the running build could not be identified; updates are disabled");
                self.update.init_error = Some(err.clone());
                if self.update.manual_after_init {
                    self.update.manual_after_init = false;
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
        let manual = self.update.active.is_some_and(|active| active.manual);
        update_state::report_check_result(manual, &result, self.notifier.as_ref());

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
                    return;
                };

                self.update.active = Some(ActiveCheck {
                    id,
                    manual,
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
            Ok(None) | Err(_) => self.update.active = None,
        }
    }

    /// Store a verified candidate and install it when the app is idle.
    pub(super) fn handle_update_ready(&mut self, id: u64, result: Result<PreparedUpdate, String>) {
        let manual = self.update.active.is_some_and(|active| active.manual);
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
                if manual
                    && install_decision(
                        true,
                        self.window_host.update_window_count(),
                        self.busy.in_flight(),
                    ) == InstallDecision::Wait
                {
                    self.notifier.send(
                        runtime::NOTIFICATION_TITLE,
                        update_state::UPDATE_READY_MESSAGE,
                    );
                }
                self.maybe_install_update();
            }
            Err(err) => {
                tracing::warn!(error = %err, "the update could not be prepared");
                if manual {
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
