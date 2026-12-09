//! The collapsible right-side `Layers` panel.
//!
//! The panel lays out the rows, applies the actions they ask for, and draws the
//! layer header. The row, reorder, and context menu drawing live in the child
//! modules.

mod menu;
mod reorder;
mod row;

use egui::{Align, Layout, Pos2, Rect, Vec2};
use minisnap_core::document::LayerId;

use crate::document_texture::EditorTextures;
use crate::editor_state::EditorState;
use crate::icons::Icon;
use crate::theme;
use crate::widgets::icon_button;

pub(super) use menu::close_context_menu;
use menu::{draw_context_menu, menu_id, menu_state_id};
use reorder::{drag_id, draw_insertion_line, draw_row_ghost, drop_index, insertion_gap};
use row::{RowAction, draw_layer_row};

/// Width of the right-side `Layers` panel, in points.
pub(crate) const LAYERS_PANEL_WIDTH: f32 = 200.0;

/// Gap between a panel edge and the content of the header and a row, so both
/// share one left and one right edge.
const LAYERS_PADDING: f32 = 8.0;

/// Gap between two rows.
const LAYER_ROW_GAP: f32 = 4.0;

/// Cap height of Noto Sans, the bundled UI face, in em. egui exposes no cap
/// height, so the header centres the title's capitals this way.
const TITLE_CAP_HEIGHT_EM: f32 = 0.714;

/// One layer as the panel needs it, without borrowing the document.
struct LayerRow {
    id: LayerId,
    name: String,
    visible: bool,
    size: [u32; 2],
}

/// Draw the right-side `Layers` panel.
pub(super) fn draw_layers_panel(
    ctx: &egui::Context,
    state: &mut EditorState,
    textures: &EditorTextures,
) {
    let tokens = theme::tokens(ctx);
    let rows: Vec<LayerRow> = state
        .document
        .layers()
        .iter()
        .rev()
        .map(|layer| LayerRow {
            id: layer.id,
            name: layer.name.clone(),
            visible: layer.visible,
            size: [layer.pixels.width(), layer.pixels.height()],
        })
        .collect();
    let visible_count = state.document.visible_layer_count();
    let selected = state.selected_layer_id();

    let mut select = None;
    let mut toggle = None;
    let mut remove = None;
    let mut reorder = None;
    let mut opened_menu = false;

    // A drag is transient UI state, so it lives in egui's temporary memory and
    // never in `EditorState`.
    let mut dragging = ctx
        .data(|data| data.get_temp::<Option<LayerId>>(drag_id()))
        .flatten();
    if dragging.is_some()
        && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        // The pointer is still down, so stop egui's drag too; the stored id
        // being gone is what keeps the next frames from committing a drop.
        dragging = None;
        ctx.stop_dragging();
    }

    egui::SidePanel::right("editor-layers")
        .resizable(false)
        .exact_width(LAYERS_PANEL_WIDTH)
        .frame(egui::Frame::NONE.fill(tokens.chrome))
        .show(ctx, |ui| {
            draw_header(ui, tokens, rows.len(), &mut state.layers_panel_open);
            ui.add_space(theme::SPACE_SM);

            let mut chip = None;
            let mut row_rects = Vec::with_capacity(rows.len());
            let mut row_layouts = Vec::with_capacity(rows.len());
            let scroll = egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .drag_to_scroll(false)
                .max_height(ui.available_height())
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = LAYER_ROW_GAP;
                    for (row, layer) in rows.iter().enumerate() {
                        let is_selected = selected == Some(layer.id);
                        let can_toggle = !(layer.visible && visible_count == 1);
                        let (row_action, response, layout, drag_started) = draw_layer_row(
                            ui,
                            tokens,
                            row,
                            layer,
                            is_selected,
                            can_toggle,
                            textures,
                        );
                        row_rects.push(layout.highlight);
                        row_layouts.push(layout);
                        match row_action {
                            Some(RowAction::Select) => select = Some(layer.id),
                            Some(RowAction::Toggle) => toggle = Some(layer.id),
                            Some(RowAction::Remove) => remove = Some(layer.id),
                            None => {}
                        }
                        if drag_started {
                            dragging = Some(layer.id);
                        }
                        if response.secondary_clicked() {
                            select = Some(layer.id);
                            opened_menu = true;
                            let anchor = response
                                .interact_pointer_pos()
                                .unwrap_or_else(|| response.rect.center());
                            ctx.data_mut(|data| {
                                data.insert_temp(menu_state_id(), (layer.id, anchor));
                            });
                            ctx.memory_mut(|memory| memory.open_popup(menu_id()));
                        }
                    }
                });

            // The scroll area clips rows past its viewport, so a pointer over
            // the footer is not over the list. The gap it names still counts
            // every row in the order the panel shows them.
            let drop_area = row_rects
                .iter()
                .copied()
                .reduce(Rect::union)
                .map(|rows| rows.intersect(scroll.inner_rect));

            // egui does not call a press and release in one frame a drag, so a
            // quick flick would be lost; the ordered events still show the row
            // body it pressed, its travel, and the release that ended it. A
            // press the panel does not own, such as one on the row context menu
            // above it, is not a flick of the row underneath.
            if dragging.is_none()
                && !ctx.input(|input| input.key_pressed(egui::Key::Escape))
                && let Some(press) = super::pointer::press_pointer_pos(ctx)
                && ctx.layer_id_at(press) == Some(ui.layer_id())
                && drop_area.is_some_and(|area| area.contains(press))
                && let Some((release, _)) = super::pointer::release_after_press(ctx)
                && super::pointer::travelled_past_click_distance(ctx, press, release)
                && let Some(row) = row_layouts.iter().position(|layout| {
                    layout.highlight.contains(press)
                        && !layout.eye.contains(press)
                        && !layout.delete.contains(press)
                })
            {
                dragging = Some(rows[row].id);
            }

            if let Some(id) = dragging {
                let (pointer, released, primary_down) = ctx.input(|input| {
                    (
                        input.pointer.interact_pos(),
                        input.pointer.button_released(egui::PointerButton::Primary),
                        input.pointer.primary_down(),
                    )
                });
                let drag_index = rows.iter().position(|row| row.id == id);
                if primary_down {
                    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                    if let Some(pointer) = pointer {
                        chip = Some((id, pointer));
                        if let Some(drag_index) = drag_index
                            && drop_area.is_some_and(|area| area.contains(pointer))
                        {
                            let gap = insertion_gap(&row_rects, pointer.y);
                            if gap != drag_index && gap != drag_index + 1 {
                                draw_insertion_line(
                                    ui.painter(),
                                    tokens,
                                    &row_rects,
                                    gap,
                                    scroll.inner_rect,
                                );
                            }
                        }
                    }
                } else {
                    // A quick flick puts its press, travel, and release in one
                    // frame, so the release event is the only one that names
                    // where it landed.
                    let pointer = super::pointer::release_after_press(ctx)
                        .map(|(pos, _)| pos)
                        .or(pointer);
                    if released
                        && let Some(pointer) = pointer
                        && drop_area.is_some_and(|area| area.contains(pointer))
                        && let Some(drag_index) = drag_index
                    {
                        let gap = insertion_gap(&row_rects, pointer.y);
                        if let Some(to_index) = drop_index(rows.len(), drag_index, gap) {
                            reorder = Some((id, to_index));
                        }
                    }
                    dragging = None;
                }
            }
            if let Some((id, pointer)) = chip
                && let Some(layer) = rows.iter().find(|row| row.id == id)
            {
                draw_row_ghost(ui, tokens, pointer, ui.max_rect(), layer, textures);
            }
        });

    if let Some(id) = select {
        state.select_layer(id);
    }
    if let Some(id) = toggle
        && let Err(err) = state.toggle_layer_visibility(id)
    {
        state.set_status(err.to_string(), true);
    }
    if let Some(id) = remove
        && let Err(err) = state.remove_layer(id)
    {
        state.set_status(err.to_string(), true);
    }
    if let Some((id, to_index)) = reorder
        && let Err(err) = state.reorder_layer(id, to_index)
    {
        state.set_status(err.to_string(), true);
    }

    draw_context_menu(ctx, state, opened_menu);

    if let Some(id) = dragging {
        ctx.data_mut(|data| data.insert_temp(drag_id(), Some(id)));
    } else {
        ctx.data_mut(|data| data.insert_temp(drag_id(), Option::<LayerId>::None));
    }
}

/// Draw the `Layers` title, its count badge, and the close button.
fn draw_header(ui: &mut egui::Ui, tokens: &theme::Tokens, count: usize, open: &mut bool) {
    ui.add_space(LAYERS_PADDING);
    ui.horizontal(|ui| {
        ui.add_space(LAYERS_PADDING);
        let title_font = egui::TextStyle::Body.resolve(ui.style());
        let cap_height = title_font.size * TITLE_CAP_HEIGHT_EM;
        let title = ui
            .painter()
            .layout_no_wrap("Layers".to_owned(), title_font, tokens.fg);
        let count = ui.painter().layout_no_wrap(
            count.to_string(),
            egui::TextStyle::Small.resolve(ui.style()),
            tokens.muted,
        );
        let size = Vec2::new(
            title.size().x + theme::SPACE_SM + count.size().x,
            theme::CONTROL_HEIGHT,
        );
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        // The close button owns the row's centre, so the title's capitals sit
        // around that centre and the count shares the title's baseline.
        let baseline = rect.center().y + cap_height / 2.0;
        let title_pos = Pos2::new(rect.left(), baseline - galley_baseline(&title));
        let count_pos = Pos2::new(
            rect.left() + title.size().x + theme::SPACE_SM,
            baseline - galley_baseline(&count),
        );
        let painter = ui.painter();
        painter.galley(title_pos, title, tokens.fg);
        painter.galley(count_pos, count, tokens.muted);

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(LAYERS_PADDING);
            let close = icon_button(ui, Icon::X, "Close Layers panel", false);
            crate::widget_record::record_widget("layers_close", &close);
            if close.clicked() {
                *open = false;
            }
        });
    });
}

/// Baseline of the first glyph in a galley, relative to its top.
fn galley_baseline(galley: &egui::epaint::Galley) -> f32 {
    galley
        .rows
        .first()
        .and_then(|row| row.glyphs.first())
        .map_or(0.0, |glyph| glyph.pos.y)
}

#[cfg(test)]
#[path = "layers_tests.rs"]
mod tests;
