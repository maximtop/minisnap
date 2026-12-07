use egui::{Pos2, Rect, Sense, Vec2};

/// Outer width budget of either canvas overlay frame; a wider child can still
/// grow the frame past it.
pub(super) const OVERLAY_WIDTH_CAP: f32 = 520.0;

/// Canvas width, both sides together, left out of either canvas overlay's
/// width budget.
pub(super) const OVERLAY_CANVAS_MARGIN: f32 = 24.0;

/// Last size recorded for this overlay Area, if any.
pub(super) fn overlay_size(ctx: &egui::Context, id: egui::Id) -> Option<Vec2> {
    ctx.memory(|memory| memory.area_rect(id))
        .map(|rect| rect.size())
}

/// The popup frame every canvas overlay shares.
pub(super) fn overlay_frame(style: &egui::Style, margin: egui::Margin) -> egui::Frame {
    egui::Frame::popup(style).inner_margin(margin)
}

/// Max content width handed to egui for an overlay.
///
/// It is not a guarantee: a wider child still grows the frame past this.
pub(super) fn overlay_content_limit(canvas: Rect, frame: &egui::Frame) -> f32 {
    let outer_cap = (canvas.width() - OVERLAY_CANVAS_MARGIN).clamp(0.0, OVERLAY_WIDTH_CAP);
    (outer_cap - frame.total_margin().sum().x).max(0.0)
}

/// Show a canvas overlay Area at the anchor.
///
/// Returns the painted frame rectangle. Requests a repaint when the Area
/// changed size, because the size is only known after it ran and the next
/// frame must come before the repaint delay.
pub(super) fn canvas_overlay(
    ctx: &egui::Context,
    id: egui::Id,
    canvas: Rect,
    pivot: egui::Align2,
    anchor: Pos2,
    frame: egui::Frame,
    add_contents: impl FnOnce(&mut egui::Ui),
) -> Rect {
    let old_size = overlay_size(ctx, id);
    let limit = overlay_content_limit(canvas, &frame);
    let area = egui::Area::new(id)
        .order(egui::Order::Middle)
        .pivot(pivot)
        .fixed_pos(anchor)
        .constrain_to(canvas)
        .sense(Sense::CLICK | Sense::DRAG)
        .show(ctx, |ui| {
            let shown = frame.show(ui, |ui| {
                ui.set_max_width(limit);
                add_contents(ui)
            });
            shown.response.rect
        });
    if let Some(old_size) = old_size
        && old_size != area.response.rect.size()
    {
        ctx.request_repaint();
    }
    area.inner
}
