use minisnap_core::document::{CropRect, EditCommand};

use super::EditorState;
use super::draft::{ActiveDraft, Corner};

/// Side of the square, in logical points, that hits a crop corner handle.
pub const CROP_HANDLE_HIT_SIZE_PT: f32 = 20.0;
/// Largest share of a selection side a corner handle may cover inside it.
pub(crate) const CROP_HANDLE_INSIDE_SHARE: f32 = 0.25;
/// Largest side, in points, of a painted corner handle of a selection.
pub const CROP_HANDLE_SIZE_PT: f32 = 9.0;

/// A crop rectangle being dragged across the image.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CropDraft {
    pub anchor: [f32; 2],
    pub current: [f32; 2],
}

impl CropDraft {
    /// Convert the drag into the whole-pixel crop rectangle it covers.
    ///
    /// Both edges are rounded out to whole pixels and clamped to the image, so
    /// a drag that crosses an edge keeps only the part inside, and a flat drag
    /// at a fractional coordinate that touches the image still selects its row
    /// or column. `None` means the rectangle has no positive-area overlap with
    /// the image.
    pub fn to_crop_rect(self, img_w: u32, img_h: u32) -> Option<CropRect> {
        let x0 = self.anchor[0]
            .min(self.current[0])
            .floor()
            .clamp(0.0, img_w as f32);
        let x1 = self.anchor[0]
            .max(self.current[0])
            .ceil()
            .clamp(0.0, img_w as f32);
        let y0 = self.anchor[1]
            .min(self.current[1])
            .floor()
            .clamp(0.0, img_h as f32);
        let y1 = self.anchor[1]
            .max(self.current[1])
            .ceil()
            .clamp(0.0, img_h as f32);

        let width = (x1 - x0) as u32;
        let height = (y1 - y0) as u32;
        if width == 0 || height == 0 {
            return None;
        }

        Some(CropRect {
            x: x0 as u32,
            y: y0 as u32,
            width,
            height,
        })
    }
}

/// What the pointer is over in the crop selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CropHit {
    Corner(Corner),
    Inside,
    Outside,
}

/// Point of one corner of `rect`, in image pixels.
fn corner_point(rect: CropRect, corner: Corner) -> [f32; 2] {
    let left = rect.x as f32;
    let top = rect.y as f32;
    let right = (rect.x + rect.width) as f32;
    let bottom = (rect.y + rect.height) as f32;
    match corner {
        Corner::TopLeft => [left, top],
        Corner::TopRight => [right, top],
        Corner::BottomLeft => [left, bottom],
        Corner::BottomRight => [right, bottom],
    }
}

/// Reach inside a selection that a corner hit area covers, per axis.
///
/// A corner is hit anywhere in a [`CROP_HANDLE_HIT_SIZE_PT`]-wide square
/// centred on it. Inside the selection the reach is capped at
/// [`CROP_HANDLE_INSIDE_SHARE`] of each side, so the middle of a small
/// selection still moves it. The overlay's bar and size readout use the same
/// rule to keep the corner hit areas free.
pub(crate) fn corner_inside_reach(width: f32, height: f32, points_per_pixel: f32) -> [f32; 2] {
    let half = CROP_HANDLE_HIT_SIZE_PT * 0.5 / points_per_pixel.max(f32::EPSILON);
    [
        half.min(width * CROP_HANDLE_INSIDE_SHARE),
        half.min(height * CROP_HANDLE_INSIDE_SHARE),
    ]
}

/// Where a point falls in the crop selection, in image pixels.
///
/// Outside the selection a corner is hit anywhere in a
/// [`CROP_HANDLE_HIT_SIZE_PT`]-wide square centred on it. Inside the selection
/// the reach is capped at [`CROP_HANDLE_INSIDE_SHARE`] of each side, so the
/// middle of a small selection still moves it. An absent selection has no
/// inside and no corners.
pub fn crop_hit(rect: Option<CropRect>, point: [f32; 2], points_per_pixel: f32) -> CropHit {
    let Some(rect) = rect else {
        return CropHit::Outside;
    };

    let left = rect.x as f32;
    let top = rect.y as f32;
    let right = (rect.x + rect.width) as f32;
    let bottom = (rect.y + rect.height) as f32;
    let inside_selection =
        point[0] >= left && point[0] <= right && point[1] >= top && point[1] <= bottom;
    let half = CROP_HANDLE_HIT_SIZE_PT * 0.5 / points_per_pixel.max(f32::EPSILON);
    let reach = if inside_selection {
        corner_inside_reach(rect.width as f32, rect.height as f32, points_per_pixel)
    } else {
        [half, half]
    };

    let mut nearest: Option<(Corner, f32)> = None;
    for corner in [
        Corner::TopLeft,
        Corner::TopRight,
        Corner::BottomLeft,
        Corner::BottomRight,
    ] {
        let center = corner_point(rect, corner);
        let delta = [point[0] - center[0], point[1] - center[1]];
        if delta[0].abs() > reach[0] || delta[1].abs() > reach[1] {
            continue;
        }

        let distance = delta[0] * delta[0] + delta[1] * delta[1];
        if nearest.is_none_or(|(_, nearest_distance)| distance < nearest_distance) {
            nearest = Some((corner, distance));
        }
    }

    if let Some((corner, _)) = nearest {
        return CropHit::Corner(corner);
    }
    if inside_selection {
        return CropHit::Inside;
    }
    CropHit::Outside
}

/// Side of a painted corner handle for a selection of the given size.
///
/// It never grows past the inside reach of the corner hit area
/// ([`CROP_HANDLE_INSIDE_SHARE`] of each side), so every point of the painted
/// handle resizes it instead of moving the selection.
pub fn crop_handle_side(selection_width: f32, selection_height: f32) -> f32 {
    CROP_HANDLE_SIZE_PT
        .min(selection_width * CROP_HANDLE_INSIDE_SHARE)
        .min(selection_height * CROP_HANDLE_INSIDE_SHARE)
}

/// One crop gesture: a new selection, a corner resize, or a move.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CropDrag {
    /// A fresh selection drawn from `anchor` to the pointer.
    New { anchor: [f32; 2] },
    /// A resize of `corner` with the opposite corner fixed at `anchor`.
    ///
    /// `grab` is the press offset from the dragged corner, so the corner keeps
    /// following the pointer from where it was grabbed.
    Resize {
        corner: Corner,
        anchor: [f32; 2],
        grab: [f32; 2],
    },
    /// A move of `start` that began at the image point `press`.
    Move { start: CropRect, press: [f32; 2] },
}

impl CropDrag {
    /// Classify the gesture that starts at `press`.
    ///
    /// `rect` is the current selection, and `points_per_pixel` is the viewport
    /// scale used to hit-test the corner handles. A new selection anchors at
    /// `press`, not at the first reported drag position, which egui only sends
    /// after the pointer has moved past its click threshold.
    pub fn begin(rect: Option<CropRect>, press: [f32; 2], points_per_pixel: f32) -> Self {
        match (crop_hit(rect, press, points_per_pixel), rect) {
            (CropHit::Corner(corner), Some(rect)) => {
                let corner_at = corner_point(rect, corner);
                Self::Resize {
                    corner,
                    anchor: corner_point(rect, corner.opposite()),
                    grab: [press[0] - corner_at[0], press[1] - corner_at[1]],
                }
            }
            (CropHit::Inside, Some(rect)) => Self::Move { start: rect, press },
            _ => Self::New { anchor: press },
        }
    }

    /// Live selection for the pointer, in image pixels.
    ///
    /// New and resize gestures keep their fixed anchor so crossing it flips the
    /// rectangle. A move rounds its whole displacement to image pixels and
    /// keeps the selection inside `image` without changing its size.
    pub fn draft_at(&self, pointer: [f32; 2], image: [u32; 2]) -> CropDraft {
        match *self {
            Self::New { anchor } => CropDraft {
                anchor,
                current: pointer,
            },
            Self::Resize { anchor, grab, .. } => CropDraft {
                anchor,
                current: [pointer[0] - grab[0], pointer[1] - grab[1]],
            },
            Self::Move { start, press } => {
                let dx = (pointer[0] - press[0]).round();
                let dy = (pointer[1] - press[1]).round();
                let max_x = image[0].saturating_sub(start.width) as f32;
                let max_y = image[1].saturating_sub(start.height) as f32;
                let x = (start.x as f32 + dx).clamp(0.0, max_x);
                let y = (start.y as f32 + dy).clamp(0.0, max_y);
                CropDraft {
                    anchor: [x, y],
                    current: [x + start.width as f32, y + start.height as f32],
                }
            }
        }
    }

    /// What the gesture started on, for the cursor that stays through the drag.
    pub fn hit(&self) -> CropHit {
        match self {
            Self::New { .. } => CropHit::Outside,
            Self::Resize { corner, .. } => CropHit::Corner(*corner),
            Self::Move { .. } => CropHit::Inside,
        }
    }
}

impl EditorState {
    /// Apply the crop draft and bump the texture revision.
    pub fn confirm_crop(&mut self) -> Result<bool, minisnap_core::document::DocumentError> {
        self.clear_selection();
        let Some(ActiveDraft::Crop { draft, .. }) = self.active_draft.take() else {
            return Ok(false);
        };

        let Some(rect) = draft.to_crop_rect(self.document.width(), self.document.height()) else {
            return Ok(false);
        };

        let previous_layers = self.document.layers().len();
        self.document.apply(EditCommand::Crop(rect))?;
        self.clear_pending_effect();
        self.texture_revision += 1;
        self.sync_layers_panel_after_layer_count_change(previous_layers);
        Ok(true)
    }
}

#[cfg(test)]
#[path = "crop_tests.rs"]
mod tests;
