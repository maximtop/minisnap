use std::sync::Arc;
#[cfg(any(test, feature = "test-util"))]
use std::sync::{Mutex, MutexGuard};

use crate::command::{CommandRunner, SystemCommandRunner};

const OSASCRIPT_PROGRAM: &str = "/usr/bin/osascript";

/// Delivers short user-facing notifications.
pub trait Notifier: Send + Sync {
    fn send(&self, title: &str, body: &str);
}

/// Build the AppleScript that shows one notification.
pub fn format_applescript_notification(title: &str, body: &str) -> String {
    format!(
        "display notification \"{}\" with title \"{}\"",
        escape_applescript(body),
        escape_applescript(title)
    )
}

fn escape_applescript(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Runs `osascript` on a separate thread to display notifications.
pub struct MacOsNotifier {
    runner: Arc<dyn CommandRunner>,
}

impl MacOsNotifier {
    /// Build a notifier that shows notifications through `osascript`.
    pub fn new() -> Self {
        Self {
            runner: Arc::new(SystemCommandRunner),
        }
    }

    /// Build a notifier with a custom command runner for tests.
    #[cfg(any(test, feature = "test-util"))]
    pub fn with_runner(runner: impl CommandRunner + 'static) -> Self {
        Self {
            runner: Arc::new(runner),
        }
    }
}

impl Default for MacOsNotifier {
    fn default() -> Self {
        Self::new()
    }
}

impl Notifier for MacOsNotifier {
    fn send(&self, title: &str, body: &str) {
        let script = format_applescript_notification(title, body);
        let runner = Arc::clone(&self.runner);

        std::thread::spawn(move || {
            let result = runner.run(OSASCRIPT_PROGRAM, &["-e", &script]);
            match result {
                Err(err) => {
                    tracing::warn!(error = %err, "macOS notification was not displayed");
                }
                Ok(output) if !output.success => {
                    tracing::warn!(
                        exit_code = ?output.exit_code,
                        stderr = %output.stderr.trim(),
                        "macOS notification was not displayed"
                    );
                }
                Ok(_) => {}
            }
        });
    }
}

/// In-memory notifier for tests.
#[cfg(any(test, feature = "test-util"))]
pub struct MockNotifier {
    sent: Mutex<Vec<(String, String)>>,
}

#[cfg(any(test, feature = "test-util"))]
impl MockNotifier {
    /// Create a notifier with an empty list of sent notifications.
    pub fn new() -> Self {
        Self {
            sent: Mutex::new(Vec::new()),
        }
    }

    /// Every notification sent so far, oldest first.
    pub fn sent(&self) -> Vec<(String, String)> {
        self.entries().clone()
    }

    fn entries(&self) -> MutexGuard<'_, Vec<(String, String)>> {
        self.sent
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(any(test, feature = "test-util"))]
impl Default for MockNotifier {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(any(test, feature = "test-util"))]
impl Notifier for MockNotifier {
    fn send(&self, title: &str, body: &str) {
        self.entries().push((title.to_string(), body.to_string()));
    }
}

#[cfg(test)]
#[path = "notify_tests.rs"]
mod tests;
