use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use image::RgbaImage;
use minisnap_core::clipboard::{ClipboardError, MockClipboard};
use minisnap_core::notify::MockNotifier;
use minisnap_core::upload::{UploadError, UploadResult};

use super::super::test_doubles::{
    ChannelSender, RecordingSender, UPLOAD_TEST_TIMEOUT, sample_image, unique_temp_dir,
};
use super::*;

/// Clipboard text a test upload starts with, to prove a failure leaves it alone.
const SEEDED_CLIPBOARD_TEXT: &str = "keep me";

/// Upload backend double that fails once and then succeeds.
struct RetryUploader {
    calls: AtomicUsize,
    url: String,
}

impl RetryUploader {
    fn new(url: &str) -> Self {
        Self {
            calls: AtomicUsize::new(0),
            url: url.to_string(),
        }
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

#[async_trait::async_trait]
impl Uploader for RetryUploader {
    async fn upload(
        &self,
        _filename: &str,
        source: UploadSource<'_>,
        _opts: &UploadOptions,
        progress: &(dyn Fn(u64, u64) + Send + Sync),
    ) -> Result<UploadResult, UploadError> {
        let bytes = match source {
            UploadSource::File(path) => std::fs::read(path).expect("the upload reads the file"),
            UploadSource::Bytes(bytes) => bytes.to_vec(),
        };
        progress(bytes.len() as u64, bytes.len() as u64);
        if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
            return Err(UploadError::Transport("connection refused".to_string()));
        }
        Ok(UploadResult {
            url: self.url.clone(),
            warning: None,
        })
    }
}

#[test]
fn test_failed_file_upload_keeps_file_and_second_attempt_copies_link() {
    let dir = unique_temp_dir("upload-file");
    let source = dir.join("clip.mp4");
    std::fs::write(&source, b"video bytes").expect("the export is written");
    let export = Arc::new(TempFileGuard::new(source.clone()));
    let uploader = Arc::new(RetryUploader::new("https://cdn.example.com/clip.mp4"));
    let clipboard = Arc::new(MockClipboard::new());
    let notifier = Arc::new(MockNotifier::new());
    let (tx, rx) = std::sync::mpsc::channel();
    let sender: Arc<dyn EventSender> = Arc::new(ChannelSender { sender: tx });
    let async_rt = AsyncRuntime::new().expect("the async runtime starts");

    let run = |attempt: usize| {
        spawn_upload_file_with(
            &async_rt,
            FileUploadJob {
                window_id: WindowId::dummy(),
                upload_id: UploadId(31),
                export: Arc::clone(&export),
                filename: "clip.mp4".to_string(),
                options: UploadOptions::default(),
                uploader: uploader.clone(),
                clipboard: clipboard.clone(),
                notifier: notifier.clone(),
                sender: Arc::clone(&sender),
            },
        );
        let outcome = loop {
            let event = rx
                .recv_timeout(UPLOAD_TEST_TIMEOUT)
                .expect("the upload reports its outcome");
            if let AppEvent::UploadFinished { outcome, .. } = event {
                break outcome;
            }
        };
        if attempt == 0 {
            assert!(
                matches!(&outcome, UploadOutcome::Failed { .. }),
                "the first attempt fails: {outcome:?}"
            );
            assert!(
                source.exists(),
                "a failed transfer keeps its file for Retry"
            );
        } else {
            assert!(
                matches!(&outcome, UploadOutcome::Copied { .. }),
                "the retry uploads the same file: {outcome:?}"
            );
        }
    };

    run(0);
    run(1);

    assert_eq!(
        uploader.calls(),
        2,
        "the second attempt uploads the same file"
    );
    assert_eq!(
        clipboard.last_text(),
        Some("https://cdn.example.com/clip.mp4".to_string()),
        "the link lands in the clipboard only after success"
    );
    assert!(
        source.exists(),
        "the cached export is kept after the upload"
    );

    std::fs::remove_dir_all(&dir).expect("the temp directory is removed");
}

struct StubUploader {
    url: String,
    warning: Option<String>,
    error: Option<String>,
    options: Mutex<Option<UploadOptions>>,
    bytes: Mutex<Option<Vec<u8>>>,
    calls: Mutex<usize>,
}

impl StubUploader {
    fn success(url: &str) -> Self {
        Self {
            url: url.to_string(),
            warning: None,
            error: None,
            options: Mutex::new(None),
            bytes: Mutex::new(None),
            calls: Mutex::new(0),
        }
    }

    fn success_with_warning(url: &str, warning: &str) -> Self {
        Self {
            warning: Some(warning.to_string()),
            ..Self::success(url)
        }
    }

    fn failure(message: &str) -> Self {
        Self {
            error: Some(message.to_string()),
            ..Self::success("")
        }
    }

    fn saw_make_public(&self) -> Option<bool> {
        self.options
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .as_ref()
            .map(|options| options.make_public)
    }

    fn bytes(&self) -> Option<Vec<u8>> {
        self.bytes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn calls(&self) -> usize {
        *self
            .calls
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[async_trait::async_trait]
impl Uploader for StubUploader {
    async fn upload(
        &self,
        filename: &str,
        source: UploadSource<'_>,
        opts: &UploadOptions,
        progress: &(dyn Fn(u64, u64) + Send + Sync),
    ) -> Result<UploadResult, UploadError> {
        *self
            .calls
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) += 1;
        let bytes = match source {
            UploadSource::Bytes(bytes) => bytes.to_vec(),
            UploadSource::File(path) => {
                std::fs::read(path).expect("the stub uploader reads a file source")
            }
        };
        progress(bytes.len() as u64, bytes.len() as u64);
        *self
            .bytes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(bytes.clone());
        assert!(filename.ends_with(".png"), "unexpected filename {filename}");
        assert!(!bytes.is_empty(), "the upload must carry PNG bytes");
        *self
            .options
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(opts.clone());

        match &self.error {
            Some(message) => Err(UploadError::Transport(message.clone())),
            None => Ok(UploadResult {
                url: self.url.clone(),
                warning: self.warning.clone(),
            }),
        }
    }
}

/// Clipboard that accepts images but fails to store text.
struct FailingTextClipboard;

impl ClipboardBackend for FailingTextClipboard {
    fn read_image(&self) -> Result<Option<RgbaImage>, ClipboardError> {
        Ok(None)
    }

    fn write_image(&self, _image: &RgbaImage) -> Result<(), ClipboardError> {
        Ok(())
    }

    fn write_text(&self, _text: &str) -> Result<(), ClipboardError> {
        Err(ClipboardError::Backend(
            "the pasteboard is locked".to_string(),
        ))
    }
}

/// What one [`spawn_upload_encoded`] test run reported and kept.
struct UploadRun {
    destination: UploadDestination,
    outcome: UploadOutcome,
    uploader: Arc<StubUploader>,
    clipboard: Arc<MockClipboard>,
    notifier: Arc<MockNotifier>,
}

/// Run one encoded upload with test doubles and return what it reported.
///
/// The clipboard starts with [`SEEDED_CLIPBOARD_TEXT`], so a run that fails
/// before uploading can prove the text is left alone.
fn run_spawn_upload_encoded(document: ImageDocument, destination: UploadDestination) -> UploadRun {
    let window_id = WindowId::dummy();
    let upload_id = UploadId(11);
    let uploader = Arc::new(StubUploader::success(&upload_url()));
    let clipboard = Arc::new(MockClipboard::new());
    clipboard
        .write_text(SEEDED_CLIPBOARD_TEXT)
        .expect("the clipboard is seeded");
    let notifier = Arc::new(MockNotifier::new());
    let (tx, rx) = std::sync::mpsc::channel();
    let sender: Arc<dyn EventSender> = Arc::new(ChannelSender { sender: tx });
    let async_rt = AsyncRuntime::new().expect("the async runtime starts");

    spawn_upload_encoded(
        &async_rt,
        document,
        UploadJob {
            origin: UploadOrigin {
                window_id,
                upload_id,
            },
            destination,
            filename: "minisnap-20260309-070504-00ab.png".to_string(),
            options: UploadOptions::default(),
            uploader: uploader.clone(),
            clipboard: clipboard.clone(),
            notifier: notifier.clone(),
            sender,
        },
    );

    let event = rx
        .recv_timeout(UPLOAD_TEST_TIMEOUT)
        .expect("the upload reports its outcome");
    match event {
        AppEvent::UploadFinished {
            window_id: event_window,
            upload_id: event_upload,
            target,
            outcome,
        } => {
            assert_eq!(event_window, window_id);
            assert_eq!(event_upload, upload_id);
            UploadRun {
                destination: target,
                outcome,
                uploader,
                clipboard,
                notifier,
            }
        }
        other => panic!("expected an upload event, got {other:?}"),
    }
}

#[test]
fn test_spawn_upload_encoded_uploads_encoded_bytes_and_reports_copied() {
    let document = ImageDocument::new(sample_image());
    let expected = encode_document_png(&document).expect("the sample document encodes");
    let run = run_spawn_upload_encoded(document, UploadDestination::Sftp);

    assert_eq!(run.destination, UploadDestination::Sftp);
    assert_eq!(
        run.outcome,
        UploadOutcome::Copied {
            url: upload_url(),
            warning: None,
        }
    );
    assert_eq!(run.uploader.calls(), 1, "the uploader runs once");
    assert_eq!(
        run.uploader.bytes(),
        Some(expected),
        "the uploader receives the encoded PNG"
    );
    assert_eq!(run.clipboard.last_text(), Some(upload_url()));
    assert_eq!(
        run.notifier.sent(),
        vec![(
            NOTIFICATION_TITLE.to_string(),
            UPLOAD_SUCCESS_NOTIFICATION.to_string()
        )]
    );
}

#[test]
fn test_spawn_upload_encoded_reports_encoding_failure_without_uploading() {
    let document = ImageDocument::new(RgbaImage::new(0, 0));
    let run = run_spawn_upload_encoded(document, UploadDestination::GDrive);

    assert_eq!(run.destination, UploadDestination::GDrive);
    match run.outcome {
        UploadOutcome::Failed { error } => assert!(
            error.contains("0x0"),
            "the failure names the invalid dimensions: {error}"
        ),
        other => panic!("expected a failed upload, got {other:?}"),
    }
    assert_eq!(
        run.uploader.calls(),
        0,
        "an encoding failure must not reach the uploader"
    );
    assert_eq!(
        run.clipboard.last_text(),
        Some(SEEDED_CLIPBOARD_TEXT.to_string()),
        "a failed encoding leaves the clipboard unchanged"
    );
    assert!(
        run.notifier.sent().is_empty(),
        "a failed encoding sends no notification"
    );
}

#[tokio::test]
async fn test_execute_upload_copies_url_notifies_and_reports_copied() {
    let window_id = WindowId::dummy();
    let upload_id = UploadId(7);
    let uploader = StubUploader::success(&upload_url());
    let clipboard = MockClipboard::new();
    let notifier = MockNotifier::new();
    let sender = RecordingSender::default();

    execute_upload(
        UploadOrigin {
            window_id,
            upload_id,
        },
        UploadDestination::Sftp,
        "minisnap-20260309-070504-00ab.png",
        UploadSource::Bytes(b"png-bytes"),
        &UploadOptions::default(),
        &uploader,
        UploadReporters {
            clipboard: &clipboard,
            notifier: &notifier,
            sender: &sender,
            progress: &no_upload_progress,
        },
    )
    .await;

    assert_eq!(
        clipboard.last_text(),
        Some(upload_url()),
        "the uploaded URL is copied to the clipboard"
    );
    assert_eq!(
        notifier.sent(),
        vec![(
            NOTIFICATION_TITLE.to_string(),
            UPLOAD_SUCCESS_NOTIFICATION.to_string()
        )]
    );

    let events = sender.take();
    assert_eq!(events.len(), 1);
    match &events[0] {
        AppEvent::UploadFinished {
            window_id: event_window,
            upload_id: event_upload,
            target,
            outcome,
        } => {
            assert_eq!(*event_window, window_id);
            assert_eq!(*event_upload, upload_id);
            assert_eq!(*target, UploadDestination::Sftp);
            assert_eq!(
                outcome,
                &UploadOutcome::Copied {
                    url: upload_url(),
                    warning: None,
                }
            );
        }
        other => panic!("expected an upload event, got {other:?}"),
    }
}

#[tokio::test]
async fn test_execute_upload_preserves_a_public_link_warning() {
    let window_id = WindowId::dummy();
    let upload_id = UploadId(8);
    let uploader = StubUploader::success_with_warning(&upload_url(), "public link failed");
    let clipboard = MockClipboard::new();
    let notifier = MockNotifier::new();
    let sender = RecordingSender::default();

    execute_upload(
        UploadOrigin {
            window_id,
            upload_id,
        },
        UploadDestination::GDrive,
        "minisnap-20260309-070504-00ab.png",
        UploadSource::Bytes(b"png-bytes"),
        &UploadOptions { make_public: true },
        &uploader,
        UploadReporters {
            clipboard: &clipboard,
            notifier: &notifier,
            sender: &sender,
            progress: &no_upload_progress,
        },
    )
    .await;

    assert_eq!(
        uploader.saw_make_public(),
        Some(true),
        "the Public link toggle must reach the uploader"
    );
    assert!(
        notifier.sent().is_empty(),
        "a copied link with a warning must not send the plain success notification"
    );
    let events = sender.take();
    assert_eq!(events.len(), 1);
    match &events[0] {
        AppEvent::UploadFinished {
            window_id: event_window,
            upload_id: event_upload,
            target,
            outcome,
        } => {
            assert_eq!(*event_window, window_id);
            assert_eq!(*event_upload, upload_id);
            assert_eq!(*target, UploadDestination::GDrive);
            assert_eq!(
                outcome,
                &UploadOutcome::Copied {
                    url: upload_url(),
                    warning: Some("public link failed".to_string()),
                }
            );
        }
        other => panic!("expected an upload event, got {other:?}"),
    }
}

#[tokio::test]
async fn test_execute_upload_reports_clipboard_failure_without_reuploading() {
    let window_id = WindowId::dummy();
    let upload_id = UploadId(9);
    let uploader = StubUploader::success(&upload_url());
    let clipboard = FailingTextClipboard;
    let notifier = MockNotifier::new();
    let sender = RecordingSender::default();

    execute_upload(
        UploadOrigin {
            window_id,
            upload_id,
        },
        UploadDestination::GDrive,
        "minisnap-20260309-070504-00ab.png",
        UploadSource::Bytes(b"png-bytes"),
        &UploadOptions::default(),
        &uploader,
        UploadReporters {
            clipboard: &clipboard,
            notifier: &notifier,
            sender: &sender,
            progress: &no_upload_progress,
        },
    )
    .await;

    assert!(
        notifier.sent().is_empty(),
        "a clipboard failure must not notify success"
    );

    let events = sender.take();
    assert_eq!(events.len(), 1);
    match &events[0] {
        AppEvent::UploadFinished {
            window_id: event_window,
            upload_id: event_upload,
            target,
            outcome,
        } => {
            assert_eq!(*event_window, window_id);
            assert_eq!(*event_upload, upload_id);
            assert_eq!(*target, UploadDestination::GDrive);
            assert_eq!(
                outcome,
                &UploadOutcome::ClipboardFailed {
                    url: upload_url(),
                    warning: None,
                    error: "clipboard backend error: the pasteboard is locked".to_string(),
                }
            );
        }
        other => panic!("expected an upload event, got {other:?}"),
    }
}

#[tokio::test]
async fn test_execute_upload_reports_failure_and_leaves_the_clipboard_untouched() {
    let window_id = WindowId::dummy();
    let upload_id = UploadId(10);
    let uploader = StubUploader::failure("connection refused");
    let clipboard = MockClipboard::new();
    clipboard
        .write_text("keep me")
        .expect("the clipboard is seeded");
    let notifier = MockNotifier::new();
    let sender = RecordingSender::default();

    execute_upload(
        UploadOrigin {
            window_id,
            upload_id,
        },
        UploadDestination::Sftp,
        "minisnap-20260309-070504-00ab.png",
        UploadSource::Bytes(b"png-bytes"),
        &UploadOptions::default(),
        &uploader,
        UploadReporters {
            clipboard: &clipboard,
            notifier: &notifier,
            sender: &sender,
            progress: &no_upload_progress,
        },
    )
    .await;

    assert_eq!(
        clipboard.last_text(),
        Some("keep me".to_string()),
        "a failed upload must leave the clipboard unchanged"
    );
    assert!(notifier.sent().is_empty());

    let events = sender.take();
    assert_eq!(events.len(), 1);
    match &events[0] {
        AppEvent::UploadFinished {
            window_id: event_window,
            upload_id: event_upload,
            target,
            outcome,
        } => {
            assert_eq!(*event_window, window_id);
            assert_eq!(*event_upload, upload_id);
            assert_eq!(*target, UploadDestination::Sftp);
            assert_eq!(
                outcome,
                &UploadOutcome::Failed {
                    error: "the connection failed: connection refused".to_string(),
                }
            );
        }
        other => panic!("expected an upload event, got {other:?}"),
    }
}

struct DecidingSender {
    decision: HostKeyDecision,
    seen: Mutex<Vec<HostKeyStatus>>,
}

impl DecidingSender {
    fn new(decision: HostKeyDecision) -> Self {
        Self {
            decision,
            seen: Mutex::new(Vec::new()),
        }
    }

    fn seen(&self) -> Vec<HostKeyStatus> {
        self.seen
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

impl EventSender for DecidingSender {
    fn send(&self, event: AppEvent) {
        if let AppEvent::HostKeyPromptRequested { status, reply } = event {
            self.seen
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(status);
            let _ = reply.send(self.decision);
        }
    }
}

struct DroppingSender;

impl EventSender for DroppingSender {
    fn send(&self, event: AppEvent) {
        drop(event);
    }
}

fn upload_url() -> String {
    "https://cdn.example.com/minisnap-20260309-070504-00ab.png".to_string()
}

#[tokio::test]
async fn test_event_loop_host_key_prompter_forwards_decision_and_handles_dropped_channel() {
    let status = HostKeyStatus::Unknown {
        host: "files.example.com".to_string(),
        key_type: "ssh-ed25519".to_string(),
        fingerprint_sha256: "SHA256:test".to_string(),
    };

    let deciding = Arc::new(DecidingSender::new(HostKeyDecision::TrustAndSave));
    let prompter = EventLoopHostKeyPrompter::new(deciding.clone());

    let decision = prompter.prompt(status.clone()).await;
    assert_eq!(decision, HostKeyDecision::TrustAndSave);
    assert_eq!(
        deciding.seen(),
        vec![status.clone()],
        "the prompt request carries the host key status"
    );

    let prompter = EventLoopHostKeyPrompter::new(Arc::new(DroppingSender));
    assert_eq!(
        prompter.prompt(status).await,
        HostKeyDecision::Cancel,
        "a closed prompt channel cancels the upload"
    );
}

#[cfg(feature = "gdrive")]
#[test]
fn test_upload_backend_config_exposes_destination_and_options() {
    let sftp = UploadBackendConfig::Sftp(SftpConfig::default());
    assert_eq!(sftp.destination(), UploadDestination::Sftp);
    assert_eq!(sftp.options(), UploadOptions::default());

    let gdrive = UploadBackendConfig::GoogleDrive {
        config: GDriveConfig::default(),
        make_public: true,
    };
    assert_eq!(gdrive.destination(), UploadDestination::GDrive);
    assert_eq!(gdrive.options(), UploadOptions { make_public: true });
}
