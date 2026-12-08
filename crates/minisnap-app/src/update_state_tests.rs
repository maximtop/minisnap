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

fn test_version(version: &str) -> AppVersion {
    AppVersion::parse(version).expect("the test version parses")
}

fn test_build(updates_enabled: bool) -> RunningBuild {
    RunningBuild {
        version: test_version("0.1.0"),
        root: None,
        updates_enabled,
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
    assert!(busy.has_clipboard_read());
    assert!(busy.has_recording());

    busy.finish_capture();
    assert!(!busy.has_capture());
    busy.finish_clipboard_read();
    assert!(!busy.has_clipboard_read());
    busy.finish_upload();
    busy.finish_copy();
    busy.finish_recording();
    assert!(!busy.has_recording());
    busy.finish_export();
    finish_gdrive_auth(&mut busy);
    busy.finish_sftp_test();
    assert_eq!(busy.in_flight(), 0);

    busy.finish_upload();
    assert_eq!(busy.in_flight(), 0, "extra finishes must not wrap");
}

#[test]
fn test_manual_check_marks_a_preparing_request_manual() {
    let version = test_version("0.2.0");
    let mut state = UpdateState {
        active: Some(ActiveCheck {
            id: 3,
            origin: CheckOrigin::Automatic,
            phase: CheckPhase::Preparing { version },
        }),
        ..UpdateState::default()
    };

    assert_eq!(
        state.mark_manual(CheckOrigin::Preferences),
        Some(CheckPhase::Preparing { version })
    );
    assert_eq!(
        state.active.expect("the request stays active").origin,
        CheckOrigin::Preferences,
        "a manual check must own the running preparation"
    );
}

#[test]
fn test_mark_manual_keeps_the_strongest_origin() {
    let version = test_version("0.2.0");
    let mut state = UpdateState {
        active: Some(ActiveCheck {
            id: 3,
            origin: CheckOrigin::Tray,
            phase: CheckPhase::Preparing { version },
        }),
        ..UpdateState::default()
    };

    assert_eq!(
        state.mark_manual(CheckOrigin::Preferences),
        Some(CheckPhase::Preparing { version })
    );
    assert_eq!(
        state.active.expect("the request stays active").origin,
        CheckOrigin::Tray,
        "a later Preferences request must not downgrade the tray origin"
    );

    state.active = Some(ActiveCheck {
        id: 3,
        origin: CheckOrigin::Preferences,
        phase: CheckPhase::Preparing { version },
    });
    state.mark_manual(CheckOrigin::Tray);
    assert_eq!(
        state.active.expect("the request stays active").origin,
        CheckOrigin::Tray,
        "a later Tray request must upgrade the Preferences origin"
    );
}

#[test]
fn test_invalidate_abandons_a_waiting_install() {
    let mut state = UpdateState {
        installing: true,
        ..UpdateState::default()
    };

    state.invalidate();

    assert!(
        !state.installing,
        "a discarded candidate must not keep the app in handoff"
    );
}

#[test]
fn test_check_action_covers_every_branch() {
    let version = test_version("0.1.0");
    let active = |phase| {
        Some(ActiveCheck {
            id: 1,
            origin: CheckOrigin::Tray,
            phase,
        })
    };

    assert_eq!(
        check_action(
            true,
            Some(&test_build(true)),
            None,
            false,
            None,
            CheckOrigin::Tray
        ),
        CheckAction::Ignore,
        "a handing-off app ignores every request"
    );
    assert_eq!(
        check_action(
            false,
            None,
            Some("broken plist"),
            false,
            None,
            CheckOrigin::Tray
        ),
        CheckAction::ReportFailedDiscovery {
            error: "broken plist".to_string()
        }
    );
    assert_eq!(
        check_action(
            false,
            None,
            Some("broken plist"),
            false,
            None,
            CheckOrigin::Automatic
        ),
        CheckAction::Ignore
    );
    assert_eq!(
        check_action(false, None, None, false, None, CheckOrigin::Preferences),
        CheckAction::WaitForDiscovery
    );
    assert_eq!(
        check_action(false, None, None, false, None, CheckOrigin::Automatic),
        CheckAction::Ignore
    );
    assert_eq!(
        check_action(
            false,
            Some(&test_build(false)),
            None,
            false,
            None,
            CheckOrigin::Tray
        ),
        CheckAction::ReportUnavailable
    );
    assert_eq!(
        check_action(
            false,
            Some(&test_build(false)),
            None,
            false,
            None,
            CheckOrigin::Automatic
        ),
        CheckAction::Ignore
    );
    assert_eq!(
        check_action(
            false,
            Some(&test_build(true)),
            None,
            true,
            None,
            CheckOrigin::Tray
        ),
        CheckAction::Ignore
    );
    assert_eq!(
        check_action(
            false,
            Some(&test_build(true)),
            None,
            true,
            None,
            CheckOrigin::Automatic
        ),
        CheckAction::Ignore
    );
    assert_eq!(
        check_action(
            false,
            Some(&test_build(true)),
            None,
            false,
            active(CheckPhase::Checking),
            CheckOrigin::Preferences,
        ),
        CheckAction::JoinManual {
            phase: CheckPhase::Checking
        }
    );
    assert_eq!(
        check_action(
            false,
            Some(&test_build(true)),
            None,
            false,
            active(CheckPhase::Preparing { version }),
            CheckOrigin::Tray,
        ),
        CheckAction::JoinManual {
            phase: CheckPhase::Preparing { version }
        }
    );
    assert_eq!(
        check_action(
            false,
            Some(&test_build(true)),
            None,
            false,
            active(CheckPhase::Checking),
            CheckOrigin::Automatic,
        ),
        CheckAction::Ignore
    );
    assert_eq!(
        check_action(
            false,
            Some(&test_build(true)),
            None,
            false,
            None,
            CheckOrigin::Automatic
        ),
        CheckAction::Start
    );
    assert_eq!(
        check_action(
            false,
            Some(&test_build(true)),
            None,
            false,
            None,
            CheckOrigin::Tray
        ),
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
        report_check_result(CheckOrigin::Tray, &Err("offline".to_string()), &notifier);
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
    report_check_result(CheckOrigin::Tray, &Ok(Some(release)), &notifier);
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
fn test_report_check_result_notifies_only_for_the_tray() {
    let notifier = MockNotifier::new();

    report_check_result(CheckOrigin::Preferences, &Ok(None), &notifier);
    assert!(
        notifier.sent().is_empty(),
        "a Preferences check must report only in its row"
    );

    report_check_result(CheckOrigin::Tray, &Ok(None), &notifier);
    assert_eq!(
        notifier.sent().len(),
        1,
        "a tray check still notifies its outcome"
    );
}

#[test]
fn test_automatic_failure_only_logs() {
    let notifier = MockNotifier::new();

    report_check_result(
        CheckOrigin::Automatic,
        &Err("offline".to_string()),
        &notifier,
    );
    report_check_result(CheckOrigin::Automatic, &Ok(None), &notifier);
    report_check_result(
        CheckOrigin::Automatic,
        &Ok(Some(test_release("0.2.0"))),
        &notifier,
    );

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
            origin: CheckOrigin::Automatic,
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
        installing: true,
        ..UpdateState::default()
    };

    let outcome = state.finish_helper_start(Err("permission denied".to_string()), &notifier);

    assert_eq!(outcome, HelperOutcome::Continue);
    assert!(!state.helper_starting);
    assert!(
        !state.installing,
        "a failed helper start must stop the install handoff"
    );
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
        installing: true,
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
        origin: CheckOrigin::Automatic,
        phase: CheckPhase::Checking,
    });
    assert!(state.accepts_checked(id));
    assert!(!state.accepts_ready(id));

    state.active = Some(ActiveCheck {
        id,
        origin: CheckOrigin::Tray,
        phase: CheckPhase::Preparing {
            version: test_version("0.2.0"),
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
    let version = test_version("0.2.0-nightly.20261204.1");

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
        report_check_result(CheckOrigin::Automatic, &result, &notifier);
    });

    let logged = std::fs::read_to_string(&path).expect("the log file is readable");
    assert!(
        logged.contains("the running build is up to date"),
        "an automatic up-to-date result must be logged at info: {logged}"
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn test_install_dialog_skips_when_nothing_is_lost() {
    let context = InstallContext::default();
    let busy = BusyWork::default();

    assert!(
        install_dialog("0.2.0", &context, &busy).is_none(),
        "an idle app with nothing to lose installs without a dialog"
    );
}

#[test]
fn test_install_dialog_offers_only_later_while_recording() {
    let mut busy = BusyWork::default();
    busy.start_recording();

    let dialog = install_dialog("0.2.0", &InstallContext::default(), &busy)
        .expect("a recording opens the dialog");

    assert_eq!(dialog.title, "minisnap 0.2.0 is ready");
    assert_eq!(dialog.body, CAPTURE_BODY);
    assert!(
        !dialog.offer_install,
        "a recording must not offer Install Now"
    );
}

#[test]
fn test_install_dialog_offers_only_later_while_capture_runs() {
    let mut busy = BusyWork::default();
    busy.start_capture();

    let dialog = install_dialog("0.2.0", &InstallContext::default(), &busy)
        .expect("a running capture opens the dialog");

    assert_eq!(dialog.body, CAPTURE_BODY);
    assert!(
        !dialog.offer_install,
        "a capture must not offer Install Now"
    );
}

#[test]
fn test_install_dialog_offers_only_later_while_clipboard_read_runs() {
    let mut busy = BusyWork::default();
    busy.start_clipboard_read();

    let dialog = install_dialog("0.2.0", &InstallContext::default(), &busy)
        .expect("a running clipboard read opens the dialog");

    assert_eq!(dialog.body, CAPTURE_BODY);
    assert!(
        !dialog.offer_install,
        "a clipboard read must not offer Install Now"
    );
}

#[test]
fn test_install_dialog_lists_images_results_and_preferences() {
    let context = InstallContext {
        editors: 2,
        clips: 1,
        preferences_unsaved: true,
        other_windows: 0,
    };
    let dialog = install_dialog("0.2.0", &context, &BusyWork::default())
        .expect("an open window opens the dialog");

    assert!(dialog.offer_install);
    let lines: Vec<&str> = dialog.body.lines().collect();
    assert_eq!(
        lines,
        vec![
            "2 open images will close",
            "1 recording window will close",
            "Unsaved Preferences changes will be lost",
        ]
    );

    let single = InstallContext {
        editors: 1,
        clips: 2,
        preferences_unsaved: false,
        other_windows: 0,
    };
    let dialog =
        install_dialog("0.2.0", &single, &BusyWork::default()).expect("a window opens the dialog");
    assert_eq!(
        dialog.body.lines().collect::<Vec<_>>(),
        vec!["1 open image will close", "2 recording windows will close",]
    );

    let other = InstallContext {
        other_windows: 1,
        ..InstallContext::default()
    };
    let dialog =
        install_dialog("0.2.0", &other, &BusyWork::default()).expect("a window opens the dialog");
    assert_eq!(dialog.body, CLOSE_AND_RELAUNCH_BODY);
}

#[test]
fn test_install_dialog_mentions_waiting_while_work_runs() {
    let mut busy = BusyWork::default();
    busy.start_upload();

    let dialog =
        install_dialog("0.2.0", &InstallContext::default(), &busy).expect("work opens the dialog");

    assert!(dialog.offer_install, "Install Now stays available");
    assert_eq!(dialog.body, WORK_WAITING_BODY);
}

#[test]
fn test_update_row_covers_each_state() {
    let mut state = UpdateState::default();
    assert_eq!(state.row(), UpdateRow::NotChecked);
    assert_eq!(state.row().text(), "Not checked yet");
    assert_eq!(state.row().button(), UpdateRowButton::Check);
    assert!(state.row().enabled());
    assert!(!state.row().spinner());

    let version = test_version("0.2.0");
    state.build = Some(test_build(true));
    state.active = Some(ActiveCheck {
        id: 1,
        origin: CheckOrigin::Tray,
        phase: CheckPhase::Checking,
    });
    let row = state.row();
    assert_eq!(row, UpdateRow::Checking);
    assert!(row.spinner());
    assert!(!row.enabled());

    state.active = Some(ActiveCheck {
        id: 1,
        origin: CheckOrigin::Tray,
        phase: CheckPhase::Preparing { version },
    });
    let row = state.row();
    assert_eq!(row, UpdateRow::Downloading("0.2.0".to_string()));
    assert_eq!(row.text(), "Downloading 0.2.0…");

    state.active = None;
    state.last_check = Some(CheckOutcome::UpToDate);
    let row = state.row();
    assert_eq!(row, UpdateRow::UpToDate);
    assert_eq!(row.text(), "Minisnap is up to date");

    state.last_check = Some(CheckOutcome::Failed("offline".to_string()));
    let row = state.row();
    assert_eq!(row.text(), "Update check failed: offline");
    assert!(!row.spinner());

    let root = std::env::temp_dir().join(format!("minisnap-row-app-{}", std::process::id()));
    let stage = root.join("stage");
    let staged_app = stage.join("minisnap.app");
    std::fs::create_dir_all(&staged_app).expect("the fake staged app is created");
    state.last_check = None;
    state.pending = Some(PreparedUpdate::from_staged(
        root.join("minisnap.app"),
        staged_app,
        stage.clone(),
    ));
    state.pending_version = Some(version);
    let row = state.row();
    assert_eq!(row, UpdateRow::Ready("0.2.0".to_string()));
    assert_eq!(row.button(), UpdateRowButton::Install);
    assert!(row.primary());
    assert!(row.enabled());

    state.pending = None;
    state.build = Some(test_build(false));
    assert_eq!(state.row(), UpdateRow::Unavailable);
    assert!(!state.row().enabled());

    let _ = std::fs::remove_dir_all(&root);
}
