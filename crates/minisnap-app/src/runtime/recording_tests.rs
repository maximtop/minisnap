use minisnap_core::recording::{ActiveRecording, RecordingError};

use super::super::test_doubles::RecordingSender;
use super::*;

/// Recording process double that settles with a fixed exit.
struct StubActiveRecording {
    exit: Option<RecordingExit>,
}

impl ActiveRecording for StubActiveRecording {
    fn try_exit(&mut self) -> Result<Option<RecordingExit>, RecordingError> {
        Ok(self.exit.take())
    }

    fn stop(&mut self) -> Result<RecordingExit, RecordingError> {
        Ok(self.exit.take().unwrap_or(RecordingExit::Stopped))
    }
}

/// Recording backend double that writes optional file contents.
struct StubRecordingBackend {
    contents: Option<&'static str>,
    exit: RecordingExit,
}

impl RecordingBackend for StubRecordingBackend {
    fn start(
        &self,
        _target: RecordTarget,
        out: &std::path::Path,
    ) -> Result<Box<dyn ActiveRecording>, RecordingError> {
        if let Some(contents) = self.contents {
            std::fs::write(out, contents).expect("the stub recording writes its file");
        }
        Ok(Box::new(StubActiveRecording {
            exit: Some(self.exit),
        }))
    }
}

/// Wait for the one recording result and return it.
fn recording_result(
    control: &mut RecordingControl,
    sender: &RecordingSender,
) -> Result<FinishedRecording, String> {
    assert!(
        control.wait_for_finish(Duration::from_secs(5)),
        "the recording worker must acknowledge its exit"
    );
    let mut events = sender.take();
    assert_eq!(events.len(), 1, "a recording posts exactly one result");
    match events.remove(0) {
        AppEvent::RecordingFinished { result, .. } => result,
        other => panic!("expected a recording result, got {other:?}"),
    }
}

#[test]
fn test_spontaneous_nonzero_recording_exit_opens_result() {
    let sender = Arc::new(RecordingSender::default());
    let backend = Arc::new(StubRecordingBackend {
        contents: Some("movie"),
        exit: RecordingExit::Natural { status: Some(1) },
    });
    let mut control = spawn_recording(
        RecordingSessionId(21),
        RecordTarget::MainDisplay,
        backend,
        sender.clone(),
    )
    .expect("the recording worker starts");

    let result = recording_result(&mut control, &sender)
        .expect("a readable movie is offered despite the nonzero status");
    assert!(
        result.guard.path().exists(),
        "the result keeps its temporary movie"
    );
}

#[test]
fn test_recording_worker_reports_an_empty_movie() {
    let sender = Arc::new(RecordingSender::default());
    let backend = Arc::new(StubRecordingBackend {
        contents: None,
        exit: RecordingExit::Natural { status: Some(0) },
    });
    let mut control = spawn_recording(
        RecordingSessionId(22),
        RecordTarget::MainDisplay,
        backend,
        sender.clone(),
    )
    .expect("the recording worker starts");

    let message =
        recording_result(&mut control, &sender).expect_err("a missing movie is a failed recording");
    assert!(
        message.contains("no readable recording"),
        "the failure explains the missing file: {message}"
    );
}
