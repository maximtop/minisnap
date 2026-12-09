//! Readers of the ordered primary pointer events in one frame's input.

use egui::Pos2;

/// First primary button release in this frame's input and its modifiers.
///
/// A frame can hold an old release, a new press, and another release. The first
/// release ends the live gesture; later releases belong to the next one.
pub(super) fn release_pointer_event(ctx: &egui::Context) -> Option<(Pos2, egui::Modifiers)> {
    ctx.input(|input| {
        input.events.iter().find_map(|event| match event {
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers,
            } => Some((*pos, *modifiers)),
            _ => None,
        })
    })
}

/// Position of the first primary button release in this frame's input, if any.
pub(super) fn release_pointer_pos(ctx: &egui::Context) -> Option<Pos2> {
    release_pointer_event(ctx).map(|(pos, _)| pos)
}

/// Position of the primary button press in this frame's input, if any.
pub(super) fn press_pointer_pos(ctx: &egui::Context) -> Option<Pos2> {
    ctx.input(|input| {
        input.events.iter().rev().find_map(|event| match event {
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                ..
            } => Some(*pos),
            _ => None,
        })
    })
}

/// Modifiers carried by the primary button press in this frame's input.
///
/// The press event, not the frame-global modifier snapshot, is what the user
/// held when the gesture started; a modifier released later in the frame must
/// not change the latched fill or spotlight mode.
pub(super) fn press_modifiers(ctx: &egui::Context) -> egui::Modifiers {
    ctx.input(|input| {
        input
            .events
            .iter()
            .rev()
            .find_map(|event| match event {
                egui::Event::PointerButton {
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers,
                    ..
                } => Some(*modifiers),
                _ => None,
            })
            .unwrap_or_default()
    })
}

/// First primary release after the last primary press, with its modifiers.
///
/// A press can arm a new drag in the same frame that a release arrives; only a
/// release after the press belongs to that drag, never the one that ended the
/// previous gesture. A frame with no press in its events has no such release.
pub(super) fn release_after_press(ctx: &egui::Context) -> Option<(Pos2, egui::Modifiers)> {
    ctx.input(|input| {
        let last_press = input.events.iter().rposition(|event| {
            matches!(
                event,
                egui::Event::PointerButton {
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    ..
                }
            )
        })?;
        input.events[last_press + 1..]
            .iter()
            .find_map(|event| match event {
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers,
                } => Some((*pos, *modifiers)),
                _ => None,
            })
    })
}

/// Whether a primary press comes after the first primary release this frame.
///
/// The release ends the old gesture; a press later in the same frame must still
/// reach the normal press handling instead of being dropped with it.
pub(super) fn primary_press_after_release(ctx: &egui::Context) -> bool {
    ctx.input(|input| {
        let Some(release) = input.events.iter().position(|event| {
            matches!(
                event,
                egui::Event::PointerButton {
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    ..
                }
            )
        }) else {
            return false;
        };
        input.events[release + 1..].iter().any(|event| {
            matches!(
                event,
                egui::Event::PointerButton {
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    ..
                }
            )
        })
    })
}

/// Whether the pointer travelled farther from the press than egui's click
/// distance.
///
/// `is_decidedly_dragging` is false in a frame that holds both the release and a
/// new press, and egui forgets the press origin when a secondary button is
/// released, so the distance from the gesture's own screen press classifies the
/// move. Screen points keep the threshold independent of the zoom.
pub(super) fn travelled_past_click_distance(
    ctx: &egui::Context,
    press: Pos2,
    pointer: Pos2,
) -> bool {
    let max_click_distance = ctx.options(|options| options.input_options.max_click_dist);
    press.distance(pointer) > max_click_distance
}
