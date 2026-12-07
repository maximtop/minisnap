use super::*;

#[test]
fn test_denied_capture_focuses_an_open_onboarding_window() {
    let onboarding = WindowId::from(7);

    assert_eq!(
        denied_capture_action(Some(onboarding)),
        DeniedCaptureAction::FocusOnboarding(onboarding),
        "a denied capture must bring the onboarding window forward"
    );
    assert_eq!(
        denied_capture_action(None),
        DeniedCaptureAction::ShowAlert,
        "without onboarding the denied capture shows the dialog"
    );
}
