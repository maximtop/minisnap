use std::path::{Path, PathBuf};
use std::sync::Arc;

use minisnap_core::config::UpdateChannel;
use minisnap_core::update::app_bundle::{
    SystemPlistReader, app_bundle_root, discover_running_build,
};
use minisnap_core::update::feed::{Release, ReleaseFeed};
use minisnap_core::update::install::{
    Installer, PreparedUpdate, RelaunchLauncher, pid_is_alive, sweep_stale_staging,
};
use minisnap_core::update::version::AppVersion;
use winit::window::WindowId;

use super::{AsyncRuntime, EventSender};
use crate::events::AppEvent;

/// Delay before the first automatic update check.
pub const UPDATE_CHECK_INITIAL_DELAY: std::time::Duration = std::time::Duration::from_secs(30);

/// Time between automatic update checks.
pub const UPDATE_CHECK_INTERVAL: std::time::Duration = std::time::Duration::from_secs(6 * 60 * 60);

/// Resolve the running build on a worker thread and report it.
pub fn spawn_update_init<P>(proxy: P)
where
    P: EventSender + Send + 'static,
{
    std::thread::spawn(move || {
        let result = std::env::current_exe()
            .map_err(|err| format!("the executable path could not be read: {err}"))
            .and_then(|executable| {
                discover_running_build(&executable, env!("CARGO_PKG_VERSION"), &SystemPlistReader)
                    .map_err(|err| err.to_string())
            });

        if let Ok(build) = &result
            && let Some(parent) = build.root.as_deref().and_then(Path::parent)
        {
            sweep_stale_staging(parent, pid_is_alive);
        }

        proxy.send(AppEvent::UpdateInitialized(result));
    });
}

/// Send an update check event after the initial delay and then every interval.
pub fn spawn_update_schedule<P>(async_rt: &AsyncRuntime, proxy: P)
where
    P: EventSender + Send + 'static,
{
    async_rt.spawn(async move {
        tokio::time::sleep(UPDATE_CHECK_INITIAL_DELAY).await;
        loop {
            proxy.send(AppEvent::UpdateCheckDue);
            tokio::time::sleep(UPDATE_CHECK_INTERVAL).await;
        }
    });
}

/// Ask the release feed for a newer release and report the answer.
pub fn spawn_update_check<P, F>(
    async_rt: &AsyncRuntime,
    feed: F,
    current: AppVersion,
    channel: UpdateChannel,
    id: u64,
    proxy: P,
) where
    P: EventSender + Send + 'static,
    F: ReleaseFeed + 'static,
{
    async_rt.spawn(async move {
        let result = feed
            .latest(channel, &current)
            .await
            .map_err(|err| err.to_string());
        proxy.send(AppEvent::UpdateChecked { id, result });
    });
}

/// Download and verify a release, then report the prepared update.
pub fn spawn_update_prepare<P, I>(
    async_rt: &AsyncRuntime,
    installer: I,
    release: Release,
    app: PathBuf,
    id: u64,
    proxy: P,
) where
    P: EventSender + Send + 'static,
    I: Installer + 'static,
{
    async_rt.spawn(async move {
        let result = installer
            .prepare(&release, &app)
            .await
            .map_err(|err| err.to_string());
        proxy.send(AppEvent::UpdateReady { id, result });
    });
}

/// Start the detached install helper on a worker thread.
pub fn spawn_update_helper<P, I>(installer: I, update: PreparedUpdate, old: AppVersion, proxy: P)
where
    P: EventSender + Send + 'static,
    I: Installer + 'static,
{
    std::thread::spawn(move || {
        let result = installer
            .launch_helper(update, std::process::id(), &old)
            .map_err(|err| err.to_string());
        proxy.send(AppEvent::UpdateHelperStarted(result));
    });
}

/// Resolve the bundle of the running app for a relaunch.
fn relaunch_bundle() -> Result<PathBuf, String> {
    std::env::current_exe()
        .map_err(|err| format!("the executable path could not be read: {err}"))
        .and_then(|executable| {
            app_bundle_root(&executable)
                .ok_or_else(|| "minisnap is not running from an app bundle".to_string())
        })
}

/// Launch the relaunch helper and report its result to the window that asked.
fn execute_relaunch(
    launcher: &dyn RelaunchLauncher,
    window_id: WindowId,
    bundle: Result<PathBuf, String>,
    sender: &dyn EventSender,
) {
    let result = bundle.and_then(|bundle| {
        launcher
            .launch(std::process::id(), &bundle)
            .map_err(|err| format!("the relaunch helper could not start: {err}"))
    });
    sender.send(AppEvent::RelaunchHelperStarted { window_id, result });
}

/// Start the detached helper and report its result from a worker thread.
fn spawn_relaunch_with<P, F>(
    launcher: Arc<dyn RelaunchLauncher>,
    window_id: WindowId,
    proxy: P,
    resolve: F,
) where
    P: EventSender + Send + 'static,
    F: FnOnce() -> Result<PathBuf, String> + Send + 'static,
{
    std::thread::spawn(move || {
        let bundle = resolve();
        execute_relaunch(launcher.as_ref(), window_id, bundle, &proxy);
    });
}

/// Start the detached helper that reopens minisnap on a worker thread.
///
/// The bundle is resolved again here, because startup discovery may still be
/// running when the onboarding window asks for a relaunch.
pub fn spawn_relaunch_helper<P>(launcher: Arc<dyn RelaunchLauncher>, window_id: WindowId, proxy: P)
where
    P: EventSender + Send + 'static,
{
    spawn_relaunch_with(launcher, window_id, proxy, relaunch_bundle);
}

#[cfg(test)]
#[path = "update_tests.rs"]
mod tests;
