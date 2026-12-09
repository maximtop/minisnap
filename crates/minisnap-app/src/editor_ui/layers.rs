//! The collapsible right-side `Layers` panel.

use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align, Color32, Layout, PointerButton, Pos2, Rect, RichText, Sense, Stroke, StrokeKind,
    TextureId, Vec2,
};
use minisnap_core::document::LayerId;

use crate::document_texture::EditorTextures;
use crate::editor_state::EditorState;
use crate::icons::Icon;
use crate::theme;
use crate::widgets::{ICON_BUTTON_WIDTH, icon_button};

/// Width of the right-side `Layers` panel, in points.
pub(crate) const LAYERS_PANEL_WIDTH: f32 = 200.0;

/// Height of one layer row, in points.
const LAYER_ROW_HEIGHT: f32 = 44.0;

/// Side of a layer thumbnail, in points.
const LAYER_THUMB_SIDE: f32 = 28.0;

/// Gap between a panel edge and the content of the header and a row, so both
/// share one left and one right edge.
const LAYERS_PADDING: f32 = 8.0;

/// Gap between a panel edge and a row's highlight.
const LAYER_ROW_INSET: f32 = LAYERS_PADDING / 2.0;

/// Gap between two rows.
const LAYER_ROW_GAP: f32 = 4.0;

/// Gap between the eye and delete icon buttons in a row.
const LAYER_BUTTON_GAP: f32 = theme::SPACE_SM;

/// Cap height of Noto Sans, the bundled UI face, in em. egui exposes no cap
/// height, so the header centres the title's capitals this way.
const TITLE_CAP_HEIGHT_EM: f32 = 0.714;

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

/// Padding on both sides of a context menu row, so its focus ring fits inside
/// the menu.
const LAYER_MENU_ROW_PADDING: f32 = 4.0;

/// Vertical gap between two rows of the context menu.
const LAYER_MENU_ROW_SPACING: f32 = 2.0;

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
fn row_key(keys: &'static [&'static str; 8], row: usize) -> Option<&'static str> {
    keys.get(row).copied()
}

/// Temporary-memory key of the layer a drag is moving.
fn drag_id() -> egui::Id {
    egui::Id::new("layers_reorder_drag")
}

/// Temporary-memory key of the open context menu's layer and anchor.
fn menu_state_id() -> egui::Id {
    egui::Id::new("layers_context_menu_state")
}

/// Id of the layer context menu popup.
fn menu_id() -> egui::Id {
    egui::Id::new("layers_context_menu")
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
            // body it pressed, its travel, and the release that ended it.
            if dragging.is_none()
                && !ctx.input(|input| input.key_pressed(egui::Key::Escape))
                && let Some(press) = super::input::press_pointer_pos(ctx)
                && drop_area.is_some_and(|area| area.contains(press))
                && let Some((release, _)) = super::input::release_after_press(ctx)
                && super::input::travelled_past_click_distance(ctx, press, release)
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
                        input.pointer.button_released(PointerButton::Primary),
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
                    let pointer = super::input::release_after_press(ctx)
                        .map(|(pos, _)| pos)
                        .or(pointer);
                    if released
                        && let Some(pointer) = pointer
                        && drop_area.is_some_and(|area| area.contains(pointer))
                        && let Some(drag_index) = drag_index
                    {
                        let gap = insertion_gap(&row_rects, pointer.y);
                        // Removing the dragged row shifts every gap below it up by one.
                        let insert_display = if drag_index < gap { gap - 1 } else { gap };
                        if insert_display != drag_index {
                            let insert_display = insert_display.min(rows.len().saturating_sub(1));
                            reorder = Some((
                                id,
                                rows.len().saturating_sub(1).saturating_sub(insert_display),
                            ));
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

/// What one row asked for.
enum RowAction {
    Select,
    Toggle,
    Remove,
}

/// The row gap a pointer at `pointer_y` would drop into.
fn insertion_gap(rows: &[Rect], pointer_y: f32) -> usize {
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
fn draw_insertion_line(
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

/// Fit a layer's pixel `size` inside `outer` by aspect ratio and centre it.
fn thumbnail_fit(outer: Rect, size: [u32; 2]) -> Rect {
    let width = size[0].max(1) as f32;
    let height = size[1].max(1) as f32;
    let scale = (outer.width() / width).min(outer.height() / height);
    Rect::from_center_size(outer.center(), Vec2::new(width * scale, height * scale))
}

/// Paint one layer's thumbnail into `rect`, letterboxed by aspect ratio, and
/// dim it with `dim` when the layer is hidden.
fn paint_layer_thumbnail(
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

/// Draw the compact chip that follows the pointer while a row is dragged.
fn draw_row_ghost(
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
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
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

/// Where the parts of one row sit. Every row of the panel shares these
/// columns, whatever its text.
struct RowLayout {
    highlight: Rect,
    thumb: Rect,
    text: Rect,
    eye: Rect,
    delete: Rect,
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

/// Draw one layer row and report what it asked for, its interaction, its
/// layout, and whether a reorder drag started on the row body.
fn draw_layer_row(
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
    let drag_started = row_response.drag_started_by(PointerButton::Primary) && !press_on_button;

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

/// Close the layer context menu if it is the open popup.
pub(super) fn close_context_menu(ctx: &egui::Context) {
    if ctx.memory(|memory| memory.is_popup_open(menu_id())) {
        ctx.memory_mut(|memory| memory.close_popup());
    }
}

/// Draw the layer context menu while it is open.
fn draw_context_menu(ctx: &egui::Context, state: &mut EditorState, opened_this_frame: bool) {
    if !ctx.memory(|memory| memory.is_popup_open(menu_id())) {
        return;
    }
    let Some((id, anchor)) = ctx.data(|data| data.get_temp::<(LayerId, Pos2)>(menu_state_id()))
    else {
        ctx.memory_mut(|memory| memory.close_popup());
        return;
    };
    let Some(index) = state.document.layer_index(id) else {
        ctx.memory_mut(|memory| memory.close_popup());
        return;
    };
    let last = state.document.layers().len().saturating_sub(1);
    let can_front = index < last;
    let can_back = index > 0;

    let style = ctx.style();
    let frame = egui::Frame::popup(&style);
    let tokens = theme::tokens(ctx);
    let font = egui::TextStyle::Button.resolve(&style);
    let labels = [
        "Bring to Front",
        "Bring Forward",
        "Send Backward",
        "Send to Back",
    ];
    let text_width = labels
        .iter()
        .map(|label| {
            ctx.fonts(|fonts| {
                fonts
                    .layout_no_wrap((*label).to_owned(), font.clone(), tokens.fg)
                    .size()
                    .x
            })
        })
        .fold(0.0_f32, f32::max);
    let row_width = text_width + 2.0 * crate::widgets::MENU_ROW_PADDING;
    let mut chosen = None;

    let area = egui::Area::new(menu_id())
        .order(egui::Order::Foreground)
        .fixed_pos(anchor)
        .sense(Sense::CLICK | Sense::DRAG)
        .show(ctx, |ui| {
            let shown = frame.show(ui, |ui| {
                egui::Frame::NONE
                    .inner_margin(LAYER_MENU_ROW_PADDING)
                    .show(ui, |ui| {
                        ui.set_max_width(row_width);
                        ui.spacing_mut().item_spacing.y = LAYER_MENU_ROW_SPACING;
                        let front = ui
                            .add_enabled_ui(can_front, |ui| {
                                crate::widgets::menu_row(ui, "Bring to Front")
                            })
                            .inner;
                        crate::widget_record::record_widget("layer_menu_front", &front);
                        if front.clicked() {
                            chosen = Some(last);
                        }

                        let forward = ui
                            .add_enabled_ui(can_front, |ui| {
                                crate::widgets::menu_row(ui, "Bring Forward")
                            })
                            .inner;
                        crate::widget_record::record_widget("layer_menu_forward", &forward);
                        if forward.clicked() {
                            chosen = Some(index + 1);
                        }

                        let backward = ui
                            .add_enabled_ui(can_back, |ui| {
                                crate::widgets::menu_row(ui, "Send Backward")
                            })
                            .inner;
                        crate::widget_record::record_widget("layer_menu_backward", &backward);
                        if backward.clicked() {
                            chosen = Some(index.saturating_sub(1));
                        }

                        let back = ui
                            .add_enabled_ui(can_back, |ui| {
                                crate::widgets::menu_row(ui, "Send to Back")
                            })
                            .inner;
                        crate::widget_record::record_widget("layer_menu_back", &back);
                        if back.clicked() {
                            chosen = Some(0);
                        }
                    });
            });
            crate::widget_record::record_widget("layer_menu_panel", &shown.response);
        });

    let escape = ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    let clicked_outside = area.response.clicked_elsewhere();

    if let Some(to_index) = chosen {
        if let Err(err) = state.reorder_layer(id, to_index) {
            state.set_status(err.to_string(), true);
        }
        ctx.memory_mut(|memory| memory.close_popup());
    } else if !opened_this_frame && (escape || clicked_outside) {
        ctx.memory_mut(|memory| memory.close_popup());
    }
}

#[cfg(test)]
#[path = "layers_tests.rs"]
mod tests;
