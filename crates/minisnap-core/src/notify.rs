use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(any(test, feature = "test-util"))]
use std::sync::{Mutex, MutexGuard};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, define_class, msg_send};
use objc2_foundation::{NSError, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotification,
    UNNotificationPresentationOptions, UNNotificationRequest, UNUserNotificationCenter,
    UNUserNotificationCenterDelegate,
};

use crate::command::{CommandRunner, SystemCommandRunner};

const OSASCRIPT_PROGRAM: &str = "/usr/bin/osascript";

/// Authorization asked of the system when the first notification is sent.
const AUTHORIZATION_OPTIONS: UNAuthorizationOptions = UNAuthorizationOptions::Alert;

/// How a notification is presented while minisnap is frontmost.
const FOREGROUND_OPTIONS: UNNotificationPresentationOptions =
    UNNotificationPresentationOptions::Banner.union(UNNotificationPresentationOptions::List);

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

/// Displays notifications through `UNUserNotificationCenter`.
///
/// Only a process running from an app bundle may build one: the center throws
/// when the process has no bundle proxy. The struct holds no Objective-C
/// object, so every thread may send through it; the center is fetched inside
/// each `send`, which is safe on any thread.
pub struct UserNotificationsNotifier {
    sequence: AtomicU64,
}

impl UserNotificationsNotifier {
    /// Build a notifier that talks to the system notification center.
    pub fn new() -> Self {
        Self {
            sequence: AtomicU64::new(0),
        }
    }
}

impl Default for UserNotificationsNotifier {
    fn default() -> Self {
        Self::new()
    }
}

impl Notifier for UserNotificationsNotifier {
    fn send(&self, title: &str, body: &str) {
        let sequence = self.sequence.fetch_add(1, Ordering::Relaxed);
        let identifier = format!("minisnap-{sequence}");
        let title = title.to_string();
        let body = body.to_string();

        // The permission is asked on every send: the system answers at once
        // for a choice the user already made, and the first answer is where
        // the notification waits until it is shown.
        let block = RcBlock::new(move |granted: Bool, error: *mut NSError| {
            if !error.is_null() {
                // SAFETY: a non-null error pointer handed to the block is a
                // valid object for the duration of the callback.
                let message = unsafe { (*error).localizedDescription().to_string() };
                tracing::warn!(error = %message, "notification authorization failed");
                return;
            }
            if !granted.as_bool() {
                tracing::info!("notifications are not allowed for minisnap");
                return;
            }
            add_notification(&identifier, &title, &body);
        });

        UNUserNotificationCenter::currentNotificationCenter()
            .requestAuthorizationWithOptions_completionHandler(AUTHORIZATION_OPTIONS, &block);
    }
}

/// Ask the system center to show one notification.
fn add_notification(identifier: &str, title: &str, body: &str) {
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(title));
    content.setBody(&NSString::from_str(body));
    let identifier = NSString::from_str(identifier);
    let request =
        UNNotificationRequest::requestWithIdentifier_content_trigger(&identifier, &content, None);

    let block = RcBlock::new(move |error: *mut NSError| {
        if !error.is_null() {
            // SAFETY: a non-null error pointer handed to the block is a valid
            // object for the duration of the callback.
            let message = unsafe { (*error).localizedDescription().to_string() };
            tracing::warn!(error = %message, "notification was not displayed");
        }
    });

    UNUserNotificationCenter::currentNotificationCenter()
        .addNotificationRequest_withCompletionHandler(&request, Some(&block));
}

define_class!(
    // SAFETY: the class has no superclass beyond NSObject and carries no state.
    #[unsafe(super(NSObject))]
    #[name = "MinisnapNotificationDelegate"]
    #[ivars = ()]
    /// Delegate that keeps notifications visible while minisnap is frontmost.
    pub struct NotificationDelegate;

    /// SAFETY: NSObject, the superclass, already conforms to NSObjectProtocol.
    unsafe impl NSObjectProtocol for NotificationDelegate {}

    // SAFETY: `willPresent` is an optional method of the delegate protocol.
    // The implementation only hands the presentation options back, so it
    // touches no minisnap state and is safe on whatever thread calls it.
    unsafe impl UNUserNotificationCenterDelegate for NotificationDelegate {
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn user_notification_center_will_present_notification(
            &self,
            _center: &UNUserNotificationCenter,
            _notification: &UNNotification,
            completion_handler: &block2::DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            completion_handler.call((FOREGROUND_OPTIONS,));
        }
    }
);

impl NotificationDelegate {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(());
        // SAFETY: `init` is the matching initializer for a freshly allocated
        // class, and the ivars are already installed.
        unsafe { msg_send![super(this), init] }
    }
}

/// Install the delegate that shows notifications while minisnap is frontmost.
///
/// The center keeps its delegate weakly, so the caller must hold the returned
/// value for the whole process. Call it on the main thread, as
/// `AppState::new` does.
pub fn install_notification_delegate() -> Retained<NotificationDelegate> {
    let delegate = NotificationDelegate::new();
    UNUserNotificationCenter::currentNotificationCenter()
        .setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    delegate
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
