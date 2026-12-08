//! The collapsible right-side `Layers` panel.

use egui::{Align, Color32, Layout, Pos2, Rect, RichText, Sense, Vec2};
use minisnap_core::document::LayerId;

use crate::document_texture::EditorTextures;
use crate::editor_state::EditorState;
use crate::icons::Icon;
use crate::theme;

/// Width of the right-side `Layers` panel, in points.
pub(crate) const LAYERS_PANEL_WIDTH: f32 = 200.0;

/// Height of one layer row, in points.
const LAYER_ROW_HEIGHT: f32 = 44.0;

/// Side of a layer thumbnail, in points.
const LAYER_THUMB_SIDE: f32 = 28.0;

/// Height of the panel footer that holds the order buttons.
const LAYERS_FOOTER_HEIGHT: f32 = 40.0;

/// Inner padding of the panel and its rows.
const LAYERS_PADDING: f32 = 8.0;

/// Record keys for the first eight rows, which is all a headless test needs.
const LAYER_ROW_KEYS: [&str; 8] = [
    "layer_row_0",
    "layer_row_1",
    "layer_row_2",
    "layer_row_3",
    "layer_row_4",
    "layer_row_5",
    "layer_row_6",
    "layer_row_7",
];
const LAYER_EYE_KEYS: [&str; 8] = [
    "layer_eye_0",
    "layer_eye_1",
    "layer_eye_2",
    "layer_eye_3",
    "layer_eye_4",
    "layer_eye_5",
    "layer_eye_6",
    "layer_eye_7",
];
const LAYER_DELETE_KEYS: [&str; 8] = [
    "layer_delete_0",
    "layer_delete_1",
    "layer_delete_2",
    "layer_delete_3",
    "layer_delete_4",
    "layer_delete_5",
    "layer_delete_6",
    "layer_delete_7",
];

/// One layer as the panel needs it, without borrowing the document.
struct LayerRow {
    id: LayerId,
    name: String,
    visible: bool,
    size: [u32; 2],
}

/// Static record key for a row position, or `None` past the recorded rows.
fn row_key(keys: &'static [&'static str; 8], row: usize) -> &'static str {
    keys[row.min(keys.len() - 1)]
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

    egui::SidePanel::right("editor-layers")
        .resizable(false)
        .exact_width(LAYERS_PANEL_WIDTH)
        .frame(egui::Frame::NONE.fill(tokens.chrome))
        .show(ctx, |ui| {
            draw_header(ui, tokens, rows.len(), &mut state.layers_panel_open);
            ui.add_space(theme::SPACE_SM);

            let scroll_height = (ui.available_height() - LAYERS_FOOTER_HEIGHT).max(0.0);
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .max_height(scroll_height)
                .show(ui, |ui| {
                    for (row, layer) in rows.iter().enumerate() {
                        let is_selected = selected == Some(layer.id);
                        let can_toggle = !(layer.visible && visible_count == 1);
                        let row_action = draw_layer_row(
                            ui,
                            tokens,
                            row,
                            layer,
                            is_selected,
                            can_toggle,
                            textures,
                        );
                        match row_action {
                            Some(RowAction::Select) => select = Some(layer.id),
                            Some(RowAction::Toggle) => toggle = Some(layer.id),
                            Some(RowAction::Remove) => remove = Some(layer.id),
                            None => {}
                        }
                        ui.add_space(4.0);
                    }
                });

            ui.separator();
            draw_footer(ui, state);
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
}

/// What one row asked for.
enum RowAction {
    Select,
    Toggle,
    Remove,
}

/// Draw the `Layers` title, its count badge, and the close button.
fn draw_header(ui: &mut egui::Ui, tokens: &theme::Tokens, count: usize, open: &mut bool) {
    ui.add_space(LAYERS_PADDING);
    ui.horizontal(|ui| {
        ui.add_space(LAYERS_PADDING);
        ui.label(RichText::new("Layers").strong().color(tokens.fg));
        let badge = RichText::new(count.to_string()).small().color(tokens.muted);
        ui.label(badge);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let response = ui
                .add(
                    egui::Button::new(RichText::new("×").color(tokens.fg))
                        .frame(false)
                        .min_size(Vec2::splat(theme::CONTROL_HEIGHT)),
                )
                .on_hover_text("Close Layers panel");
            crate::widget_record::record_widget("layers_close", &response);
            if response.clicked() {
                *open = false;
            }
            ui.add_space(LAYERS_PADDING);
        });
    });
}

/// Draw one layer row and report what it asked for.
fn draw_layer_row(
    ui: &mut egui::Ui,
    tokens: &theme::Tokens,
    row: usize,
    layer: &LayerRow,
    selected: bool,
    can_toggle: bool,
    textures: &EditorTextures,
) -> Option<RowAction> {
    let (row_rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), LAYER_ROW_HEIGHT),
        Sense::hover(),
    );
    let hovered = ui.rect_contains_pointer(row_rect);
    let fill = if selected {
        tokens.accent.gamma_multiply(0.22)
    } else if hovered {
        tokens.surface
    } else {
        Color32::TRANSPARENT
    };
    ui.painter()
        .rect_filled(row_rect, theme::RADIUS_MD as f32, fill);

    let mut action = None;

    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(row_rect.shrink(LAYERS_PADDING * 0.5))
            .layout(Layout::left_to_right(Align::Center)),
    );
    child.spacing_mut().item_spacing.x = theme::SPACE_SM;

    let (thumb_rect, _) = child.allocate_exact_size(Vec2::splat(LAYER_THUMB_SIDE), Sense::hover());
    let texture = textures.layer_id(layer.id).unwrap_or(textures.placeholder);
    child.painter().image(
        texture,
        thumb_rect,
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        Color32::WHITE,
    );
    if !layer.visible {
        child
            .painter()
            .rect_filled(thumb_rect, 0.0, tokens.chrome.gamma_multiply(0.55));
    }

    let meta_width =
        (child.available_width() - 2.0 * crate::widgets::ICON_BUTTON_WIDTH - 2.0 * theme::SPACE_SM)
            .max(0.0);
    let dims = if layer.visible {
        format!("{} × {}", layer.size[0], layer.size[1])
    } else {
        format!("{} × {} · Hidden", layer.size[0], layer.size[1])
    };
    let meta = child.allocate_ui_with_layout(
        Vec2::new(meta_width, LAYER_ROW_HEIGHT),
        Layout::top_down(Align::Min),
        |ui| {
            let color = if layer.visible {
                tokens.fg
            } else {
                tokens.muted
            };
            ui.add(
                egui::Label::new(
                    RichText::new(format!("{}\n{}", layer.name, dims))
                        .small()
                        .color(color),
                )
                .sense(Sense::click()),
            )
        },
    );
    crate::widget_record::record_widget(row_key(&LAYER_ROW_KEYS, row), &meta.inner);
    if meta.inner.clicked() {
        action = Some(RowAction::Select);
    }

    let eye = child.add_enabled(can_toggle, |ui: &mut egui::Ui| {
        crate::widgets::icon_button(
            ui,
            if layer.visible {
                Icon::Eye
            } else {
                Icon::EyeOff
            },
            if layer.visible {
                "Hide layer"
            } else {
                "Show layer"
            },
            false,
        )
    });
    crate::widget_record::record_widget(row_key(&LAYER_EYE_KEYS, row), &eye);
    if eye.clicked() {
        action = Some(RowAction::Toggle);
    }

    let delete = child.add_enabled(can_toggle, |ui: &mut egui::Ui| {
        crate::widgets::icon_button(ui, Icon::X, "Delete layer", false)
    });
    crate::widget_record::record_widget(row_key(&LAYER_DELETE_KEYS, row), &delete);
    if delete.clicked() {
        action = Some(RowAction::Remove);
    }

    action
}

/// Draw the `Order` footer with the up and down buttons.
fn draw_footer(ui: &mut egui::Ui, state: &mut EditorState) {
    let tokens = theme::tokens(ui.ctx());
    ui.add_space(LAYERS_PADDING * 0.5);
    ui.horizontal(|ui| {
        ui.add_space(LAYERS_PADDING);
        ui.label(RichText::new("Order").small().color(tokens.muted));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(LAYERS_PADDING);
            let down = crate::widgets::icon_button(ui, Icon::ArrowDown, "Move layer down", false);
            crate::widget_record::record_widget("layers_order_down", &down);
            if down.clicked()
                && let Err(err) = state.move_selected_layer_down()
            {
                state.set_status(err.to_string(), true);
            }
            let up = crate::widgets::icon_button(ui, Icon::ArrowUp, "Move layer up", false);
            crate::widget_record::record_widget("layers_order_up", &up);
            if up.clicked()
                && let Err(err) = state.move_selected_layer_up()
            {
                state.set_status(err.to_string(), true);
            }
        });
    });
    ui.add_space(LAYERS_PADDING * 0.5);
}

#[cfg(test)]
#[path = "layers_tests.rs"]
mod tests;
