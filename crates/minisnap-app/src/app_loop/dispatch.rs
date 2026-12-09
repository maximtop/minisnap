use std::time::Instant;

use minisnap_core::document::ImageDocument;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::window::WindowId;

use crate::events::{AppEvent, CaptureKind, CaptureResult, CopyOutcome, MenuAction};
use crate::macos;
use crate::onboarding_state::OnboardingEvent;
use crate::recording_state::{RecordKind, RecordingEvent, RecordingOutcome, RecordingState};
use crate::runtime;
use crate::selection_ui::SelectionAction;
use crate::window_host::{TextureApply, WindowRedrawAction};

use super::AppState;
use super::clip::{clip_reply_is_current, report_unapplied_upload, upload_status};
use super::prefs::ConfigSource;

impl ApplicationHandler<AppEvent> for AppState {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.ensure_initialized();
        self.start_pending_onboarding(event_loop);
        event_loop.set_control_flow(ControlFlow::Wait);
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        if !self.window_host.has_window(window_id) {
            tracing::debug!(
                window_id = ?window_id,
                "a window event arrived after its window closed"
            );
            return;
        }
        let outcome = self.window_host.handle_window_event(window_id, &event);
        if outcome.close_requested {
            if self.window_host.onboarding_state_mut(window_id).is_some() {
                self.handle_onboarding_action(window_id, OnboardingEvent::Close);
            } else if self.selection_window == Some(window_id) {
                self.handle_selection_action(event_loop, window_id, SelectionAction::Cancel);
            } else if self.recording_panel == Some(window_id) {
                tracing::debug!("the recording panel has no close button");
                return;
            } else if self.window_host.clip_state(window_id).is_some() {
                self.request_close_clip(window_id);
            } else {
                self.close_window(window_id);
                if self.window_host.is_empty() {
                    tracing::debug!("all windows are closed");
                }
            }
            return;
        }

        if matches!(event, WindowEvent::RedrawRequested) {
            let redraw = self.window_host.redraw(window_id);
            let changes = self.window_host.take_tool_default_changes(window_id);
            self.apply_tool_default_changes(changes);
            let conversion = self.window_host.take_texture_conversion(window_id);
            match redraw {
                Ok(action) => match action {
                    WindowRedrawAction::Editor(action) => {
                        self.handle_editor_action(window_id, action);
                    }
                    WindowRedrawAction::Prefs(action) => {
                        self.handle_prefs_action(window_id, action);
                    }
                    WindowRedrawAction::HostKeyHandled => {
                        self.close_window(window_id);
                    }
                    WindowRedrawAction::Onboarding(action) => {
                        self.handle_onboarding_action(window_id, action);
                    }
                    WindowRedrawAction::Selection(action) => {
                        self.handle_selection_action(event_loop, window_id, action);
                    }
                    WindowRedrawAction::RecordingPanel(action) => {
                        self.handle_panel_action(event_loop, action);
                    }
                    WindowRedrawAction::Clip(action) => {
                        self.handle_clip_action(event_loop, window_id, action);
                    }
                    WindowRedrawAction::None => {}
                },
                Err(err) => {
                    tracing::warn!(error = %err, window_id = ?window_id, "a window failed to redraw");
                }
            }
            if let Some(conversion) = conversion {
                self.start_texture_conversion(window_id, conversion);
            }
            for conversion in self.window_host.take_layer_texture_conversions(window_id) {
                self.start_layer_texture_conversion(window_id, conversion);
            }
            for conversion in self.window_host.take_layer_thumbnail_conversions(window_id) {
                self.start_layer_thumbnail_conversion(window_id, conversion);
            }
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: AppEvent) {
        match event {
            AppEvent::Menu(MenuAction::CaptureArea) => self.request_capture(CaptureKind::Area),
            AppEvent::Menu(MenuAction::CaptureFullscreen) => {
                self.request_capture(CaptureKind::Fullscreen);
            }
            AppEvent::Menu(MenuAction::RecordArea) => {
                self.request_recording(event_loop, RecordKind::Area);
            }
            AppEvent::Menu(MenuAction::RecordFullscreen) => {
                self.request_recording(event_loop, RecordKind::Fullscreen);
            }
            AppEvent::Menu(MenuAction::StopRecording) => self.stop_recording(event_loop),
            AppEvent::Menu(MenuAction::OpenClipboard) => {
                if self.is_handing_off() {
                    tracing::debug!("the clipboard read is deferred while the app hands off");
                    return;
                }
                self.busy.start_clipboard_read();
                runtime::spawn_clipboard_open(
                    self.clipboard.clone(),
                    self.notifier.clone(),
                    self.proxy.clone(),
                );
            }
            AppEvent::Menu(MenuAction::OpenLastImage) => self.open_last_image(event_loop),
            AppEvent::Menu(MenuAction::CheckForUpdates) => self.handle_update_menu(),
            AppEvent::Menu(MenuAction::Preferences) => self.open_preferences(event_loop),
            AppEvent::Menu(MenuAction::Quit) => {
                self.begin_quit(event_loop);
                event_loop.exit();
            }
            AppEvent::Hotkey(kind) => {
                let consumed = match self.window_host.prefs_state_mut() {
                    Some(state) => state.record_registered_hotkey(kind, &self.config.hotkeys),
                    None => false,
                };
                if consumed {
                    self.window_host.request_prefs_redraw();
                } else if let Some(capture) = kind.capture_kind() {
                    self.request_capture(capture);
                } else if let Some(record) = kind.record_kind() {
                    if matches!(
                        self.recording_state,
                        RecordingState::Recording { .. } | RecordingState::Stopping { .. }
                    ) {
                        self.stop_recording(event_loop);
                    } else {
                        self.request_recording(event_loop, record);
                    }
                }
            }
            AppEvent::ClipboardReadFinished { image } => {
                self.busy.finish_clipboard_read();
                if let Some(image) = image {
                    drop(self.open_editor(event_loop, ImageDocument::new(image)));
                }
                self.maybe_install_update();
            }
            AppEvent::ClipboardPasteFinished {
                window_id,
                instance_id,
                image,
            } => {
                self.busy.finish_clipboard_read();
                if let Some(image) = image
                    && let Err(err) =
                        self.window_host
                            .paste_clipboard_image(window_id, instance_id, image)
                {
                    tracing::warn!(
                        error = %err,
                        window_id = ?window_id,
                        "the pasted image could not be added"
                    );
                }
                self.maybe_install_update();
            }
            AppEvent::CaptureFinished(result) => {
                self.busy.finish_capture();
                match result {
                    CaptureResult::Captured(image) => {
                        let opened = self.open_editor(event_loop, ImageDocument::new(image));
                        if let Ok(window_id) = opened
                            && self.config.copy_on_capture
                        {
                            self.start_document_copy(window_id);
                        }
                    }
                    CaptureResult::Cancelled => {}
                    CaptureResult::PermissionDenied => self.report_denied_capture(),
                    CaptureResult::Failed(message) => {
                        self.notifier.send(runtime::NOTIFICATION_TITLE, &message);
                    }
                }
                self.maybe_install_update();
            }
            AppEvent::RecordingFinished { id, result } => {
                self.recording = None;
                let outcome = match result {
                    Ok(finished) => {
                        tracing::debug!(session = id.0, "a recording settled");
                        self.pending_recording = Some((id, finished.guard));
                        RecordingOutcome::Ready
                    }
                    Err(message) => RecordingOutcome::Failed(message),
                };
                self.handle_recording_event(
                    event_loop,
                    RecordingEvent::WorkerFinished { id, outcome },
                );
                self.pending_recording = None;
            }
            AppEvent::ClipMetadataReady {
                window_id,
                generation,
                info,
            } => {
                self.handle_clip_metadata_ready(window_id, generation, info);
            }
            AppEvent::ClipFrameReady {
                window_id,
                generation,
            } => {
                if clip_reply_is_current(self.window_host.clip_generation(window_id), generation) {
                    self.window_host.request_window_redraw(window_id);
                }
            }
            AppEvent::ClipPlayerFailed {
                window_id,
                generation,
                error,
            } => {
                if clip_reply_is_current(self.window_host.clip_generation(window_id), generation) {
                    self.window_host.set_clip_player_error(window_id, error);
                } else {
                    tracing::debug!(window_id = ?window_id, "a stale player failure was dropped");
                }
            }
            AppEvent::ClipThumbnailsReady {
                window_id,
                generation,
                result,
            } => {
                if let Ok(images) = result
                    && clip_reply_is_current(
                        self.window_host.clip_generation(window_id),
                        generation,
                    )
                {
                    self.window_host.set_clip_thumbnails(window_id, images);
                }
            }
            AppEvent::ClipExportProgress {
                window_id,
                job_id,
                progress,
            } => {
                self.window_host
                    .apply_clip_export_progress(window_id, job_id, progress);
            }
            AppEvent::ClipExportFinished {
                window_id,
                job_id,
                result,
            } => self.handle_clip_export_finished(window_id, job_id, result),
            AppEvent::ClipUploadProgress {
                window_id,
                upload_id,
                sent,
                total,
            } => {
                self.window_host
                    .apply_clip_upload_progress(window_id, upload_id, sent, total);
            }
            AppEvent::ClipSaveFinished {
                window_id,
                generation,
                result,
            } => {
                self.handle_clip_save_finished(window_id, generation, result);
            }
            AppEvent::StatusMessage {
                window_id,
                message,
                is_error,
            } => self.apply_status(window_id, message, is_error),
            AppEvent::CopyFinished { window_id, outcome } => {
                self.busy.finish_copy();
                match outcome {
                    CopyOutcome::Copied => {
                        self.apply_status(window_id, runtime::COPY_NOTICE.to_string(), false);
                    }
                    CopyOutcome::Failed(message) => {
                        self.apply_status(window_id, message, true);
                    }
                    CopyOutcome::Superseded => {
                        tracing::debug!(
                            window_id = ?window_id,
                            "a copy was superseded before it reached the clipboard"
                        );
                    }
                }
                self.maybe_install_update();
            }
            AppEvent::DocumentTextureFinished {
                window_id,
                job_id,
                key,
                color_image,
            } => {
                match self
                    .window_host
                    .apply_document_texture(window_id, job_id, key, color_image)
                {
                    TextureApply::Applied => {}
                    TextureApply::Restarted => {
                        tracing::debug!(
                            window_id = ?window_id,
                            job_id = ?job_id,
                            revision = key.revision,
                            omitted_effect = ?key.omitted_effect,
                            "a converted document texture finished a stale key"
                        );
                    }
                    TextureApply::Dropped => {
                        tracing::debug!(
                            window_id = ?window_id,
                            job_id = ?job_id,
                            revision = key.revision,
                            omitted_effect = ?key.omitted_effect,
                            "a converted document texture was dropped"
                        );
                    }
                }
            }
            AppEvent::LayerTextureFinished {
                window_id,
                layer_id,
                job_id,
                color_image,
            } => {
                if !self
                    .window_host
                    .apply_layer_texture(window_id, layer_id, job_id, color_image)
                {
                    tracing::debug!(
                        window_id = ?window_id,
                        layer_id = ?layer_id,
                        job_id = ?job_id,
                        "a converted layer texture was dropped"
                    );
                }
            }
            AppEvent::LayerThumbnailFinished {
                window_id,
                layer_id,
                job_id,
                color_image,
            } => {
                if !self
                    .window_host
                    .apply_layer_thumbnail(window_id, layer_id, job_id, color_image)
                {
                    tracing::debug!(
                        window_id = ?window_id,
                        layer_id = ?layer_id,
                        job_id = ?job_id,
                        "a converted layer thumbnail was dropped"
                    );
                }
            }
            AppEvent::UploadFinished {
                window_id,
                upload_id,
                target,
                outcome,
            } => {
                let status = upload_status(target, outcome, Instant::now());
                if !self
                    .window_host
                    .set_upload_status(window_id, upload_id, status.clone())
                {
                    report_unapplied_upload(
                        window_id,
                        upload_id,
                        target,
                        &status,
                        self.notifier.as_ref(),
                    );
                }
                self.busy.finish_upload();
                self.maybe_install_update();
            }
            AppEvent::SftpTestFinished { result } => {
                self.busy.finish_sftp_test();
                self.window_host.update_sftp_test_result(result);
                self.maybe_install_update();
            }
            #[cfg(feature = "gdrive")]
            AppEvent::GDriveAuthFinished { result } => self.finish_gdrive_auth(result),
            AppEvent::HostKeyPromptRequested { status, reply } => {
                if self.update.helper_starting || self.relaunch_in_flight {
                    tracing::debug!("a host key prompt was cancelled while the app hands off");
                    drop(reply);
                    return;
                }
                match self
                    .window_host
                    .open_host_key_prompt(event_loop, status, reply)
                {
                    Ok(_) => {
                        self.sync_dock_icon();
                        macos::activate_app();
                    }
                    Err(err) => {
                        tracing::error!(error = %err, "the host key prompt was not created");
                    }
                }
            }
            AppEvent::ConfigUpdated { config } => {
                self.apply_config(*config, ConfigSource::Preferences);
            }
            AppEvent::UpdateInitialized(result) => {
                self.handle_update_initialized(result);
            }
            AppEvent::UpdateCheckDue => {
                self.start_update_check(crate::update_state::CheckOrigin::Automatic)
            }
            AppEvent::UpdateChecked { id, result } => self.handle_update_checked(id, result),
            AppEvent::UpdateReady { id, result } => {
                self.handle_update_ready(id, result);
            }
            AppEvent::UpdateHelperStarted(result) => {
                self.handle_update_helper_started(event_loop, result);
            }
            AppEvent::RelaunchHelperStarted { window_id, result } => {
                self.handle_relaunch_helper_started(event_loop, window_id, result);
            }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.sync_update_ui();
        match self
            .window_host
            .request_due_repaints(std::time::Instant::now())
        {
            Some(deadline) => event_loop.set_control_flow(ControlFlow::WaitUntil(deadline)),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }

    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        self.begin_quit(event_loop);
        self.stop_workers_on_exit();
        self.release_all_reserved_saves();
        self.persist_editor_window_frame();
        self.persist_tool_defaults();
        let pending = self
            .save_queue
            .wait_for_pending(runtime::SAVE_ON_EXIT_TIMEOUT);
        self.delete_known_temp_files();
        if pending > 0 {
            tracing::warn!(
                timeout_seconds = runtime::SAVE_ON_EXIT_TIMEOUT.as_secs(),
                pending_saves = pending,
                "not every save finished before the app exited"
            );
            runtime::report_unfinished_saves(pending, self.notifier.as_ref());
        }
    }
}
