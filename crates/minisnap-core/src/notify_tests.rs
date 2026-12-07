use std::io;
use std::sync::mpsc;
use std::time::Duration;

use crate::command::CommandOutput;

use super::*;

const CALL_TIMEOUT: Duration = Duration::from_secs(5);

struct FailingRunner {
    calls: mpsc::Sender<(String, Vec<String>)>,
    result: Result<CommandOutput, io::ErrorKind>,
}

impl CommandRunner for FailingRunner {
    fn run(&self, program: &str, args: &[&str]) -> io::Result<CommandOutput> {
        let _ = self.calls.send((
            program.to_string(),
            args.iter().map(|arg| (*arg).to_string()).collect(),
        ));
        self.result
            .clone()
            .map_err(|kind| io::Error::new(kind, "osascript is unavailable"))
    }
}

#[test]
fn test_mock_notifier_records_title_and_body() {
    let notifier = MockNotifier::new();

    notifier.send("Saved", "minisnap.png");
    notifier.send("Uploaded", "https://cdn.example.com/minisnap.png");

    assert_eq!(
        notifier.sent(),
        vec![
            ("Saved".to_string(), "minisnap.png".to_string()),
            (
                "Uploaded".to_string(),
                "https://cdn.example.com/minisnap.png".to_string()
            ),
        ]
    );
}

#[test]
fn test_format_applescript_notification_escapes_quotes_and_backslashes() {
    let script = format_applescript_notification(r#"Quote "here""#, r"C:\path\file");

    assert_eq!(
        script,
        r#"display notification "C:\\path\\file" with title "Quote \"here\"""#
    );
}

#[test]
fn test_macos_notifier_calls_osascript_with_script_on_runner_error() {
    let (calls, received) = mpsc::channel();
    let notifier = MacOsNotifier::with_runner(FailingRunner {
        calls,
        result: Err(io::ErrorKind::NotFound),
    });

    notifier.send("Upload failed", "SFTP is unreachable");

    let (program, args) = received
        .recv_timeout(CALL_TIMEOUT)
        .expect("the runner receives the command");
    assert_eq!(program, "/usr/bin/osascript");
    assert_eq!(
        args,
        [
            "-e",
            r#"display notification "SFTP is unreachable" with title "Upload failed""#,
        ]
    );
}
