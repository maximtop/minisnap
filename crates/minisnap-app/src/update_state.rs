use minisnap_core::config::UpdateChannel;
use minisnap_core::notify::Notifier;
use minisnap_core::update::app_bundle::RunningBuild;
use minisnap_core::update::feed::Release;
use minisnap_core::update::install::PreparedUpdate;
use minisnap_core::update::version::AppVersion;

use crate::runtime::NOTIFICATION_TITLE;

/// Message a manual check sends when the running build is current.
pub(crate) const UP_TO_DATE_MESSAGE: &str = "Minisnap is up to date";

/// Message a manual check sends when this build cannot install updates.
pub(crate) const UPDATE_UNAVAILABLE_MESSAGE: &str =
    "Automatic updates are unavailable for this build";

/// Tray item text while a verified update waits to install.
const INSTALL_UPDATE_LABEL: &str = "Install Update...";

/// Tray item text when no verified update waits.
const CHECK_FOR_UPDATES_LABEL: &str = "Check for Updates";

/// Dialog line that names the busy work delaying the install.
const WORK_WAITING_BODY: &str = "minisnap relaunches when the current work finishes";

/// Preferences row text while an install waits for busy work.
const WORK_WAITING_ROW: &str = "Installs when the current work finishes";

/// Dialog line used when the closing windows lose nothing listed.
const CLOSE_AND_RELAUNCH_BODY: &str = "minisnap closes its windows and relaunches";

/// Dialog line shown while a recording blocks the install.
const RECORDING_BODY: &str =
    "Stop the recording to install the update. It installs by itself once minisnap is idle.";

/// Who asked for an update check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CheckOrigin {
    /// The scheduled or configuration-triggered check.
    Automatic,
    /// The menu bar item.
    Tray,
    /// The **Check for Updates** button in Preferences.
    Preferences,
}

impl CheckOrigin {
    /// Whether the user asked for this check.
    fn is_manual(self) -> bool {
        matches!(self, Self::Tray | Self::Preferences)
    }
}

/// What to do with a verified update right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallDecision {
    /// There is no verified update.
    None,
    /// An update is ready but a minisnap window is open.
    Wait,
    /// An update is ready and the app is idle.
    InstallNow,
}

/// Counts background work that must finish before an update may install.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct BusyWork {
    captures: usize,
    clipboard_reads: usize,
    uploads: usize,
    copies: usize,
    recordings: usize,
    exports: usize,
    #[cfg(feature = "gdrive")]
    gdrive_auths: usize,
    sftp_tests: usize,
}

impl BusyWork {
    /// Mark a capture as started.
    pub(crate) fn start_capture(&mut self) {
        self.captures = self.captures.saturating_add(1);
    }

    /// Mark a capture result as handled, whatever its outcome.
    pub(crate) fn finish_capture(&mut self) {
        self.captures = self.captures.saturating_sub(1);
    }

    /// Whether a capture is already running.
    pub(crate) fn has_capture(&self) -> bool {
        self.captures > 0
    }

    /// Mark a clipboard read as started.
    pub(crate) fn start_clipboard_read(&mut self) {
        self.clipboard_reads = self.clipboard_reads.saturating_add(1);
    }

    /// Mark a clipboard read result as handled.
    pub(crate) fn finish_clipboard_read(&mut self) {
        self.clipboard_reads = self.clipboard_reads.saturating_sub(1);
    }

    /// Mark an upload as started.
    pub(crate) fn start_upload(&mut self) {
        self.uploads = self.uploads.saturating_add(1);
    }

    /// Mark an upload result as handled, including failures and closed editors.
    pub(crate) fn finish_upload(&mut self) {
        self.uploads = self.uploads.saturating_sub(1);
    }

    /// Mark a Copy to clipboard as started.
    pub(crate) fn start_copy(&mut self) {
        self.copies = self.copies.saturating_add(1);
    }

    /// Mark a Copy result as handled.
    pub(crate) fn finish_copy(&mut self) {
        self.copies = self.copies.saturating_sub(1);
    }

    /// Mark a recording or its area selection as started.
    pub(crate) fn start_recording(&mut self) {
        self.recordings = self.recordings.saturating_add(1);
    }

    /// Mark a recording result as handled, including failures and discards.
    pub(crate) fn finish_recording(&mut self) {
        self.recordings = self.recordings.saturating_sub(1);
    }

    /// Whether a recording or its area selection is running.
    pub(crate) fn has_recording(&self) -> bool {
        self.recordings > 0
    }

    /// Mark an export as started.
    pub(crate) fn start_export(&mut self) {
        self.exports = self.exports.saturating_add(1);
    }

    /// Mark an export result as handled, including failures and closed windows.
    pub(crate) fn finish_export(&mut self) {
        self.exports = self.exports.saturating_sub(1);
    }

    /// Mark a Google Drive connection attempt as started.
    #[cfg(feature = "gdrive")]
    pub(crate) fn start_gdrive_auth(&mut self) {
        self.gdrive_auths = self.gdrive_auths.saturating_add(1);
    }

    /// Mark a Google Drive connection result as handled.
    #[cfg(feature = "gdrive")]
    pub(crate) fn finish_gdrive_auth(&mut self) {
        self.gdrive_auths = self.gdrive_auths.saturating_sub(1);
    }

    /// Mark an SFTP connection test as started.
    pub(crate) fn start_sftp_test(&mut self) {
        self.sftp_tests = self.sftp_tests.saturating_add(1);
    }

    /// Mark an SFTP connection test result as handled.
    pub(crate) fn finish_sftp_test(&mut self) {
        self.sftp_tests = self.sftp_tests.saturating_sub(1);
    }

    /// Number of jobs still in flight.
    pub(crate) fn in_flight(&self) -> usize {
        let total = self.captures
            + self.clipboard_reads
            + self.uploads
            + self.copies
            + self.recordings
            + self.exports
            + self.sftp_tests;
        #[cfg(feature = "gdrive")]
        let total = total + self.gdrive_auths;
        total
    }
}

/// Decide whether to install a verified update.
pub fn install_decision(
    has_verified_update: bool,
    window_count: usize,
    busy_work: usize,
) -> InstallDecision {
    match (has_verified_update, window_count, busy_work) {
        (false, _, _) => InstallDecision::None,
        (true, 0, 0) => InstallDecision::InstallNow,
        (true, _, _) => InstallDecision::Wait,
    }
}

/// What closing windows for an install loses, and what work still runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct InstallContext {
    /// Open editor windows.
    pub editors: usize,
    /// Open result windows.
    pub clips: usize,
    /// Whether the open Preferences window has unsaved changes.
    pub preferences_unsaved: bool,
    /// Windows that are neither an editor, a result, nor Preferences.
    pub other_windows: usize,
}

/// The native dialog shown before an install that has something to lose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InstallDialog {
    /// Alert title naming the update.
    pub title: String,
    /// Alert body listing what closing loses and what work still runs.
    pub body: String,
    /// Whether the alert offers **Install Now** beside **Later**.
    pub offer_install: bool,
}

/// Build the alert for an install, or `None` when it can proceed directly.
///
/// A clean Preferences window loses nothing, so it installs without a dialog.
pub(crate) fn install_dialog(
    version: &str,
    context: &InstallContext,
    busy: &BusyWork,
) -> Option<InstallDialog> {
    let title = format!("minisnap {version} is ready");

    if busy.has_recording() {
        return Some(InstallDialog {
            title,
            body: RECORDING_BODY.to_string(),
            offer_install: false,
        });
    }

    let only_clean_preferences = context.editors == 0
        && context.clips == 0
        && context.other_windows == 0
        && !context.preferences_unsaved;
    if only_clean_preferences && busy.in_flight() == 0 {
        return None;
    }

    let mut lines = Vec::new();
    match context.editors {
        0 => {}
        1 => lines.push("1 open image will close".to_string()),
        count => lines.push(format!("{count} open images will close")),
    }
    match context.clips {
        0 => {}
        1 => lines.push("1 recording window will close".to_string()),
        count => lines.push(format!("{count} recording windows will close")),
    }
    if context.preferences_unsaved {
        lines.push("Unsaved Preferences changes will be lost".to_string());
    }
    if busy.in_flight() > 0 {
        lines.push(WORK_WAITING_BODY.to_string());
    }
    if lines.is_empty() {
        lines.push(CLOSE_AND_RELAUNCH_BODY.to_string());
    }

    Some(InstallDialog {
        title,
        body: lines.join("\n"),
        offer_install: true,
    })
}

/// Tray item text for whether a verified update waits.
pub(crate) fn update_menu_label(pending: bool) -> &'static str {
    if pending {
        INSTALL_UPDATE_LABEL
    } else {
        CHECK_FOR_UPDATES_LABEL
    }
}

/// A user-facing status for one finished check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CheckOutcome {
    /// The running build is current.
    UpToDate,
    /// The check or the download failed.
    Failed(String),
}

/// The button one Preferences update row shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UpdateRowButton {
    /// Check again.
    Check,
    /// Install the verified update.
    Install,
}

/// The state of the **Software update** row in Preferences.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) enum UpdateRow {
    /// No check has finished in this session.
    #[default]
    NotChecked,
    /// A feed request is in flight.
    Checking,
    /// A selected release downloads and verifies.
    Downloading(String),
    /// The running build is current.
    UpToDate,
    /// A verified update waits for the user.
    Ready(String),
    /// An install was chosen and waits for the current work to finish.
    InstallsWhenIdle,
    /// The last check or download failed.
    Failed(String),
    /// This build cannot install updates.
    Unavailable,
}

impl UpdateRow {
    /// Status text shown left of the button.
    pub(crate) fn text(&self) -> String {
        match self {
            Self::NotChecked => "Not checked yet".to_string(),
            Self::Checking => "Checking…".to_string(),
            Self::Downloading(version) => format!("Downloading {version}…"),
            Self::UpToDate => "Minisnap is up to date".to_string(),
            Self::Ready(version) => format!("Version {version} is ready"),
            Self::InstallsWhenIdle => WORK_WAITING_ROW.to_string(),
            Self::Failed(error) => format!("Update check failed: {error}"),
            Self::Unavailable => "Updates are unavailable for this build".to_string(),
        }
    }

    /// The single button shown right of the status text.
    pub(crate) fn button(&self) -> UpdateRowButton {
        match self {
            Self::Ready(_) | Self::InstallsWhenIdle => UpdateRowButton::Install,
            _ => UpdateRowButton::Check,
        }
    }

    /// Whether the button accepts a click.
    pub(crate) fn enabled(&self) -> bool {
        matches!(
            self,
            Self::NotChecked | Self::UpToDate | Self::Ready(_) | Self::Failed(_)
        )
    }

    /// Whether the status text uses a spinner.
    pub(crate) fn spinner(&self) -> bool {
        matches!(self, Self::Checking | Self::Downloading(_))
    }

    /// Whether the button is the primary install action.
    pub(crate) fn primary(&self) -> bool {
        matches!(self, Self::Ready(_))
    }
}

/// What one update check request should do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CheckAction {
    /// Do nothing.
    Ignore,
    /// A manual check found that startup discovery failed.
    ReportFailedDiscovery { error: String },
    /// A manual check found that this build cannot install updates.
    ReportUnavailable,
    /// A manual check found an update already waiting to install.
    ReportPending,
    /// A manual check joined the request in flight.
    JoinManual { phase: CheckPhase },
    /// A manual check arrived before startup discovery finished.
    WaitForDiscovery,
    /// Start a new feed request.
    Start,
}

/// Decide what an update check request does with the current state.
pub(crate) fn check_action(
    handing_off: bool,
    build: Option<&RunningBuild>,
    init_error: Option<&str>,
    pending: bool,
    active: Option<ActiveCheck>,
    origin: CheckOrigin,
) -> CheckAction {
    if handing_off {
        return CheckAction::Ignore;
    }
    let manual = origin.is_manual();

    let Some(build) = build else {
        return match init_error {
            Some(error) if manual => CheckAction::ReportFailedDiscovery {
                error: error.to_string(),
            },
            Some(_) => CheckAction::Ignore,
            None if manual => CheckAction::WaitForDiscovery,
            None => CheckAction::Ignore,
        };
    };

    if !build.updates_enabled {
        return if manual {
            CheckAction::ReportUnavailable
        } else {
            CheckAction::Ignore
        };
    }

    if pending {
        return if manual {
            CheckAction::ReportPending
        } else {
            CheckAction::Ignore
        };
    }

    if let Some(active) = active {
        return if manual {
            CheckAction::JoinManual {
                phase: active.phase,
            }
        } else {
            CheckAction::Ignore
        };
    }

    CheckAction::Start
}

/// How far one update request has progressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CheckPhase {
    /// Asking the feed for a newer release.
    Checking,
    /// Downloading and verifying the selected release.
    Preparing {
        /// Version being prepared.
        version: AppVersion,
    },
}

/// One update request whose result the app still accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ActiveCheck {
    /// Request identity carried through every event.
    pub id: u64,
    /// Who asked for this check.
    pub origin: CheckOrigin,
    /// Stage the request is in.
    pub phase: CheckPhase,
}

/// What the app does after the install helper starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HelperOutcome {
    /// The helper is running; quit so it can replace the bundle.
    Exit,
    /// The helper did not start; keep the app running.
    Continue,
}

/// Update fields owned by [`crate::app_loop::AppState`].
#[derive(Debug, Default)]
pub(crate) struct UpdateState {
    /// Running build, once startup discovery finishes.
    pub build: Option<RunningBuild>,
    /// Effective channel for the running build and configuration.
    pub channel: Option<UpdateChannel>,
    /// Last request identity handed out.
    pub last_request_id: u64,
    /// Request whose result the app still accepts.
    pub active: Option<ActiveCheck>,
    /// Verified update waiting for the app to go idle.
    pub pending: Option<PreparedUpdate>,
    /// Version of [`Self::pending`].
    pub pending_version: Option<AppVersion>,
    /// Whether the helper is starting and new windows must wait.
    pub helper_starting: bool,
    /// Whether the user chose **Install Now** and the app waits to hand off.
    pub installing: bool,
    /// A manual check arrived before startup discovery finished.
    pub manual_after_init: Option<CheckOrigin>,
    /// Why startup discovery failed, when it did.
    pub init_error: Option<String>,
    /// Result of the last finished check, shown in Preferences.
    pub last_check: Option<CheckOutcome>,
}

impl UpdateState {
    /// Hand out the next request identity.
    pub(crate) fn next_request_id(&mut self) -> u64 {
        self.last_request_id = self.last_request_id.wrapping_add(1);
        self.last_request_id
    }

    /// Whether a feed result belongs to the request in flight.
    pub(crate) fn accepts_checked(&self, id: u64) -> bool {
        self.active
            .is_some_and(|active| active.id == id && active.phase == CheckPhase::Checking)
    }

    /// Whether a prepared update belongs to the request in flight.
    pub(crate) fn accepts_ready(&self, id: u64) -> bool {
        self.active.is_some_and(|active| {
            active.id == id && matches!(active.phase, CheckPhase::Preparing { .. })
        })
    }

    /// Accept a prepared update only for the request in flight.
    ///
    /// A stale result is returned as `None`, so the caller drops it and its
    /// staging directory is cleaned up.
    pub(crate) fn receive_ready(
        &mut self,
        id: u64,
        result: Result<PreparedUpdate, String>,
    ) -> Option<Result<PreparedUpdate, String>> {
        if !self.accepts_ready(id) {
            return None;
        }
        self.active = None;
        Some(result)
    }

    /// Mark the request in flight as user-requested and report its phase.
    ///
    /// An automatic request takes the given origin. A request the user already
    /// owns keeps it, so the first manual origin wins.
    pub(crate) fn mark_manual(&mut self, origin: CheckOrigin) -> Option<CheckPhase> {
        let active = self.active.as_mut()?;
        if active.origin == CheckOrigin::Automatic {
            active.origin = origin;
        }
        Some(active.phase)
    }

    /// The status Preferences shows for this state.
    pub(crate) fn row(&self, busy: &BusyWork) -> UpdateRow {
        if self.pending.is_some() {
            if self.installing && busy.in_flight() > 0 {
                return UpdateRow::InstallsWhenIdle;
            }
            let version = self
                .pending_version
                .as_ref()
                .map(AppVersion::short_version)
                .unwrap_or_default();
            return UpdateRow::Ready(version);
        }

        if let Some(active) = self.active {
            return match active.phase {
                CheckPhase::Checking => UpdateRow::Checking,
                CheckPhase::Preparing { version } => {
                    UpdateRow::Downloading(version.short_version())
                }
            };
        }

        match &self.build {
            Some(build) if !build.updates_enabled => UpdateRow::Unavailable,
            None => match &self.init_error {
                Some(error) => UpdateRow::Failed(error.clone()),
                None => UpdateRow::NotChecked,
            },
            Some(_) => match &self.last_check {
                Some(CheckOutcome::UpToDate) => UpdateRow::UpToDate,
                Some(CheckOutcome::Failed(error)) => UpdateRow::Failed(error.clone()),
                None => UpdateRow::NotChecked,
            },
        }
    }

    /// Drop in-flight work and discard any staged candidate.
    ///
    /// Workers keep running; their results are discarded when they arrive. A
    /// chosen install that has not reached the helper is abandoned too, so the
    /// app never stays in handoff without an update to install.
    pub(crate) fn invalidate(&mut self) {
        self.active = None;
        self.pending = None;
        self.pending_version = None;
        self.last_check = None;
        self.installing = false;
        self.last_request_id = self.last_request_id.wrapping_add(1);
    }

    /// Apply the result of starting the install helper.
    pub(crate) fn finish_helper_start(
        &mut self,
        result: Result<(), String>,
        notifier: &dyn Notifier,
    ) -> HelperOutcome {
        match result {
            Ok(()) => HelperOutcome::Exit,
            Err(err) => {
                self.helper_starting = false;
                self.installing = false;
                tracing::warn!(error = %err, "the update helper did not start");
                notifier.send(
                    NOTIFICATION_TITLE,
                    &format!("The update could not be installed: {err}"),
                );
                HelperOutcome::Continue
            }
        }
    }
}

/// Report the result of one feed check.
///
/// A tray check always notifies. A Preferences check only updates its row, and
/// an automatic check only logs, so the user sees no notification unless they
/// asked for the check from the menu bar.
pub(crate) fn report_check_result(
    origin: CheckOrigin,
    result: &Result<Option<Release>, String>,
    notifier: &dyn Notifier,
) {
    match result {
        Ok(Some(release)) => tracing::info!(
            version = %release.version.short_version(),
            "an update is available"
        ),
        Ok(None) => tracing::info!("the running build is up to date"),
        Err(err) => {
            if origin.is_manual() {
                tracing::warn!(error = %err, "the manual update check failed");
            } else {
                tracing::warn!(error = %err, "the automatic update check failed");
            }
        }
    }

    if origin == CheckOrigin::Tray {
        report_manual_check(result, notifier);
    }
}

/// Send the message one tray check result produces.
pub(crate) fn report_manual_check(
    result: &Result<Option<Release>, String>,
    notifier: &dyn Notifier,
) {
    let message = match result {
        Ok(None) => UP_TO_DATE_MESSAGE.to_string(),
        Ok(Some(release)) => downloading_message(&release.version),
        Err(err) => check_failed_message(err),
    };
    notifier.send(NOTIFICATION_TITLE, &message);
}

/// The user-facing text for a failed update check.
pub(crate) fn check_failed_message(error: &str) -> String {
    format!("Update check failed: {error}")
}

/// Message that reports a download starting for `version`.
pub(crate) fn downloading_message(version: &AppVersion) -> String {
    format!("Downloading minisnap {} ...", version.short_version())
}

/// Report that this build cannot install updates.
pub(crate) fn report_unavailable(notifier: &dyn Notifier) {
    notifier.send(NOTIFICATION_TITLE, UPDATE_UNAVAILABLE_MESSAGE);
}

/// Message that reports a successful relaunch after an update.
pub(crate) fn updated_message(version: &AppVersion) -> String {
    format!("Updated to {}", version.short_version())
}

#[cfg(test)]
#[path = "update_state_tests.rs"]
mod tests;
