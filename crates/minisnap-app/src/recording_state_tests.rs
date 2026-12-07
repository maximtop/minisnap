use super::*;

fn id(value: u64) -> RecordingSessionId {
    RecordingSessionId(value)
}

fn screen() -> ScreenRect {
    ScreenRect {
        x: 0,
        y: 0,
        width: 1200,
        height: 800,
    }
}

fn display() -> DisplayFrame {
    DisplayFrame {
        capture: screen(),
        appkit: [0.0, 100.0, 1200.0, 800.0],
    }
}

#[test]
fn test_transitions_emit_ordered_effects() {
    use RecordKind::{Area, Fullscreen};
    use RecordingEffect as Effect;
    use RecordingEvent as Event;
    use RecordingState as State;

    let cases = vec![
        (
            "area request opens the overlay",
            State::Idle,
            Event::Request {
                id: id(1),
                kind: Area,
                display: display(),
                pointer: Some([10.0, 20.0]),
            },
            State::Selecting {
                id: id(1),
                display: display(),
            },
            vec![Effect::OpenOverlay {
                pointer: Some([10.0, 20.0]),
            }],
        ),
        (
            "fullscreen request starts at once and shows the panel",
            State::Idle,
            Event::Request {
                id: id(2),
                kind: Fullscreen,
                display: display(),
                pointer: None,
            },
            State::Recording { id: id(2) },
            vec![
                Effect::SetTrayRecording(true),
                Effect::OpenPanel {
                    id: id(2),
                    display: display(),
                },
                Effect::StartWorker {
                    id: id(2),
                    target: RecordTarget::MainDisplay,
                },
            ],
        ),
        (
            "a chosen rectangle closes the overlay before the panel and the worker",
            State::Selecting {
                id: id(3),
                display: display(),
            },
            Event::SelectionChosen {
                id: id(3),
                rect: ScreenRect {
                    x: 10,
                    y: 20,
                    width: 300,
                    height: 200,
                },
            },
            State::Recording { id: id(3) },
            vec![
                Effect::CloseOverlay,
                Effect::SetTrayRecording(true),
                Effect::OpenPanel {
                    id: id(3),
                    display: display(),
                },
                Effect::StartWorker {
                    id: id(3),
                    target: RecordTarget::Area(ScreenRect {
                        x: 10,
                        y: 20,
                        width: 300,
                        height: 200,
                    }),
                },
            ],
        ),
        (
            "a cancelled selection closes the overlay",
            State::Selecting {
                id: id(4),
                display: display(),
            },
            Event::SelectionCancelled { id: id(4) },
            State::Idle,
            vec![Effect::CloseOverlay],
        ),
        (
            "stop asks the worker to stop and closes the panel",
            State::Recording { id: id(5) },
            Event::Stop { id: id(5) },
            State::Stopping {
                id: id(5),
                discard: false,
            },
            vec![Effect::StopWorker { id: id(5) }, Effect::ClosePanel],
        ),
        (
            "discard asks the worker to stop, closes the panel, and drops the result",
            State::Recording { id: id(13) },
            Event::Discard { id: id(13) },
            State::Stopping {
                id: id(13),
                discard: true,
            },
            vec![Effect::StopWorker { id: id(13) }, Effect::ClosePanel],
        ),
        (
            "a natural exit closes the panel and opens the result",
            State::Recording { id: id(6) },
            Event::WorkerFinished {
                id: id(6),
                outcome: RecordingOutcome::Ready,
            },
            State::Idle,
            vec![
                Effect::ClosePanel,
                Effect::SetTrayRecording(false),
                Effect::OpenResult { id: id(6) },
            ],
        ),
        (
            "a failed recording closes the panel and notifies",
            State::Recording { id: id(7) },
            Event::WorkerFinished {
                id: id(7),
                outcome: RecordingOutcome::Failed("empty file".to_string()),
            },
            State::Idle,
            vec![
                Effect::ClosePanel,
                Effect::SetTrayRecording(false),
                Effect::Notify {
                    message: "empty file".to_string(),
                },
            ],
        ),
        (
            "a stopped recording opens its result",
            State::Stopping {
                id: id(8),
                discard: false,
            },
            Event::WorkerFinished {
                id: id(8),
                outcome: RecordingOutcome::Ready,
            },
            State::Idle,
            vec![
                Effect::SetTrayRecording(false),
                Effect::OpenResult { id: id(8) },
            ],
        ),
        (
            "quit while recording stops, discards, and closes the panel",
            State::Recording { id: id(9) },
            Event::Quit,
            State::Stopping {
                id: id(9),
                discard: true,
            },
            vec![Effect::StopWorker { id: id(9) }, Effect::ClosePanel],
        ),
        (
            "quit while stopping keeps waiting and discards",
            State::Stopping {
                id: id(10),
                discard: false,
            },
            Event::Quit,
            State::Stopping {
                id: id(10),
                discard: true,
            },
            Vec::new(),
        ),
        (
            "a discarded stop drops the result",
            State::Stopping {
                id: id(11),
                discard: true,
            },
            Event::WorkerFinished {
                id: id(11),
                outcome: RecordingOutcome::Ready,
            },
            State::Idle,
            vec![
                Effect::SetTrayRecording(false),
                Effect::DiscardResult { id: id(11) },
            ],
        ),
    ];

    for (name, state, event, expected_state, expected_effects) in cases {
        let (state, effects) = transition(state, event);
        assert_eq!(state, expected_state, "{name}");
        assert_eq!(effects, expected_effects, "{name}");
    }
}

#[test]
fn test_chosen_area_opens_the_panel_on_the_overlay_display() {
    use RecordingEffect as Effect;
    use RecordingEvent as Event;
    use RecordingState as State;

    let selected = DisplayFrame {
        capture: ScreenRect {
            x: 1200,
            y: -200,
            width: 1000,
            height: 700,
        },
        appkit: [1200.0, 400.0, 1000.0, 700.0],
    };
    let (next, effects) = transition(
        State::Selecting {
            id: id(15),
            display: selected,
        },
        Event::SelectionChosen {
            id: id(15),
            rect: ScreenRect {
                x: 1400,
                y: 0,
                width: 300,
                height: 200,
            },
        },
    );

    assert_eq!(next, State::Recording { id: id(15) });
    assert!(
        effects.contains(&Effect::OpenPanel {
            id: id(15),
            display: selected,
        }),
        "the panel must keep the display the overlay used: {effects:?}"
    );
}

#[test]
fn test_quit_while_stopping_discards_result() {
    use RecordingEffect as Effect;
    use RecordingEvent as Event;
    use RecordingState as State;

    let stopping = State::Stopping {
        id: id(12),
        discard: false,
    };
    let (next, effects) = transition(stopping, Event::Quit);
    assert_eq!(
        next,
        State::Stopping {
            id: id(12),
            discard: true,
        },
        "quitting an already stopping recording marks its result for discard"
    );
    assert!(
        effects.is_empty(),
        "the stop request is already in flight: {effects:?}"
    );

    let (next, effects) = transition(
        next,
        Event::WorkerFinished {
            id: id(12),
            outcome: RecordingOutcome::Ready,
        },
    );
    assert_eq!(next, State::Idle);
    assert_eq!(
        effects,
        vec![
            Effect::SetTrayRecording(false),
            Effect::DiscardResult { id: id(12) },
        ],
        "a quit turns the stopped result into a discard"
    );
}

#[test]
fn test_discard_drops_the_recording_without_a_second_panel_close() {
    use RecordingEffect as Effect;
    use RecordingEvent as Event;
    use RecordingState as State;

    let (stopping, effects) = transition(
        State::Recording { id: id(14) },
        Event::Discard { id: id(14) },
    );
    assert_eq!(
        stopping,
        State::Stopping {
            id: id(14),
            discard: true,
        }
    );
    assert_eq!(
        effects,
        vec![Effect::StopWorker { id: id(14) }, Effect::ClosePanel],
        "discard closes the panel once, as the recording is left"
    );

    let (state, effects) = transition(
        stopping,
        Event::WorkerFinished {
            id: id(14),
            outcome: RecordingOutcome::Ready,
        },
    );
    assert_eq!(state, State::Idle);
    assert_eq!(
        effects,
        vec![
            Effect::SetTrayRecording(false),
            Effect::DiscardResult { id: id(14) },
        ],
        "a discarded recording never opens a result and asks for no panel close"
    );
}

#[test]
fn test_transitions_ignore_duplicates_and_stale_ids() {
    use RecordKind::Area;
    use RecordingEvent as Event;
    use RecordingState as State;

    let recording = State::Recording { id: id(1) };
    for event in [
        Event::Request {
            id: id(2),
            kind: Area,
            display: display(),
            pointer: None,
        },
        Event::Stop { id: id(2) },
        Event::Discard { id: id(2) },
        Event::WorkerFinished {
            id: id(2),
            outcome: RecordingOutcome::Ready,
        },
    ] {
        let (state, effects) = transition(recording, event);
        assert_eq!(state, recording);
        assert!(effects.is_empty());
    }

    let stopping = State::Stopping {
        id: id(1),
        discard: false,
    };
    let (state, effects) = transition(stopping, Event::Stop { id: id(1) });
    assert_eq!(state, stopping);
    assert!(effects.is_empty());

    let selecting = State::Selecting {
        id: id(1),
        display: display(),
    };
    let (state, effects) = transition(
        selecting,
        Event::SelectionChosen {
            id: id(2),
            rect: screen(),
        },
    );
    assert_eq!(state, selecting);
    assert!(effects.is_empty());
}

#[test]
fn test_selection_clamps_reversed_drag_on_negative_origin() {
    let display = ScreenRect {
        x: -1440,
        y: -200,
        width: 1440,
        height: 900,
    };

    let rect = selection_rect(display, [800.0, 700.0], [200.0, 100.0])
        .expect("a reversed drag selects the same rectangle");
    assert_eq!(
        rect,
        ScreenRect {
            x: -1240,
            y: -100,
            width: 600,
            height: 600,
        }
    );
}

#[test]
fn test_selection_clamps_drag_beyond_the_display() {
    let rect = selection_rect(screen(), [-40.0, -20.0], [1300.0, 900.0])
        .expect("a drag beyond the display clamps to its edges");
    assert_eq!(
        rect,
        ScreenRect {
            x: 0,
            y: 0,
            width: 1200,
            height: 800,
        }
    );
}

#[test]
fn test_small_selection_cancels() {
    assert_eq!(
        selection_rect(screen(), [100.0, 100.0], [115.0, 200.0]),
        None
    );
    assert_eq!(
        selection_rect(screen(), [100.0, 100.0], [200.0, 110.0]),
        None
    );
    assert_eq!(
        selection_rect(screen(), [100.0, 100.0], [115.0, 116.0]),
        None
    );
}

#[test]
fn test_selection_accepts_the_minimum_area() {
    let rect = selection_rect(screen(), [100.0, 100.0], [116.0, 116.0]);
    assert_eq!(
        rect,
        Some(ScreenRect {
            x: 100,
            y: 100,
            width: 16,
            height: 16,
        })
    );
}
