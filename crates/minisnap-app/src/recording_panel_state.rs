//! Timing state of the floating panel shown while a recording runs.
//!
//! The module holds no egui or winit types.

use std::time::{Duration, Instant};

/// Seconds in one minute.
const SECONDS_PER_MINUTE: u64 = 60;
/// Nanoseconds in one second.
const NANOS_PER_SECOND: u32 = 1_000_000_000;
/// Extra time past a whole second before the panel asks for its next frame.
///
/// egui subtracts a predicted frame interval from the requested delay, so a
/// delay that ends exactly on the boundary repaints before the second ticks
/// over and then repaints again almost at once. The margin keeps the repaint
/// just past the boundary after that subtraction.
const NEXT_SECOND_MARGIN: Duration = Duration::from_millis(20);

/// Start of the recording the panel shows, and its elapsed-time formatting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PanelState {
    start: Instant,
}

impl PanelState {
    /// A panel whose timer counts from `start`.
    pub fn new(start: Instant) -> Self {
        Self { start }
    }

    /// Time between the start of the recording and `now`.
    pub fn elapsed(&self, now: Instant) -> Duration {
        now.saturating_duration_since(self.start)
    }
}

/// Format an elapsed time as `m:ss`.
///
/// Minutes are never folded into hours, so a long recording shows `75:00`
/// rather than `1:15:00`; the panel stays narrow at every length.
pub fn format_elapsed(elapsed: Duration) -> String {
    let seconds = elapsed.as_secs();
    format!(
        "{}:{:02}",
        seconds / SECONDS_PER_MINUTE,
        seconds % SECONDS_PER_MINUTE
    )
}

/// Time from an elapsed duration to just past the next whole second.
///
/// The panel schedules its next frame with this, so it repaints once per second
/// and never continuously.
pub fn until_next_second(elapsed: Duration) -> Duration {
    Duration::from_nanos(u64::from(
        NANOS_PER_SECOND.saturating_sub(elapsed.subsec_nanos()),
    )) + NEXT_SECOND_MARGIN
}

#[cfg(test)]
#[path = "recording_panel_state_tests.rs"]
mod tests;
