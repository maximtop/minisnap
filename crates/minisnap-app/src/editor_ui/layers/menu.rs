//! Context menu of one `Layers` panel row.

use egui::Pos2;
use minisnap_core::document::LayerId;

use crate::editor_state::EditorState;
use crate::theme;

/// Padding on both sides of a context menu row, so its focus ring fits inside
/// the menu.
const LAYER_MENU_ROW_PADDING: f32 = 4.0;

/// Vertical gap between two rows of the context menu.
const LAYER_MENU_ROW_SPACING: f32 = 2.0;

/// One row of the layer context menu.
struct MenuEntry {
    /// Text the row shows.
    label: &'static str,
    /// Record key a headless test reads.
    record: &'static str,
    /// Model index a layer at `index` among `last + 1` layers moves to, or
    /// `None` when the layer cannot move that way.
    move_to: fn(usize, usize) -> Option<usize>,
}

/// Rows of the layer context menu, from the front of the stack to its back.
const LAYER_MENU: [MenuEntry; 4] = [
    MenuEntry {
        label: "Bring to Front",
        record: "layer_menu_front",
        move_to: |index, last| (index < last).then_some(last),
    },
    MenuEntry {
        label: "Bring Forward",
        record: "layer_menu_forward",
        move_to: |index, last| (index < last).then(|| index + 1),
    },
    MenuEntry {
        label: "Send Backward",
        record: "layer_menu_backward",
        move_to: |index, _| index.checked_sub(1),
    },
    MenuEntry {
        label: "Send to Back",
        record: "layer_menu_back",
        move_to: |index, _| (index > 0).then_some(0),
    },
];

/// Temporary-memory key of the open context menu's layer and anchor.
pub(super) fn menu_state_id() -> egui::Id {
    egui::Id::new("layers_context_menu_state")
}

/// Id of the layer context menu popup.
pub(super) fn menu_id() -> egui::Id {
    egui::Id::new("layers_context_menu")
}

/// Close the layer context menu if it is the open popup.
pub(crate) fn close_context_menu(ctx: &egui::Context) {
    if ctx.memory(|memory| memory.is_popup_open(menu_id())) {
        ctx.memory_mut(|memory| memory.close_popup());
    }
}

/// Draw the layer context menu while it is open.
pub(super) fn draw_context_menu(
    ctx: &egui::Context,
    state: &mut EditorState,
    opened_this_frame: bool,
) {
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

    let style = ctx.style();
    let frame = egui::Frame::popup(&style);
    let tokens = theme::tokens(ctx);
    let font = egui::TextStyle::Button.resolve(&style);
    let text_width = LAYER_MENU
        .iter()
        .map(|entry| {
            ctx.fonts(|fonts| {
                fonts
                    .layout_no_wrap(entry.label.to_owned(), font.clone(), tokens.fg)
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
        .sense(egui::Sense::CLICK | egui::Sense::DRAG)
        .show(ctx, |ui| {
            let shown = frame.show(ui, |ui| {
                egui::Frame::NONE
                    .inner_margin(LAYER_MENU_ROW_PADDING)
                    .show(ui, |ui| {
                        ui.set_max_width(row_width);
                        ui.spacing_mut().item_spacing.y = LAYER_MENU_ROW_SPACING;
                        for entry in &LAYER_MENU {
                            let target = (entry.move_to)(index, last);
                            let response = ui
                                .add_enabled_ui(target.is_some(), |ui| {
                                    crate::widgets::menu_row(ui, entry.label)
                                })
                                .inner;
                            crate::widget_record::record_widget(entry.record, &response);
                            if response.clicked() {
                                chosen = target;
                            }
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
