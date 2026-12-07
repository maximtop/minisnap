use super::*;
use minisnap_core::notify::MockNotifier;

#[test]
fn test_report_unapplied_status_notifies_an_error_only() {
    let error_notifier = MockNotifier::new();

    report_unapplied_status(WindowId::dummy(), "the disk is full", true, &error_notifier);

    assert_eq!(
        error_notifier.sent(),
        vec![(
            runtime::NOTIFICATION_TITLE.to_string(),
            "the disk is full".to_string()
        )],
        "a failed save for a closed editor is still shown"
    );

    let success_notifier = MockNotifier::new();
    report_unapplied_status(
        WindowId::dummy(),
        "Saved to /tmp/shot.png",
        false,
        &success_notifier,
    );
    assert!(
        success_notifier.sent().is_empty(),
        "a success for a closed window is only logged"
    );
}
