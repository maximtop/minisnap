//! Reorder drag of a `Layers` panel row: drop gap, insertion line, and chip.

use egui::text::{LayoutJob, TextFormat};
use egui::{Pos2, Rect, Stroke, StrokeKind, Vec2};

use crate::document_texture::EditorTextures;
use crate::theme;

use super::row::paint_layer_thumbnail;
use super::{LAYER_ROW_GAP, LayerRow};

/// Width of the accent line that marks where a dragged row will land.
const LAYER_INSERTION_LINE_WIDTH: f32 = 2.0;

/// Width of the outline around the dragged chip.
const GHOST_OUTLINE_WIDTH: f32 = 1.0;

/// Side of the dragged chip's thumbnail, in points.
const GHOST_THUMB_SIDE: f32 = 20.0;

/// Padding inside the dragged chip, in points.
const GHOST_PADDING: f32 = 6.0;

/// Gap between the dragged chip's thumbnail and its name, in points.
const GHOST_GAP: f32 = 6.0;

/// Maximum width of the dragged chip, in points.
const GHOST_MAX_WIDTH: f32 = 140.0;

/// Offset from the pointer to the dragged chip's top-left corner, in points.
const GHOST_OFFSET_X: f32 = 12.0;

/// Vertical offset from the pointer to the dragged chip's top-left corner.
const GHOST_OFFSET_Y: f32 = 8.0;

/// Temporary-memory key of the layer a drag is moving.
pub(super) fn drag_id() -> egui::Id {
    egui::Id::new("layers_reorder_drag")
}

/// The row gap a pointer at `pointer_y` would drop into.
pub(super) fn insertion_gap(rows: &[Rect], pointer_y: f32) -> usize {
    rows.iter().filter(|row| row.center().y < pointer_y).count()
}

/// The y of the insertion line for `gap`.
fn insertion_y(rows: &[Rect], gap: usize) -> f32 {
    match (rows.first(), rows.last()) {
        (Some(first), Some(_)) if gap == 0 => first.top() - LAYER_ROW_GAP / 2.0,
        (Some(_), Some(last)) if gap >= rows.len() => last.bottom() + LAYER_ROW_GAP / 2.0,
        (Some(_), Some(_)) => {
            let gap = gap.min(rows.len() - 1);
            (rows[gap - 1].bottom() + rows[gap].top()) / 2.0
        }
        _ => 0.0,
    }
}

/// Draw the accent line for a drop at `gap` between rows, clipped to `visible`.
pub(super) fn draw_insertion_line(
    painter: &egui::Painter,
    tokens: &theme::Tokens,
    rows: &[Rect],
    gap: usize,
    visible: Rect,
) {
    let (Some(first), Some(last)) = (rows.first(), rows.last()) else {
        return;
    };
    let y = insertion_y(rows, gap);
    let half = LAYER_INSERTION_LINE_WIDTH / 2.0;
    let line = Rect::from_min_max(
        Pos2::new(first.left(), y - half),
        Pos2::new(last.right(), y + half),
    );
    painter.rect_filled(line.intersect(visible), half, tokens.accent);
}

/// Model index a dragged row lands on, or `None` when it stays where it is.
///
/// The panel shows the layers top to bottom, the reverse of the document order,
/// and removing the dragged row shifts every gap below it up by one.
pub(super) fn drop_index(row_count: usize, drag_index: usize, gap: usize) -> Option<usize> {
    let insert_display = if drag_index < gap { gap - 1 } else { gap };
    if insert_display == drag_index {
        return None;
    }
    let insert_display = insert_display.min(row_count.saturating_sub(1));
    Some(row_count.saturating_sub(1).saturating_sub(insert_display))
}

/// Draw the compact chip that follows the pointer while a row is dragged.
pub(super) fn draw_row_ghost(
    ui: &mut egui::Ui,
    tokens: &theme::Tokens,
    pointer: Pos2,
    panel: Rect,
    layer: &LayerRow,
    textures: &EditorTextures,
) {
    let font = egui::TextStyle::Small.resolve(ui.style());
    let color = if layer.visible {
        tokens.fg
    } else {
        tokens.muted
    };
    let max_name_width =
        (GHOST_MAX_WIDTH - 2.0 * GHOST_PADDING - GHOST_THUMB_SIDE - GHOST_GAP).max(0.0);
    let mut job = LayoutJob::single_section(layer.name.clone(), TextFormat::simple(font, color));
    job.wrap.max_width = max_name_width;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    let name = ui.painter().layout_job(job);
    let name_size = name.size();
    let width = 2.0 * GHOST_PADDING + GHOST_THUMB_SIDE + GHOST_GAP + name_size.x;
    let height = GHOST_THUMB_SIDE.max(name_size.y) + 2.0 * GHOST_PADDING;

    let top_left = pointer + Vec2::new(GHOST_OFFSET_X, GHOST_OFFSET_Y);
    let x = top_left
        .x
        .clamp(panel.left(), (panel.right() - width).max(panel.left()));
    let y = top_left
        .y
        .clamp(panel.top(), (panel.bottom() - height).max(panel.top()));
    let rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(width, height));

    let radius = theme::RADIUS_MD as f32;
    let painter = ui.painter();
    painter.add(ui.visuals().popup_shadow.as_shape(rect, radius));
    painter.rect_filled(rect, radius, tokens.surface);
    let thumb = Rect::from_min_size(
        Pos2::new(
            rect.left() + GHOST_PADDING,
            rect.center().y - GHOST_THUMB_SIDE / 2.0,
        ),
        Vec2::splat(GHOST_THUMB_SIDE),
    );
    let texture = textures
        .thumbnail_id(layer.id)
        .unwrap_or(textures.placeholder);
    let dim = (!layer.visible).then(|| tokens.chrome.gamma_multiply(0.55));
    paint_layer_thumbnail(painter, thumb, layer.size, texture, dim);
    painter.galley(
        Pos2::new(
            thumb.right() + GHOST_GAP,
            rect.center().y - name_size.y / 2.0,
        ),
        name,
        color,
    );
    painter.rect_stroke(
        rect,
        radius,
        Stroke::new(GHOST_OUTLINE_WIDTH, tokens.border),
        StrokeKind::Inside,
    );
}
