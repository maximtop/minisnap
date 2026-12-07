use super::*;

#[test]
fn test_denied_recording_never_starts() {
    assert_eq!(
        recording_state::recording_gate(RecordingState::Idle, false, false),
        recording_state::RecordingGate::PermissionDenied,
        "a missing permission stops the request before any window opens"
    );
    assert_eq!(
        recording_state::recording_gate(
            RecordingState::Recording {
                id: RecordingSessionId(1)
            },
            false,
            false,
        ),
        recording_state::RecordingGate::Busy,
        "a running flow is reported before the missing permission"
    );
    assert_eq!(
        recording_state::recording_gate(RecordingState::Idle, true, true),
        recording_state::RecordingGate::Deferred,
        "a handoff defers every new request"
    );
    assert_eq!(
        recording_state::recording_gate(RecordingState::Idle, false, true),
        recording_state::RecordingGate::Start
    );
}
