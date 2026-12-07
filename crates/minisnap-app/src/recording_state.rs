//! The recording state machine and the geometry of an area selection.
//!
//! The module holds no egui or winit types. `app_loop/recording.rs` carries
//! out the effects that [`transition`] returns.

use minisnap_core::recording::RecordTarget;
pub use minisnap_core::recording::ScreenRect;

/// Smallest side of a recording area, in points.
pub const MIN_RECORD_AREA: f64 = 16.0;

/// Identity of one recording session, unique for the life of the process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct RecordingSessionId(pub u64);

impl RecordingSessionId {
    /// Take the next identity from a process-wide counter.
    ///
    /// A `u64` counter of user-started recordings never wraps in practice.
    pub fn next(counter: &mut u64) -> Self {
        *counter = counter.wrapping_add(1);
        Self(*counter)
    }
}

/// What the user asked to record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordKind {
    /// A rectangle chosen in the selection overlay.
    Area,
    /// The main display.
    Fullscreen,
}

/// One display a recording uses, in both coordinate spaces.
///
/// The flow samples the display once, when the request starts, and carries the
/// AppKit frame with the capture rectangle. The panel is then centred on that
/// frame without searching the screens again.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DisplayFrame {
    /// Display rectangle in global capture points, top-left origin.
    pub capture: ScreenRect,
    /// The same display in AppKit points, bottom-left origin.
    pub appkit: [f64; 4],
}

/// Whether a finished worker left a result worth showing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordingOutcome {
    /// The recording finished and the file opens.
    Ready,
    /// The process failed, or its output is missing or unusable.
    Failed(String),
}

/// One thing that happened to the recording flow.
#[derive(Debug, Clone, PartialEq)]
pub enum RecordingEvent {
    /// A menu item or hotkey asked for a recording.
    Request {
        /// Session the request starts.
        id: RecordingSessionId,
        /// What to record.
        kind: RecordKind,
        /// Display the recording covers, and where its panel opens.
        display: DisplayFrame,
        /// Pointer position relative to the display when the request started,
        /// so the overlay can paint its reticle from the first frame.
        pointer: Option<[f64; 2]>,
    },
    /// The overlay returned a rectangle.
    SelectionChosen {
        /// Session that opened the overlay.
        id: RecordingSessionId,
        /// Rectangle in global display points.
        rect: ScreenRect,
    },
    /// The overlay was cancelled.
    SelectionCancelled {
        /// Session that opened the overlay.
        id: RecordingSessionId,
    },
    /// The user asked the running recording to stop.
    Stop {
        /// Session to stop.
        id: RecordingSessionId,
    },
    /// The user asked to stop the recording and drop its output.
    Discard {
        /// Session to stop and drop.
        id: RecordingSessionId,
    },
    /// The recording worker settled its process.
    WorkerFinished {
        /// Session the worker belongs to.
        id: RecordingSessionId,
        /// Whether the output is usable.
        outcome: RecordingOutcome,
    },
    /// The app is quitting.
    Quit,
}

/// Something the app loop must carry out for the recording flow.
#[derive(Debug, Clone, PartialEq)]
pub enum RecordingEffect {
    /// Open the selection overlay with the pointer position to seed it.
    OpenOverlay {
        /// Local pointer position when the request started, when known.
        pointer: Option<[f64; 2]>,
    },
    /// Close the selection overlay.
    CloseOverlay,
    /// Open the floating recording panel.
    OpenPanel {
        /// Session the panel shows.
        id: RecordingSessionId,
        /// Display the panel is centred on, in both coordinate spaces.
        display: DisplayFrame,
    },
    /// Close the floating recording panel.
    ClosePanel,
    /// Start the recording worker.
    StartWorker {
        /// Session to start.
        id: RecordingSessionId,
        /// What to record.
        target: RecordTarget,
    },
    /// Ask the recording worker to stop.
    StopWorker {
        /// Session to stop.
        id: RecordingSessionId,
    },
    /// Show or hide the recording state in the tray.
    SetTrayRecording(bool),
    /// Open the result window for the session.
    OpenResult {
        /// Session whose output is shown.
        id: RecordingSessionId,
    },
    /// Tell the user that the recording failed.
    Notify {
        /// Text of the notification.
        message: String,
    },
    /// Drop the output of the session.
    DiscardResult {
        /// Session whose output is dropped.
        id: RecordingSessionId,
    },
}

/// Where the recording flow stands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RecordingState {
    /// Nothing is recording and no overlay is open.
    Idle,
    /// The selection overlay is open for this session.
    Selecting {
        /// Session that opened the overlay.
        id: RecordingSessionId,
        /// Display the overlay covers, and where the panel opens afterwards.
        display: DisplayFrame,
    },
    /// A recording process runs for this session.
    Recording {
        /// Running session.
        id: RecordingSessionId,
    },
    /// The recording process is stopping.
    Stopping {
        /// Session that is stopping.
        id: RecordingSessionId,
        /// Whether the result is dropped when the worker settles.
        discard: bool,
    },
}

/// Apply one event and return the new state with the effects to carry out.
///
/// Duplicate starts, stops, and discards, and events for another session,
/// change nothing.
pub fn transition(
    state: RecordingState,
    event: RecordingEvent,
) -> (RecordingState, Vec<RecordingEffect>) {
    use RecordingEffect as Effect;
    use RecordingEvent as Event;
    use RecordingState as State;

    match (state, event) {
        (
            State::Idle,
            Event::Request {
                id,
                kind: RecordKind::Area,
                display,
                pointer,
            },
        ) => (
            State::Selecting { id, display },
            vec![Effect::OpenOverlay { pointer }],
        ),
        (
            State::Idle,
            Event::Request {
                id,
                kind: RecordKind::Fullscreen,
                display,
                pointer: _,
            },
        ) => (
            State::Recording { id },
            vec![
                Effect::SetTrayRecording(true),
                Effect::OpenPanel { id, display },
                Effect::StartWorker {
                    id,
                    target: RecordTarget::MainDisplay,
                },
            ],
        ),
        (State::Selecting { id, display }, Event::SelectionChosen { id: chosen, rect })
            if id == chosen =>
        {
            (
                State::Recording { id },
                vec![
                    Effect::CloseOverlay,
                    Effect::SetTrayRecording(true),
                    Effect::OpenPanel { id, display },
                    Effect::StartWorker {
                        id,
                        target: RecordTarget::Area(rect),
                    },
                ],
            )
        }
        (State::Selecting { id, .. }, Event::SelectionCancelled { id: cancelled })
            if id == cancelled =>
        {
            (State::Idle, vec![Effect::CloseOverlay])
        }
        (State::Recording { id }, Event::Stop { id: stopped }) if id == stopped => (
            State::Stopping { id, discard: false },
            vec![Effect::StopWorker { id }, Effect::ClosePanel],
        ),
        (State::Recording { id }, Event::Discard { id: discarded }) if id == discarded => (
            State::Stopping { id, discard: true },
            vec![Effect::StopWorker { id }, Effect::ClosePanel],
        ),
        (
            State::Recording { id },
            Event::WorkerFinished {
                id: finished,
                outcome,
            },
        ) if id == finished => (State::Idle, recording_settled_effects(id, outcome)),
        (
            State::Stopping { id, discard: false },
            Event::WorkerFinished {
                id: finished,
                outcome,
            },
        ) if id == finished => (State::Idle, settled_effects(id, outcome)),
        (State::Stopping { id, discard: true }, Event::WorkerFinished { id: finished, .. })
            if id == finished =>
        {
            (
                State::Idle,
                vec![
                    Effect::SetTrayRecording(false),
                    Effect::DiscardResult { id },
                ],
            )
        }
        (State::Recording { id }, Event::Quit) => (
            State::Stopping { id, discard: true },
            vec![Effect::StopWorker { id }, Effect::ClosePanel],
        ),
        (State::Stopping { id, discard: false }, Event::Quit) => {
            (State::Stopping { id, discard: true }, Vec::new())
        }
        (State::Selecting { .. }, Event::Quit) => (State::Idle, vec![Effect::CloseOverlay]),
        (state, _) => (state, Vec::new()),
    }
}

/// Effects of a worker that settled while the panel was still open.
fn recording_settled_effects(
    id: RecordingSessionId,
    outcome: RecordingOutcome,
) -> Vec<RecordingEffect> {
    let mut effects = vec![RecordingEffect::ClosePanel];
    effects.extend(settled_effects(id, outcome));
    effects
}

/// Effects of a worker that settled without a quit request.
fn settled_effects(id: RecordingSessionId, outcome: RecordingOutcome) -> Vec<RecordingEffect> {
    let mut effects = vec![RecordingEffect::SetTrayRecording(false)];
    match outcome {
        RecordingOutcome::Ready => effects.push(RecordingEffect::OpenResult { id }),
        RecordingOutcome::Failed(message) => effects.push(RecordingEffect::Notify { message }),
    }
    effects
}

/// What one recording request may do right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordingGate {
    /// Start the request.
    Start,
    /// The app is handing off to a helper and takes no new work.
    Deferred,
    /// A recording flow is already running.
    Busy,
    /// Screen Recording access is missing.
    PermissionDenied,
}

/// Decide whether a recording request can start.
///
/// The handoff and the busy flow win over a missing permission, so a duplicate
/// request never opens the denied dialog.
pub fn recording_gate(
    state: RecordingState,
    handing_off: bool,
    has_permission: bool,
) -> RecordingGate {
    if handing_off {
        RecordingGate::Deferred
    } else if !matches!(state, RecordingState::Idle) {
        RecordingGate::Busy
    } else if !has_permission {
        RecordingGate::PermissionDenied
    } else {
        RecordingGate::Start
    }
}

/// Build the rectangle a drag selects on one display.
///
/// `anchor` and `tip` are local points inside the display, in any drag
/// direction. Each edge is clamped to the display and rounded to whole points.
/// A rectangle narrower or shorter than [`MIN_RECORD_AREA`] selects nothing.
/// The returned rectangle carries the display's signed global origin.
pub fn selection_rect(display: ScreenRect, anchor: [f64; 2], tip: [f64; 2]) -> Option<ScreenRect> {
    let width = f64::from(display.width);
    let height = f64::from(display.height);
    if !(width > 0.0 && height > 0.0) {
        return None;
    }

    let left = anchor[0].min(tip[0]).clamp(0.0, width).round();
    let right = anchor[0].max(tip[0]).clamp(0.0, width).round();
    let top = anchor[1].min(tip[1]).clamp(0.0, height).round();
    let bottom = anchor[1].max(tip[1]).clamp(0.0, height).round();

    let selected_width = right - left;
    let selected_height = bottom - top;
    if selected_width < MIN_RECORD_AREA || selected_height < MIN_RECORD_AREA {
        return None;
    }

    Some(ScreenRect {
        x: display.x + left as i32,
        y: display.y + top as i32,
        width: selected_width as u32,
        height: selected_height as u32,
    })
}

#[cfg(test)]
#[path = "recording_state_tests.rs"]
mod tests;
