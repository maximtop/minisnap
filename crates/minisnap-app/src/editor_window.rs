use minisnap_core::config::EditorWindowFrame;

use crate::window_host::{MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH};

/// Logical width a new editor window opens at when nothing is remembered.
pub const DEFAULT_EDITOR_WINDOW_WIDTH: f32 = 1100.0;
/// Logical height a new editor window opens at when nothing is remembered.
pub const DEFAULT_EDITOR_WINDOW_HEIGHT: f32 = 760.0;
/// Distance a new editor window moves away from one already at the target.
pub const EDITOR_CASCADE_OFFSET: f32 = 24.0;
/// Screen size used when the platform reports no monitors at all.
pub const FALLBACK_SCREEN_SIZE: [f32; 2] = [1440.0, 900.0];
/// Largest distance in points at which two window origins count as the same.
pub const SAME_POSITION_TOLERANCE: f32 = 1.0;
/// Scale factor used when the platform reports a zero or non-finite one.
const FALLBACK_SCALE_FACTOR: f32 = 1.0;

/// Rectangle covered by one screen, in logical points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenRect {
    /// Left edge in points.
    pub x: f32,
    /// Top edge in points.
    pub y: f32,
    /// Width in points.
    pub width: f32,
    /// Height in points.
    pub height: f32,
}

impl ScreenRect {
    /// Whether a window origin lies inside this screen.
    pub fn contains(&self, point: [f32; 2]) -> bool {
        point[0] >= self.x
            && point[0] < self.x + self.width
            && point[1] >= self.y
            && point[1] < self.y + self.height
    }
}

/// Choose the frame a new editor window opens with.
///
/// The remembered frame is used only when all its values are finite and both
/// sides are positive, and only while its origin still lies on a reported
/// screen. A frame whose screen is gone is centred on the primary screen; no
/// usable memory means the default size centred on that screen. The size never
/// drops below the editor minimum and the frame stays inside its screen. A
/// frame on another editor cascades down and right while the next step still
/// fits the screen.
pub fn place_editor_window(
    remembered: Option<EditorWindowFrame>,
    screens: &[ScreenRect],
    primary: Option<ScreenRect>,
    occupied: &[EditorWindowFrame],
) -> EditorWindowFrame {
    let remembered = remembered.filter(is_usable_frame);
    let holding_screen = remembered.and_then(|frame| {
        screens
            .iter()
            .find(|screen| screen.contains([frame.x, frame.y]))
            .copied()
    });
    let screen = holding_screen
        .or(primary)
        .or_else(|| screens.first().copied())
        .unwrap_or_else(fallback_screen);

    let mut frame = match remembered {
        Some(frame) if holding_screen.is_some() => fit_frame(frame, screen),
        Some(frame) => centred_frame(frame.width, frame.height, screen),
        None => centred_frame(
            DEFAULT_EDITOR_WINDOW_WIDTH,
            DEFAULT_EDITOR_WINDOW_HEIGHT,
            screen,
        ),
    };

    cascade_away_from_occupied(&mut frame, occupied, screen);
    frame
}

/// Convert a physical outer position and inner size into a logical frame.
///
/// The scale factor is the one of the window's own screen; a zero or non-finite
/// value falls back to one so the division always yields usable numbers.
pub fn editor_frame_from_physical(
    outer: [i32; 2],
    inner: [u32; 2],
    scale_factor: f32,
) -> EditorWindowFrame {
    let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        FALLBACK_SCALE_FACTOR
    };

    EditorWindowFrame {
        x: outer[0] as f32 / scale,
        y: outer[1] as f32 / scale,
        width: inner[0] as f32 / scale,
        height: inner[1] as f32 / scale,
    }
}

/// Screen used when neither the platform nor a remembered frame names one.
fn fallback_screen() -> ScreenRect {
    ScreenRect {
        x: 0.0,
        y: 0.0,
        width: FALLBACK_SCREEN_SIZE[0],
        height: FALLBACK_SCREEN_SIZE[1],
    }
}

/// Whether a remembered frame can be restored at all.
fn is_usable_frame(frame: &EditorWindowFrame) -> bool {
    frame.x.is_finite()
        && frame.y.is_finite()
        && frame.width.is_finite()
        && frame.height.is_finite()
        && frame.width > 0.0
        && frame.height > 0.0
}

/// Size a frame to the screen, never below the editor minimum.
fn clamped_size([width, height]: [f32; 2], screen: ScreenRect) -> [f32; 2] {
    [
        width.clamp(MIN_WINDOW_WIDTH, screen.width.max(MIN_WINDOW_WIDTH)),
        height.clamp(MIN_WINDOW_HEIGHT, screen.height.max(MIN_WINDOW_HEIGHT)),
    ]
}

/// Keep a frame's size and origin inside one screen.
fn fit_frame(frame: EditorWindowFrame, screen: ScreenRect) -> EditorWindowFrame {
    let [width, height] = clamped_size([frame.width, frame.height], screen);

    EditorWindowFrame {
        x: frame
            .x
            .clamp(screen.x, (screen.x + screen.width - width).max(screen.x)),
        y: frame
            .y
            .clamp(screen.y, (screen.y + screen.height - height).max(screen.y)),
        width,
        height,
    }
}

/// Centre a frame of the given size on one screen.
pub(crate) fn centred_frame(width: f32, height: f32, screen: ScreenRect) -> EditorWindowFrame {
    let [width, height] = clamped_size([width, height], screen);

    EditorWindowFrame {
        x: screen.x + (screen.width - width) / 2.0,
        y: screen.y + (screen.height - height) / 2.0,
        width,
        height,
    }
}

/// Move a frame away from every editor already at its origin while it fits.
fn cascade_away_from_occupied(
    frame: &mut EditorWindowFrame,
    occupied: &[EditorWindowFrame],
    screen: ScreenRect,
) {
    while occupied.iter().any(|other| same_origin(frame, other)) {
        let next = EditorWindowFrame {
            x: frame.x + EDITOR_CASCADE_OFFSET,
            y: frame.y + EDITOR_CASCADE_OFFSET,
            ..*frame
        };
        if !fits_inside(&next, screen) {
            return;
        }
        *frame = next;
    }
}

/// Whether two window origins are the same within the placement tolerance.
fn same_origin(left: &EditorWindowFrame, right: &EditorWindowFrame) -> bool {
    (left.x - right.x).abs() <= SAME_POSITION_TOLERANCE
        && (left.y - right.y).abs() <= SAME_POSITION_TOLERANCE
}

/// Whether the whole of a frame lies inside one screen.
fn fits_inside(frame: &EditorWindowFrame, screen: ScreenRect) -> bool {
    frame.x >= screen.x
        && frame.y >= screen.y
        && frame.x + frame.width <= screen.x + screen.width
        && frame.y + frame.height <= screen.y + screen.height
}

#[cfg(test)]
#[path = "editor_window_tests.rs"]
mod tests;
