use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use objc2::define_class;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, DefinedClass, MainThreadMarker};
use objc2_av_foundation::{
    AVAssetTrack, AVMediaTypeVideo, AVPlayer, AVPlayerItem, AVPlayerItemOutput,
    AVPlayerItemOutputPullDelegate, AVPlayerItemVideoOutput, AVURLAsset,
};
use objc2_core_foundation::{CGAffineTransform, CGSize};
use objc2_core_media::{CMTime, CMTimeFlags, kCMTimeZero};
use objc2_core_video::{
    CVGetCurrentHostTime, CVGetHostClockFrequency, CVPixelBuffer, CVPixelBufferGetBaseAddress,
    CVPixelBufferGetBytesPerRow, CVPixelBufferGetHeight, CVPixelBufferGetPixelFormatType,
    CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags,
    CVPixelBufferUnlockBaseAddress, kCVPixelBufferHeightKey, kCVPixelBufferPixelFormatTypeKey,
    kCVPixelBufferWidthKey, kCVPixelFormatType_32BGRA, kCVReturnSuccess,
};
use objc2_foundation::{NSDictionary, NSNumber, NSString, NSURL};

use crate::media::{BGRA_BYTES_PER_PIXEL, MediaError, MediaInfo, MediaPlayer, VideoFrame};

/// Timescale given to every `CMTime` built from a `Duration`.
const TIME_SCALE: i32 = 600;
/// Frame interval used when a track reports no usable rate.
const DEFAULT_FRAME_INTERVAL: Duration = Duration::from_millis(33);
/// Seconds of lead time asked of the output delegate before media is ready.
const NOTIFICATION_ADVANCE_INTERVAL: f64 = 0.05;
/// Smallest |a| or |d| of a preferred transform that keeps the axes.
const QUARTER_TURN_AXIS_THRESHOLD: f64 = 0.5;
/// Smallest nominal frame rate accepted as a frame interval.
const MIN_NOMINAL_FRAME_RATE: f32 = 0.5;

/// Read the metadata needed before playback, off the main thread.
pub fn probe_media(path: &Path) -> Result<MediaInfo, MediaError> {
    let url = file_url(path)?;
    // SAFETY: the URL comes from a path we own, and a local asset is safe to
    // inspect from a worker thread. The returned values are all owned.
    let asset = unsafe { AVURLAsset::URLAssetWithURL_options(&url, None) };
    // SAFETY: reading the duration of a local asset is supported off the main
    // thread. A non-finite or non-positive value is rejected below.
    let seconds = unsafe { asset.duration().seconds() };
    if !seconds.is_finite() || seconds <= 0.0 {
        return Err(MediaError::Open(
            "the recording has no usable duration".to_string(),
        ));
    }

    // SAFETY: the asset lives for the whole function, and the returned array
    // and tracks are retained values.
    let tracks = unsafe { asset.tracks() };
    let track = tracks
        .to_vec()
        .into_iter()
        .find(|track| is_video_track(track))
        .ok_or_else(|| MediaError::Open("the recording has no video track".to_string()))?;

    // SAFETY: the track is a live video track owned by the asset, and both
    // values are plain geometry data.
    let natural = unsafe { track.naturalSize() };
    let transform = unsafe { track.preferredTransform() };
    // SAFETY: both properties are plain values. A zero or unknown frame rate is
    // replaced with the named fallback.
    let nominal_rate = unsafe { track.nominalFrameRate() };
    let minimum = unsafe { track.minFrameDuration() };

    Ok(MediaInfo {
        duration: Duration::from_secs_f64(seconds),
        size: effective_size(natural, transform),
        frame_interval: frame_interval(nominal_rate, minimum),
    })
}

/// Build the URL of a local recording.
pub(crate) fn file_url(path: &Path) -> Result<Retained<NSURL>, MediaError> {
    let path = path
        .to_str()
        .ok_or_else(|| MediaError::Open("the recording path is not valid UTF-8".to_string()))?;
    Ok(NSURL::fileURLWithPath(&NSString::from_str(path)))
}

/// Build a `CMTime` from a non-negative duration.
pub(crate) fn cm_time(duration: Duration) -> CMTime {
    // SAFETY: the seconds are finite and the timescale is positive.
    unsafe { CMTime::with_seconds(duration.as_secs_f64(), TIME_SCALE) }
}

/// The zero time constant.
pub(crate) fn zero_time() -> CMTime {
    // SAFETY: `kCMTimeZero` is a static constant time value.
    unsafe { kCMTimeZero }
}

fn is_video_track(track: &AVAssetTrack) -> bool {
    // SAFETY: the track is live, and the media type is an owned string constant.
    let media_type = unsafe { track.mediaType() };
    // SAFETY: `AVMediaTypeVideo` is a static Foundation string.
    unsafe { AVMediaTypeVideo }.is_some_and(|video| media_type.isEqualToString(video))
}

/// Dimensions after applying the track's preferred transform.
fn effective_size(natural: CGSize, transform: CGAffineTransform) -> [u32; 2] {
    let width = natural.width.abs();
    let height = natural.height.abs();
    let swaps_axes = transform.a.abs() < QUARTER_TURN_AXIS_THRESHOLD
        && transform.d.abs() < QUARTER_TURN_AXIS_THRESHOLD;
    let (width, height) = if swaps_axes {
        (height, width)
    } else {
        (width, height)
    };
    [
        width.round().max(1.0) as u32,
        height.round().max(1.0) as u32,
    ]
}

/// Pick the frame interval from the track, or the named fallback.
fn frame_interval(nominal_rate: f32, minimum: CMTime) -> Duration {
    if let Some(seconds) = valid_time_seconds(minimum) {
        return Duration::from_secs_f64(seconds);
    }
    if nominal_rate.is_finite() && nominal_rate > MIN_NOMINAL_FRAME_RATE {
        return Duration::from_secs_f64(1.0 / f64::from(nominal_rate));
    }
    DEFAULT_FRAME_INTERVAL
}

/// Seconds of a valid, positive `CMTime`.
fn valid_time_seconds(time: CMTime) -> Option<f64> {
    if !time.flags.contains(CMTimeFlags::Valid) || time.timescale <= 0 {
        return None;
    }
    // SAFETY: the time is valid with a positive timescale.
    let seconds = unsafe { time.seconds() };
    (seconds.is_finite() && seconds > 0.0).then_some(seconds)
}

/// Fit the source into the preview box, keeping its aspect and never enlarging.
fn preview_size(source: [u32; 2], preview: [u32; 2]) -> [u32; 2] {
    if preview[0] == 0 || preview[1] == 0 {
        return source;
    }
    let scale = (f64::from(preview[0]) / f64::from(source[0]))
        .min(f64::from(preview[1]) / f64::from(source[1]));
    if scale >= 1.0 {
        return source;
    }
    [
        (f64::from(source[0]) * scale).round().max(1.0) as u32,
        (f64::from(source[1]) * scale).round().max(1.0) as u32,
    ]
}

/// Delegate that wakes the window once new video output is available.
struct OutputPullDelegateIvars {
    wake: Arc<dyn Fn() + Send + Sync>,
}

define_class!(
    // SAFETY: the class has no superclass beyond NSObject, and its only storage
    // is a thread-safe wake callback.
    #[unsafe(super(NSObject))]
    #[name = "MinisnapOutputPullDelegate"]
    #[ivars = OutputPullDelegateIvars]
    struct OutputPullDelegate;

    /// SAFETY: NSObject, the superclass, already conforms to NSObjectProtocol.
    unsafe impl NSObjectProtocol for OutputPullDelegate {}

    // SAFETY: both selectors are the optional methods of the pull delegate
    // protocol. The callback only invokes thread-safe captured data and never
    // touches a player or a window.
    unsafe impl AVPlayerItemOutputPullDelegate for OutputPullDelegate {
        #[unsafe(method(outputMediaDataWillChange:))]
        fn output_media_data_will_change(&self, _sender: &AVPlayerItemOutput) {
            (self.ivars().wake)();
        }

        #[unsafe(method(outputSequenceWasFlushed:))]
        fn output_sequence_was_flushed(&self, _output: &AVPlayerItemOutput) {
            (self.ivars().wake)();
        }
    }
);

impl OutputPullDelegate {
    fn new(wake: Arc<dyn Fn() + Send + Sync>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(OutputPullDelegateIvars { wake });
        // SAFETY: `init` is the matching initializer for a freshly allocated
        // class, and the ivars are already installed.
        unsafe { msg_send![super(this), init] }
    }
}

/// Player over `AVPlayer` and `AVPlayerItemVideoOutput`.
///
/// Metadata comes from [`probe_media`]; the player attaches the movie on the
/// main thread and pulls frames during the window's redraw.
pub struct AvMediaPlayer {
    info: MediaInfo,
    wake: Arc<dyn Fn() + Send + Sync>,
    player: Option<Retained<AVPlayer>>,
    item: Option<Retained<AVPlayerItem>>,
    output: Option<Retained<AVPlayerItemVideoOutput>>,
    delegate: Option<Retained<OutputPullDelegate>>,
}

impl AvMediaPlayer {
    /// Build a player for a recording whose metadata was probed first.
    pub fn new(info: MediaInfo, wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            info,
            wake: Arc::new(wake),
            player: None,
            item: None,
            output: None,
            delegate: None,
        }
    }
}

impl MediaPlayer for AvMediaPlayer {
    fn open(&mut self, path: &Path, preview: [u32; 2]) -> Result<MediaInfo, MediaError> {
        let mtm = MainThreadMarker::new().ok_or_else(|| {
            MediaError::Open("the player must be opened on the main thread".to_string())
        })?;
        let url = file_url(path)?;
        let attributes = pixel_buffer_attributes(preview_size(self.info.size, preview));

        // SAFETY: a local URL is inspected on the main thread here, and every
        // created object is retained by this player. The item gets a fresh
        // output, and the item replaces any previous one on the same player.
        let asset = unsafe { AVURLAsset::URLAssetWithURL_options(&url, None) };
        let item = unsafe { AVPlayerItem::playerItemWithAsset(&asset, mtm) };
        let output = unsafe {
            AVPlayerItemVideoOutput::initWithPixelBufferAttributes(
                AVPlayerItemVideoOutput::alloc(),
                Some(&attributes),
            )
        };
        // SAFETY: the output is fresh and belongs to no item yet, and the item
        // outlives it through this player.
        unsafe { item.addOutput(&output) };

        let player = match &self.player {
            Some(player) => {
                // SAFETY: the item is a fresh object that belongs to no other
                // player, and the player is live.
                unsafe { player.replaceCurrentItemWithPlayerItem(Some(&item)) };
                player.clone()
            }
            // SAFETY: a fresh item is attached on the main thread, which the
            // constructor requires.
            None => unsafe { AVPlayer::playerWithPlayerItem(Some(&item), mtm) },
        };

        let delegate = OutputPullDelegate::new(Arc::clone(&self.wake));
        // SAFETY: the delegate is retained by this player for as long as the
        // output lives, and the main queue exists for the whole process.
        unsafe {
            output.setDelegate_queue(
                Some(ProtocolObject::from_ref(&*delegate)),
                Some(dispatch2::DispatchQueue::main()),
            );
            output.requestNotificationOfMediaDataChangeWithAdvanceInterval(
                NOTIFICATION_ADVANCE_INTERVAL,
            );
        }

        // Preroll from the start: the first completion wakes the window once a
        // frame is ready, which is what the result window waits for.
        seek_player(&player, &self.wake, zero_time());

        self.player = Some(player);
        self.item = Some(item);
        self.output = Some(output);
        self.delegate = Some(delegate);
        Ok(self.info)
    }

    fn play(&mut self) {
        if let Some(player) = &self.player {
            // SAFETY: the player is live and this runs on the main thread.
            unsafe { player.play() };
        }
    }

    fn pause(&mut self) {
        if let Some(player) = &self.player {
            // SAFETY: the player is live and this runs on the main thread.
            unsafe { player.pause() };
        }
    }

    fn seek(&mut self, t: Duration) {
        let Some(player) = &self.player else {
            return;
        };
        seek_player(player, &self.wake, cm_time(t.min(self.info.duration)));
        if let Some(output) = &self.output {
            // SAFETY: the output is live, and the interval is a small positive
            // wall-clock value.
            unsafe {
                output.requestNotificationOfMediaDataChangeWithAdvanceInterval(
                    NOTIFICATION_ADVANCE_INTERVAL,
                );
            }
        }
    }

    fn set_end(&mut self, end: Duration) {
        let end = end.min(self.info.duration);
        if let Some(item) = &self.item {
            // SAFETY: the item is live, and the end time is finite with a
            // positive timescale.
            unsafe { item.setForwardPlaybackEndTime(cm_time(end)) };
        }
    }

    fn current_time(&self) -> Duration {
        let Some(player) = &self.player else {
            return Duration::ZERO;
        };
        // SAFETY: the player is live and returns a plain time value.
        let seconds = unsafe { player.currentTime().seconds() };
        if seconds.is_finite() && seconds > 0.0 {
            Duration::from_secs_f64(seconds)
        } else {
            Duration::ZERO
        }
    }

    fn next_frame(&mut self) -> Result<Option<VideoFrame>, MediaError> {
        let (Some(output), Some(_player)) = (&self.output, &self.player) else {
            return Ok(None);
        };

        if let Some(item) = &self.item {
            // SAFETY: the item is live; a failed item reports a retained error.
            if let Some(error) = unsafe { item.error() } {
                return Err(MediaError::Frame(format!(
                    "the recording could not be played: {}",
                    error.localizedDescription()
                )));
            }
        }

        let host_seconds = CVGetCurrentHostTime() as f64 / CVGetHostClockFrequency();
        // SAFETY: the output is live, and host seconds are finite.
        let item_time = unsafe { output.itemTimeForHostTime(host_seconds) };
        // SAFETY: the output is live and the time came from its own conversion.
        if !unsafe { output.hasNewPixelBufferForItemTime(item_time) } {
            return Ok(None);
        }

        let mut display_time = zero_time();
        // SAFETY: the out pointer is valid for the duration of the call, and a
        // null buffer is treated as no new frame.
        let buffer = unsafe {
            output.copyPixelBufferForItemTime_itemTimeForDisplay(item_time, &mut display_time)
        };
        let Some(buffer) = buffer else {
            return Ok(None);
        };
        frame_from_pixel_buffer(&buffer)
    }
}

/// Seek the player and wake the window when the seek actually lands.
fn seek_player(player: &AVPlayer, wake: &Arc<dyn Fn() + Send + Sync>, target: CMTime) {
    let wake = Arc::clone(wake);
    // The player copies the handler. A superseded seek reports `false` and must
    // not wake the window; only the seek that landed does.
    let completion: block2::RcBlock<dyn Fn(objc2::runtime::Bool)> =
        block2::RcBlock::new(move |finished: objc2::runtime::Bool| {
            if finished.as_bool() {
                wake();
            }
        });
    // SAFETY: the player is live, the time is finite with a positive timescale,
    // zero tolerances place the frame exactly at the target, and the copied
    // block only calls a thread-safe callback.
    unsafe {
        player.seekToTime_toleranceBefore_toleranceAfter_completionHandler(
            target,
            zero_time(),
            zero_time(),
            &completion,
        );
    }
}

impl Drop for AvMediaPlayer {
    fn drop(&mut self) {
        if let Some(output) = &self.output {
            // SAFETY: the output is live, and clearing its delegate before the
            // player and items go away stops any late wake callback.
            unsafe { output.setDelegate_queue(None, None) };
        }
        self.delegate = None;
        self.output = None;
        self.item = None;
        self.player = None;
    }
}

/// Build the pixel-buffer attributes that ask for BGRA at the preview size.
fn pixel_buffer_attributes(size: [u32; 2]) -> Retained<NSDictionary<NSString, AnyObject>> {
    // SAFETY: the three keys are static CoreVideo strings.
    let (format_key, width_key, height_key) = unsafe {
        (
            kCVPixelBufferPixelFormatTypeKey,
            kCVPixelBufferWidthKey,
            kCVPixelBufferHeightKey,
        )
    };
    let format_key = NSString::from_str(&format_key.to_string());
    let width_key = NSString::from_str(&width_key.to_string());
    let height_key = NSString::from_str(&height_key.to_string());

    let format_value: Retained<AnyObject> =
        NSNumber::numberWithUnsignedInt(kCVPixelFormatType_32BGRA).into();
    let width_value: Retained<AnyObject> = NSNumber::numberWithUnsignedInt(size[0]).into();
    let height_value: Retained<AnyObject> = NSNumber::numberWithUnsignedInt(size[1]).into();

    let keys: [&NSString; 3] = [&format_key, &width_key, &height_key];
    let values = [format_value, width_value, height_value];
    NSDictionary::from_retained_objects(&keys, &values)
}

/// Copy a BGRA pixel buffer into a packed frame.
fn frame_from_pixel_buffer(buffer: &CVPixelBuffer) -> Result<Option<VideoFrame>, MediaError> {
    if CVPixelBufferGetPixelFormatType(buffer) != kCVPixelFormatType_32BGRA {
        return Err(MediaError::Frame(
            "the video output is not 32-bit BGRA".to_string(),
        ));
    }

    let width = CVPixelBufferGetWidth(buffer);
    let height = CVPixelBufferGetHeight(buffer);
    let stride = CVPixelBufferGetBytesPerRow(buffer);
    let row_bytes = width
        .checked_mul(BGRA_BYTES_PER_PIXEL)
        .ok_or_else(|| MediaError::Frame("the frame row is too long".to_string()))?;
    if stride < row_bytes {
        return Err(MediaError::Frame(
            "the frame stride is shorter than its row".to_string(),
        ));
    }

    // SAFETY: the buffer is retained and this thread takes the read lock once.
    if unsafe { CVPixelBufferLockBaseAddress(buffer, CVPixelBufferLockFlags::ReadOnly) }
        != kCVReturnSuccess
    {
        return Err(MediaError::Frame(
            "the pixel buffer could not be locked".to_string(),
        ));
    }
    // Unlock on every exit, including the error returns below.
    let _unlock = PixelBufferLock { buffer };

    let base = CVPixelBufferGetBaseAddress(buffer);
    if base.is_null() {
        return Err(MediaError::Frame(
            "the pixel buffer has no base address".to_string(),
        ));
    }

    let required = stride
        .checked_mul(height.saturating_sub(1))
        .and_then(|bytes| bytes.checked_add(row_bytes))
        .ok_or_else(|| MediaError::Frame("the frame extent is too large".to_string()))?;
    // SAFETY: the buffer is read-locked for the lifetime of this slice, and the
    // extent was computed from its own stride, width, and height.
    let source = unsafe { std::slice::from_raw_parts(base.cast::<u8>(), required) };
    let bgra = pack_rows(source, width, height, stride)?;

    Ok(Some(VideoFrame {
        width: width as u32,
        height: height as u32,
        bgra,
    }))
}

/// Unlocks a pixel buffer when it leaves scope.
struct PixelBufferLock<'a> {
    buffer: &'a CVPixelBuffer,
}

impl Drop for PixelBufferLock<'_> {
    fn drop(&mut self) {
        // SAFETY: this drops the read lock taken by `frame_from_pixel_buffer`
        // with the same flags.
        unsafe {
            CVPixelBufferUnlockBaseAddress(self.buffer, CVPixelBufferLockFlags::ReadOnly);
        }
    }
}

/// Copy the active rows of a padded buffer into a packed BGRA byte vector.
fn pack_rows(
    source: &[u8],
    width: usize,
    height: usize,
    stride: usize,
) -> Result<Vec<u8>, MediaError> {
    if width == 0 || height == 0 {
        return Err(MediaError::Frame(
            "the frame has an empty extent".to_string(),
        ));
    }
    let row_bytes = width
        .checked_mul(BGRA_BYTES_PER_PIXEL)
        .ok_or_else(|| MediaError::Frame("the frame row is too long".to_string()))?;
    if stride < row_bytes {
        return Err(MediaError::Frame(
            "the frame stride is shorter than its row".to_string(),
        ));
    }
    let required = stride
        .checked_mul(height.saturating_sub(1))
        .and_then(|bytes| bytes.checked_add(row_bytes))
        .ok_or_else(|| MediaError::Frame("the frame extent is too large".to_string()))?;
    if source.len() < required {
        return Err(MediaError::Frame(
            "the frame buffer is shorter than its extent".to_string(),
        ));
    }

    let mut packed = Vec::with_capacity(row_bytes * height);
    for row in 0..height {
        let start = row * stride;
        packed.extend_from_slice(&source[start..start + row_bytes]);
    }
    Ok(packed)
}

#[cfg(test)]
#[path = "player_tests.rs"]
mod tests;
