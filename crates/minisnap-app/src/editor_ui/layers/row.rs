//! One layer row of the `Layers` panel: its layout, thumbnail, and buttons.

use egui::{Align, Color32, Layout, Pos2, Rect, RichText, Sense, TextureId, Vec2};
use minisnap_core::document::LayerId;

use crate::document_texture::EditorTextures;
use crate::icons::Icon;
use crate::theme;
use crate::widgets::{ICON_BUTTON_WIDTH, icon_button};

use super::reorder::drag_id;
use super::{LAYERS_PADDING, LayerRow};

/// Height of one layer row, in points.
const LAYER_ROW_HEIGHT: f32 = 44.0;

/// Side of a layer thumbnail, in points.
const LAYER_THUMB_SIDE: f32 = 28.0;

/// Gap between a panel edge and a row's highlight.
const LAYER_ROW_INSET: f32 = LAYERS_PADDING / 2.0;

/// Gap between the eye and delete icon buttons in a row.
const LAYER_BUTTON_GAP: f32 = theme::SPACE_SM;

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

/// Static record key for a row position, or `None` past the recorded rows.
fn row_key(keys: &'static [&'static str; 8], row: usize) -> Option<&'static str> {
    keys.get(row).copied()
}

/// What one row asked for.
pub(super) enum RowAction {
    Select,
    Toggle,
    Remove,
}

/// Where the parts of one row sit. Every row of the panel shares these
/// columns, whatever its text.
pub(super) struct RowLayout {
    pub(super) highlight: Rect,
    thumb: Rect,
    text: Rect,
    pub(super) eye: Rect,
    pub(super) delete: Rect,
}

/// Lay out one row inside `slot`, the full-width strip the panel gave it.
fn row_layout(slot: Rect) -> RowLayout {
    let content = slot.shrink2(Vec2::new(LAYERS_PADDING, 0.0));
    let centre_y = content.center().y;
    let button = Vec2::new(ICON_BUTTON_WIDTH, theme::CONTROL_HEIGHT);

    let thumb = Rect::from_min_size(
        Pos2::new(content.left(), centre_y - LAYER_THUMB_SIDE / 2.0),
        Vec2::splat(LAYER_THUMB_SIDE),
    );
    let delete = Rect::from_min_size(
        Pos2::new(content.right() - button.x, centre_y - button.y / 2.0),
        button,
    );
    let eye = delete.translate(Vec2::new(-(button.x + LAYER_BUTTON_GAP), 0.0));
    let text = Rect::from_min_max(
        Pos2::new(thumb.right() + theme::SPACE_SM, content.top()),
        Pos2::new(eye.left() - theme::SPACE_SM, content.bottom()),
    );

    RowLayout {
        highlight: slot.shrink2(Vec2::new(LAYER_ROW_INSET, 0.0)),
        thumb,
        text,
        eye,
        delete,
    }
}

/// Fit a layer's pixel `size` inside `outer` by aspect ratio and centre it.
pub(super) fn thumbnail_fit(outer: Rect, size: [u32; 2]) -> Rect {
    let width = size[0].max(1) as f32;
    let height = size[1].max(1) as f32;
    let scale = (outer.width() / width).min(outer.height() / height);
    Rect::from_center_size(outer.center(), Vec2::new(width * scale, height * scale))
}

/// Paint one layer's thumbnail into `rect`, letterboxed by aspect ratio, and
/// dim it with `dim` when the layer is hidden.
pub(super) fn paint_layer_thumbnail(
    painter: &egui::Painter,
    rect: Rect,
    size: [u32; 2],
    texture: TextureId,
    dim: Option<Color32>,
) {
    let fitted = thumbnail_fit(rect, size);
    painter.image(
        texture,
        fitted,
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        Color32::WHITE,
    );
    if let Some(color) = dim {
        painter.rect_filled(fitted, 0.0, color);
    }
}

/// Draw one layer row and report what it asked for, its interaction, its
/// layout, and whether a reorder drag started on the row body.
pub(super) fn draw_layer_row(
    ui: &mut egui::Ui,
    tokens: &theme::Tokens,
    row: usize,
    layer: &LayerRow,
    selected: bool,
    can_toggle: bool,
    textures: &EditorTextures,
) -> (Option<RowAction>, egui::Response, RowLayout, bool) {
    let drag = ui
        .ctx()
        .data(|data| data.get_temp::<Option<LayerId>>(drag_id()))
        .flatten();
    let drag_active = drag.is_some();
    let dragging = drag == Some(layer.id);
    let (slot, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), LAYER_ROW_HEIGHT),
        Sense::hover(),
    );
    let layout = row_layout(slot);

    // The row senses the click before its buttons are added, so a button
    // press goes to the button and everything else in the row selects.
    let row_response = ui.interact(
        layout.highlight,
        ui.id().with(("layer_row", row)),
        Sense::click_and_drag(),
    );
    if let Some(key) = row_key(&LAYER_ROW_KEYS, row) {
        crate::widget_record::record_widget(key, &row_response);
    }
    let fill = if selected {
        tokens.accent.gamma_multiply(0.22)
    } else if !drag_active && ui.rect_contains_pointer(layout.highlight) {
        tokens.surface
    } else {
        Color32::TRANSPARENT
    };
    ui.painter()
        .rect_filled(layout.highlight, theme::RADIUS_MD as f32, fill);

    let mut action = row_response.clicked().then_some(RowAction::Select);

    let texture = textures
        .thumbnail_id(layer.id)
        .unwrap_or(textures.placeholder);
    let dim = (!layer.visible).then(|| tokens.chrome.gamma_multiply(0.55));
    paint_layer_thumbnail(ui.painter(), layout.thumb, layer.size, texture, dim);

    let dims = if layer.visible {
        format!("{} × {}", layer.size[0], layer.size[1])
    } else {
        format!("{} × {} · Hidden", layer.size[0], layer.size[1])
    };
    let color = if layer.visible {
        tokens.fg
    } else {
        tokens.muted
    };
    // The label wraps inside its column instead of pushing the buttons, and
    // the layout centres whatever height it ends up with.
    let mut text = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(layout.text)
            .layout(Layout::left_to_right(Align::Center)),
    );
    text.add(
        egui::Label::new(
            RichText::new(format!("{}\n{}", layer.name, dims))
                .small()
                .color(color),
        )
        .wrap()
        .selectable(false),
    );

    let eye_icon = if layer.visible {
        Icon::Eye
    } else {
        Icon::EyeOff
    };
    let eye_tooltip = if layer.visible {
        "Hide layer"
    } else {
        "Show layer"
    };
    let eye = row_button(ui, layout.eye, can_toggle, eye_icon, eye_tooltip);
    if let Some(key) = row_key(&LAYER_EYE_KEYS, row) {
        crate::widget_record::record_widget(key, &eye);
    }
    if eye.clicked() {
        action = Some(RowAction::Toggle);
    }

    let delete = row_button(ui, layout.delete, can_toggle, Icon::X, "Delete layer");
    if let Some(key) = row_key(&LAYER_DELETE_KEYS, row) {
        crate::widget_record::record_widget(key, &delete);
    }
    if delete.clicked() {
        action = Some(RowAction::Remove);
    }

    // The row is drawn under the pointer, so a press on a button must not
    // start a reorder that would swallow the button's own click.
    let press_on_button = ui
        .ctx()
        .input(|input| input.pointer.press_origin())
        .is_some_and(|origin| layout.eye.contains(origin) || layout.delete.contains(origin));
    let drag_started =
        row_response.drag_started_by(egui::PointerButton::Primary) && !press_on_button;

    if dragging {
        ui.painter().rect_filled(
            layout.highlight,
            theme::RADIUS_MD as f32,
            tokens.chrome.gamma_multiply(0.7),
        );
    }

    (action, row_response, layout, drag_started)
}

/// Draw an icon button in the exact `rect` a row reserved for it.
fn row_button(
    ui: &mut egui::Ui,
    rect: Rect,
    enabled: bool,
    icon: Icon,
    tooltip: &str,
) -> egui::Response {
    let mut slot = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    if !enabled {
        slot.disable();
    }
    icon_button(&mut slot, icon, tooltip, false)
}
