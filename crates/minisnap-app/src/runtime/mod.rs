mod capture;
mod media;
mod recording;
mod save;
mod update;
mod upload;

use std::path::PathBuf;
use std::sync::Arc;

use image::RgbaImage;

use minisnap_core::capture::CaptureBackend;
use minisnap_core::config::VideoFormat;
use minisnap_core::document::LayerId;
use winit::event_loop::EventLoopProxy;
use winit::window::WindowId;

use crate::document_texture::{
    TextureJobId, TextureSource, document_color_image, layer_color_image,
    layer_thumbnail_color_image,
};
use crate::editor_state::TextureKey;
use crate::events::AppEvent;
use crate::macos;

pub(crate) use capture::{
    CopyOrder, CopySequence, snapshot_for_export, spawn_capture, spawn_clipboard_open,
    spawn_clipboard_paste, spawn_copy_document,
};
pub(crate) use media::{ExportControl, spawn_clip_probe, spawn_clip_thumbnails, spawn_export};
pub(crate) use recording::{RECORDING_SHUTDOWN_TIMEOUT, RecordingControl, spawn_recording};
pub(crate) use save::{SAVE_ON_EXIT_TIMEOUT, SaveQueue, report_unfinished_saves};
pub(crate) use update::{
    spawn_relaunch_helper, spawn_update_check, spawn_update_helper, spawn_update_init,
    spawn_update_prepare, spawn_update_schedule,
};
#[cfg(feature = "gdrive")]
pub(crate) use upload::spawn_gdrive_auth;
pub(crate) use upload::{
    UploadBackendConfig, UploadServices, spawn_sftp_test, spawn_upload, spawn_upload_file,
};

/// Notification sent when the clipboard holds no image.
pub const EMPTY_CLIPBOARD_MESSAGE: &str = "Clipboard does not contain an image";
/// Editor notice shown after a copy reaches the clipboard.
pub const COPY_NOTICE: &str = "Image copied to the clipboard";
/// Notification sent when an imported image has a zero width or height.
pub const INVALID_IMAGE_SIZE_MESSAGE: &str = "Image has a zero width or height and was not opened";
/// Notification sent after a successful upload.
pub const UPLOAD_SUCCESS_NOTIFICATION: &str = "Uploaded. Link copied to clipboard.";
/// Title used for every user-facing notification.
pub const NOTIFICATION_TITLE: &str = "minisnap";

/// Producer of [`AppEvent`]s, implemented for the winit event loop proxy.
pub trait EventSender: Send + Sync {
    fn send(&self, event: AppEvent);
}

impl EventSender for EventLoopProxy<AppEvent> {
    fn send(&self, event: AppEvent) {
        if self.send_event(event).is_err() {
            tracing::debug!("the event loop is no longer accepting events");
        }
    }
}

/// Request access for a denied capture and open the Screen Recording settings.
///
/// The request is sent before the settings open so minisnap appears in the
/// list the user is about to look at. Its result is only logged.
pub fn handle_permission_choice(
    open: bool,
    capture: &dyn CaptureBackend,
    open_settings: impl FnOnce() -> std::io::Result<()>,
) {
    if !open {
        return;
    }

    let granted = capture.request_permission();
    tracing::info!(granted, "screen recording access was requested");

    if let Err(err) = open_settings() {
        tracing::warn!(error = %err, "Screen Recording settings were not opened");
    }
}

/// Explain that Screen Recording permission is missing and offer a settings shortcut.
pub fn show_permission_alert(capture: &dyn CaptureBackend) {
    let result = rfd::MessageDialog::new()
        .set_title("Screen Recording Permission Required")
        .set_description(
            "Minisnap needs Screen Recording permission before it can capture the screen.\n\
             Enable it for minisnap in System Settings, then relaunch minisnap and try again.",
        )
        .set_buttons(rfd::MessageButtons::OkCancelCustom(
            "Open System Settings".to_string(),
            "Cancel".to_string(),
        ))
        .show();

    let open_settings = match result {
        rfd::MessageDialogResult::Ok => true,
        rfd::MessageDialogResult::Custom(label) => label == "Open System Settings",
        _ => false,
    };

    handle_permission_choice(
        open_settings,
        capture,
        macos::open_screen_recording_settings,
    );
}

/// Ask for a save destination and return the chosen path.
pub fn choose_save_path(suggested_name: &str) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .add_filter("PNG image", &["png"])
        .add_filter("JPEG image", &["jpg", "jpeg"])
        .set_file_name(suggested_name)
        .save_file()
}

/// Ask for a save destination for one exported recording.
pub fn choose_video_save_path(suggested_name: &str, format: VideoFormat) -> Option<PathBuf> {
    let label = match format {
        VideoFormat::Mp4 => "MP4 video",
        VideoFormat::Mov => "QuickTime movie",
    };
    rfd::FileDialog::new()
        .add_filter(label, &[format.extension().as_str()])
        .set_file_name(suggested_name)
        .save_file()
}

/// Ask whether an unsaved result window may be closed and its clip deleted.
///
/// The dialog is parented to the result window, so rfd presents it as an
/// `NSAlert` sheet instead of a user notification that an accessory app may
/// fail to show from inside an event handler.
pub fn confirm_discard_recording(parent: &winit::window::Window) -> bool {
    let result = rfd::MessageDialog::new()
        .set_parent(parent)
        .set_title("Discard this recording?")
        .set_description(
            "This recording has not been saved or uploaded. Discarding it deletes the recording.",
        )
        .set_buttons(rfd::MessageButtons::OkCancelCustom(
            "Discard".to_string(),
            "Cancel".to_string(),
        ))
        .show();
    match result {
        rfd::MessageDialogResult::Ok => true,
        rfd::MessageDialogResult::Custom(label) => label == "Discard",
        _ => false,
    }
}

/// Convert a texture source for egui and report the result to its window.
pub fn execute_document_texture(
    window_id: WindowId,
    job_id: TextureJobId,
    key: TextureKey,
    source: TextureSource,
    preview: [u32; 2],
    max_side: u32,
    sender: &dyn EventSender,
) {
    let pixels = source.into_pixels();
    sender.send(AppEvent::DocumentTextureFinished {
        window_id,
        job_id,
        key,
        color_image: document_color_image(&pixels, preview, max_side),
    });
}

/// Convert one layer's pixels for the GPU texture cache and report the result.
pub fn execute_layer_texture(
    window_id: WindowId,
    layer_id: LayerId,
    job_id: TextureJobId,
    pixels: Arc<RgbaImage>,
    size: [u32; 2],
    sender: &dyn EventSender,
) {
    let color_image = layer_color_image(&pixels, size);
    sender.send(AppEvent::LayerTextureFinished {
        window_id,
        layer_id,
        job_id,
        color_image,
    });
}

/// Convert one layer texture on a worker thread.
pub(crate) fn spawn_layer_texture(
    window_id: WindowId,
    layer_id: LayerId,
    job_id: TextureJobId,
    pixels: Arc<RgbaImage>,
    size: [u32; 2],
    proxy: EventLoopProxy<AppEvent>,
) -> Result<(), String> {
    std::thread::Builder::new()
        .name(TEXTURE_THREAD_NAME.to_string())
        .spawn(move || {
            execute_layer_texture(window_id, layer_id, job_id, pixels, size, &proxy);
        })
        .map(|_| ())
        .map_err(|err| format!("the layer texture thread could not start: {err}"))
}

/// Convert one layer's pixels for the `Layers` panel and report the result.
pub fn execute_layer_thumbnail(
    window_id: WindowId,
    layer_id: LayerId,
    job_id: TextureJobId,
    pixels: Arc<RgbaImage>,
    size: [u32; 2],
    sender: &dyn EventSender,
) {
    let color_image = layer_thumbnail_color_image(&pixels, size);
    sender.send(AppEvent::LayerThumbnailFinished {
        window_id,
        layer_id,
        job_id,
        color_image,
    });
}

/// Convert one layer thumbnail on a worker thread.
pub(crate) fn spawn_layer_thumbnail(
    window_id: WindowId,
    layer_id: LayerId,
    job_id: TextureJobId,
    pixels: Arc<RgbaImage>,
    size: [u32; 2],
    proxy: EventLoopProxy<AppEvent>,
) -> Result<(), String> {
    std::thread::Builder::new()
        .name(TEXTURE_THREAD_NAME.to_string())
        .spawn(move || {
            execute_layer_thumbnail(window_id, layer_id, job_id, pixels, size, &proxy);
        })
        .map(|_| ())
        .map_err(|err| format!("the layer thumbnail thread could not start: {err}"))
}

/// Name of the thread that converts a document texture.
const TEXTURE_THREAD_NAME: &str = "minisnap-texture";

/// Convert a document texture source on a worker thread and post the result to
/// the event loop.
pub fn spawn_document_texture(
    window_id: WindowId,
    job_id: TextureJobId,
    key: TextureKey,
    source: TextureSource,
    preview: [u32; 2],
    max_side: u32,
    proxy: EventLoopProxy<AppEvent>,
) -> Result<(), String> {
    std::thread::Builder::new()
        .name(TEXTURE_THREAD_NAME.to_string())
        .spawn(move || {
            execute_document_texture(window_id, job_id, key, source, preview, max_side, &proxy);
        })
        .map(|_| ())
        .map_err(|err| format!("the document texture thread could not start: {err}"))
}

/// Worker threads that run the network work.
const ASYNC_WORKER_THREADS: usize = 2;

/// Tokio runtime that runs SFTP work off the winit thread.
pub struct AsyncRuntime {
    runtime: tokio::runtime::Runtime,
}

impl AsyncRuntime {
    /// Start the runtime that runs network work off the winit thread.
    pub fn new() -> Result<Self, String> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(ASYNC_WORKER_THREADS)
            .enable_all()
            .build()
            .map_err(|err| format!("the async runtime could not start: {err}"))?;

        Ok(Self { runtime })
    }

    /// Run one future on the runtime's worker threads.
    pub fn spawn<F>(&self, future: F)
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        self.runtime.spawn(future);
    }
}

#[cfg(test)]
mod test_doubles;

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod tests;
