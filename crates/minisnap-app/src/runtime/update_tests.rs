use super::super::test_doubles::{ChannelSender, UPLOAD_TEST_TIMEOUT};
use super::*;

struct StubRelaunchLauncher {
    error: Option<String>,
}

impl RelaunchLauncher for StubRelaunchLauncher {
    fn launch(&self, _pid: u32, _bundle: &Path) -> std::io::Result<()> {
        match &self.error {
            Some(error) => Err(std::io::Error::other(error.clone())),
            None => Ok(()),
        }
    }
}

#[test]
fn test_relaunch_worker_reports_started_for_its_window() {
    let (tx, rx) = std::sync::mpsc::channel();
    let window_id = WindowId::from(7);
    let launcher: Arc<dyn RelaunchLauncher> = Arc::new(StubRelaunchLauncher { error: None });

    spawn_relaunch_with(launcher, window_id, ChannelSender { sender: tx }, || {
        Ok(PathBuf::from("/Applications/minisnap.app"))
    });

    let event = rx
        .recv_timeout(UPLOAD_TEST_TIMEOUT)
        .expect("the relaunch result arrives");
    match event {
        AppEvent::RelaunchHelperStarted {
            window_id: event_window,
            result,
        } => {
            assert_eq!(event_window, window_id);
            assert!(result.is_ok(), "the relaunch helper started");
        }
        other => panic!("expected a relaunch event, got {other:?}"),
    }
}

#[test]
fn test_relaunch_worker_reports_failure_for_its_window() {
    let (tx, rx) = std::sync::mpsc::channel();
    let window_id = WindowId::from(8);
    let launcher: Arc<dyn RelaunchLauncher> = Arc::new(StubRelaunchLauncher {
        error: Some("no helper".to_string()),
    });

    spawn_relaunch_with(launcher, window_id, ChannelSender { sender: tx }, || {
        Ok(PathBuf::from("/Applications/minisnap.app"))
    });

    let event = rx
        .recv_timeout(UPLOAD_TEST_TIMEOUT)
        .expect("the relaunch failure arrives");
    match event {
        AppEvent::RelaunchHelperStarted {
            window_id: event_window,
            result,
        } => {
            assert_eq!(event_window, window_id);
            assert!(
                matches!(&result, Err(message) if message.contains("no helper")),
                "the failure keeps the helper error: {result:?}"
            );
        }
        other => panic!("expected a relaunch event, got {other:?}"),
    }
}
