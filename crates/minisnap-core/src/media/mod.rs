/// Exporting a recording through `avconvert`.
pub mod export;
/// Playback through `AVPlayer`.
pub mod player;
/// Thumbnail strips through `AVAssetImageGenerator`.
pub mod thumbnails;

pub use export::{
    ExportError, ExportKey, VideoExporter, export_args, export_preset, parse_progress,
};
pub use player::{AvMediaPlayer, probe_media};
pub use thumbnails::MacOsThumbnailer;

use std::path::Path;
use std::time::Duration;

/// Bytes per pixel of a BGRA frame.
pub(crate) const BGRA_BYTES_PER_PIXEL: usize = 4;

/// Metadata read from a recording before playback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MediaInfo {
    /// Length of the recording.
    pub duration: Duration,
    /// Video dimensions in pixels, after the preferred transform.
    pub size: [u32; 2],
    /// Frame interval used to pace redraws.
    pub frame_interval: Duration,
}

/// One decoded video frame in BGRA byte order, rows packed without padding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoFrame {
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// `width * height * 4` bytes, row by row, in B, G, R, A order.
    pub bgra: Vec<u8>,
}

impl VideoFrame {
    /// Bytes between the start of one row and the next.
    pub fn bytes_per_row(&self) -> usize {
        self.width as usize * BGRA_BYTES_PER_PIXEL
    }
}

/// Reasons playback or thumbnail generation failed.
#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    #[error("the recording could not be opened: {0}")]
    Open(String),
    #[error("a video frame could not be read: {0}")]
    Frame(String),
    #[error("the thumbnail strip could not be generated: {0}")]
    Thumbnails(String),
}

/// Playback of one recording.
///
/// The methods are called on the main thread: the real player wraps `AVPlayer`,
/// which needs a run loop there. Metadata is read by [`probe_media`] on a
/// worker first, then handed to the player.
pub trait MediaPlayer {
    /// Attach `path` to the player and prepare its output at `preview` size.
    fn open(&mut self, path: &Path, preview: [u32; 2]) -> Result<MediaInfo, MediaError>;
    /// Start playing at the current rate.
    fn play(&mut self);
    /// Pause playback, keeping the current frame.
    fn pause(&mut self);
    /// Seek to `t`, keeping the current frame until a new one arrives.
    fn seek(&mut self, t: Duration);
    /// Stop forward playback at `end`.
    fn set_end(&mut self, end: Duration);
    /// Current playback position.
    fn current_time(&self) -> Duration;
    /// Copy the newest frame, or `None` when no new sample arrived.
    fn next_frame(&mut self) -> Result<Option<VideoFrame>, MediaError>;
}

/// Builds the thumbnail strip of a recording.
pub trait Thumbnailer: Send + Sync {
    /// Return `count` frames spread over the recording, in order.
    fn strip(
        &self,
        path: &Path,
        info: &MediaInfo,
        count: usize,
    ) -> Result<Vec<image::RgbaImage>, MediaError>;
}

#[cfg(test)]
#[path = "media_tests.rs"]
mod tests;
