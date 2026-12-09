use crate::editor_state::{ActiveDraft, EditorState, MIN_LAYERS_FOR_PANEL, ToolKind};

use super::EditorAction;
use super::canvas::ZOOM_STEP;
use super::text_edit::{focused_text_field, inline_text_id};
use super::toolbar::TOOL_BINDINGS;

/// Select a toolbar tool from an unmodified letter key press.
///
/// The tool letters type into the inline label and the two resize fields
/// while one of them owns the keyboard, instead of switching tools. A field
/// that was focused at the end of the previous frame keeps the letters until a
/// pressed Escape, or an Enter that ends its editing, releases them; the walk
/// follows the event order, so a letter after such a key still selects its tool.
fn select_tool_from_letter(
    ctx: &egui::Context,
    state: &mut EditorState,
    mut owner: Option<egui::Id>,
) {
    if owner.is_none() && focused_text_field(ctx).is_some() {
        return;
    }

    let pressed_tools: Vec<ToolKind> = ctx.input(|input| {
        let mut pressed = Vec::new();
        for event in &input.events {
            match event {
                egui::Event::Key {
                    key: egui::Key::Enter,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    let releases = match owner {
                        Some(id) if id == inline_text_id() => {
                            modifiers.is_none() || modifiers.command
                        }
                        Some(_) => modifiers.is_none(),
                        None => false,
                    };
                    if releases {
                        owner = None;
                    }
                }
                egui::Event::Key {
                    key: egui::Key::Escape,
                    pressed: true,
                    ..
                } => owner = None,
                egui::Event::Key {
                    key,
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } if modifiers.is_none() && owner.is_none() => {
                    if let Some(binding) = TOOL_BINDINGS.iter().find(|binding| binding.2 == *key) {
                        pressed.push(binding.0);
                    }
                }
                _ => {}
            }
        }
        pressed
    });

    let tool_changed = !pressed_tools.is_empty();
    for tool in pressed_tools {
        state.select_tool(tool);
    }
    if tool_changed {
        // A tool key cancels the draft; the press that owned it must not start
        // another stroke under the new tool.
        state.gestures.clear_shape_press();
    }
}

fn is_shortcut(input: &egui::InputState, key: egui::Key, command: bool, shift: bool) -> bool {
    let from_event = input.events.iter().any(|event| {
        matches!(
            event,
            egui::Event::Key {
                key: event_key,
                pressed: true,
                modifiers,
                ..
            } if *event_key == key
                && modifiers.command == command
                && modifiers.shift == shift
        )
    });

    from_event
        || (input.key_pressed(key)
            && input.modifiers.command == command
            && input.modifiers.shift == shift)
}

pub(super) fn handle_shortcuts(
    ctx: &egui::Context,
    state: &mut EditorState,
    action: &mut EditorAction,
    upload_menu_was_open: bool,
    text_field_owner: Option<egui::Id>,
) {
    let escape = ctx.input(|input| input.key_pressed(egui::Key::Escape));

    if escape && !upload_menu_was_open {
        let annotation_edit = matches!(
            state.active_draft,
            Some(ActiveDraft::AnnotationDrag { .. } | ActiveDraft::SizeEdit { .. })
        );
        if state.active_draft.is_some() {
            state.cancel_draft();
        } else if state.resize_popover.is_some() {
            state.close_resize_popover();
        }
        if annotation_edit {
            state.gestures.suppress_gesture_until_release();
        }
        state.clear_selection();
    }

    select_tool_from_letter(ctx, state, text_field_owner);

    let text_field_protected = focused_text_field(ctx).is_some() || text_field_owner.is_some();
    if !text_field_protected
        && ctx.input(|input| {
            input.key_pressed(egui::Key::Backspace) || input.key_pressed(egui::Key::Delete)
        })
        && let Err(err) = state.delete_selection()
    {
        state.set_status(err.to_string(), true);
    }

    if !super::editor_text_field_has_focus(ctx)
        && ctx.input(|input| is_shortcut(input, egui::Key::V, true, false))
    {
        *action = EditorAction::PasteFromClipboard;
    }

    if ctx.wants_keyboard_input() {
        return;
    }

    if state.document.layers().len() >= MIN_LAYERS_FOR_PANEL
        && ctx.input(|input| {
            input.events.iter().any(|event| {
                matches!(
                    event,
                    egui::Event::Key {
                        key: egui::Key::L,
                        pressed: true,
                        repeat: false,
                        modifiers,
                        ..
                    } if modifiers.is_none()
                )
            })
        })
    {
        state.layers_panel_open = !state.layers_panel_open;
    }

    let (enter, copy, save, undo, redo, zoom_in, zoom_out, zoom_reset) = ctx.input(|input| {
        (
            input.key_pressed(egui::Key::Enter),
            input
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::Copy))
                || is_shortcut(input, egui::Key::C, true, false),
            is_shortcut(input, egui::Key::S, true, false),
            is_shortcut(input, egui::Key::Z, true, false),
            is_shortcut(input, egui::Key::Z, true, true),
            is_shortcut(input, egui::Key::Plus, true, true)
                || is_shortcut(input, egui::Key::Plus, true, false)
                || is_shortcut(input, egui::Key::Equals, true, false),
            is_shortcut(input, egui::Key::Minus, true, false),
            is_shortcut(input, egui::Key::Num0, true, false),
        )
    });

    let history_step = if redo {
        state.redo()
    } else if undo {
        state.undo()
    } else {
        false
    };
    if history_step {
        // Undo and redo cancel the draft; its press must not revive it.
        state.gestures.clear_shape_press();
    }

    if zoom_in {
        state.zoom_by(ZOOM_STEP);
    }
    if zoom_out {
        state.zoom_by(1.0 / ZOOM_STEP);
    }
    if zoom_reset {
        state.reset_zoom();
    }

    if enter
        && matches!(state.active_draft, Some(ActiveDraft::Crop { .. }))
        && let Err(err) = state.confirm_crop()
    {
        state.set_status(err.to_string(), true);
    }

    let drawing = state.holds_live_canvas_gesture();
    if copy && !drawing && !egui::text_selection::LabelSelectionState::load(ctx).has_selection() {
        *action = EditorAction::Copy;
    }
    if save {
        *action = EditorAction::Save;
    }
}

#[cfg(test)]
#[path = "shortcuts_tests.rs"]
mod tests;
