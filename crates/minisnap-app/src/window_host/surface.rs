use std::sync::Arc;

use minisnap_core::config::{ThemeSetting, UploadDestination};
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::platform::macos::WindowAttributesExtMacOS;
use winit::window::{Theme, Window, WindowAttributes, WindowId};

use super::clip::{next_video_deadline, update_clip_video};
use super::input::{
    PasteKey, has_pending_release, has_stale_canvas_gesture, interrupt_content_gesture,
    is_close_shortcut, queue_editor_paste, queue_recording_command,
    release_command_keys_on_focus_loss, restore_held_events, settle_queue_on_focus_loss,
    split_pointer_reset_frame,
};
use super::texture::{DocumentTextureState, SYNC_TEXTURE_PIXELS, sync_document_texture};
use super::windows::{editor_frame, records_current_frame};
use super::{ManagedWindow, WindowContent, WindowHost};
use crate::clip_state::ClipAction;
use crate::clip_ui::draw_clip_ui;
use crate::document_texture::EditorTextures;
use crate::editor_ui::{EditorAction, configure_egui_fonts, draw_editor_ui};
use crate::icons;
use crate::macos::{self, SurfaceLayer};
use crate::onboarding_ui::{OnboardingAction, draw_onboarding};
use crate::prefs_ui::{PrefsAction, draw_host_key_dialog, draw_prefs_ui};
use crate::recording_panel_ui::{PanelAction, draw_recording_panel};
use crate::selection_ui::{SelectionAction, draw_selection};
use crate::theme;

pub(super) fn create_egui_context(setting: ThemeSetting) -> Result<egui::Context, String> {
    let ctx = egui::Context::default();
    ctx.options_mut(|options| options.zoom_with_keyboard = false);
    configure_egui_fonts(&ctx);
    theme::apply(&ctx, setting);
    icons::install(&ctx)?;
    Ok(ctx)
}

/// Winit theme requested for a Theme setting.
pub(super) fn requested_winit_theme(setting: ThemeSetting) -> Option<Theme> {
    match setting {
        ThemeSetting::System => None,
        ThemeSetting::Light => Some(Theme::Light),
        ThemeSetting::Dark => Some(Theme::Dark),
    }
}

/// Convert a winit theme into the egui theme sent as input.
pub(super) fn to_egui_theme(theme: Theme) -> egui::Theme {
    match theme {
        Theme::Light => egui::Theme::Light,
        Theme::Dark => egui::Theme::Dark,
    }
}

/// Create a window with the transparent title bar shared by the editor and
/// Preferences, then stop AppKit from dragging it on its own.
pub(super) fn create_titlebar_window(
    event_loop: &ActiveEventLoop,
    attributes: WindowAttributes,
) -> Result<Arc<Window>, String> {
    let attributes = attributes
        .with_titlebar_transparent(true)
        .with_title_hidden(true)
        .with_fullsize_content_view(true);
    let window = event_loop
        .create_window(attributes)
        .map_err(|err| err.to_string())?;
    crate::macos::align_traffic_lights(&window);
    if let Err(err) = crate::macos::disable_native_titlebar_drag(&window) {
        tracing::warn!(error = %err, "native title-bar dragging stays enabled");
    }
    Ok(Arc::new(window))
}

/// GPU resources shared by every window.
pub struct SharedGpu {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
}

/// Initialize the GPU device and queue against one surface.
pub fn init_gpu_with_surface(
    instance: wgpu::Instance,
    surface: &wgpu::Surface<'_>,
) -> Result<SharedGpu, String> {
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::default(),
        compatible_surface: Some(surface),
        force_fallback_adapter: false,
    }))
    .ok_or_else(|| "no compatible GPU adapter was found".to_string())?;

    let (device, queue) = pollster::block_on(adapter.request_device(
        &wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits {
                max_texture_dimension_2d: adapter.limits().max_texture_dimension_2d,
                ..wgpu::Limits::default()
            },
            ..wgpu::DeviceDescriptor::default()
        },
        None,
    ))
    .map_err(|err| err.to_string())?;

    Ok(SharedGpu {
        instance,
        adapter,
        device,
        queue,
    })
}

/// Outcome the UI of a window asks the app loop to act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowRedrawAction {
    None,
    Editor(EditorAction),
    Prefs(PrefsAction),
    HostKeyHandled,
    Onboarding(OnboardingAction),
    Selection(SelectionAction),
    RecordingPanel(PanelAction),
    Clip(ClipAction),
}

/// When a window should paint its next frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepaintSchedule {
    Immediate,
    After(std::time::Instant),
    Never,
}

/// Map an egui repaint delay to an absolute deadline.
pub fn schedule_from_repaint_delay(
    now: std::time::Instant,
    delay: std::time::Duration,
) -> RepaintSchedule {
    if delay.is_zero() {
        RepaintSchedule::Immediate
    } else if delay >= std::time::Duration::from_secs(3600) {
        RepaintSchedule::Never
    } else {
        RepaintSchedule::After(now.checked_add(delay).unwrap_or(now))
    }
}

/// Result of forwarding a window event to one managed window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowEventOutcome {
    pub consumed: bool,
    pub close_requested: bool,
}

impl WindowEventOutcome {
    fn ignored() -> Self {
        Self {
            consumed: false,
            close_requested: false,
        }
    }
}

/// egui and surface resources created for one new window.
pub(super) struct EguiWindowResources {
    surface: wgpu::Surface<'static>,
    surface_layer: SurfaceLayer,
    config: wgpu::SurfaceConfiguration,
    egui_state: egui_winit::State,
    egui_ctx: egui::Context,
    renderer: egui_wgpu::Renderer,
}

impl ManagedWindow {
    pub(super) fn new(
        window: Arc<Window>,
        content: WindowContent,
        resources: EguiWindowResources,
    ) -> Self {
        Self {
            surface: resources.surface,
            surface_layer: resources.surface_layer,
            window,
            content,
            config: resources.config,
            egui_state: resources.egui_state,
            egui_ctx: resources.egui_ctx,
            renderer: resources.renderer,
            document_texture: DocumentTextureState::default(),
            clip_media: None,
            next_repaint_at: None,
            next_video_at: None,
            recording_command_keys: Vec::new(),
            needs_pointer_reset: false,
        }
    }
}

/// Whether the viewport commands ask the window to start dragging.
pub fn wants_window_drag(commands: &[egui::ViewportCommand]) -> bool {
    commands
        .iter()
        .any(|command| matches!(command, egui::ViewportCommand::StartDrag))
}

/// Whether the event should schedule a repaint of the window.
pub fn should_request_redraw(event: &WindowEvent, egui_wants_repaint: bool) -> bool {
    !matches!(event, WindowEvent::RedrawRequested) && egui_wants_repaint
}

/// Alpha mode of a transparent surface.
///
/// Prefer premultiplied alpha, accept postmultiplied, and refuse an opaque
/// surface, which would paint the overlay black.
fn transparent_alpha_mode(
    alpha_modes: &[wgpu::CompositeAlphaMode],
) -> Result<wgpu::CompositeAlphaMode, String> {
    if alpha_modes.contains(&wgpu::CompositeAlphaMode::PreMultiplied) {
        Ok(wgpu::CompositeAlphaMode::PreMultiplied)
    } else if alpha_modes.contains(&wgpu::CompositeAlphaMode::PostMultiplied) {
        Ok(wgpu::CompositeAlphaMode::PostMultiplied)
    } else {
        Err("the window surface offers no transparent alpha mode".to_string())
    }
}

/// Release the GPU textures egui finished with this frame.
///
/// The failed surface acquisition path frees them too, so a redraw that drops a
/// composite never leaks it when the surface cannot present.
fn free_textures(renderer: &mut egui_wgpu::Renderer, textures: &[egui::TextureId]) {
    for id in textures {
        renderer.free_texture(id);
    }
}

pub(super) fn draw_content(
    ctx: &egui::Context,
    content: &mut WindowContent,
    textures: &EditorTextures,
    scale_factor: f32,
    destination: UploadDestination,
    clip_frame: Option<egui::TextureId>,
    thumbnails: &[egui::TextureId],
) -> WindowRedrawAction {
    match content {
        WindowContent::Editor(state) => {
            match draw_editor_ui(ctx, state, textures, scale_factor, destination) {
                EditorAction::None => WindowRedrawAction::None,
                action => WindowRedrawAction::Editor(action),
            }
        }
        WindowContent::Preferences(state) => match draw_prefs_ui(ctx, state) {
            PrefsAction::None => WindowRedrawAction::None,
            action => WindowRedrawAction::Prefs(action),
        },
        WindowContent::HostKeyPrompt(state) => match draw_host_key_dialog(ctx, state) {
            Some(decision) => {
                state.respond(decision);
                WindowRedrawAction::HostKeyHandled
            }
            None => WindowRedrawAction::None,
        },
        WindowContent::Onboarding(state) => match draw_onboarding(ctx, state) {
            Some(action) => WindowRedrawAction::Onboarding(action),
            None => WindowRedrawAction::None,
        },
        WindowContent::Selection(state) => match draw_selection(ctx, state) {
            SelectionAction::Selected(rect) => {
                WindowRedrawAction::Selection(SelectionAction::Selected(rect))
            }
            SelectionAction::Cancel => WindowRedrawAction::Selection(SelectionAction::Cancel),
            SelectionAction::None => WindowRedrawAction::None,
        },
        WindowContent::RecordingPanel(state) => match draw_recording_panel(ctx, state) {
            Some(action) => WindowRedrawAction::RecordingPanel(action),
            None => WindowRedrawAction::None,
        },
        WindowContent::Clip(state) => {
            let action = draw_clip_ui(ctx, state, clip_frame, thumbnails);
            match action {
                ClipAction::None => WindowRedrawAction::None,
                action => WindowRedrawAction::Clip(action),
            }
        }
    }
}

impl WindowHost {
    /// Window behind one open window, whatever it shows.
    pub fn window_for(&self, window_id: WindowId) -> Option<Arc<Window>> {
        self.windows
            .get(&window_id)
            .map(|managed| Arc::clone(&managed.window))
    }

    pub(super) fn open_egui_window(
        &mut self,
        event_loop: &ActiveEventLoop,
        window: &Window,
        transparent: bool,
    ) -> Result<EguiWindowResources, String> {
        let instance = match &self.gpu {
            Some(gpu) => gpu.instance.clone(),
            None => wgpu::Instance::new(&wgpu::InstanceDescriptor::default()),
        };
        let (surface_layer, surface) = macos::create_window_surface(&instance, window)?;

        if self.gpu.is_none() {
            self.gpu = Some(init_gpu_with_surface(instance, &surface)?);
        }
        let gpu = self
            .gpu
            .as_ref()
            .ok_or_else(|| "the GPU device is not initialized".to_string())?;

        let capabilities = surface.get_capabilities(&gpu.adapter);
        let format = egui_wgpu::preferred_framebuffer_format(&capabilities.formats)
            .map_err(|err| err.to_string())?;
        let physical = window.inner_size();
        let mut config = surface
            .get_default_config(&gpu.adapter, physical.width.max(1), physical.height.max(1))
            .ok_or_else(|| "the window surface is not supported by the adapter".to_string())?;
        config.format = format;
        if transparent {
            config.alpha_mode = transparent_alpha_mode(&capabilities.alpha_modes)?;
        }
        surface.configure(&gpu.device, &config);

        window.set_theme(requested_winit_theme(self.theme));
        let egui_ctx = create_egui_context(self.theme)?;
        let egui_state = egui_winit::State::new(
            egui_ctx.clone(),
            egui::ViewportId::ROOT,
            event_loop,
            Some(window.scale_factor() as f32),
            window.theme(),
            Some(gpu.device.limits().max_texture_dimension_2d as usize),
        );
        let renderer = egui_wgpu::Renderer::new(&gpu.device, format, None, 1, false);

        Ok(EguiWindowResources {
            surface,
            surface_layer,
            config,
            egui_state,
            egui_ctx,
            renderer,
        })
    }

    /// Forward a winit window event into the matching window.
    pub fn handle_window_event(
        &mut self,
        window_id: WindowId,
        event: &WindowEvent,
    ) -> WindowEventOutcome {
        let Some(gpu) = self.gpu.as_ref() else {
            return WindowEventOutcome::ignored();
        };
        let Some(managed) = self.windows.get_mut(&window_id) else {
            return WindowEventOutcome::ignored();
        };

        match event {
            WindowEvent::Resized(size) => {
                if size.width == 0 || size.height == 0 {
                    return WindowEventOutcome::ignored();
                }
                managed.config.width = size.width;
                managed.config.height = size.height;
                managed.surface.configure(&gpu.device, &managed.config);
                managed.window.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                managed.surface_layer.set_contents_scale(*scale_factor);
                let size = managed.window.inner_size();
                if size.width > 0 && size.height > 0 {
                    managed.config.width = size.width;
                    managed.config.height = size.height;
                    managed.surface.configure(&gpu.device, &managed.config);
                }
                managed.window.request_redraw();
            }
            WindowEvent::Occluded(true) => {
                if let WindowContent::Clip(state) = &mut managed.content {
                    state.pause();
                    if let Some(media) = managed.clip_media.as_mut()
                        && let Some(playback) = media.playback.as_mut()
                    {
                        playback.player.pause();
                    }
                    managed.window.request_redraw();
                }
            }
            WindowEvent::CloseRequested => {
                return WindowEventOutcome {
                    consumed: true,
                    close_requested: true,
                };
            }
            WindowEvent::Focused(false) => {
                release_command_keys_on_focus_loss(
                    &mut managed.content,
                    managed.egui_state.egui_input_mut(),
                    &mut managed.recording_command_keys,
                );
                let interrupt = settle_queue_on_focus_loss(
                    &mut managed.egui_state.egui_input_mut().events,
                    &managed.content,
                );
                if interrupt {
                    interrupt_content_gesture(
                        &mut managed.content,
                        &managed.egui_ctx,
                        &mut managed.needs_pointer_reset,
                    );
                }
                managed.window.request_redraw();
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } if has_stale_canvas_gesture(&managed.content)
                && !has_pending_release(
                    &managed.egui_state.egui_input().events,
                    &managed.content,
                ) =>
            {
                // The host sees the press before egui does, so this clears the
                // lost gesture before egui builds the drag snapshot for it.
                interrupt_content_gesture(
                    &mut managed.content,
                    &managed.egui_ctx,
                    &mut managed.needs_pointer_reset,
                );
            }
            _ => {}
        }

        if matches!(event, WindowEvent::Resized(_) | WindowEvent::Moved(_))
            && matches!(&managed.content, WindowContent::Editor(_))
            && records_current_frame(managed.window.as_ref())
            && let Some(frame) = editor_frame(managed.window.as_ref())
        {
            self.editor_window = Some(frame);
        }

        if matches!(
            event,
            WindowEvent::Resized(_)
                | WindowEvent::ScaleFactorChanged { .. }
                | WindowEvent::ThemeChanged(_)
                | WindowEvent::Focused(_)
        ) && matches!(
            &managed.content,
            WindowContent::Editor(_)
                | WindowContent::Preferences(_)
                | WindowContent::Onboarding(_)
                | WindowContent::Clip(_)
        ) {
            crate::macos::align_traffic_lights(managed.window.as_ref());
        }

        if let WindowEvent::KeyboardInput {
            event: key_event,
            is_synthetic: false,
            ..
        } = event
        {
            let modifiers = managed.egui_state.egui_input().modifiers;
            if queue_editor_paste(
                &managed.content,
                &managed.egui_ctx,
                PasteKey {
                    logical: &key_event.logical_key,
                    physical: key_event.physical_key,
                    state: key_event.state,
                    repeat: key_event.repeat,
                    modifiers,
                },
                managed.egui_state.egui_input_mut(),
            ) {
                managed.window.request_redraw();
                return WindowEventOutcome {
                    consumed: true,
                    close_requested: false,
                };
            }
            let consumed = queue_recording_command(
                &managed.content,
                managed.egui_state.egui_input_mut(),
                key_event.physical_key,
                key_event.state,
                key_event.repeat,
                &mut managed.recording_command_keys,
            );
            if consumed {
                managed.window.request_redraw();
                return WindowEventOutcome {
                    consumed: true,
                    close_requested: false,
                };
            }
            if is_close_shortcut(
                &managed.content,
                &key_event.logical_key,
                key_event.physical_key,
                key_event.state,
                key_event.repeat,
                managed.egui_state.egui_input().modifiers,
            ) {
                return WindowEventOutcome {
                    consumed: true,
                    close_requested: true,
                };
            }
        }

        let response = managed.egui_state.on_window_event(&managed.window, event);
        if should_request_redraw(event, response.repaint) {
            managed.window.request_redraw();
        }

        WindowEventOutcome {
            consumed: response.consumed,
            close_requested: false,
        }
    }

    /// Draw one frame and report the action the window asked for.
    ///
    /// The document texture is synced before and after the content draws, so a
    /// commit that grows the image still paints with a texture of the new size.
    /// A texture conversion the frame needs is stored in the window so the app
    /// loop can start it even when the frame later fails to present.
    pub fn redraw(&mut self, window_id: WindowId) -> Result<WindowRedrawAction, String> {
        let Some(gpu) = self.gpu.as_ref() else {
            return Err("the GPU device is not initialized".to_string());
        };
        let upload_destination = self.upload_destination;
        let Some(managed) = self.windows.get_mut(&window_id) else {
            return Err("the window no longer exists".to_string());
        };

        let egui_ctx = managed.egui_ctx.clone();
        let scale_factor = managed.window.scale_factor() as f32;
        let mut raw_input = managed.egui_state.take_egui_input(&managed.window);
        let held_events = if std::mem::take(&mut managed.needs_pointer_reset) {
            Some(split_pointer_reset_frame(&mut raw_input.events))
        } else {
            None
        };

        let now = std::time::Instant::now();
        let mut clip_frame = None;
        if let Some(media) = managed.clip_media.as_mut()
            && let WindowContent::Clip(state) = &mut managed.content
        {
            if state.is_playing()
                && let Some(playback) = media.playback.as_ref()
            {
                state.tick(playback.player.current_time());
            }
            if !state.is_playing()
                && let Some(playback) = media.playback.as_mut()
            {
                playback.player.pause();
            }

            if let Some(playback) = media.playback.as_mut() {
                match playback.player.next_frame() {
                    Ok(Some(frame)) => {
                        clip_frame =
                            Some(update_clip_video(gpu, &mut managed.renderer, media, frame));
                    }
                    Ok(None) => clip_frame = media.video.as_ref().map(|video| video.id),
                    Err(err) => {
                        tracing::warn!(error = %err, "a video frame could not be read");
                        state.set_player_error(err.to_string());
                        clip_frame = media.video.as_ref().map(|video| video.id);
                    }
                }
            } else {
                clip_frame = media.video.as_ref().map(|video| video.id);
            }
        }
        let thumbnails: Vec<egui::TextureId> = managed
            .clip_media
            .as_ref()
            .map(|media| media.thumbnails.iter().map(|handle| handle.id()).collect())
            .unwrap_or_default();

        let ManagedWindow {
            content,
            document_texture,
            ..
        } = managed;

        let mut action = WindowRedrawAction::None;
        let mut sync_budget = SYNC_TEXTURE_PIXELS;
        let full_output = egui_ctx.run(raw_input, |ctx| {
            let textures = match &mut *content {
                WindowContent::Editor(state) => {
                    sync_document_texture(ctx, state, document_texture, &mut sync_budget)
                }
                // Preferences, the host key prompt, and onboarding draw no
                // document; their branches never sample the texture ids.
                WindowContent::Preferences(_)
                | WindowContent::HostKeyPrompt(_)
                | WindowContent::Onboarding(_)
                | WindowContent::Selection(_)
                | WindowContent::RecordingPanel(_)
                | WindowContent::Clip(_) => {
                    EditorTextures::placeholder(egui::TextureId::Managed(0))
                }
            };
            action = draw_content(
                ctx,
                content,
                &textures,
                scale_factor,
                upload_destination,
                clip_frame,
                &thumbnails,
            );
            if let WindowContent::Editor(state) = &mut *content {
                let after = sync_document_texture(ctx, state, document_texture, &mut sync_budget);
                if after != textures {
                    // An edit during the frame changes the textures the window
                    // paints next, so the frame has to draw again.
                    ctx.request_repaint();
                }
            }
        });

        let conversion = match &*content {
            WindowContent::Editor(state) => {
                let max_side = egui_ctx.input(|input| input.max_texture_side as u32);
                document_texture.conversion(state, max_side)
            }
            WindowContent::Preferences(_)
            | WindowContent::HostKeyPrompt(_)
            | WindowContent::Onboarding(_)
            | WindowContent::Selection(_)
            | WindowContent::RecordingPanel(_)
            | WindowContent::Clip(_) => None,
        };
        document_texture.requested = conversion;

        let playing = matches!(&*content, WindowContent::Clip(state) if state.is_playing());
        let frame_interval = managed
            .clip_media
            .as_ref()
            .and_then(|media| media.playback.as_ref())
            .map(|playback| playback.info.frame_interval);
        managed.next_video_at = next_video_deadline(playing, frame_interval, now);

        // The reset frame cleared egui's click target. Everything queued with it
        // belongs to the next frame, which starts with no stale pointer owner.
        if let Some(held) = held_events {
            let queued = &mut managed.egui_state.egui_input_mut().events;
            if restore_held_events(queued, held) {
                managed.window.request_redraw();
            }
        }

        if let Some(viewport) = full_output.viewport_output.get(&egui::ViewportId::ROOT)
            && wants_window_drag(&viewport.commands)
            && let Err(err) = managed.window.drag_window()
        {
            tracing::warn!(error = %err, "the window could not start a drag");
        }

        managed
            .egui_state
            .handle_platform_output(&managed.window, full_output.platform_output);
        let paint_jobs = egui_ctx.tessellate(full_output.shapes, full_output.pixels_per_point);
        let screen_descriptor = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [managed.config.width, managed.config.height],
            pixels_per_point: full_output.pixels_per_point,
        };

        for (id, image_delta) in &full_output.textures_delta.set {
            managed
                .renderer
                .update_texture(&gpu.device, &gpu.queue, *id, image_delta);
        }

        let frame = match managed.surface.get_current_texture() {
            Ok(frame) => frame,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                managed.surface.configure(&gpu.device, &managed.config);
                match managed.surface.get_current_texture() {
                    Ok(frame) => frame,
                    Err(err) => {
                        free_textures(&mut managed.renderer, &full_output.textures_delta.free);
                        return Err(err.to_string());
                    }
                }
            }
            Err(err) => {
                free_textures(&mut managed.renderer, &full_output.textures_delta.free);
                return Err(err.to_string());
            }
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("minisnap-window"),
            });
        let background = theme::tokens(&egui_ctx).bg;
        let (clear_rgb, clear_alpha) = if matches!(
            &managed.content,
            WindowContent::Selection(_) | WindowContent::RecordingPanel(_)
        ) {
            ([0.0_f64; 3], 0.0)
        } else {
            (
                [
                    f64::from(background.r()) / 255.0,
                    f64::from(background.g()) / 255.0,
                    f64::from(background.b()) / 255.0,
                ],
                1.0,
            )
        };

        let user_buffers = managed.renderer.update_buffers(
            &gpu.device,
            &gpu.queue,
            &mut encoder,
            &paint_jobs,
            &screen_descriptor,
        );

        {
            let render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("minisnap-window"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: clear_rgb[0],
                            g: clear_rgb[1],
                            b: clear_rgb[2],
                            a: clear_alpha,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            managed.renderer.render(
                &mut render_pass.forget_lifetime(),
                &paint_jobs,
                &screen_descriptor,
            );
        }

        gpu.queue.submit(
            user_buffers
                .into_iter()
                .chain(std::iter::once(encoder.finish())),
        );
        frame.present();

        free_textures(&mut managed.renderer, &full_output.textures_delta.free);

        match full_output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|viewport| viewport.repaint_delay)
        {
            Some(delay) => match schedule_from_repaint_delay(std::time::Instant::now(), delay) {
                RepaintSchedule::Immediate => {
                    managed.next_repaint_at = None;
                    managed.window.request_redraw();
                }
                RepaintSchedule::After(at) => managed.next_repaint_at = Some(at),
                RepaintSchedule::Never => managed.next_repaint_at = None,
            },
            None => managed.next_repaint_at = None,
        }

        Ok(action)
    }
}

#[cfg(test)]
#[path = "surface_tests.rs"]
mod tests;
