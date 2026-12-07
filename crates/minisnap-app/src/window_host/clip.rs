use std::path::PathBuf;
use std::sync::Arc;

use image::RgbaImage;
use minisnap_core::capture::TempFileGuard;
use minisnap_core::media::{ExportKey, MediaInfo, MediaPlayer, VideoFrame};
use winit::window::{Window, WindowId};

use super::surface::SharedGpu;
use super::upload::upload_keeps_retry;
use super::{WindowContent, WindowHost};
use crate::clip_state::ClipState;
use crate::editor_state::UploadId;

/// Texture format egui-wgpu expects for a user image.
///
/// The sRGB view decodes the BGRA samples the player produced, so the preview
/// has the same contrast as egui's own sRGB textures and the thumbnails.
const CLIP_TEXTURE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8UnormSrgb;

/// Shortest interval between two video frames drawn by the player.
const MIN_VIDEO_FRAME_INTERVAL: std::time::Duration = std::time::Duration::from_millis(8);

/// Video texture of one result window and the extent it holds.
pub(super) struct ClipVideo {
    pub(super) texture: wgpu::Texture,
    pub(super) id: egui::TextureId,
    extent: [u32; 2],
}

/// One complete export kept for a later Save or Upload.
pub(super) struct ClipExport {
    pub(super) key: ExportKey,
    pub(super) guard: Arc<TempFileGuard>,
}

/// Player and metadata attached to one result window.
pub(super) struct ClipPlayback {
    pub(super) player: Box<dyn MediaPlayer>,
    pub(super) info: MediaInfo,
}

/// Playback objects of one result window.
pub(super) struct ClipMedia {
    /// Identity that async replies must match.
    pub(super) generation: u64,
    /// Temporary recording kept alive while the window exists.
    pub(super) _source: Arc<TempFileGuard>,
    pub(super) playback: Option<ClipPlayback>,
    pub(super) thumbnails: Vec<egui::TextureHandle>,
    pub(super) video: Option<ClipVideo>,
    pub(super) export: Option<ClipExport>,
    /// Export of the last failed upload, kept for its Retry.
    pub(super) failed_upload: Option<ClipExport>,
}

/// Deadline of the next video frame a playing result window must draw.
///
/// A paused player has no deadline, so the event loop can wait for input. The
/// interval is clamped so a broken frame rate cannot spin the loop.
pub fn video_deadline(
    playing: bool,
    frame_interval: std::time::Duration,
    now: std::time::Instant,
) -> Option<std::time::Instant> {
    playing.then(|| now + frame_interval.max(MIN_VIDEO_FRAME_INTERVAL))
}

/// Deadline of the next frame of a result window with an optional interval.
///
/// A paused window has no deadline even when its media reports an interval.
pub fn next_video_deadline(
    playing: bool,
    frame_interval: Option<std::time::Duration>,
    now: std::time::Instant,
) -> Option<std::time::Instant> {
    frame_interval.and_then(|interval| video_deadline(playing, interval, now))
}

/// Upload one video frame into the window's texture, recreating it on a size change.
pub(super) fn update_clip_video(
    gpu: &SharedGpu,
    renderer: &mut egui_wgpu::Renderer,
    media: &mut ClipMedia,
    frame: VideoFrame,
) -> egui::TextureId {
    let extent = [frame.width.max(1), frame.height.max(1)];
    let recreate = media
        .video
        .as_ref()
        .is_none_or(|video| video.extent != extent);

    if recreate {
        if let Some(old) = media.video.take() {
            renderer.free_texture(&old.id);
            old.texture.destroy();
        }
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("minisnap-clip-video"),
            size: wgpu::Extent3d {
                width: extent[0],
                height: extent[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: CLIP_TEXTURE_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[CLIP_TEXTURE_FORMAT],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let id = renderer.register_native_texture(&gpu.device, &view, wgpu::FilterMode::Linear);
        media.video = Some(ClipVideo {
            texture,
            id,
            extent,
        });
    }

    let Some(video) = media.video.as_ref() else {
        return egui::TextureId::Managed(0);
    };
    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &video.texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &frame.bgra,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(frame.bytes_per_row() as u32),
            rows_per_image: Some(extent[1]),
        },
        wgpu::Extent3d {
            width: extent[0],
            height: extent[1],
            depth_or_array_layers: 1,
        },
    );
    video.id
}

impl WindowHost {
    /// Attach the player and metadata of an opened recording to its window.
    pub fn attach_clip_player(
        &mut self,
        window_id: WindowId,
        mut player: Box<dyn MediaPlayer>,
        info: MediaInfo,
    ) {
        let Some(managed) = self.windows.get_mut(&window_id) else {
            return;
        };
        let mut trim_end = info.duration;
        if let WindowContent::Clip(state) = &mut managed.content {
            state.set_media_info(info);
            trim_end = state.trim_end();
        }
        player.set_end(trim_end);
        if let Some(media) = managed.clip_media.as_mut() {
            media.playback = Some(ClipPlayback { player, info });
        }
        managed.window.request_redraw();
    }

    /// Pure state of one result window.
    pub fn clip_state(&self, window_id: WindowId) -> Option<&ClipState> {
        match self.windows.get(&window_id).map(|managed| &managed.content) {
            Some(WindowContent::Clip(state)) => Some(state),
            _ => None,
        }
    }

    /// Mutable state of one result window.
    pub fn clip_state_mut(&mut self, window_id: WindowId) -> Option<&mut ClipState> {
        match self
            .windows
            .get_mut(&window_id)
            .map(|managed| &mut managed.content)
        {
            Some(WindowContent::Clip(state)) => Some(state),
            _ => None,
        }
    }

    /// Guarded temporary recording one result window keeps alive.
    pub fn clip_source(&self, window_id: WindowId) -> Option<Arc<TempFileGuard>> {
        self.windows
            .get(&window_id)
            .and_then(|managed| managed.clip_media.as_ref())
            .map(|media| Arc::clone(&media._source))
    }

    /// Every temporary recording and export a result window still holds.
    pub fn clip_temp_paths(&self) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        for managed in self.windows.values() {
            let Some(media) = &managed.clip_media else {
                continue;
            };
            paths.push(media._source.path().to_path_buf());
            for export in [&media.export, &media.failed_upload].into_iter().flatten() {
                paths.push(export.guard.path().to_path_buf());
            }
        }
        paths
    }

    /// Size in physical pixels the player should produce frames at.
    ///
    /// The frame never exceeds the source, so an enlarged window shows the
    /// recording at its own resolution instead of an upscaled copy.
    pub fn clip_preview_pixels(&self, window_id: WindowId, source: [u32; 2]) -> [u32; 2] {
        let monitor = self
            .windows
            .get(&window_id)
            .and_then(|managed| managed.window.current_monitor())
            .map(|monitor| {
                let size = monitor.size();
                [size.width.max(1), size.height.max(1)]
            });
        match monitor {
            Some(monitor) => [source[0].min(monitor[0]), source[1].min(monitor[1])],
            None => source,
        }
    }

    /// Window behind one result window.
    pub fn clip_window(&self, window_id: WindowId) -> Option<Arc<Window>> {
        self.windows
            .get(&window_id)
            .filter(|managed| matches!(&managed.content, WindowContent::Clip(_)))
            .map(|managed| Arc::clone(&managed.window))
    }

    /// Identity async replies for one result window must match.
    pub fn clip_generation(&self, window_id: WindowId) -> Option<u64> {
        self.windows
            .get(&window_id)
            .and_then(|managed| managed.clip_media.as_ref())
            .map(|media| media.generation)
    }

    /// Complete export cached for a later Save or Upload.
    pub fn clip_export(&self, window_id: WindowId) -> Option<(ExportKey, Arc<TempFileGuard>)> {
        self.windows
            .get(&window_id)
            .and_then(|managed| managed.clip_media.as_ref())
            .and_then(|media| media.export.as_ref())
            .map(|export| (export.key, Arc::clone(&export.guard)))
    }

    /// Keep one complete export for a later Save or Upload.
    pub fn store_clip_export(
        &mut self,
        window_id: WindowId,
        key: ExportKey,
        guard: Arc<TempFileGuard>,
    ) {
        if let Some(media) = self
            .windows
            .get_mut(&window_id)
            .and_then(|managed| managed.clip_media.as_mut())
        {
            media.export = Some(ClipExport { key, guard });
        }
    }

    /// Drop a cached export the current range and settings no longer use.
    pub fn clear_clip_export(&mut self, window_id: WindowId) {
        if let Some(media) = self
            .windows
            .get_mut(&window_id)
            .and_then(|managed| managed.clip_media.as_mut())
        {
            media.export = None;
        }
    }

    /// Report that the player could not open one recording.
    pub fn set_clip_player_error(&mut self, window_id: WindowId, message: String) {
        self.update_content(window_id, |content| {
            if let WindowContent::Clip(state) = content {
                state.set_player_error(message);
            }
        });
    }

    /// Remove the visible failure, upload problem, or Saved status from one
    /// result window.
    ///
    /// Dismissing a failed upload also drops the file kept for its Retry.
    pub fn dismiss_clip_status(&mut self, window_id: WindowId) {
        let Some(managed) = self.windows.get_mut(&window_id) else {
            return;
        };
        let WindowContent::Clip(state) = &mut managed.content else {
            return;
        };
        state.dismiss_status();
        let keep_retry = state.upload_status().is_some_and(upload_keeps_retry);
        if !keep_retry && let Some(media) = managed.clip_media.as_mut() {
            media.failed_upload = None;
        }
        managed.window.request_redraw();
    }

    /// Start or pause playback of one result window.
    pub fn toggle_clip_playback(&mut self, window_id: WindowId) {
        let Some(managed) = self.windows.get_mut(&window_id) else {
            return;
        };
        let WindowContent::Clip(state) = &mut managed.content else {
            return;
        };
        state.toggle_play();
        let playing = state.is_playing();
        let playhead = state.playhead();
        let trim_end = state.trim_end();
        if let Some(media) = managed.clip_media.as_mut()
            && let Some(playback) = media.playback.as_mut()
        {
            playback.player.set_end(trim_end);
            if playing {
                playback.player.seek(playhead);
                playback.player.play();
            } else {
                playback.player.pause();
            }
        }
        managed.window.request_redraw();
    }

    /// Move the playhead of one result window and preview that frame.
    pub fn seek_clip(&mut self, window_id: WindowId, time: std::time::Duration) {
        let Some(managed) = self.windows.get_mut(&window_id) else {
            return;
        };
        let WindowContent::Clip(state) = &mut managed.content else {
            return;
        };
        state.seek(time);
        let playhead = state.playhead();
        if let Some(media) = managed.clip_media.as_mut()
            && let Some(playback) = media.playback.as_mut()
        {
            playback.player.seek(playhead);
        }
        managed.window.request_redraw();
    }

    /// Move one trim handle of a result window and preview its frame.
    pub fn trim_clip(
        &mut self,
        window_id: WindowId,
        handle: crate::clip_state::TrimHandle,
        time: std::time::Duration,
    ) {
        let Some(managed) = self.windows.get_mut(&window_id) else {
            return;
        };
        let WindowContent::Clip(state) = &mut managed.content else {
            return;
        };
        let position = state.preview_trim(handle, time);
        let trim_end = state.trim_end();
        if let Some(media) = managed.clip_media.as_mut()
            && let Some(playback) = media.playback.as_mut()
        {
            playback.player.set_end(trim_end);
            playback.player.seek(position);
        }
        managed.window.request_redraw();
    }

    /// Change the container of the next export.
    pub fn set_clip_format(
        &mut self,
        window_id: WindowId,
        format: minisnap_core::config::VideoFormat,
    ) {
        self.update_content(window_id, |content| {
            if let WindowContent::Clip(state) = content {
                state.set_format(format);
            }
        });
    }

    /// Change the quality of the next export.
    pub fn set_clip_quality(
        &mut self,
        window_id: WindowId,
        quality: minisnap_core::config::VideoQuality,
    ) {
        self.update_content(window_id, |content| {
            if let WindowContent::Clip(state) = content {
                state.set_quality(quality);
            }
        });
    }

    /// Apply export progress to the result window that started the job.
    pub fn apply_clip_export_progress(
        &mut self,
        window_id: WindowId,
        job_id: crate::clip_state::ClipJobId,
        progress: f32,
    ) {
        let Some(managed) = self.windows.get_mut(&window_id) else {
            return;
        };
        let WindowContent::Clip(state) = &mut managed.content else {
            return;
        };
        if state.job_progress(job_id, progress) {
            managed.window.request_redraw();
        }
    }

    /// Apply upload progress to the result window that started the upload.
    pub fn apply_clip_upload_progress(
        &mut self,
        window_id: WindowId,
        upload_id: UploadId,
        sent: u64,
        total: u64,
    ) {
        let Some(managed) = self.windows.get_mut(&window_id) else {
            return;
        };
        let WindowContent::Clip(state) = &mut managed.content else {
            return;
        };
        if state.report_upload_progress(upload_id, sent, total) {
            managed.window.request_redraw();
        }
    }

    /// Show the result of a Save in the result window that asked for it.
    ///
    /// Returns `false` when the window is gone.
    pub fn apply_clip_save_result(
        &mut self,
        window_id: WindowId,
        generation: u64,
        result: Result<PathBuf, String>,
    ) -> bool {
        let Some(managed) = self.windows.get_mut(&window_id) else {
            return false;
        };
        if managed
            .clip_media
            .as_ref()
            .is_none_or(|media| media.generation != generation)
        {
            return false;
        }
        let WindowContent::Clip(state) = &mut managed.content else {
            return false;
        };
        match result {
            Ok(path) => state.mark_saved(path),
            Err(message) => state.set_status(message, true),
        }
        managed.window.request_redraw();
        true
    }

    /// Load the thumbnail strip of a result window.
    pub fn set_clip_thumbnails(&mut self, window_id: WindowId, images: Vec<RgbaImage>) {
        let Some(managed) = self.windows.get_mut(&window_id) else {
            return;
        };
        let ctx = managed.egui_ctx.clone();
        let Some(media) = managed.clip_media.as_mut() else {
            return;
        };
        media.thumbnails = images
            .into_iter()
            .enumerate()
            .map(|(index, image)| {
                let size = [image.width() as usize, image.height() as usize];
                let color = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
                ctx.load_texture(
                    format!("minisnap-clip-thumbnail-{index}"),
                    color,
                    egui::TextureOptions::LINEAR,
                )
            })
            .collect();
        managed.window.request_redraw();
    }
}

#[cfg(test)]
#[path = "clip_tests.rs"]
mod tests;
