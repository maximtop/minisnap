use std::sync::Arc;

use minisnap_core::config::{AppConfig, ToolDefaults};
use minisnap_core::document::ImageDocument;
use minisnap_core::filename::FileExtension;
use minisnap_core::notify::Notifier;
use winit::event_loop::ActiveEventLoop;
use winit::window::WindowId;

use crate::editor_ui::EditorAction;
use crate::macos;
use crate::runtime;
use crate::window_host::TextureConversion;

use super::AppState;

/// Report a status whose editor window is already closed.
///
/// Copy and Save both go through it. A failure is logged as a warning and sent
/// as a notification, so a failed save after the editor closed is not lost. A
/// success is only logged.
fn report_unapplied_status(
    window_id: WindowId,
    message: &str,
    is_error: bool,
    notifier: &dyn Notifier,
) {
    if is_error {
        tracing::warn!(
            window_id = ?window_id,
            message = %message,
            "an editor status arrived after its window closed"
        );
        notifier.send(runtime::NOTIFICATION_TITLE, message);
    } else {
        tracing::debug!(
            window_id = ?window_id,
            message = %message,
            "an editor status arrived after its window closed"
        );
    }
}

impl AppState {
    /// Open a document, or return it boxed when the editor cannot open.
    pub(super) fn open_editor(
        &mut self,
        event_loop: &ActiveEventLoop,
        document: ImageDocument,
    ) -> Result<WindowId, Box<ImageDocument>> {
        if self.is_handing_off() {
            tracing::debug!("the editor is deferred while the app hands off");
            return Err(Box::new(document));
        }
        let opened = self.window_host.open_editor(
            event_loop,
            document,
            self.config.tool_defaults,
            #[cfg(feature = "gdrive")]
            self.config.gdrive.public_by_default,
        );
        match opened {
            Ok(window_id) => {
                self.sync_dock_icon();
                macos::activate_app();
                tracing::debug!(
                    windows = self.window_host.window_count(),
                    "editor window opened"
                );
                Ok(window_id)
            }
            Err((error, document)) => {
                tracing::error!(%error, "the editor window was not created");
                Err(document)
            }
        }
    }

    /// Reopen the last closed editor's document through the shared open path.
    pub(super) fn open_last_image(&mut self, event_loop: &ActiveEventLoop) {
        let mut last_image = std::mem::take(&mut self.last_image);
        last_image.reopen(|document| {
            self.open_editor(event_loop, document)
                .err()
                .map(|document| *document)
        });
        self.last_image = last_image;
        self.sync_open_last_image_item();
    }

    /// Match the tray action to the presence of a document to reopen.
    pub(super) fn sync_open_last_image_item(&self) {
        if let Some(tray) = &self._tray {
            tray.set_open_last_image_enabled(self.last_image.is_available());
        }
    }

    /// Match the Dock icon to whether any window is open.
    pub(super) fn sync_dock_icon(&mut self) {
        if let Some(visible) = self.dock_icon.update(self.window_host.dock_window_count()) {
            macos::set_dock_icon_visible(visible);
        }
    }

    /// Keep changed editor values for new editors and the next Preferences save.
    pub(super) fn apply_tool_default_changes(&mut self, changes: ToolDefaults) {
        if changes == ToolDefaults::default() {
            return;
        }
        self.config.tool_defaults.apply_changes(changes);
        if let Some(state) = self.window_host.prefs_state_mut() {
            state.set_tool_defaults(self.config.tool_defaults);
        }
    }

    /// Save pending tool defaults and keep them pending if the write fails.
    pub(super) fn persist_tool_defaults(&mut self) {
        let current = self.config.tool_defaults;
        let changes = current.changes_since(self.last_saved_tool_defaults);
        if changes == ToolDefaults::default() {
            return;
        }
        match AppConfig::save_tool_defaults(&self.config_path, changes) {
            Ok(()) => self.last_saved_tool_defaults = current,
            Err(err) => tracing::warn!(error = %err, "the tool defaults could not be saved"),
        }
    }

    /// Write only the remembered editor frame, keeping the rest of the file.
    ///
    /// A malformed `config.toml` is reported to the log and left untouched; the
    /// user is not interrupted and no notification is sent.
    pub(super) fn persist_editor_window_frame(&mut self) {
        let Some(frame) = self.window_host.editor_window_frame() else {
            return;
        };
        self.config.editor_window = Some(frame);

        if let Err(err) = AppConfig::save_editor_window(&self.config_path, frame) {
            tracing::warn!(error = %err, "the editor window frame could not be saved");
        }
    }

    /// Show a background status in its editor, or report it when the editor is gone.
    pub(super) fn apply_status(&mut self, window_id: WindowId, message: String, is_error: bool) {
        let taken = self
            .window_host
            .set_status(window_id, message.clone(), is_error);
        if !taken {
            report_unapplied_status(window_id, &message, is_error, self.notifier.as_ref());
        }
    }

    /// Close a window without a prompt, drop the Dock icon when it was the
    /// last one, and keep an editor document for **Open Last Image**.
    ///
    /// A running export keeps going; its result is dropped when the window is
    /// already gone.
    pub(super) fn close_window_now(&mut self, window_id: WindowId) {
        let editor = self.window_host.close_window(window_id);
        self.sync_dock_icon();
        if let Some((document, changes)) = editor {
            self.apply_tool_default_changes(changes);
            self.last_image.remember(document);
            self.sync_open_last_image_item();
            self.persist_editor_window_frame();
            self.persist_tool_defaults();
        }
    }

    /// Close a window and install a waiting update once the app becomes idle.
    pub(super) fn close_window(&mut self, window_id: WindowId) {
        self.close_window_now(window_id);
        self.maybe_install_update();
    }

    /// Read the clipboard on a worker for one `⌘V` paste.
    pub(super) fn start_clipboard_paste(&mut self, window_id: WindowId) {
        if self.is_handing_off() {
            tracing::debug!("the clipboard paste is deferred while the app hands off");
            return;
        }
        let Some(instance_id) = self.window_host.editor_instance_id(window_id) else {
            return;
        };
        self.busy.start_clipboard_read();
        runtime::spawn_clipboard_paste(
            window_id,
            instance_id,
            self.clipboard.clone(),
            self.notifier.clone(),
            self.proxy.clone(),
        );
    }

    /// Copy a window's current document to the clipboard.
    ///
    /// The copy takes the next number so a slow one never overwrites a newer
    /// copy that already reached the pasteboard.
    pub(super) fn start_document_copy(&mut self, window_id: WindowId) {
        if let Some(document) = self.window_host.document_for(window_id) {
            let sequence = self.copy_sequence;
            self.copy_sequence = sequence.next();
            self.busy.start_copy();
            runtime::spawn_copy_document(
                window_id,
                sequence,
                Arc::clone(&self.copy_order),
                runtime::snapshot_for_export(document),
                self.clipboard.clone(),
                self.proxy.clone(),
            );
        }
    }

    pub(super) fn handle_editor_action(&mut self, window_id: WindowId, action: EditorAction) {
        match action {
            EditorAction::None => {}
            EditorAction::Copy => {
                self.start_document_copy(window_id);
            }
            EditorAction::Save => {
                self.window_host.interrupt_canvas_gesture(window_id);
                let suggested_name = minisnap_core::filename::next_screenshot_filename(
                    &self.config.filename_template,
                    FileExtension::Png,
                );
                if let Some(document) = self.window_host.document_for(window_id)
                    && let Some(path) = runtime::choose_save_path(&suggested_name)
                {
                    let snapshot = runtime::snapshot_for_export(document);
                    self.save_queue.enqueue(window_id, snapshot, path);
                }
            }
            EditorAction::Upload(destination) => self.start_upload(window_id, destination),
            #[cfg(feature = "gdrive")]
            EditorAction::SelectUploadDestination(destination) => {
                self.window_host.set_upload_destination(destination);
            }
            EditorAction::RetryUpload => {
                let destination = self
                    .window_host
                    .retry_destination_for(window_id)
                    .unwrap_or_default();
                self.start_upload(window_id, destination);
            }
            EditorAction::PasteFromClipboard => self.start_clipboard_paste(window_id),
        }
    }

    /// Start the worker that converts one layer into its GPU texture.
    pub(super) fn start_layer_texture_conversion(
        &mut self,
        window_id: WindowId,
        conversion: crate::window_host::LayerTextureConversion,
    ) {
        let Some(pixels) = self
            .window_host
            .layer_pixels(window_id, conversion.layer_id)
        else {
            return;
        };
        let Some(job_id) = self
            .window_host
            .start_layer_texture(window_id, conversion.layer_id)
        else {
            return;
        };

        if let Err(err) = runtime::spawn_layer_texture(
            window_id,
            conversion.layer_id,
            job_id,
            pixels,
            conversion.preview,
            self.proxy.clone(),
        ) {
            tracing::warn!(
                error = %err,
                window_id = ?window_id,
                layer_id = ?conversion.layer_id,
                "the layer texture worker could not start"
            );
            self.window_host
                .abandon_layer_texture(window_id, conversion.layer_id, job_id);
        }
    }

    /// Start the worker that converts one layer into its panel thumbnail.
    pub(super) fn start_layer_thumbnail_conversion(
        &mut self,
        window_id: WindowId,
        conversion: crate::window_host::LayerThumbnailConversion,
    ) {
        let Some(pixels) = self
            .window_host
            .layer_pixels(window_id, conversion.layer_id)
        else {
            return;
        };
        let Some(job_id) = self
            .window_host
            .start_layer_thumbnail(window_id, conversion.layer_id)
        else {
            return;
        };

        if let Err(err) = runtime::spawn_layer_thumbnail(
            window_id,
            conversion.layer_id,
            job_id,
            pixels,
            conversion.size,
            self.proxy.clone(),
        ) {
            tracing::warn!(
                error = %err,
                window_id = ?window_id,
                layer_id = ?conversion.layer_id,
                "the layer thumbnail worker could not start"
            );
            self.window_host
                .abandon_layer_thumbnail(window_id, conversion.layer_id, job_id);
        }
    }

    /// Start the worker that converts one texture key into a texture.
    pub(super) fn start_texture_conversion(
        &mut self,
        window_id: WindowId,
        conversion: TextureConversion,
    ) {
        let Some(source) = self.window_host.texture_source(window_id, conversion.key) else {
            return;
        };
        let Some(job_id) = self
            .window_host
            .start_document_texture(window_id, conversion.key)
        else {
            return;
        };

        if let Err(err) = runtime::spawn_document_texture(
            window_id,
            job_id,
            conversion.key,
            source,
            conversion.preview,
            conversion.max_side,
            self.proxy.clone(),
        ) {
            tracing::warn!(
                error = %err,
                window_id = ?window_id,
                revision = conversion.key.revision,
                omitted_effect = ?conversion.key.omitted_effect,
                "the document texture worker could not start"
            );
            self.window_host.abandon_document_texture(window_id, job_id);
        }
    }
}

#[cfg(test)]
#[path = "windows_tests.rs"]
mod tests;
