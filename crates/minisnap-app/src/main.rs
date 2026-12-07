mod app_loop;
mod clip_state;
mod clip_ui;
mod document_texture;
mod editor_state;
mod editor_ui;
mod editor_window;
mod events;
mod hotkeys;
mod icons;
mod macos;
mod onboarding_state;
mod onboarding_ui;
mod prefs_state;
mod prefs_ui;
mod recording_panel_state;
mod recording_panel_ui;
mod recording_state;
mod runtime;
mod selection_ui;
#[cfg(test)]
mod test_support;
mod theme;
mod traffic_lights;
mod update_state;
mod widget_record;
mod widgets;
mod window_host;

use std::path::PathBuf;

use minisnap_core::update::UPDATED_FROM_FLAG;
use minisnap_core::update::version::AppVersion;
use tracing_subscriber::EnvFilter;

/// Log file written next to the other user logs.
pub fn default_log_path() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
        .join("Library/Logs/minisnap/minisnap.log")
}

/// Send tracing output to the log file, falling back to stderr.
fn init_tracing() {
    let filter = EnvFilter::try_from_env("MINISNAP_LOG")
        .or_else(|_| EnvFilter::try_from_env("RUST_LOG"))
        .unwrap_or_else(|_| EnvFilter::new("minisnap_app=info,minisnap_core=info,warn"));

    let path = default_log_path();
    let file = path.parent().and_then(|parent| {
        std::fs::create_dir_all(parent).ok()?;
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .ok()
    });

    let builder = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(false);
    match file {
        Some(file) => {
            // Another subscriber may already be installed; that is fine.
            let _ = builder.with_writer(file).try_init();
        }
        None => {
            let _ = builder.with_writer(std::io::stderr).try_init();
        }
    }
}

/// Read the version passed by the install helper after an update.
pub(crate) fn parse_updated_from(args: &[String]) -> Result<Option<AppVersion>, String> {
    let mut args = args.iter();
    while let Some(argument) = args.next() {
        if argument != UPDATED_FROM_FLAG {
            continue;
        }
        let value = args
            .next()
            .ok_or_else(|| format!("{UPDATED_FROM_FLAG} needs a version"))?;
        return AppVersion::parse(value)
            .map(Some)
            .map_err(|err| format!("`{UPDATED_FROM_FLAG} {value}` is invalid: {err}"));
    }

    Ok(None)
}

fn main() {
    init_tracing();

    let args: Vec<String> = std::env::args().collect();
    let updated_from = match parse_updated_from(&args) {
        Ok(updated_from) => updated_from,
        Err(err) => {
            tracing::warn!(error = %err, "the update flag was ignored");
            None
        }
    };

    if let Err(err) = app_loop::run(updated_from) {
        tracing::error!(error = %err, "minisnap could not start");
        eprintln!("Minisnap could not start: {err}");
        std::process::exit(1);
    }
}

#[cfg(test)]
#[path = "main_tests.rs"]
mod tests;
