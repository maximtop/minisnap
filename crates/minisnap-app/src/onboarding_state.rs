//! Pure state and changes of the Screen Recording onboarding window.
//!
//! Nothing in this module touches egui or winit: the app loop decides when to
//! open the window and carries out the effects returned by [`transition`].

use minisnap_core::config::OnboardingStage;

/// Screen the onboarding window currently shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnboardingScreen {
    /// The permission has not been requested yet.
    Intro,
    /// Access was requested and the user must turn it on and relaunch.
    AwaitingGrant {
        /// Whether an earlier relaunch still found the permission missing.
        still_missing: bool,
    },
    /// Access is granted and capture works.
    Granted,
}

/// What the user did in the onboarding window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnboardingEvent {
    /// The user asked for Screen Recording access.
    Grant,
    /// The user asked to open the Screen Recording settings pane.
    OpenSettings,
    /// The user asked to relaunch minisnap.
    Relaunch,
    /// The user finished the granted screen.
    Done,
    /// The user closed the window, by its close button, Esc, or Command-W.
    Close,
}

/// Work the app loop carries out for one transition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Ask macOS for Screen Recording access.
    RequestAccess,
    /// Open the Screen Recording pane of System Settings.
    OpenSettings,
    /// Persist the onboarding stage.
    PersistStage(OnboardingStage),
    /// Start the detached helper that reopens minisnap.
    Relaunch,
}

/// What to do with the onboarding window when the app starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchDecision {
    /// Open the window on this screen.
    Open(OnboardingScreen),
    /// Persist `Completed` and open nothing.
    Complete,
    /// Open nothing and change nothing.
    Skip,
}

/// State of one onboarding window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OnboardingWindowState {
    /// Screen the window draws.
    pub screen: OnboardingScreen,
    /// Why the relaunch helper did not start, shown until the user retries.
    pub helper_error: Option<String>,
    /// The configured `capture_area` shortcut, shown on the granted screen.
    pub capture_area: String,
}

impl OnboardingWindowState {
    /// Build the state of a window that opens on `screen`.
    pub fn new(screen: OnboardingScreen, capture_area: String) -> Self {
        Self {
            screen,
            helper_error: None,
            capture_area,
        }
    }
}

/// Clear a stale helper error when the user asks to relaunch again.
pub fn clear_helper_error(state: &mut OnboardingWindowState, event: OnboardingEvent) {
    if event == OnboardingEvent::Relaunch {
        state.helper_error = None;
    }
}

/// Decide what the app does with onboarding when it starts.
pub fn launch_decision(stage: OnboardingStage, granted: bool) -> LaunchDecision {
    match (stage, granted) {
        (OnboardingStage::NotStarted, false) => LaunchDecision::Open(OnboardingScreen::Intro),
        (OnboardingStage::NotStarted, true) => LaunchDecision::Complete,
        (OnboardingStage::AwaitingRelaunch, true) => {
            LaunchDecision::Open(OnboardingScreen::Granted)
        }
        (OnboardingStage::AwaitingRelaunch, false) => {
            LaunchDecision::Open(OnboardingScreen::AwaitingGrant {
                still_missing: true,
            })
        }
        (OnboardingStage::Completed, _) => LaunchDecision::Skip,
    }
}

/// What the app does after the relaunch helper start result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelaunchOutcome {
    /// Quit so the helper can reopen the app.
    Exit,
    /// Keep running and show this error in the onboarding window.
    Failed(String),
}

/// Decide what to do after the relaunch helper start result.
///
/// A failed helper clears the in-flight flag; a successful one leaves it set
/// until the process exits.
pub fn finish_relaunch(
    relaunch_in_flight: &mut bool,
    result: Result<(), String>,
) -> RelaunchOutcome {
    match result {
        Ok(()) => RelaunchOutcome::Exit,
        Err(error) => {
            *relaunch_in_flight = false;
            RelaunchOutcome::Failed(error)
        }
    }
}

/// Apply one user event to a screen.
///
/// `None` means the window closes. Every change to the window's screen goes
/// through this function; the app loop only carries out the effects.
pub fn transition(
    screen: OnboardingScreen,
    event: OnboardingEvent,
) -> (Option<OnboardingScreen>, Vec<Effect>) {
    match (screen, event) {
        (OnboardingScreen::Intro, OnboardingEvent::Grant) => (
            Some(OnboardingScreen::AwaitingGrant {
                still_missing: false,
            }),
            vec![
                Effect::RequestAccess,
                Effect::PersistStage(OnboardingStage::AwaitingRelaunch),
            ],
        ),
        (screen, OnboardingEvent::OpenSettings) => (Some(screen), vec![Effect::OpenSettings]),
        (screen @ OnboardingScreen::AwaitingGrant { .. }, OnboardingEvent::Relaunch) => {
            (Some(screen), vec![Effect::Relaunch])
        }
        (OnboardingScreen::Granted, OnboardingEvent::Done) => {
            (None, vec![Effect::PersistStage(OnboardingStage::Completed)])
        }
        (_, OnboardingEvent::Close) => {
            (None, vec![Effect::PersistStage(OnboardingStage::Completed)])
        }
        (screen, _) => (Some(screen), Vec::new()),
    }
}

#[cfg(test)]
#[path = "onboarding_state_tests.rs"]
mod tests;
