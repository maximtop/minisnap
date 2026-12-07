use crate::window_host::ONBOARDING_SIZE;

use super::*;

/// Context with the fonts and icon masks the window installs at creation.
fn onboarding_context() -> egui::Context {
    let ctx = egui::Context::default();
    crate::editor_ui::configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    ctx
}

fn state_on(screen: OnboardingScreen) -> OnboardingWindowState {
    OnboardingWindowState::new(screen, "⌥⌘5".to_string())
}

fn draw(ctx: &egui::Context, state: &OnboardingWindowState) -> Option<OnboardingAction> {
    draw_onboarding(ctx, state)
}

#[test]
fn test_onboarding_buttons_return_screen_actions() {
    let ctx = onboarding_context();
    let cases = [
        (
            OnboardingScreen::Intro,
            "grant_access",
            OnboardingAction::Grant,
        ),
        (
            OnboardingScreen::Intro,
            "open_settings",
            OnboardingAction::OpenSettings,
        ),
        (
            OnboardingScreen::AwaitingGrant {
                still_missing: false,
            },
            "relaunch",
            OnboardingAction::Relaunch,
        ),
        (
            OnboardingScreen::AwaitingGrant {
                still_missing: true,
            },
            "relaunch",
            OnboardingAction::Relaunch,
        ),
        (
            OnboardingScreen::AwaitingGrant {
                still_missing: true,
            },
            "open_settings",
            OnboardingAction::OpenSettings,
        ),
        (OnboardingScreen::Granted, "done", OnboardingAction::Done),
    ];

    for (screen, key, expected) in cases {
        let state = state_on(screen);
        let action = crate::test_support::click_widget(&ctx, key, |ctx| draw(ctx, &state));
        assert_eq!(
            action,
            Some(expected),
            "the `{key}` button on {screen:?} must report {expected:?}"
        );
    }

    let state = state_on(OnboardingScreen::Granted);
    crate::test_support::run_frame(&ctx, Vec::new(), |ctx| draw(ctx, &state));
    assert!(
        crate::test_support::widget_rect("open_settings").is_none(),
        "the granted screen shows only Done"
    );
}

#[test]
fn test_primary_action_sits_right_of_open_settings() {
    let ctx = onboarding_context();
    for (screen, primary_key) in [
        (OnboardingScreen::Intro, "grant_access"),
        (
            OnboardingScreen::AwaitingGrant {
                still_missing: false,
            },
            "relaunch",
        ),
    ] {
        let state = state_on(screen);
        crate::test_support::run_frame(&ctx, Vec::new(), |ctx| draw(ctx, &state));
        let primary = crate::test_support::widget_rect(primary_key)
            .unwrap_or_else(|| panic!("no `{primary_key}` button on {screen:?}"));
        let settings = crate::test_support::widget_rect("open_settings")
            .expect("the settings button is recorded");

        assert!(
            primary.center().x > settings.center().x,
            "the primary button on {screen:?} must sit right of Open System Settings: {primary:?} vs {settings:?}"
        );
    }
}

#[test]
fn test_onboarding_text_reflects_permission_and_retry_state() {
    let ctx = onboarding_context();

    let intro = state_on(OnboardingScreen::Intro);
    let texts = crate::test_support::frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw(ctx, &intro);
    });
    assert!(texts.iter().any(|text| text == ONBOARDING_TITLE));
    assert!(texts.iter().any(|text| text == STATUS_LABEL));
    assert!(texts.iter().any(|text| text == NOT_GRANTED_TEXT));

    let awaiting = state_on(OnboardingScreen::AwaitingGrant {
        still_missing: false,
    });
    let texts = crate::test_support::frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw(ctx, &awaiting);
    });
    assert!(texts.iter().any(|text| text == AWAITING_TEXT));
    assert!(
        !texts.iter().any(|text| text.contains(STILL_MISSING_TEXT)),
        "a first attempt must not report a missing permission: {texts:?}"
    );

    let retry = state_on(OnboardingScreen::AwaitingGrant {
        still_missing: true,
    });
    let texts = crate::test_support::frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw(ctx, &retry);
    });
    assert!(
        texts.iter().any(|text| text == STILL_MISSING_TEXT),
        "the status row reports the still-missing permission: {texts:?}"
    );
    assert!(
        !texts
            .iter()
            .any(|text| text == &format!("{AWAITING_TEXT} {STILL_MISSING_TEXT}")),
        "the still-missing wording must leave the body text: {texts:?}"
    );

    let mut failed = state_on(OnboardingScreen::AwaitingGrant {
        still_missing: true,
    });
    failed.helper_error = Some("the relaunch helper did not start".to_string());
    let texts = crate::test_support::frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw(ctx, &failed);
    });
    assert!(
        texts
            .iter()
            .any(|text| text == "the relaunch helper did not start"),
        "a helper failure is shown in the window: {texts:?}"
    );

    let granted = state_on(OnboardingScreen::Granted);
    let texts = crate::test_support::frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw(ctx, &granted);
    });
    assert!(texts.iter().any(|text| text == GRANTED_TEXT));
}

#[test]
fn test_intro_describes_user_initiated_recording() {
    let ctx = onboarding_context();
    let intro = state_on(OnboardingScreen::Intro);
    let texts = crate::test_support::frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw(ctx, &intro);
    });

    assert!(
        texts
            .iter()
            .any(|text| text.contains("records silent screencasts")),
        "the intro says minisnap records: {texts:?}"
    );
    assert!(
        texts
            .iter()
            .any(|text| text.contains("only when you ask for it")),
        "the intro says recording is user-initiated: {texts:?}"
    );
    assert!(
        !texts
            .iter()
            .any(|text| text.contains("never records video")),
        "the old promise must be gone: {texts:?}"
    );
}

#[test]
fn test_granted_text_uses_configured_shortcut() {
    let ctx = onboarding_context();

    let state = OnboardingWindowState::new(OnboardingScreen::Granted, "Cmd+Shift+4".to_string());
    let texts = crate::test_support::frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw(ctx, &state);
    });
    assert!(
        texts
            .iter()
            .any(|text| text.contains("Press ⇧⌘4 to capture an area")),
        "the granted text uses the configured shortcut keycaps: {texts:?}"
    );

    let state = OnboardingWindowState::new(OnboardingScreen::Granted, "not a shortcut".to_string());
    let texts = crate::test_support::frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw(ctx, &state);
    });
    assert!(
        texts
            .iter()
            .any(|text| text.contains("Press not a shortcut to capture an area")),
        "an unparsable shortcut is shown as typed: {texts:?}"
    );
}

#[test]
fn test_escape_returns_close_on_each_screen() {
    let ctx = onboarding_context();
    let screens = [
        OnboardingScreen::Intro,
        OnboardingScreen::AwaitingGrant {
            still_missing: false,
        },
        OnboardingScreen::AwaitingGrant {
            still_missing: true,
        },
        OnboardingScreen::Granted,
    ];

    for screen in screens {
        let state = state_on(screen);
        let action =
            crate::test_support::press_key(&ctx, egui::Key::Escape, |ctx| draw(ctx, &state));
        assert_eq!(
            action,
            Some(OnboardingAction::Close),
            "Esc must close the {screen:?} screen"
        );
    }
}

#[test]
fn test_card_rows_centre_their_text_vertically() {
    let ctx = onboarding_context();
    let screens = [
        OnboardingScreen::Intro,
        OnboardingScreen::AwaitingGrant {
            still_missing: false,
        },
        OnboardingScreen::AwaitingGrant {
            still_missing: true,
        },
        OnboardingScreen::Granted,
    ];
    let rows: [(&str, &[&str]); 2] = [
        (
            "onboarding_status_row",
            &["onboarding_status_label", "onboarding_status_text"],
        ),
        ("onboarding_body_row", &["onboarding_body_text"]),
    ];

    for screen in screens {
        let state = state_on(screen);
        crate::test_support::run_frame(&ctx, Vec::new(), |ctx| draw(ctx, &state));

        for (row_key, text_keys) in rows {
            let row = crate::test_support::widget_rect(row_key)
                .unwrap_or_else(|| panic!("no `{row_key}` on {screen:?}"));
            for text_key in text_keys {
                let text = crate::test_support::widget_rect(text_key)
                    .unwrap_or_else(|| panic!("no `{text_key}` on {screen:?}"));
                let offset = (text.center().y - row.center().y).abs();
                assert!(
                    offset <= 1.0,
                    "the {screen:?} `{text_key}` must be vertically centred in `{row_key}`: offset {offset}"
                );
            }
        }
    }
}

#[test]
fn test_onboarding_content_fits_the_fixed_window() {
    const LONG_HELPER_ERROR: &str = "the relaunch helper could not start because the \
                                     application bundle was not writable; quit minisnap \
                                     and start it again from Applications";
    let ctx = onboarding_context();
    let cases = [
        (OnboardingScreen::Intro, None),
        (
            OnboardingScreen::AwaitingGrant {
                still_missing: false,
            },
            None,
        ),
        (
            OnboardingScreen::AwaitingGrant {
                still_missing: true,
            },
            None,
        ),
        (OnboardingScreen::Granted, None),
        (
            OnboardingScreen::AwaitingGrant {
                still_missing: true,
            },
            Some(LONG_HELPER_ERROR),
        ),
    ];

    let screen_rect = egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(ONBOARDING_SIZE[0], ONBOARDING_SIZE[1]),
    );
    for (screen, error) in cases {
        let mut state = state_on(screen);
        state.helper_error = error.map(str::to_string);
        crate::test_support::run_frame_with_screen(&ctx, ONBOARDING_SIZE, Vec::new(), |ctx| {
            let _ = draw(ctx, &state);
        });

        let mut keys = vec!["onboarding_content", "onboarding_actions_content"];
        if error.is_some() {
            keys.push("onboarding_error_content");
        }
        for key in keys {
            let rect = crate::test_support::widget_rect(key)
                .unwrap_or_else(|| panic!("no `{key}` rect on {screen:?}"));
            assert!(
                screen_rect.contains_rect(rect),
                "the {screen:?} `{key}` must fit the window: {rect:?}"
            );
        }
    }
}
