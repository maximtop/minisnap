use minisnap_core::media::export::ExportError;

use super::super::test_doubles::{RecordingSender, unique_temp_dir};
use super::*;

/// Exporter double that writes a file or fails with a fixed error.
struct StubVideoExporter {
    fail: bool,
}

impl VideoExporter for StubVideoExporter {
    fn export(
        &self,
        _source: &std::path::Path,
        out: &std::path::Path,
        _key: &ExportKey,
        _cancel: &std::sync::atomic::AtomicBool,
        progress: &dyn Fn(f32),
    ) -> Result<(), ExportError> {
        progress(50.0);
        if self.fail {
            // Leave a partial file like a real exporter that fails mid-write.
            std::fs::write(out, b"partial export").expect("the stub writes its partial file");
            return Err(ExportError::Failed {
                status: Some(1),
                message: "stub failure".to_string(),
            });
        }
        std::fs::write(out, b"exported movie").expect("the stub export writes its file");
        Ok(())
    }
}

/// Key of an export that keeps the whole stub recording.
fn stub_export_key() -> ExportKey {
    ExportKey {
        start: Duration::ZERO,
        end: Duration::from_secs(2),
        settings: minisnap_core::config::RecordingExport::default(),
    }
}

#[test]
fn test_spawn_export_hands_the_finished_file_to_its_window() {
    let dir = unique_temp_dir("export-success");
    let source = dir.join("source.mov");
    std::fs::write(&source, b"movie").expect("the source is written");
    let source = Arc::new(TempFileGuard::new(source));
    let sender = Arc::new(RecordingSender::default());
    let window_id = WindowId::dummy();
    let job_id = ClipJobId(7);

    let mut control = spawn_export(
        window_id,
        job_id,
        source,
        stub_export_key(),
        Arc::new(StubVideoExporter { fail: false }),
        sender.clone(),
    )
    .expect("the export worker starts");
    assert!(
        control.wait_for_finish(Duration::from_secs(5)),
        "the export worker acknowledges its exit"
    );

    let mut progress = None;
    let mut finished = None;
    for event in sender.take() {
        match event {
            AppEvent::ClipExportProgress {
                window_id: event_window,
                job_id: event_job,
                progress: percent,
            } => {
                assert_eq!(event_window, window_id);
                assert_eq!(event_job, job_id);
                progress = Some(percent);
            }
            AppEvent::ClipExportFinished {
                window_id: event_window,
                job_id: event_job,
                result,
            } => {
                assert_eq!(event_window, window_id);
                assert_eq!(event_job, job_id);
                finished = Some(result);
            }
            other => panic!("unexpected export event: {other:?}"),
        }
    }

    assert_eq!(progress, Some(50.0), "progress reaches the window");
    let output = finished
        .expect("the export posts its result")
        .expect("the export succeeds");
    assert!(
        output.path().exists(),
        "the finished file is handed to the window"
    );
    assert_eq!(
        std::fs::read(output.path()).expect("the finished export is readable"),
        b"exported movie"
    );

    let path = output.path().to_path_buf();
    drop(output);
    assert!(!path.exists(), "the guard removes the export when it drops");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_spawn_export_failure_leaves_no_file_for_its_window() {
    let dir = unique_temp_dir("export-failure");
    let source = dir.join("source.mov");
    std::fs::write(&source, b"movie").expect("the source is written");
    let source = Arc::new(TempFileGuard::new(source));
    let sender = Arc::new(RecordingSender::default());

    let mut control = spawn_export(
        WindowId::dummy(),
        ClipJobId(8),
        source,
        stub_export_key(),
        Arc::new(StubVideoExporter { fail: true }),
        sender.clone(),
    )
    .expect("the export worker starts");
    assert!(
        control.wait_for_finish(Duration::from_secs(5)),
        "the export worker acknowledges its exit"
    );
    let output_path = control.output_path().to_path_buf();

    let finished = sender
        .take()
        .into_iter()
        .find_map(|event| match event {
            AppEvent::ClipExportFinished { result, .. } => Some(result),
            _ => None,
        })
        .expect("the export posts its result");
    let message = finished.expect_err("the export fails");

    assert!(
        message.contains("stub failure"),
        "the error reaches the window"
    );
    assert!(
        !output_path.exists(),
        "a failed export leaves no partial file behind"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
