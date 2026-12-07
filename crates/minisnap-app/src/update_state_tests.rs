use super::*;
use minisnap_core::notify::MockNotifier;
use minisnap_core::update::feed::ReleaseAsset;
use minisnap_core::update::install::PreparedUpdate;
use std::sync::Mutex;

fn test_release(version: &str) -> Release {
    Release {
        version: AppVersion::parse(version).expect("the test version parses"),
        asset: ReleaseAsset {
            url: "https://example.com/minisnap.app.zip".to_string(),
            digest: None,
        },
    }
}

#[test]
fn test_install_decision_covers_absent_idle_and_open_windows() {
    assert_eq!(install_decision(false, 0, 0), InstallDecision::None);
    assert_eq!(install_decision(false, 2, 1), InstallDecision::None);
    assert_eq!(install_decision(true, 0, 0), InstallDecision::InstallNow);
    assert_eq!(install_decision(true, 1, 0), InstallDecision::Wait);
    assert_eq!(install_decision(true, 3, 0), InstallDecision::Wait);
    assert_eq!(
        install_decision(true, 0, 1),
        InstallDecision::Wait,
        "busy work must delay an install even with no window open"
    );
}

#[cfg(feature = "gdrive")]
fn start_gdrive_auth(busy: &mut BusyWork) {
    busy.start_gdrive_auth();
}

#[cfg(not(feature = "gdrive"))]
fn start_gdrive_auth(_busy: &mut BusyWork) {}

#[cfg(feature = "gdrive")]
fn finish_gdrive_auth(busy: &mut BusyWork) {
    busy.finish_gdrive_auth();
}

#[cfg(not(feature = "gdrive"))]
fn finish_gdrive_auth(_busy: &mut BusyWork) {}

#[test]
fn test_busy_work_counts_each_job() {
    let mut busy = BusyWork::default();
    assert_eq!(busy.in_flight(), 0);

    busy.start_capture();
    busy.start_clipboard_read();
    busy.start_upload();
    busy.start_copy();
    busy.start_recording();
    busy.start_export();
    start_gdrive_auth(&mut busy);
    busy.start_sftp_test();
    assert_eq!(
        busy.in_flight(),
        if cfg!(feature = "gdrive") { 8 } else { 7 }
    );
    assert!(busy.has_capture());

    busy.finish_capture();
    assert!(!busy.has_capture());
    busy.finish_clipboard_read();
    busy.finish_upload();
    busy.finish_copy();
    busy.finish_recording();
    busy.finish_export();
    finish_gdrive_auth(&mut busy);
    busy.finish_sftp_test();
    assert_eq!(busy.in_flight(), 0);

    busy.finish_upload();
    assert_eq!(busy.in_flight(), 0, "extra finishes must not wrap");
}

#[test]
fn test_manual_check_marks_a_preparing_request_manual() {
    let version = AppVersion::parse("0.2.0").expect("the test version parses");
    let mut state = UpdateState {
        active: Some(ActiveCheck {
            id: 3,
            manual: false,
            phase: CheckPhase::Preparing { version },
        }),
        ..UpdateState::default()
    };

    assert_eq!(state.mark_manual(), Some(CheckPhase::Preparing { version }));
    assert!(
        state.active.expect("the request stays active").manual,
        "a manual check must own the running preparation"
    );
}

#[test]
fn test_check_action_covers_every_branch() {
    let version = AppVersion::parse("0.1.0").expect("the test version parses");
    let build = |updates_enabled| RunningBuild {
        version,
        root: None,
        updates_enabled,
    };
    let active = |phase| {
        Some(ActiveCheck {
            id: 1,
            manual: false,
            phase,
        })
    };

    assert_eq!(
        check_action(true, Some(&build(true)), None, false, None, true),
        CheckAction::Ignore,
        "a handing-off app ignores every request"
    );
    assert_eq!(
        check_action(false, None, Some("broken plist"), false, None, true),
        CheckAction::ReportFailedDiscovery {
            error: "broken plist".to_string()
        }
    );
    assert_eq!(
        check_action(false, None, Some("broken plist"), false, None, false),
        CheckAction::Ignore
    );
    assert_eq!(
        check_action(false, None, None, false, None, true),
        CheckAction::WaitForDiscovery
    );
    assert_eq!(
        check_action(false, None, None, false, None, false),
        CheckAction::Ignore
    );
    assert_eq!(
        check_action(false, Some(&build(false)), None, false, None, true),
        CheckAction::ReportUnavailable
    );
    assert_eq!(
        check_action(false, Some(&build(false)), None, false, None, false),
        CheckAction::Ignore
    );
    assert_eq!(
        check_action(false, Some(&build(true)), None, true, None, true),
        CheckAction::ReportPending
    );
    assert_eq!(
        check_action(false, Some(&build(true)), None, true, None, false),
        CheckAction::Ignore
    );
    assert_eq!(
        check_action(
            false,
            Some(&build(true)),
            None,
            false,
            active(CheckPhase::Checking),
            true,
        ),
        CheckAction::JoinManual {
            phase: CheckPhase::Checking
        }
    );
    assert_eq!(
        check_action(
            false,
            Some(&build(true)),
            None,
            false,
            active(CheckPhase::Preparing { version }),
            true,
        ),
        CheckAction::JoinManual {
            phase: CheckPhase::Preparing { version }
        }
    );
    assert_eq!(
        check_action(
            false,
            Some(&build(true)),
            None,
            false,
            active(CheckPhase::Checking),
            false,
        ),
        CheckAction::Ignore
    );
    assert_eq!(
        check_action(false, Some(&build(true)), None, false, None, false),
        CheckAction::Start
    );
    assert_eq!(
        check_action(false, Some(&build(true)), None, false, None, true),
        CheckAction::Start
    );
}

#[test]
fn test_manual_check_failure_is_logged() {
    let root = std::env::temp_dir().join(format!("minisnap-update-log-{}", std::process::id()));
    std::fs::create_dir_all(&root).expect("the log directory is created");
    let path = root.join("test.log");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .expect("the log file is created");
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(Mutex::new(file))
        .finish();
    let notifier = MockNotifier::new();

    tracing::subscriber::with_default(subscriber, || {
        report_check_result(true, &Err("offline".to_string()), &notifier);
    });

    let logged = std::fs::read_to_string(&path).expect("the log file is readable");
    assert!(
        logged.contains("the manual update check failed"),
        "a failed manual check must reach the log: {logged}"
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn test_manual_check_notifies_each_outcome() {
    let notifier = MockNotifier::new();
    report_manual_check(&Ok(None), &notifier);
    assert_eq!(
        notifier.sent(),
        vec![(
            NOTIFICATION_TITLE.to_string(),
            UP_TO_DATE_MESSAGE.to_string()
        )]
    );

    let notifier = MockNotifier::new();
    let release = test_release("0.2.0");
    report_check_result(true, &Ok(Some(release)), &notifier);
    let sent = notifier.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].0, NOTIFICATION_TITLE);
    assert!(
        sent[0].1.contains("Downloading minisnap 0.2.0"),
        "a manual check must report the download: {}",
        sent[0].1
    );

    let notifier = MockNotifier::new();
    report_manual_check(&Err("offline".to_string()), &notifier);
    let sent = notifier.sent();
    assert_eq!(sent.len(), 1);
    assert!(
        sent[0].1.contains("offline"),
        "a manual check must report the error: {}",
        sent[0].1
    );

    let notifier = MockNotifier::new();
    report_unavailable(&notifier);
    assert_eq!(
        notifier.sent(),
        vec![(
            NOTIFICATION_TITLE.to_string(),
            UPDATE_UNAVAILABLE_MESSAGE.to_string()
        )],
        "a manual check outside an app bundle must explain why it cannot run"
    );
}

#[test]
fn test_automatic_failure_only_logs() {
    let notifier = MockNotifier::new();

    report_check_result(false, &Err("offline".to_string()), &notifier);
    report_check_result(false, &Ok(None), &notifier);
    report_check_result(false, &Ok(Some(test_release("0.2.0"))), &notifier);

    assert!(
        notifier.sent().is_empty(),
        "an automatic check must not notify the user"
    );
}

#[test]
fn test_stale_ready_result_discards_candidate() {
    let release = test_release("0.2.0");
    let root = std::env::temp_dir().join(format!("minisnap-stale-app-{}", std::process::id()));
    let stage = root.join("stage");
    let staged_app = stage.join("minisnap.app");
    std::fs::create_dir_all(&staged_app).expect("the fake staged app is created");
    let update = PreparedUpdate::from_staged(root.join("minisnap.app"), staged_app, stage.clone());
    assert!(stage.exists());

    let mut state = UpdateState {
        active: Some(ActiveCheck {
            id: 7,
            manual: false,
            phase: CheckPhase::Preparing {
                version: release.version,
            },
        }),
        ..UpdateState::default()
    };

    assert!(state.accepts_ready(7), "the active request is accepted");
    let stale = state.receive_ready(6, Ok(update));
    assert!(stale.is_none(), "a stale request id is rejected");
    assert!(
        state.active.is_some(),
        "a stale result must not clear the active request"
    );
    assert!(
        !stage.exists(),
        "a stale candidate must clean up its staging directory"
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn test_helper_spawn_failure_keeps_app_running() {
    let notifier = MockNotifier::new();
    let mut state = UpdateState {
        helper_starting: true,
        ..UpdateState::default()
    };

    let outcome = state.finish_helper_start(Err("permission denied".to_string()), &notifier);

    assert_eq!(outcome, HelperOutcome::Continue);
    assert!(!state.helper_starting);
    let sent = notifier.sent();
    assert_eq!(sent.len(), 1);
    assert!(
        sent[0].1.contains("permission denied"),
        "the failure must reach the user: {}",
        sent[0].1
    );
}

#[test]
fn test_helper_spawn_success_exits() {
    let notifier = MockNotifier::new();
    let mut state = UpdateState {
        helper_starting: true,
        ..UpdateState::default()
    };

    let outcome = state.finish_helper_start(Ok(()), &notifier);

    assert_eq!(outcome, HelperOutcome::Exit);
    assert!(notifier.sent().is_empty());
}

#[test]
fn test_request_ids_follow_the_check_phase() {
    let mut state = UpdateState::default();
    let id = state.next_request_id();
    assert_eq!(id, 1);

    state.active = Some(ActiveCheck {
        id,
        manual: false,
        phase: CheckPhase::Checking,
    });
    assert!(state.accepts_checked(id));
    assert!(!state.accepts_ready(id));

    state.active = Some(ActiveCheck {
        id,
        manual: true,
        phase: CheckPhase::Preparing {
            version: AppVersion::parse("0.2.0").expect("valid"),
        },
    });
    assert!(!state.accepts_checked(id));
    assert!(state.accepts_ready(id));

    state.invalidate();
    assert!(!state.accepts_ready(id));
    assert_eq!(state.next_request_id(), 3);
}

#[test]
fn test_messages_name_the_update_version() {
    let version = AppVersion::parse("0.2.0-nightly.20261204.1").expect("valid");

    assert_eq!(
        downloading_message(&version),
        "Downloading minisnap 0.2.0-nightly.20261204.1 ..."
    );
    assert_eq!(
        updated_message(&version),
        "Updated to 0.2.0-nightly.20261204.1"
    );
}

#[test]
fn test_automatic_up_to_date_is_logged_at_info() {
    let root = std::env::temp_dir().join(format!(
        "minisnap-update-up-to-date-log-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&root).expect("the log directory is created");
    let path = root.join("test.log");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .expect("the log file is created");
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(Mutex::new(file))
        .finish();
    let notifier = MockNotifier::new();
    let result: Result<Option<Release>, String> = Ok(None);

    tracing::subscriber::with_default(subscriber, || {
        report_check_result(false, &result, &notifier);
    });

    let logged = std::fs::read_to_string(&path).expect("the log file is readable");
    assert!(
        logged.contains("the running build is up to date"),
        "an automatic up-to-date result must be logged at info: {logged}"
    );

    let _ = std::fs::remove_dir_all(&root);
}
