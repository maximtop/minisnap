use egui::{Pos2, Rect, Stroke, StrokeKind, Vec2};
use minisnap_core::document::CropRect;

use crate::editor_state::{
    ActiveDraft, CROP_HANDLE_HIT_SIZE_PT, CropDrag, CropHit, EditorState, ViewportTransform,
    crop_handle_side, crop_hit,
};
use crate::widgets::CROP_HANDLE_OUTLINE;

use super::input::corner_cursor;
use super::overlay::{canvas_overlay, overlay_frame, overlay_size};
use super::paint::overlay_color;
use super::pointer::release_pointer_pos;
use super::resize::CANCEL_BUTTON_WIDTH;

/// Distance between the crop strip and the canvas bottom when no status shows.
const CROP_INSET: f32 = 16.0;

/// Gap between the crop strip and the canvas status.
pub(super) const CROP_STATUS_GAP: f32 = 8.0;

/// Gap between the size label and the buttons of the crop strip.
const CROP_CONTROL_GAP: f32 = 10.0;

/// Left padding inside the crop strip popup frame.
const CROP_PADDING_LEFT: i8 = 12;

/// Padding on the other three sides of the crop strip popup frame.
const CROP_PADDING_OTHER: i8 = 8;

/// Padding inside the crop strip popup frame.
const CROP_PADDING: egui::Margin = egui::Margin {
    left: CROP_PADDING_LEFT,
    right: CROP_PADDING_OTHER,
    top: CROP_PADDING_OTHER,
    bottom: CROP_PADDING_OTHER,
};

/// Width of the border drawn inside the crop selection.
const CROP_EDGE_WIDTH: f32 = 1.5;

/// Width of one thirds line of the crop grid.
const CROP_GRID_WIDTH: f32 = 1.0;

/// Dim fill over the part of the image the crop removes.
const CROP_DIM: [u8; 4] = [20, 22, 24, 148];

/// Thirds line over the crop selection.
const CROP_GRID: [u8; 4] = [255, 255, 255, 102];

/// Border and handle fill of the crop selection.
const CROP_EDGE: [u8; 4] = [255, 255, 255, 255];

/// Height the crop strip reserves above the canvas status.
///
/// Assumes the strip is a single row of `CONTROL_HEIGHT` controls.
pub(super) fn crop_strip_height(style: &egui::Style) -> f32 {
    crate::theme::CONTROL_HEIGHT + overlay_frame(style, CROP_PADDING).total_margin().sum().y
}

/// The crop rectangle the active draft shows, in image pixels.
pub(super) fn active_crop_rect(state: &EditorState) -> Option<CropRect> {
    match &state.active_draft {
        Some(ActiveDraft::Crop { draft, .. }) => {
            draft.to_crop_rect(state.document.width(), state.document.height())
        }
        _ => None,
    }
}

/// Screen rectangle of a crop selection.
pub(super) fn crop_selection_rect(crop: CropRect, transform: &ViewportTransform) -> Rect {
    let min = transform.image_to_screen([crop.x as f32, crop.y as f32]);
    let max =
        transform.image_to_screen([(crop.x + crop.width) as f32, (crop.y + crop.height) as f32]);
    Rect::from_two_pos(Pos2::from(min), Pos2::from(max))
}

/// Dim the area outside the crop and mark its thirds and inside corners.
pub(super) fn paint_crop_overlay(
    painter: &egui::Painter,
    crop: CropRect,
    transform: &ViewportTransform,
) {
    let selection = crop_selection_rect(crop, transform);
    let logical = transform.logical_image_size();
    let image = Rect::from_min_size(
        Pos2::new(transform.origin[0], transform.origin[1]),
        Vec2::new(logical[0], logical[1]),
    );

    let dim = overlay_color(CROP_DIM);
    let bands = [
        Rect::from_min_max(image.min, egui::pos2(image.max.x, selection.min.y)),
        Rect::from_min_max(egui::pos2(image.min.x, selection.max.y), image.max),
        Rect::from_min_max(
            egui::pos2(image.min.x, selection.min.y),
            egui::pos2(selection.min.x, selection.max.y),
        ),
        Rect::from_min_max(
            egui::pos2(selection.max.x, selection.min.y),
            egui::pos2(image.max.x, selection.max.y),
        ),
    ];
    for band in bands {
        if band.width() > 0.0 && band.height() > 0.0 {
            painter.rect_filled(band, 0.0, dim);
        }
    }

    let grid = overlay_color(CROP_GRID);
    for fraction in [1.0_f32, 2.0] {
        let x = selection.left() + fraction * selection.width() / 3.0;
        painter.line_segment(
            [
                egui::pos2(x, selection.top()),
                egui::pos2(x, selection.bottom()),
            ],
            Stroke::new(CROP_GRID_WIDTH, grid),
        );
        let y = selection.top() + fraction * selection.height() / 3.0;
        painter.line_segment(
            [
                egui::pos2(selection.left(), y),
                egui::pos2(selection.right(), y),
            ],
            Stroke::new(CROP_GRID_WIDTH, grid),
        );
    }

    let edge = overlay_color(CROP_EDGE);
    painter.rect_stroke(
        selection,
        0.0,
        Stroke::new(CROP_EDGE_WIDTH, edge),
        StrokeKind::Inside,
    );

    let side = crop_handle_side(selection.width(), selection.height());
    crate::widgets::paint_corner_handles(
        painter,
        selection,
        side,
        edge,
        overlay_color(CROP_HANDLE_OUTLINE),
    );
}

/// Where the crop strip sits so it leaves the corner handles reachable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CropControlsPlacement {
    /// Bottom centre of the canvas, the default.
    Bottom,
    /// Top centre of the canvas, when the bottom placement covers a handle.
    Top,
}

/// Pick the strip position that does not cover a corner handle hit square.
///
/// Without a previous strip size the bottom placement is kept, because the
/// area has not been laid out yet. It moves to the top only when the bottom
/// rectangle intersects a handle and the top rectangle does not, so a
/// selection tall enough to reach both keeps the strip at the bottom.
fn crop_controls_placement(
    selection: Rect,
    strip_size: Option<Vec2>,
    canvas: Rect,
    bottom: f32,
) -> CropControlsPlacement {
    let Some(strip_size) = strip_size else {
        return CropControlsPlacement::Bottom;
    };

    let handles = [
        Rect::from_center_size(selection.left_top(), Vec2::splat(CROP_HANDLE_HIT_SIZE_PT)),
        Rect::from_center_size(selection.right_top(), Vec2::splat(CROP_HANDLE_HIT_SIZE_PT)),
        Rect::from_center_size(
            selection.left_bottom(),
            Vec2::splat(CROP_HANDLE_HIT_SIZE_PT),
        ),
        Rect::from_center_size(
            selection.right_bottom(),
            Vec2::splat(CROP_HANDLE_HIT_SIZE_PT),
        ),
    ];
    let covers_handle = |rect: Rect| handles.iter().any(|handle| rect.intersects(*handle));
    let left = canvas.center().x - strip_size.x * 0.5;

    let bottom_rect = Rect::from_min_size(Pos2::new(left, bottom - strip_size.y), strip_size);
    if !covers_handle(bottom_rect) {
        return CropControlsPlacement::Bottom;
    }

    let top_rect = Rect::from_min_size(Pos2::new(left, canvas.top() + CROP_INSET), strip_size);
    if covers_handle(top_rect) {
        CropControlsPlacement::Bottom
    } else {
        CropControlsPlacement::Top
    }
}

/// Draw the crop size and its Cancel and Crop actions above the canvas status.
pub(super) fn draw_crop_controls(
    ctx: &egui::Context,
    canvas: Rect,
    selection: Rect,
    crop: CropRect,
    state: &mut EditorState,
    status_rect: Option<Rect>,
) {
    let style = ctx.style();
    let frame = overlay_frame(&style, CROP_PADDING);
    let area_id = egui::Id::new("editor_crop_controls");
    let old_size = overlay_size(ctx, area_id);
    let bottom = status_rect.map_or(canvas.bottom() - CROP_INSET, |rect| {
        rect.top() - CROP_STATUS_GAP
    });
    let placement = crop_controls_placement(selection, old_size, canvas, bottom);
    let (pivot, anchor) = match placement {
        CropControlsPlacement::Bottom => (
            egui::Align2::CENTER_BOTTOM,
            egui::pos2(canvas.center().x, bottom),
        ),
        CropControlsPlacement::Top => (
            egui::Align2::CENTER_TOP,
            egui::pos2(canvas.center().x, canvas.top() + CROP_INSET),
        ),
    };

    let mut cancel = false;
    let mut confirm = false;

    let strip = canvas_overlay(ctx, area_id, canvas, pivot, anchor, frame, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = CROP_CONTROL_GAP;
            let tokens = crate::theme::tokens(ctx);
            let text = format!("{} × {} px", crop.width, crop.height);
            let font = egui::TextStyle::Body.resolve(ui.style());
            // Measure with the style the label resolves so the slot matches
            // the painted text exactly.
            let galley = ui.painter().layout_no_wrap(text, font, tokens.muted);
            let label_width = galley.size().x;
            let _ = ui.add_sized(
                Vec2::new(label_width, crate::theme::CONTROL_HEIGHT),
                egui::Label::new(egui::WidgetText::Galley(galley))
                    .selectable(false)
                    .wrap_mode(egui::TextWrapMode::Extend),
            );

            let cancel_button = crate::widgets::ghost_button(ui, "Cancel", CANCEL_BUTTON_WIDTH);
            crate::widget_record::record_widget("crop_cancel", &cancel_button);
            if cancel_button.clicked() {
                cancel = true;
            }

            let crop_button =
                crate::widgets::button(ui, crate::widgets::ButtonKind::Default, "Crop");
            crate::widget_record::record_widget("crop_apply", &crop_button);
            if crop_button.clicked() {
                confirm = true;
            }
        });
    });
    crate::widget_record::record_widget_rect("crop_controls", strip);

    if cancel {
        state.cancel_draft();
    }
    if confirm && let Err(err) = state.confirm_crop() {
        state.set_status(err.to_string(), true);
    }
}

/// Cursor that matches what a crop drag would start on.
fn crop_cursor(hit: CropHit) -> egui::CursorIcon {
    match hit {
        CropHit::Corner(corner) => corner_cursor(corner),
        CropHit::Inside => egui::CursorIcon::Move,
        CropHit::Outside => egui::CursorIcon::Default,
    }
}

/// Start, update, and finish a crop gesture, and set the cursor it implies.
pub(super) fn handle_crop_pointer(
    ui: &egui::Ui,
    response: &egui::Response,
    state: &mut EditorState,
    transform: &ViewportTransform,
) {
    let points_per_pixel = transform.points_per_pixel();
    let selection = active_crop_rect(state);
    let mut gesture = match &state.active_draft {
        Some(ActiveDraft::Crop { drag, .. }) => *drag,
        _ => None,
    };

    if response.drag_started() {
        let press = ui.input(|input| input.pointer.press_origin());
        if let Some(press) = press {
            gesture = Some(CropDrag::begin(
                selection,
                transform.screen_to_image([press.x, press.y]),
                points_per_pixel,
            ));
        }
    }

    let Some(drag) = gesture else {
        if let Some(hover) = response.hover_pos() {
            let point = transform.screen_to_image([hover.x, hover.y]);
            ui.ctx()
                .set_cursor_icon(crop_cursor(crop_hit(selection, point, points_per_pixel)));
        }
        return;
    };

    let stopping = response.drag_stopped();
    let pointer = if stopping {
        release_pointer_pos(ui.ctx()).or_else(|| response.interact_pointer_pos())
    } else {
        response.interact_pointer_pos()
    };
    let point = pointer.map(|pointer| transform.screen_to_image([pointer.x, pointer.y]));
    let image = [state.document.width(), state.document.height()];
    let updated = point.map(|point| drag.draft_at(point, image));
    let gesture_after = if stopping { None } else { Some(drag) };

    match (updated, state.active_draft.take()) {
        (Some(draft), _) => {
            state.active_draft = Some(ActiveDraft::Crop {
                draft,
                drag: gesture_after,
            });
        }
        (None, Some(ActiveDraft::Crop { draft, .. })) => {
            state.active_draft = Some(ActiveDraft::Crop {
                draft,
                drag: gesture_after,
            });
        }
        (None, other) => state.active_draft = other,
    }

    if stopping {
        if let Some(point) = point {
            let selection = active_crop_rect(state);
            ui.ctx()
                .set_cursor_icon(crop_cursor(crop_hit(selection, point, points_per_pixel)));
        }
    } else {
        ui.ctx().set_cursor_icon(crop_cursor(drag.hit()));
    }
}

#[cfg(test)]
#[path = "crop_tests.rs"]
mod tests;
