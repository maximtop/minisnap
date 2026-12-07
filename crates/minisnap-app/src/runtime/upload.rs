use std::sync::Arc;

use minisnap_core::capture::TempFileGuard;
use minisnap_core::clipboard::ClipboardBackend;
#[cfg(feature = "gdrive")]
use minisnap_core::config::GDriveConfig;
use minisnap_core::config::{SecretStore, SftpConfig, UploadDestination};
use minisnap_core::document::ImageDocument;
use minisnap_core::notify::Notifier;
use minisnap_core::render::{ExportFormat, encode_image, flatten_document};
#[cfg(feature = "gdrive")]
use minisnap_core::upload::GoogleDriveUploader;
use minisnap_core::upload::{
    HostKeyDecision, HostKeyPrompter, HostKeyStatus, SftpUploader, UploadOptions, UploadSource,
    Uploader,
};
use winit::event_loop::EventLoopProxy;
use winit::window::WindowId;

use super::{AsyncRuntime, EventSender, NOTIFICATION_TITLE, UPLOAD_SUCCESS_NOTIFICATION};
use crate::editor_state::UploadId;
use crate::events::{AppEvent, UploadOutcome};

/// Host key prompter that pauses the upload until the event loop answers.
pub struct EventLoopHostKeyPrompter {
    sender: Arc<dyn EventSender>,
}

impl EventLoopHostKeyPrompter {
    /// Wrap the sender that carries host key prompts to the event loop.
    pub fn new(sender: Arc<dyn EventSender>) -> Self {
        Self { sender }
    }
}

#[async_trait::async_trait]
impl HostKeyPrompter for EventLoopHostKeyPrompter {
    async fn prompt(&self, status: HostKeyStatus) -> HostKeyDecision {
        let (reply, answer) = tokio::sync::oneshot::channel();
        self.sender
            .send(AppEvent::HostKeyPromptRequested { status, reply });

        answer.await.unwrap_or(HostKeyDecision::Cancel)
    }
}

/// Everything the shared upload pipeline needs.
pub struct UploadServices {
    /// Keychain access for the upload credentials.
    pub secrets: Arc<dyn SecretStore>,
    /// Clipboard that receives the uploaded link.
    pub clipboard: Arc<dyn ClipboardBackend>,
    /// User notifications for upload results.
    pub notifier: Arc<dyn Notifier>,
    /// Event loop proxy that receives the upload result.
    pub proxy: EventLoopProxy<AppEvent>,
}

/// Backend settings for one upload.
pub enum UploadBackendConfig {
    Sftp(SftpConfig),
    #[cfg(feature = "gdrive")]
    GoogleDrive {
        config: GDriveConfig,
        make_public: bool,
    },
}

impl UploadBackendConfig {
    /// Destination the finished upload should be reported as.
    pub fn destination(&self) -> UploadDestination {
        match self {
            Self::Sftp(_) => UploadDestination::Sftp,
            #[cfg(feature = "gdrive")]
            Self::GoogleDrive { .. } => UploadDestination::GDrive,
        }
    }

    fn options(&self) -> UploadOptions {
        match self {
            Self::Sftp(_) => UploadOptions::default(),
            #[cfg(feature = "gdrive")]
            Self::GoogleDrive { make_public, .. } => UploadOptions {
                make_public: *make_public,
            },
        }
    }

    fn into_uploader(
        self,
        secrets: Arc<dyn SecretStore>,
        sender: Arc<dyn EventSender>,
    ) -> Arc<dyn Uploader> {
        match self {
            Self::Sftp(config) => {
                let prompter = Arc::new(EventLoopHostKeyPrompter::new(sender));
                Arc::new(SftpUploader::new(config, secrets, prompter))
            }
            #[cfg(feature = "gdrive")]
            Self::GoogleDrive { config, .. } => Arc::new(GoogleDriveUploader::new(config, secrets)),
        }
    }
}

/// UI and IO handles used while finishing one upload.
pub struct UploadReporters<'a> {
    /// Clipboard that receives the uploaded link.
    pub clipboard: &'a dyn ClipboardBackend,
    /// Notifier for a successful upload.
    pub notifier: &'a dyn Notifier,
    /// Sender that delivers the finished event to the window.
    pub sender: &'a dyn EventSender,
    /// Progress callback, in bytes sent and total bytes.
    pub progress: &'a (dyn Fn(u64, u64) + Send + Sync),
}

/// Window and upload identity a background upload reports to.
#[derive(Debug, Clone, Copy)]
pub struct UploadOrigin {
    /// Window the upload belongs to.
    pub window_id: WindowId,
    /// Identity of the upload inside that window.
    pub upload_id: UploadId,
}

/// Upload one encoded image or exported file and report the outcome to its
/// window.
pub async fn execute_upload(
    origin: UploadOrigin,
    destination: UploadDestination,
    filename: &str,
    source: UploadSource<'_>,
    options: &UploadOptions,
    uploader: &dyn Uploader,
    reporters: UploadReporters<'_>,
) {
    let UploadReporters {
        clipboard,
        notifier,
        sender,
        progress,
    } = reporters;

    let outcome = match uploader.upload(filename, source, options, progress).await {
        Ok(uploaded) => {
            let warning = uploaded.warning;
            match clipboard.write_text(&uploaded.url) {
                Ok(()) => {
                    if warning.is_none() {
                        notifier.send(NOTIFICATION_TITLE, UPLOAD_SUCCESS_NOTIFICATION);
                    }
                    UploadOutcome::Copied {
                        url: uploaded.url,
                        warning,
                    }
                }
                Err(err) => {
                    tracing::warn!(
                        error = %err,
                        destination = ?destination,
                        "the uploaded link could not be written to the clipboard"
                    );
                    UploadOutcome::ClipboardFailed {
                        url: uploaded.url,
                        warning,
                        error: err.to_string(),
                    }
                }
            }
        }
        Err(err) => {
            tracing::warn!(
                error = %err,
                destination = ?destination,
                "the upload failed"
            );
            UploadOutcome::Failed {
                error: err.to_string(),
            }
        }
    };

    sender.send(AppEvent::UploadFinished {
        window_id: origin.window_id,
        upload_id: origin.upload_id,
        target: destination,
        outcome,
    });
}

/// Where one upload goes and who reports its result.
struct UploadJob {
    origin: UploadOrigin,
    destination: UploadDestination,
    filename: String,
    options: UploadOptions,
    uploader: Arc<dyn Uploader>,
    clipboard: Arc<dyn ClipboardBackend>,
    notifier: Arc<dyn Notifier>,
    sender: Arc<dyn EventSender>,
}

/// Name of the thread that flattens and encodes an upload snapshot.
const UPLOAD_ENCODER_THREAD_NAME: &str = "minisnap-upload-encoder";

/// Progress callback for uploads that report no byte progress.
fn no_upload_progress(_sent: u64, _total: u64) {}

/// Report an upload that never reached the network: log it and finish the
/// editor's upload with a failure.
fn report_upload_failure(
    origin: UploadOrigin,
    destination: UploadDestination,
    sender: &dyn EventSender,
    error: String,
) {
    tracing::warn!(
        error = %error,
        window_id = ?origin.window_id,
        upload_id = ?origin.upload_id,
        "the upload stopped before the network transfer"
    );
    sender.send(AppEvent::UploadFinished {
        window_id: origin.window_id,
        upload_id: origin.upload_id,
        target: destination,
        outcome: UploadOutcome::Failed { error },
    });
}

/// Flatten and encode the document on a worker thread, then upload the bytes on
/// the async runtime and report the outcome to the editor window.
fn spawn_upload_encoded(async_rt: &AsyncRuntime, doc: ImageDocument, job: UploadJob) {
    let UploadJob {
        origin,
        destination,
        filename,
        options,
        uploader,
        clipboard,
        notifier,
        sender,
    } = job;
    let (encoded_tx, encoded_rx) = tokio::sync::oneshot::channel();

    let encoder = std::thread::Builder::new()
        .name(UPLOAD_ENCODER_THREAD_NAME.to_string())
        .spawn(move || {
            let encoded = encode_document_png(&doc);
            // The snapshot must be gone before the network transfer starts.
            drop(doc);
            let _ = encoded_tx.send(encoded);
        });

    if let Err(err) = encoder {
        report_upload_failure(
            origin,
            destination,
            sender.as_ref(),
            format!("the upload encoder thread could not start: {err}"),
        );
        return;
    }

    async_rt.spawn(async move {
        let encoded = match encoded_rx.await {
            Ok(encoded) => encoded,
            Err(_) => Err("the image encoder stopped before producing bytes".to_string()),
        };

        match encoded {
            Ok(bytes) => {
                execute_upload(
                    origin,
                    destination,
                    &filename,
                    UploadSource::Bytes(&bytes),
                    &options,
                    uploader.as_ref(),
                    UploadReporters {
                        clipboard: clipboard.as_ref(),
                        notifier: notifier.as_ref(),
                        sender: sender.as_ref(),
                        progress: &no_upload_progress,
                    },
                )
                .await;
            }
            Err(error) => report_upload_failure(origin, destination, sender.as_ref(), error),
        }
    });
}

/// Encode the document on a worker thread and hand the PNG bytes to one upload
/// backend on the async runtime.
pub fn spawn_upload(
    async_rt: &AsyncRuntime,
    window_id: WindowId,
    upload_id: UploadId,
    doc: ImageDocument,
    filename: String,
    backend: UploadBackendConfig,
    services: UploadServices,
) {
    let destination = backend.destination();
    let options = backend.options();
    let sender: Arc<dyn EventSender> = Arc::new(services.proxy);
    let uploader = backend.into_uploader(Arc::clone(&services.secrets), Arc::clone(&sender));

    let job = UploadJob {
        origin: UploadOrigin {
            window_id,
            upload_id,
        },
        destination,
        filename,
        options,
        uploader,
        clipboard: services.clipboard,
        notifier: services.notifier,
        sender,
    };

    spawn_upload_encoded(async_rt, doc, job);
}

/// Upload one exported recording from disk to SFTP and report to its window.
pub fn spawn_upload_file(
    async_rt: &AsyncRuntime,
    window_id: WindowId,
    upload_id: UploadId,
    export: Arc<TempFileGuard>,
    filename: String,
    config: SftpConfig,
    services: UploadServices,
) {
    let sender: Arc<dyn EventSender> = Arc::new(services.proxy);
    let prompter = Arc::new(EventLoopHostKeyPrompter::new(Arc::clone(&sender)));
    let uploader: Arc<dyn Uploader> =
        Arc::new(SftpUploader::new(config, services.secrets, prompter));
    spawn_upload_file_with(
        async_rt,
        FileUploadJob {
            window_id,
            upload_id,
            export,
            filename,
            options: UploadOptions::default(),
            uploader,
            clipboard: services.clipboard,
            notifier: services.notifier,
            sender,
        },
    );
}

/// Everything one file upload needs, with an injectable backend.
struct FileUploadJob {
    window_id: WindowId,
    upload_id: UploadId,
    export: Arc<TempFileGuard>,
    filename: String,
    options: UploadOptions,
    uploader: Arc<dyn Uploader>,
    clipboard: Arc<dyn ClipboardBackend>,
    notifier: Arc<dyn Notifier>,
    sender: Arc<dyn EventSender>,
}

/// Upload a file with an injected backend and report byte progress.
fn spawn_upload_file_with(async_rt: &AsyncRuntime, job: FileUploadJob) {
    let FileUploadJob {
        window_id,
        upload_id,
        export,
        filename,
        options,
        uploader,
        clipboard,
        notifier,
        sender,
    } = job;
    let progress_sender = Arc::clone(&sender);
    async_rt.spawn(async move {
        let path = export.path().to_path_buf();
        let progress = move |sent: u64, total: u64| {
            progress_sender.send(AppEvent::ClipUploadProgress {
                window_id,
                upload_id,
                sent,
                total,
            });
        };
        execute_upload(
            UploadOrigin {
                window_id,
                upload_id,
            },
            UploadDestination::Sftp,
            &filename,
            UploadSource::File(&path),
            &options,
            uploader.as_ref(),
            UploadReporters {
                clipboard: clipboard.as_ref(),
                notifier: notifier.as_ref(),
                sender: sender.as_ref(),
                progress: &progress,
            },
        )
        .await;
        drop(export);
    });
}

/// Flatten a document into PNG bytes for an upload.
fn encode_document_png(doc: &ImageDocument) -> Result<Vec<u8>, String> {
    let flattened = flatten_document(doc).map_err(|err| err.to_string())?;
    encode_image(&flattened, ExportFormat::Png).map_err(|err| err.to_string())
}

/// Run the Google Drive OAuth loopback flow and report the result.
#[cfg(feature = "gdrive")]
pub fn spawn_gdrive_auth(
    async_rt: &AsyncRuntime,
    config: GDriveConfig,
    client_secret_override: Option<String>,
    secrets: Arc<dyn SecretStore>,
    proxy: EventLoopProxy<AppEvent>,
) {
    let uploader = GoogleDriveUploader::new(config.clone(), secrets);

    async_rt.spawn(async move {
        let result = match uploader.authorize(client_secret_override.clone()).await {
            Ok(()) => Ok((config, client_secret_override)),
            Err(err) => Err(err.to_string()),
        };
        if proxy
            .send_event(AppEvent::GDriveAuthFinished { result })
            .is_err()
        {
            tracing::debug!("the event loop is no longer accepting events");
        }
    });
}

/// Check the SFTP destination on the async runtime and report the result.
pub fn spawn_sftp_test(
    async_rt: &AsyncRuntime,
    config: SftpConfig,
    secrets: Arc<dyn SecretStore>,
    proxy: EventLoopProxy<AppEvent>,
) {
    let sender: Arc<dyn EventSender> = Arc::new(proxy.clone());
    let prompter: Arc<dyn HostKeyPrompter> = Arc::new(EventLoopHostKeyPrompter::new(sender));
    let uploader = SftpUploader::new(config, secrets, prompter);

    async_rt.spawn(async move {
        let result = uploader
            .test_connection()
            .await
            .map_err(|err| err.to_string());
        if proxy
            .send_event(AppEvent::SftpTestFinished { result })
            .is_err()
        {
            tracing::debug!("the event loop is no longer accepting events");
        }
    });
}

#[cfg(test)]
#[path = "upload_tests.rs"]
mod tests;
