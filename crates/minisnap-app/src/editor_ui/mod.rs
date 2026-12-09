mod canvas;
mod crop;
mod fonts;
mod footer;
mod gestures;
mod input;
mod layers;
mod overlay;
mod paint;
mod resize;
mod shortcuts;
mod status;
mod text_edit;
mod toolbar;

use std::time::Instant;

use canvas::draw_canvas;
use footer::draw_action_bar;
#[cfg(feature = "gdrive")]
use footer::upload_destination_menu_id;
use minisnap_core::config::UploadDestination;
use resize::{RESIZE_POPOVER_OFFSET, draw_resize_popover};
use shortcuts::handle_shortcuts;
use text_edit::{focused_text_field, inline_text_id, take_inline_enter_committed};
use toolbar::draw_toolbar;

use crate::document_texture::EditorTextures;
use crate::editor_state::{ActiveDraft, EditorState};

pub(crate) use fonts::configure_egui_fonts;
pub(crate) use footer::FOOTER_SINGLE_ROW_WIDTH;
pub(crate) use toolbar::TOOLBAR_SINGLE_ROW_WIDTH;

/// Outcome the editor UI asks the window host to act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorAction {
    None,
    Copy,
    Save,
    Upload(UploadDestination),
    RetryUpload,
    /// Read the clipboard and add a valid image as a new layer.
    PasteFromClipboard,
    #[cfg(feature = "gdrive")]
    SelectUploadDestination(UploadDestination),
}

/// Whether an editor text field, not just any focused control, owns the keyboard.
///
/// `Context::wants_keyboard_input` is also true for a Tab-focused toolbar
/// button, which must not block a clipboard paste into the canvas.
pub(crate) fn editor_text_field_has_focus(ctx: &egui::Context) -> bool {
    ctx.memory(|memory| {
        memory.has_focus(inline_text_id())
            || memory.has_focus(resize::resize_width_input_id())
            || memory.has_focus(resize::resize_height_input_id())
    })
}

/// Per-context flag set when a text field owned the keyboard at the end of a frame.
fn text_field_owned_id() -> egui::Id {
    egui::Id::new("minisnap_text_field_owned")
}

/// Draw the toolbar, canvas, resize popover, and action bar, and report the requested action.
pub fn draw_editor_ui(
    ctx: &egui::Context,
    state: &mut EditorState,
    textures: &EditorTextures,
    scale_factor: f32,
    destination: UploadDestination,
) -> EditorAction {
    let mut action = EditorAction::None;
    let mut fit_requested = false;
    let now = Instant::now();
    state.set_window_scale_factor(scale_factor);
    let size_before = [state.document.width(), state.document.height()];
    #[cfg(feature = "gdrive")]
    let upload_menu_was_open =
        ctx.memory(|memory| memory.is_popup_open(upload_destination_menu_id()));
    #[cfg(not(feature = "gdrive"))]
    let upload_menu_was_open = false;
    // A text field that held the keyboard at the end of the previous frame owns
    // the letters of this frame until a pressed Escape, or an Enter that ends
    // its editing, releases them.
    let text_field_owner = ctx.data(|data| {
        data.get_temp::<Option<egui::Id>>(text_field_owned_id())
            .unwrap_or(None)
    });

    let resize_button = draw_toolbar(ctx, state);
    let bar_bottom = egui::containers::panel::PanelState::load(ctx, egui::Id::new("toolbar"))
        .map_or_else(|| ctx.available_rect().top(), |panel| panel.rect.bottom());
    draw_action_bar(ctx, state, destination, &mut fit_requested, &mut action);
    if state.layers_panel_open && state.document.layers().len() >= 2 {
        layers::draw_layers_panel(ctx, state, textures);
    } else {
        layers::close_context_menu(ctx);
    }
    draw_resize_popover(
        ctx,
        state,
        egui::pos2(resize_button.left(), bar_bottom + RESIZE_POPOVER_OFFSET),
        resize_button,
    );
    draw_canvas(
        ctx,
        state,
        textures,
        scale_factor,
        fit_requested,
        now,
        &mut action,
    );
    let enter_committed = take_inline_enter_committed(ctx);
    handle_shortcuts(
        ctx,
        state,
        &mut action,
        upload_menu_was_open,
        if enter_committed {
            None
        } else {
            text_field_owner
        },
    );

    if !matches!(state.active_draft, Some(ActiveDraft::Text(_))) {
        ctx.data_mut(|data| {
            data.remove::<egui::widgets::text_edit::TextEditState>(inline_text_id());
        });
        state.gestures.clear_inline_drag();
    }

    let text_field_owner_now = focused_text_field(ctx);
    ctx.data_mut(|data| data.insert_temp(text_field_owned_id(), text_field_owner_now));
    state
        .gestures
        .refresh_gesture_suppression(ctx.input(|input| input.pointer.primary_down()));

    if size_before != [state.document.width(), state.document.height()] {
        ctx.request_repaint();
    }

    action
}

#[cfg(test)]
mod test_helpers;

#[cfg(test)]
#[path = "editor_ui_tests.rs"]
mod tests;
