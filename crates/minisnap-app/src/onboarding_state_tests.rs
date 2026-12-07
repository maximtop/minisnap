use super::*;

#[test]
fn test_finish_relaunch_exits_and_keeps_the_in_flight_flag() {
    let mut relaunch_in_flight = true;

    let outcome = finish_relaunch(&mut relaunch_in_flight, Ok(()));

    assert_eq!(outcome, RelaunchOutcome::Exit);
    assert!(
        relaunch_in_flight,
        "the in-flight flag stays set until the process exits"
    );
}

#[test]
fn test_finish_relaunch_failure_clears_in_flight_and_keeps_error() {
    let mut relaunch_in_flight = true;

    let outcome = finish_relaunch(&mut relaunch_in_flight, Err("no helper".to_string()));

    assert_eq!(outcome, RelaunchOutcome::Failed("no helper".to_string()));
    assert!(
        !relaunch_in_flight,
        "a failed helper clears the in-flight flag"
    );
}

#[test]
fn test_second_relaunch_clears_the_helper_error() {
    let mut state = OnboardingWindowState::new(
        OnboardingScreen::AwaitingGrant {
            still_missing: true,
        },
        "⌥⌘5".to_string(),
    );
    state.helper_error = Some("the helper did not start".to_string());

    clear_helper_error(&mut state, OnboardingEvent::Grant);
    assert!(
        state.helper_error.is_some(),
        "another action keeps the previous helper error"
    );

    clear_helper_error(&mut state, OnboardingEvent::Relaunch);
    assert_eq!(
        state.helper_error, None,
        "retrying the relaunch clears the previous helper error"
    );
}

#[test]
fn test_launch_decision_matches_stage_and_permission() {
    let cases = [
        (
            OnboardingStage::NotStarted,
            false,
            LaunchDecision::Open(OnboardingScreen::Intro),
        ),
        (OnboardingStage::NotStarted, true, LaunchDecision::Complete),
        (
            OnboardingStage::AwaitingRelaunch,
            true,
            LaunchDecision::Open(OnboardingScreen::Granted),
        ),
        (
            OnboardingStage::AwaitingRelaunch,
            false,
            LaunchDecision::Open(OnboardingScreen::AwaitingGrant {
                still_missing: true,
            }),
        ),
        (OnboardingStage::Completed, false, LaunchDecision::Skip),
        (OnboardingStage::Completed, true, LaunchDecision::Skip),
    ];

    for (stage, granted, expected) in cases {
        assert_eq!(
            launch_decision(stage, granted),
            expected,
            "unexpected decision for {stage:?}, granted={granted}"
        );
    }
}

#[test]
fn test_transition_returns_next_screen_and_ordered_effects() {
    let intro = OnboardingScreen::Intro;
    let awaiting = OnboardingScreen::AwaitingGrant {
        still_missing: false,
    };
    let awaiting_retry = OnboardingScreen::AwaitingGrant {
        still_missing: true,
    };
    let granted = OnboardingScreen::Granted;

    let cases = [
        (
            intro,
            OnboardingEvent::Grant,
            Some(awaiting),
            vec![
                Effect::RequestAccess,
                Effect::PersistStage(OnboardingStage::AwaitingRelaunch),
            ],
        ),
        (
            intro,
            OnboardingEvent::OpenSettings,
            Some(intro),
            vec![Effect::OpenSettings],
        ),
        (
            awaiting,
            OnboardingEvent::OpenSettings,
            Some(awaiting),
            vec![Effect::OpenSettings],
        ),
        (
            awaiting_retry,
            OnboardingEvent::OpenSettings,
            Some(awaiting_retry),
            vec![Effect::OpenSettings],
        ),
        (
            granted,
            OnboardingEvent::OpenSettings,
            Some(granted),
            vec![Effect::OpenSettings],
        ),
        (
            awaiting,
            OnboardingEvent::Relaunch,
            Some(awaiting),
            vec![Effect::Relaunch],
        ),
        (
            awaiting_retry,
            OnboardingEvent::Relaunch,
            Some(awaiting_retry),
            vec![Effect::Relaunch],
        ),
        (
            granted,
            OnboardingEvent::Done,
            None,
            vec![Effect::PersistStage(OnboardingStage::Completed)],
        ),
        (
            intro,
            OnboardingEvent::Close,
            None,
            vec![Effect::PersistStage(OnboardingStage::Completed)],
        ),
        (
            awaiting,
            OnboardingEvent::Close,
            None,
            vec![Effect::PersistStage(OnboardingStage::Completed)],
        ),
        (
            awaiting_retry,
            OnboardingEvent::Close,
            None,
            vec![Effect::PersistStage(OnboardingStage::Completed)],
        ),
        (
            granted,
            OnboardingEvent::Close,
            None,
            vec![Effect::PersistStage(OnboardingStage::Completed)],
        ),
        (intro, OnboardingEvent::Done, Some(intro), Vec::new()),
        (intro, OnboardingEvent::Relaunch, Some(intro), Vec::new()),
        (granted, OnboardingEvent::Grant, Some(granted), Vec::new()),
        (
            granted,
            OnboardingEvent::Relaunch,
            Some(granted),
            Vec::new(),
        ),
        (awaiting, OnboardingEvent::Grant, Some(awaiting), Vec::new()),
        (awaiting, OnboardingEvent::Done, Some(awaiting), Vec::new()),
    ];

    for (screen, event, next, effects) in cases {
        assert_eq!(
            transition(screen, event),
            (next, effects),
            "unexpected transition for {screen:?} and {event:?}"
        );
    }
}
