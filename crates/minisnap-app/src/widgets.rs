//! The top and bottom bars each window draws its chrome in, and the
//! controls they share.

use std::ops::RangeInclusive;

use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Layout, Rect, Sense, Stroke, StrokeKind,
    UiBuilder, Vec2,
    text::{LayoutJob, TextFormat},
};

use crate::icons::{self, Icon};
use crate::theme;

/// Vertical padding above and below a bar's row, so one row of controls
/// fills `theme::BAR_HEIGHT`.
const BAR_VERTICAL_PADDING: f32 = (theme::BAR_HEIGHT - theme::CONTROL_HEIGHT) / 2.0;
/// Width of an icon button.
pub(crate) const ICON_BUTTON_WIDTH: f32 = 32.0;
/// Side of the square an icon is painted into.
const ICON_SIZE: f32 = 18.0;
/// Width of the outline that marks a selected icon button.
const SELECTED_OUTLINE_WIDTH: f32 = 1.0;
/// Width of the outline around a neutral button.
const BUTTON_OUTLINE_WIDTH: f32 = 1.0;
/// Diameter of a color swatch.
pub(crate) const SWATCH_SIZE: f32 = 18.0;
/// Corner radius that makes the focus ring around a swatch a circle.
const SWATCH_RADIUS: u8 = 9;
/// Width of the ring drawn inside a swatch.
const SWATCH_INNER_RING_WIDTH: f32 = 1.0;
/// How much `fg` shows in the ring inside a swatch.
const SWATCH_INNER_RING_MIX: f32 = 0.22;
/// Gap between a selected swatch and its outline.
const SWATCH_SELECTED_GAP: f32 = 2.0;
/// Width of the outline around a selected swatch.
const SWATCH_SELECTED_RING_WIDTH: f32 = 1.5;
/// How far the selected swatch's ring reaches beyond the swatch.
pub(crate) const SWATCH_RING_REACH: f32 = SWATCH_SELECTED_GAP + SWATCH_SELECTED_RING_WIDTH;
/// Diameter of the dot in a status pill.
const PILL_DOT_SIZE: f32 = 7.0;
/// Diameter of the spinner that replaces the dot of a busy status pill.
const PILL_SPINNER_SIZE: f32 = 9.0;
/// Gap between the dot and the text of a status pill.
const PILL_GAP: f32 = 6.0;
/// Padding inside the frame that groups a row of segments.
const SEGMENT_GROUP_PADDING: f32 = 2.0;
/// Corner radius of the frame that groups a row of segments.
const SEGMENT_GROUP_RADIUS: u8 = 8;
/// Gap between two segments in a group.
const SEGMENT_GAP: f32 = 2.0;
/// Height of one segment.
const SEGMENT_HEIGHT: f32 = 24.0;
/// Padding on the sides of a segment label.
const SEGMENT_PADDING: f32 = 11.0;
/// Corner radius of one segment.
const SEGMENT_RADIUS: u8 = 6;
/// Font size of a form group title.
const FORM_TITLE_SIZE: f32 = 12.0;
/// Gap between a form group title and its frame.
const FORM_TITLE_GAP: f32 = 6.0;
/// Width of the border around a form group frame.
const FORM_GROUP_BORDER_WIDTH: f32 = 1.0;
/// Width of the desktop leading label column of a form row.
const FORM_LABEL_WIDTH: f32 = 168.0;
/// Gap between the label column and the controls of a form row.
const FORM_LABEL_GAP: f32 = 12.0;
/// Padding on the sides of a form row.
const FORM_ROW_SIDE_PADDING: i8 = 12;
/// Padding above and below the content of a form row.
const FORM_ROW_VERTICAL_PADDING: i8 = 8;
/// Width of the divider drawn before a non-first form row.
const FORM_ROW_DIVIDER_WIDTH: f32 = 1.0;
/// Gap between the controls of a form row.
const FORM_CONTROL_GAP: f32 = 8.0;
/// Gap between a label and its controls when a form row stacks them.
const FORM_STACKED_GAP: f32 = 6.0;
/// Window width at or below which a form row stacks its label above its controls.
const FORM_STACK_WIDTH: f32 = 560.0;
/// Corner radius of a painted selection handle.
const CORNER_HANDLE_RADIUS: u8 = 2;
/// Width of the outline drawn inside a painted selection handle.
const CORNER_HANDLE_OUTLINE_WIDTH: f32 = 1.0;
/// Outline around every painted corner handle of a selection.
pub(crate) const CROP_HANDLE_OUTLINE: [u8; 4] = [20, 22, 24, 255];
/// Side of the icon painted inside an icon text button.
const ICON_TEXT_ICON_SIZE: f32 = 16.0;
/// Gap between the icon, the label and the shortcut of an icon text button.
const ICON_TEXT_GAP: f32 = 6.0;
/// Font size of the shortcut of an icon text button.
const ICON_TEXT_SHORTCUT_SIZE: f32 = 11.0;
/// Width of the divider between the two halves of a split button.
#[cfg(feature = "gdrive")]
const SPLIT_DIVIDER_WIDTH: f32 = 1.0;
/// Width of the chevron half of a split button.
#[cfg(feature = "gdrive")]
const SPLIT_CHEVRON_WIDTH: f32 = 28.0;
/// Side of the icons painted inside a split button.
#[cfg(feature = "gdrive")]
const SPLIT_ICON_SIZE: f32 = 16.0;
/// Gap between the icon and the label of a split button.
#[cfg(feature = "gdrive")]
const SPLIT_ICON_GAP: f32 = 8.0;
/// Corner radius of one menu row.
const MENU_ROW_RADIUS: u8 = 5;
/// Padding before the check slot and after the label of a menu row.
pub(crate) const MENU_ROW_PADDING: f32 = 9.0;
/// Width reserved for the check icon at the start of a menu row.
#[cfg(feature = "gdrive")]
pub(crate) const MENU_ROW_CHECK_SLOT: f32 = 14.0;
/// Gap between the check slot and the label of a menu row.
#[cfg(feature = "gdrive")]
const MENU_ROW_LABEL_GAP: f32 = 8.0;
/// Width of a switch track.
const SWITCH_WIDTH: f32 = 36.0;
/// Height of a switch track.
const SWITCH_HEIGHT: f32 = 20.0;
/// Corner radius of a switch track.
const SWITCH_RADIUS: u8 = 10;
/// Diameter of a switch thumb.
const SWITCH_THUMB_SIZE: f32 = 16.0;
/// Inset of the switch thumb from the track edge.
const SWITCH_THUMB_INSET: f32 = 2.0;
/// Horizontal distance the switch thumb travels between its two positions.
const SWITCH_THUMB_TRAVEL: f32 = SWITCH_WIDTH - 2.0 * SWITCH_THUMB_INSET - SWITCH_THUMB_SIZE;
/// Width of the slot a size slider occupies.
const SLIDER_WIDTH: f32 = 120.0;
/// Height of the rail of a size slider.
const SLIDER_RAIL_HEIGHT: f32 = 4.0;
/// Corner radius of the rail of a size slider.
const SLIDER_RAIL_RADIUS: u8 = 2;
/// Diameter of the thumb of a size slider.
const SLIDER_THUMB_SIZE: f32 = 14.0;
/// Width of the outline around the thumb of a size slider.
const SLIDER_THUMB_OUTLINE_WIDTH: f32 = 1.0;
/// Minimum width of a shortcut recorder field.
const RECORDER_MIN_WIDTH: f32 = 150.0;
/// Padding on the sides of a shortcut recorder field.
const RECORDER_SIDE_PADDING: f32 = 6.0;
/// Width of the border around a shortcut recorder field or a keycap.
const RECORDER_BORDER_WIDTH: f32 = 1.0;
/// Minimum side of one keycap.
const KEYCAP_MIN_SIZE: f32 = 20.0;
/// Padding on the sides of a keycap label.
const KEYCAP_TEXT_PADDING: f32 = 6.0;
/// Gap between two keycaps.
const KEYCAP_GAP: f32 = 4.0;
/// Corner radius of one keycap.
const KEYCAP_RADIUS: u8 = 5;
/// Font size of a keycap label and of an invalid specification.
const RECORDER_FONT_SIZE: f32 = 12.0;
/// The text an armed recorder shows.
const RECORDER_LISTENING_TEXT: &str = "Type shortcut…";
/// Keys that stay with the focused recorder while it listens.
const RECORDER_EVENT_FILTER: egui::EventFilter = egui::EventFilter {
    tab: true,
    horizontal_arrows: true,
    vertical_arrows: true,
    escape: true,
};

/// Draw the top bar of a window and let a drag on its background move the window.
pub fn top_bar<R>(
    ctx: &egui::Context,
    id: &'static str,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    bar(ctx, id, true, theme::TRAFFIC_LIGHTS_INSET, add_contents)
}

/// Draw the bottom bar of a window.
pub fn bottom_bar<R>(
    ctx: &egui::Context,
    id: &'static str,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    bar(ctx, id, false, theme::SPACE_MD, add_contents)
}

/// Reserve one whole group of a bar and let the caller fill it.
///
/// The group claims its full `width` in the wrapping bar before the caller
/// draws its controls, so a group never splits across rows. A `trailing`
/// group is right-aligned on the row it occupies.
pub fn bar_group<R>(
    ui: &mut egui::Ui,
    width: f32,
    gap: f32,
    trailing: bool,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    if trailing
        && ui.cursor().left() > ui.max_rect().left()
        && width > ui.available_size_before_wrap().x
    {
        ui.end_row();
    }
    if trailing {
        let slack = ui.available_size_before_wrap().x - width;
        if slack > 0.0 {
            ui.add_space(slack);
        }
    }

    let (_, rect) = ui.allocate_space(Vec2::new(width, theme::CONTROL_HEIGHT));
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    child.spacing_mut().item_spacing.x = gap;
    add(&mut child)
}

/// Draw an icon button and report how the user interacted with it.
pub fn icon_button(ui: &mut egui::Ui, icon: Icon, tooltip: &str, selected: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(ICON_BUTTON_WIDTH, theme::CONTROL_HEIGHT),
        Sense::click(),
    );
    let tokens = theme::tokens(ui.ctx());

    let fill = if response.is_pointer_button_down_on() || selected {
        translucent(tokens.fg, theme::PRESSED_MIX)
    } else if response.hovered() {
        translucent(tokens.fg, theme::HOVER_MIX)
    } else {
        Color32::TRANSPARENT
    };

    let painter = ui.painter();
    painter.rect_filled(rect, theme::RADIUS_MD, fill);
    if selected {
        painter.rect_stroke(
            rect,
            theme::RADIUS_MD,
            Stroke::new(SELECTED_OUTLINE_WIDTH, tokens.border_strong),
            StrokeKind::Inside,
        );
    }

    icons::paint(
        ui,
        icon,
        Rect::from_center_size(rect.center(), Vec2::splat(ICON_SIZE)),
        tokens.fg,
    );
    focus_ring(ui, &response, theme::RADIUS_MD);

    response.on_hover_text(tooltip)
}

/// Which of the two button styles a shared button is drawn in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    /// A control-colored button with an outline.
    Default,
    /// The filled accent button; a window has one.
    Primary,
}

/// Width of a text button, its label plus both side paddings.
pub(crate) fn button_width(ui: &egui::Ui, label: &str) -> f32 {
    let tokens = theme::tokens(ui.ctx());
    let font = egui::TextStyle::Button.resolve(ui.style());
    let label_width = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, tokens.fg)
        .size()
        .x;
    label_width + 2.0 * theme::SPACE_MD
}

/// Paint four corner handles inside a selection.
///
/// The crop tool and the recording area overlay share this, so both paint the
/// same handle at the corners of a chosen rectangle. Every painted square lies
/// inside that corner's hit area: the hit area is a
/// [`crate::editor_state::CROP_HANDLE_HIT_SIZE_PT`] square centred on the
/// corner, so only a quarter of it lies inside the selection, capped at
/// [`crate::editor_state::CROP_HANDLE_INSIDE_SHARE`] of each side, while the
/// painted side is at most
/// [`crate::editor_state::CROP_HANDLE_SIZE_PT`] and always inside the
/// selection. A control painted over a corner therefore covers part of the hit
/// area: the recording overlay gives the corner hit priority there, and the
/// crop strip is placed clear of the handles instead.
pub(crate) fn paint_corner_handles(
    painter: &egui::Painter,
    selection: Rect,
    side: f32,
    fill: Color32,
    outline: Color32,
) {
    if side <= 0.0 {
        return;
    }
    let radius = CORNER_HANDLE_RADIUS.min((side / 2.0) as u8);
    let handles = [
        Rect::from_min_size(selection.min, Vec2::splat(side)),
        Rect::from_min_size(
            egui::pos2(selection.max.x - side, selection.min.y),
            Vec2::splat(side),
        ),
        Rect::from_min_size(
            egui::pos2(selection.min.x, selection.max.y - side),
            Vec2::splat(side),
        ),
        Rect::from_min_size(selection.max - Vec2::splat(side), Vec2::splat(side)),
    ];
    for handle in handles {
        painter.rect(
            handle,
            radius,
            fill,
            Stroke::new(CORNER_HANDLE_OUTLINE_WIDTH, outline),
            StrokeKind::Inside,
        );
    }
}

/// Draw a text button and report how the user interacted with it.
pub fn button(ui: &mut egui::Ui, kind: ButtonKind, label: &str) -> egui::Response {
    let width = button_width(ui, label);
    button_sized(ui, kind, label, width)
}

/// Draw a text button with a chosen width and report its interaction.
///
/// A caller that reserved the width of a group uses this so the drawn button
/// ends where the reservation does.
pub fn button_sized(
    ui: &mut egui::Ui,
    kind: ButtonKind,
    label: &str,
    width: f32,
) -> egui::Response {
    let tokens = theme::tokens(ui.ctx());
    let font = egui::TextStyle::Button.resolve(ui.style());
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(width, theme::CONTROL_HEIGHT), Sense::click());

    let (fill, text_color) = match kind {
        ButtonKind::Default => {
            let fill = if response.is_pointer_button_down_on() {
                theme::mix(tokens.control, tokens.fg, theme::PRESSED_MIX)
            } else if response.hovered() {
                theme::mix(tokens.control, tokens.fg, theme::HOVER_MIX)
            } else {
                tokens.control
            };
            (fill, tokens.fg)
        }
        ButtonKind::Primary => {
            let fill = if response.is_pointer_button_down_on() || response.hovered() {
                tokens.accent_solid_hover
            } else {
                tokens.accent_solid
            };
            (fill, tokens.on_accent)
        }
    };

    let painter = ui.painter();
    painter.rect_filled(rect, theme::RADIUS_MD, fill);
    if matches!(kind, ButtonKind::Default) {
        painter.rect_stroke(
            rect,
            theme::RADIUS_MD,
            Stroke::new(BUTTON_OUTLINE_WIDTH, tokens.border_strong),
            StrokeKind::Inside,
        );
    }
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        font,
        text_color,
    );
    focus_ring(ui, &response, theme::RADIUS_MD);

    response
}

/// Draw a button with an icon, a label and an optional trailing shortcut.
///
/// `kind` picks the neutral or primary fill. An empty `shortcut` reserves no
/// gap, so the icon and label stay centred.
pub fn icon_text_button(
    ui: &mut egui::Ui,
    kind: ButtonKind,
    icon: Icon,
    label: &str,
    shortcut: &str,
    width: f32,
) -> egui::Response {
    let tokens = theme::tokens(ui.ctx());
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(width, theme::CONTROL_HEIGHT), Sense::click());

    let (fill, content, shortcut_color) = match kind {
        ButtonKind::Default => {
            let fill = if response.is_pointer_button_down_on() {
                theme::mix(tokens.control, tokens.fg, theme::PRESSED_MIX)
            } else if response.hovered() {
                theme::mix(tokens.control, tokens.fg, theme::HOVER_MIX)
            } else {
                tokens.control
            };
            (fill, tokens.fg, tokens.muted)
        }
        ButtonKind::Primary => {
            let fill = if response.is_pointer_button_down_on() || response.hovered() {
                tokens.accent_solid_hover
            } else {
                tokens.accent_solid
            };
            (fill, tokens.on_accent, tokens.on_accent)
        }
    };

    let font = egui::TextStyle::Button.resolve(ui.style());
    let shortcut_font = FontId::proportional(ICON_TEXT_SHORTCUT_SIZE);
    let painter = ui.painter();
    let label_width = painter
        .layout_no_wrap(label.to_owned(), font.clone(), content)
        .size()
        .x;
    let shortcut_width = painter
        .layout_no_wrap(shortcut.to_owned(), shortcut_font.clone(), shortcut_color)
        .size()
        .x;
    let has_shortcut = !shortcut.is_empty();
    let content_width = ICON_TEXT_ICON_SIZE
        + ICON_TEXT_GAP
        + label_width
        + if has_shortcut {
            ICON_TEXT_GAP + shortcut_width
        } else {
            0.0
        };
    let left = rect.center().x - content_width / 2.0;

    painter.rect_filled(rect, theme::RADIUS_MD, fill);
    if matches!(kind, ButtonKind::Default) {
        painter.rect_stroke(
            rect,
            theme::RADIUS_MD,
            Stroke::new(BUTTON_OUTLINE_WIDTH, tokens.border_strong),
            StrokeKind::Inside,
        );
    }

    let icon_rect = Rect::from_min_size(
        egui::pos2(left, rect.center().y - ICON_TEXT_ICON_SIZE / 2.0),
        Vec2::splat(ICON_TEXT_ICON_SIZE),
    );
    icons::paint(ui, icon, icon_rect, content);
    painter.text(
        egui::pos2(icon_rect.right() + ICON_TEXT_GAP, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        content,
    );
    if has_shortcut {
        painter.text(
            egui::pos2(
                icon_rect.right() + ICON_TEXT_GAP + label_width + ICON_TEXT_GAP,
                rect.center().y,
            ),
            Align2::LEFT_CENTER,
            shortcut,
            shortcut_font,
            shortcut_color,
        );
    }
    focus_ring(ui, &response, theme::RADIUS_MD);

    response
}

/// Draw a borderless button for a secondary action such as a zoom reset.
pub fn ghost_button(ui: &mut egui::Ui, label: &str, width: f32) -> egui::Response {
    let tokens = theme::tokens(ui.ctx());
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(width, theme::CONTROL_HEIGHT), Sense::click());

    let fill = if response.is_pointer_button_down_on() {
        translucent(tokens.fg, theme::PRESSED_MIX)
    } else if response.hovered() {
        translucent(tokens.fg, theme::HOVER_MIX)
    } else {
        Color32::TRANSPARENT
    };

    let font = egui::TextStyle::Button.resolve(ui.style());
    let painter = ui.painter();
    painter.rect_filled(rect, theme::RADIUS_MD, fill);
    painter.text(rect.center(), Align2::CENTER_CENTER, label, font, tokens.fg);
    focus_ring(ui, &response, theme::RADIUS_MD);

    response
}

/// Fill of one half of a split button in its current interaction state.
#[cfg(feature = "gdrive")]
fn split_fill(response: &egui::Response, tokens: &theme::Tokens) -> Color32 {
    if response.is_pointer_button_down_on() || response.hovered() {
        tokens.accent_solid_hover
    } else {
        tokens.accent_solid
    }
}

/// Draw a primary button with an attached menu half and report each half's interaction.
///
/// `icon` is painted before the label and `id_salt` keeps the two halves'
/// ids unique among the split buttons of one window.
#[cfg(feature = "gdrive")]
pub fn split_button(
    ui: &mut egui::Ui,
    label: &str,
    width: f32,
    enabled: bool,
    icon: Icon,
    id_salt: &str,
) -> (egui::Response, egui::Response) {
    let tokens = theme::tokens(ui.ctx());
    let (_, rect) = ui.allocate_space(Vec2::new(width, theme::CONTROL_HEIGHT));
    let main_width = (width - SPLIT_DIVIDER_WIDTH - SPLIT_CHEVRON_WIDTH).max(0.0);
    let main_rect = Rect::from_min_size(rect.min, Vec2::new(main_width, theme::CONTROL_HEIGHT));
    let chevron_rect = Rect::from_min_max(
        egui::pos2(rect.right() - SPLIT_CHEVRON_WIDTH, rect.top()),
        rect.max,
    );
    let main_id = ui.id().with(format!("{id_salt}_main"));
    let chevron_id = ui.id().with(format!("{id_salt}_chevron"));
    let font = egui::TextStyle::Button.resolve(ui.style());

    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center)),
    );

    let main = child.add_enabled(enabled, |ui: &mut egui::Ui| {
        let response = ui.interact(main_rect, main_id, Sense::click());
        let painter = ui.painter();
        painter.rect_filled(
            main_rect,
            CornerRadius {
                nw: theme::RADIUS_MD,
                ne: 0,
                sw: theme::RADIUS_MD,
                se: 0,
            },
            split_fill(&response, tokens),
        );

        let label_width = painter
            .layout_no_wrap(label.to_owned(), font.clone(), tokens.on_accent)
            .size()
            .x;
        let content_width = SPLIT_ICON_SIZE + SPLIT_ICON_GAP + label_width;
        let content_left = main_rect.center().x - content_width / 2.0;
        let icon_rect = Rect::from_min_size(
            egui::pos2(content_left, main_rect.center().y - SPLIT_ICON_SIZE / 2.0),
            Vec2::splat(SPLIT_ICON_SIZE),
        );
        icons::paint(ui, icon, icon_rect, tokens.on_accent);
        painter.text(
            egui::pos2(icon_rect.right() + SPLIT_ICON_GAP, main_rect.center().y),
            Align2::LEFT_CENTER,
            label,
            font.clone(),
            tokens.on_accent,
        );
        response
    });

    let chevron = child.add_enabled(enabled, |ui: &mut egui::Ui| {
        let response = ui.interact(chevron_rect, chevron_id, Sense::click());
        ui.painter().rect_filled(
            chevron_rect,
            CornerRadius {
                nw: 0,
                ne: theme::RADIUS_MD,
                sw: 0,
                se: theme::RADIUS_MD,
            },
            split_fill(&response, tokens),
        );
        icons::paint(
            ui,
            Icon::Chevron,
            Rect::from_center_size(chevron_rect.center(), Vec2::splat(SPLIT_ICON_SIZE)),
            tokens.on_accent,
        );
        response
    });

    focus_ring(ui, &main, theme::RADIUS_MD);
    focus_ring(ui, &chevron, theme::RADIUS_MD);

    (main, chevron)
}

/// Draw one selectable row of a menu with a reserved check slot.
#[cfg(feature = "gdrive")]
pub fn checked_menu_row(ui: &mut egui::Ui, label: &str, checked: bool) -> egui::Response {
    let tokens = theme::tokens(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), theme::CONTROL_HEIGHT),
        Sense::click(),
    );

    let fill = if response.is_pointer_button_down_on() {
        translucent(tokens.fg, theme::PRESSED_MIX)
    } else if response.hovered() {
        translucent(tokens.fg, theme::HOVER_MIX)
    } else {
        Color32::TRANSPARENT
    };

    let painter = ui.painter();
    painter.rect_filled(rect, MENU_ROW_RADIUS, fill);

    let slot = Rect::from_min_size(
        egui::pos2(
            rect.left() + MENU_ROW_PADDING,
            rect.center().y - MENU_ROW_CHECK_SLOT / 2.0,
        ),
        Vec2::splat(MENU_ROW_CHECK_SLOT),
    );
    if checked {
        icons::paint(ui, Icon::Check, slot, tokens.fg);
    }

    painter.text(
        egui::pos2(slot.right() + MENU_ROW_LABEL_GAP, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        egui::TextStyle::Button.resolve(ui.style()),
        tokens.fg,
    );
    focus_ring(ui, &response, MENU_ROW_RADIUS);

    response
}

/// Draw one selectable menu row with no check slot.
///
/// The label starts at the normal row padding, so a menu that never carries a
/// check mark does not indent its labels.
pub fn menu_row(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let tokens = theme::tokens(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), theme::CONTROL_HEIGHT),
        Sense::click(),
    );

    let fill = if response.is_pointer_button_down_on() {
        translucent(tokens.fg, theme::PRESSED_MIX)
    } else if response.hovered() {
        translucent(tokens.fg, theme::HOVER_MIX)
    } else {
        Color32::TRANSPARENT
    };

    let painter = ui.painter();
    painter.rect_filled(rect, MENU_ROW_RADIUS, fill);
    painter.text(
        egui::pos2(rect.left() + MENU_ROW_PADDING, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        egui::TextStyle::Button.resolve(ui.style()),
        tokens.fg,
    );
    focus_ring(ui, &response, MENU_ROW_RADIUS);

    response
}

/// Draw a color swatch and report how the user interacted with it.
pub fn swatch(ui: &mut egui::Ui, color: Color32, selected: bool, name: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(SWATCH_SIZE), Sense::click());
    let tokens = theme::tokens(ui.ctx());
    let center = rect.center();
    let radius = SWATCH_SIZE / 2.0;
    let painter = ui.painter();

    if selected {
        painter.circle_stroke(
            center,
            radius + SWATCH_SELECTED_GAP / 2.0,
            Stroke::new(SWATCH_SELECTED_GAP, tokens.chrome),
        );
        painter.circle_stroke(
            center,
            radius + SWATCH_SELECTED_GAP + SWATCH_SELECTED_RING_WIDTH / 2.0,
            Stroke::new(SWATCH_SELECTED_RING_WIDTH, tokens.fg),
        );
    }

    painter.circle_filled(center, radius, color);
    painter.circle_stroke(
        center,
        radius - SWATCH_INNER_RING_WIDTH / 2.0,
        Stroke::new(
            SWATCH_INNER_RING_WIDTH,
            translucent(tokens.fg, SWATCH_INNER_RING_MIX),
        ),
    );
    focus_ring(ui, &response, SWATCH_RADIUS);

    response.on_hover_text(name)
}

/// Draw a numeric size slider and report how the user interacted with it.
///
/// The pointer sets the value between the two end points of the rail, rounded
/// to the nearest `step`. A focused slider takes the left and right arrows as
/// one step each.
pub fn size_slider(
    ui: &mut egui::Ui,
    id: egui::Id,
    value: &mut f32,
    range: RangeInclusive<f32>,
    step: f32,
) -> egui::Response {
    let tokens = theme::tokens(ui.ctx());
    let (_, rect) = ui.allocate_space(Vec2::new(SLIDER_WIDTH, theme::CONTROL_HEIGHT));
    let mut response = ui.interact(rect, id, Sense::click_and_drag());

    let min = *range.start();
    let max = *range.end();
    let step = step.max(f32::EPSILON);
    let left = rect.left() + SLIDER_THUMB_SIZE / 2.0;
    let right = rect.right() - SLIDER_THUMB_SIZE / 2.0;
    let span = (right - left).max(f32::EPSILON);
    let snap = |raw: f32| -> f32 { (((raw - min) / step).round() * step + min).clamp(min, max) };

    let mut changed = false;
    if let Some(pointer) = response.interact_pointer_pos() {
        let fraction = ((pointer.x - left) / span).clamp(0.0, 1.0);
        let next = snap(min + fraction * (max - min));
        if (next - *value).abs() > f32::EPSILON {
            *value = next;
            changed = true;
        }
    }

    if response.has_focus() {
        ui.ctx().memory_mut(|memory| {
            memory.set_focus_lock_filter(
                id,
                egui::EventFilter {
                    horizontal_arrows: true,
                    ..Default::default()
                },
            );
        });

        let steps = ui.input(|input| {
            input.num_presses(egui::Key::ArrowRight) as f32
                - input.num_presses(egui::Key::ArrowLeft) as f32
        });
        if steps != 0.0 {
            let next = snap(*value + steps * step);
            if (next - *value).abs() > f32::EPSILON {
                *value = next;
                changed = true;
            }
        }
    }

    if changed {
        response.mark_changed();
    }

    let fraction = ((*value - min) / (max - min).max(f32::EPSILON)).clamp(0.0, 1.0);
    let thumb_x = left + fraction * span;
    let center = egui::pos2(thumb_x, rect.center().y);
    let rail = Rect::from_min_max(
        egui::pos2(rect.left(), rect.center().y - SLIDER_RAIL_HEIGHT / 2.0),
        egui::pos2(rect.right(), rect.center().y + SLIDER_RAIL_HEIGHT / 2.0),
    );
    let painter = ui.painter();
    painter.rect_filled(rail, SLIDER_RAIL_RADIUS, tokens.border_strong);
    painter.rect_filled(
        Rect::from_min_max(rail.min, egui::pos2(thumb_x, rail.max.y)),
        SLIDER_RAIL_RADIUS,
        tokens.fg,
    );

    let thumb_tint = if response.is_pointer_button_down_on() {
        theme::PRESSED_MIX
    } else if response.hovered() {
        theme::HOVER_MIX
    } else {
        0.0
    };
    painter.circle_filled(
        center,
        SLIDER_THUMB_SIZE / 2.0,
        theme::mix(tokens.on_accent, tokens.fg, thumb_tint),
    );
    painter.circle_stroke(
        center,
        SLIDER_THUMB_SIZE / 2.0,
        Stroke::new(SLIDER_THUMB_OUTLINE_WIDTH, tokens.border_strong),
    );
    focus_ring(ui, &response, theme::RADIUS_MD);

    response
}

/// What a [`shortcut_recorder`] field shows.
pub(crate) enum RecorderFace<'a> {
    /// A row is waiting for a combination.
    Listening,
    /// The formatted keycaps of the current shortcut.
    Keycaps(&'a [String]),
    /// A specification the app cannot parse, shown as it was typed.
    Invalid(&'a str),
}

/// Draw a shortcut recorder field and report how the user interacted with it.
pub(crate) fn shortcut_recorder(
    ui: &mut egui::Ui,
    id: egui::Id,
    face: RecorderFace<'_>,
) -> egui::Response {
    let tokens = theme::tokens(ui.ctx());
    let font = FontId::proportional(RECORDER_FONT_SIZE);
    let listening = matches!(face, RecorderFace::Listening);
    let desired_width = match &face {
        RecorderFace::Keycaps(caps) => {
            let width: f32 = caps
                .iter()
                .map(|cap| keycap_width(ui, &font, cap))
                .sum::<f32>()
                + KEYCAP_GAP * caps.len().saturating_sub(1) as f32;
            2.0 * RECORDER_SIDE_PADDING + width
        }
        RecorderFace::Listening | RecorderFace::Invalid(_) => RECORDER_MIN_WIDTH,
    }
    .max(RECORDER_MIN_WIDTH);

    let (_, rect) = ui.allocate_space(Vec2::new(desired_width, theme::CONTROL_HEIGHT));
    let mut response = ui.interact(rect, id, Sense::click());
    let fill = if response.is_pointer_button_down_on() {
        theme::mix(tokens.field, tokens.fg, theme::PRESSED_MIX)
    } else if response.hovered() {
        theme::mix(tokens.field, tokens.fg, theme::HOVER_MIX)
    } else {
        tokens.field
    };
    let painter = ui.painter();

    painter.rect_filled(rect, theme::RADIUS_MD, fill);
    painter.rect_stroke(
        rect,
        theme::RADIUS_MD,
        Stroke::new(
            RECORDER_BORDER_WIDTH,
            if listening {
                tokens.accent
            } else {
                tokens.border_strong
            },
        ),
        StrokeKind::Inside,
    );

    match &face {
        RecorderFace::Listening => {
            painter.text(
                egui::pos2(rect.left() + RECORDER_SIDE_PADDING, rect.center().y),
                Align2::LEFT_CENTER,
                RECORDER_LISTENING_TEXT,
                font.clone(),
                tokens.muted,
            );
        }
        RecorderFace::Keycaps(caps) => {
            let mut left = rect.left() + RECORDER_SIDE_PADDING;
            for cap in *caps {
                let width = keycap_width(ui, &font, cap);
                let cap_rect = Rect::from_min_size(
                    egui::pos2(left, rect.center().y - KEYCAP_MIN_SIZE / 2.0),
                    Vec2::new(width, KEYCAP_MIN_SIZE),
                );
                painter.rect_filled(cap_rect, KEYCAP_RADIUS, tokens.control);
                painter.rect_stroke(
                    cap_rect,
                    KEYCAP_RADIUS,
                    Stroke::new(RECORDER_BORDER_WIDTH, tokens.border_strong),
                    StrokeKind::Inside,
                );
                painter.text(
                    cap_rect.center(),
                    Align2::CENTER_CENTER,
                    cap,
                    font.clone(),
                    tokens.fg,
                );
                left += width + KEYCAP_GAP;
            }
        }
        RecorderFace::Invalid(spec) => {
            let max_width = (rect.width() - 2.0 * RECORDER_SIDE_PADDING).max(0.0);
            let mut job = LayoutJob::single_section(
                (*spec).to_string(),
                TextFormat::simple(font.clone(), tokens.fg),
            );
            job.wrap.max_width = max_width;
            job.wrap.max_rows = 1;
            job.wrap.break_anywhere = true;
            job.wrap.overflow_character = Some('…');
            let galley = painter.layout_job(job);
            painter.galley(
                egui::pos2(
                    rect.left() + RECORDER_SIDE_PADDING,
                    rect.center().y - galley.rect.height() / 2.0,
                ),
                galley,
                tokens.fg,
            );
        }
    }

    focus_ring(ui, &response, theme::RADIUS_MD);

    if response.has_focus() {
        let filter = if listening {
            RECORDER_EVENT_FILTER
        } else {
            egui::EventFilter::default()
        };
        ui.ctx()
            .memory_mut(|memory| memory.set_focus_lock_filter(id, filter));
    }

    if let RecorderFace::Invalid(spec) = &face {
        response = response.on_hover_text((*spec).to_string());
    }

    response
}

/// Width of one keycap, its side padding and its minimum size included.
fn keycap_width(ui: &egui::Ui, font: &FontId, cap: &str) -> f32 {
    let text_width = ui
        .painter()
        .layout_no_wrap(cap.to_owned(), font.clone(), theme::tokens(ui.ctx()).fg)
        .size()
        .x;
    (text_width + 2.0 * KEYCAP_TEXT_PADDING).max(KEYCAP_MIN_SIZE)
}

/// Height of a chip.
const CHIP_HEIGHT: f32 = 22.0;
/// Padding on the sides of a chip.
const CHIP_SIDE_PADDING: f32 = 7.0;
/// Corner radius of a chip.
const CHIP_RADIUS: u8 = 5;
/// Gap the filename token row keeps between its chips.
const CHIP_GAP: f32 = 4.0;
/// Font size of a chip.
const CHIP_FONT_SIZE: f32 = 11.5;
/// Width of the border around a chip.
const CHIP_BORDER_WIDTH: f32 = 1.0;

/// Draw one clickable chip and report how the user interacted with it.
///
/// The caller owns the spacing around the chip, so a row can place chips at
/// its own gap.
pub(crate) fn chip(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let tokens = theme::tokens(ui.ctx());
    let font = FontId::monospace(CHIP_FONT_SIZE);
    let text_width = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), tokens.fg)
        .size()
        .x;
    let size = Vec2::new(text_width + 2.0 * CHIP_SIDE_PADDING, CHIP_HEIGHT);

    let (rect, response) = ui.allocate_exact_size(size, Sense::click());

    let (fill, border) = if response.is_pointer_button_down_on() {
        (
            translucent(tokens.fg, theme::PRESSED_MIX),
            tokens.border_strong,
        )
    } else if response.hovered() {
        (
            translucent(tokens.fg, theme::HOVER_MIX),
            tokens.border_strong,
        )
    } else {
        (Color32::TRANSPARENT, tokens.border)
    };

    let painter = ui.painter();
    painter.rect_filled(rect, CHIP_RADIUS, fill);
    painter.rect_stroke(
        rect,
        CHIP_RADIUS,
        Stroke::new(CHIP_BORDER_WIDTH, border),
        StrokeKind::Inside,
    );
    painter.text(rect.center(), Align2::CENTER_CENTER, label, font, tokens.fg);
    focus_ring(ui, &response, CHIP_RADIUS);

    response
}

/// Draw one clickable filename token chip and report how the user interacted
/// with it.
pub(crate) fn token_chip(ui: &mut egui::Ui, label: &str, tip: &str) -> egui::Response {
    // Chips sit closer together than the controls around them, so the chip
    // carries its own spacing for the row it is added to.
    ui.spacing_mut().item_spacing = Vec2::splat(CHIP_GAP);

    let response = chip(ui, label);

    response.on_hover_text(tip)
}

/// Draw an on/off switch and report how the user interacted with it.
pub(crate) fn switch(ui: &mut egui::Ui, checked: &mut bool) -> egui::Response {
    let tokens = theme::tokens(ui.ctx());
    let (rect, mut response) =
        ui.allocate_exact_size(Vec2::new(SWITCH_WIDTH, SWITCH_HEIGHT), Sense::click());

    let base = if *checked {
        tokens.accent_solid
    } else {
        tokens.border_strong
    };
    let fill = if response.is_pointer_button_down_on() {
        theme::mix(base, tokens.fg, theme::PRESSED_MIX)
    } else if response.hovered() {
        theme::mix(base, tokens.fg, theme::HOVER_MIX)
    } else {
        base
    };

    let painter = ui.painter();
    painter.rect_filled(rect, SWITCH_RADIUS, fill);
    let travel = if *checked { SWITCH_THUMB_TRAVEL } else { 0.0 };
    painter.circle_filled(
        egui::pos2(
            rect.left() + SWITCH_THUMB_INSET + SWITCH_THUMB_SIZE / 2.0 + travel,
            rect.center().y,
        ),
        SWITCH_THUMB_SIZE / 2.0,
        tokens.on_accent,
    );

    if response.clicked() {
        *checked = !*checked;
        response.mark_changed();
    }
    focus_ring(ui, &response, SWITCH_RADIUS);

    response
}

/// The state a status pill reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PillKind {
    /// Nothing to report.
    Neutral,
    /// A successful connection or save.
    Success,
    /// A failure.
    Danger,
    /// Work in progress.
    Busy,
}

/// Draw a dot and a line of status text as one unit.
pub fn status_pill(ui: &mut egui::Ui, kind: PillKind, text: &str) -> egui::Response {
    ui.horizontal(|ui| pill_contents(ui, kind, text, egui::TextWrapMode::Extend))
        .response
}

/// Draw a status pill whose label wraps inside `width` and report its text.
///
/// Use it in a form row where a trailing control keeps the rest of the row.
pub fn status_pill_wrapped(
    ui: &mut egui::Ui,
    kind: PillKind,
    text: &str,
    width: f32,
) -> egui::Response {
    ui.set_max_width(width);
    ui.horizontal_top(|ui| pill_contents(ui, kind, text, egui::TextWrapMode::Wrap))
        .inner
}

/// Paint a pill's dot or spinner and its label in the current row.
fn pill_contents(
    ui: &mut egui::Ui,
    kind: PillKind,
    text: &str,
    wrap_mode: egui::TextWrapMode,
) -> egui::Response {
    let tokens = theme::tokens(ui.ctx());
    let (dot, text_color) = match kind {
        PillKind::Neutral => (tokens.muted, tokens.fg),
        PillKind::Success => (tokens.success, tokens.success),
        PillKind::Danger => (tokens.danger, tokens.danger),
        PillKind::Busy => (tokens.muted, tokens.fg),
    };

    ui.spacing_mut().item_spacing.x = PILL_GAP;
    if matches!(kind, PillKind::Busy) {
        ui.add(
            egui::Spinner::new()
                .size(PILL_SPINNER_SIZE)
                .color(tokens.muted),
        );
    } else {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(PILL_DOT_SIZE), Sense::hover());
        ui.painter()
            .circle_filled(rect.center(), PILL_DOT_SIZE / 2.0, dot);
    }

    ui.add(
        egui::Label::new(egui::RichText::new(text).color(text_color))
            .wrap_mode(wrap_mode)
            .selectable(false),
    )
}

/// Draw a status pill whose label stays inside `width` and can be selected.
///
/// The full text is available as a tooltip when the row truncates it.
pub fn status_pill_limited(
    ui: &mut egui::Ui,
    kind: PillKind,
    text: &str,
    width: f32,
) -> egui::Response {
    let tokens = theme::tokens(ui.ctx());
    let (dot, text_color) = match kind {
        PillKind::Neutral => (tokens.muted, tokens.fg),
        PillKind::Success => (tokens.success, tokens.success),
        PillKind::Danger => (tokens.danger, tokens.danger),
        PillKind::Busy => (tokens.muted, tokens.fg),
    };

    ui.set_max_width(width);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = PILL_GAP;
        if matches!(kind, PillKind::Busy) {
            ui.add(
                egui::Spinner::new()
                    .size(PILL_SPINNER_SIZE)
                    .color(tokens.muted),
            );
        } else {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(PILL_DOT_SIZE), Sense::hover());
            ui.painter()
                .circle_filled(rect.center(), PILL_DOT_SIZE / 2.0, dot);
        }

        ui.add(
            egui::Label::new(egui::RichText::new(text).color(text_color))
                .wrap_mode(egui::TextWrapMode::Truncate)
                .selectable(true),
        )
        .on_hover_text(text)
    })
    .response
}

/// The font of a segment label.
fn segment_font(ui: &egui::Ui) -> FontId {
    egui::TextStyle::Button.resolve(ui.style())
}

/// Width of one segment label, without its side padding.
fn segment_label_width(ui: &egui::Ui, font: &FontId, label: &str) -> f32 {
    ui.painter()
        .layout_no_wrap(label.to_owned(), font.clone(), theme::tokens(ui.ctx()).fg)
        .size()
        .x
}

/// Total width of a segmented control holding `labels`, frame and gaps included.
///
/// Shares the label measurement, side padding, gap and frame insets that
/// [`segment`] and [`segmented_group`] paint, so a caller can reserve the
/// whole control before drawing it.
pub(crate) fn segmented_width(ui: &egui::Ui, labels: &[&str]) -> f32 {
    let font = segment_font(ui);
    let labels_width: f32 = labels
        .iter()
        .map(|label| segment_label_width(ui, &font, label) + 2.0 * SEGMENT_PADDING)
        .sum();
    let gaps = SEGMENT_GAP * labels.len().saturating_sub(1) as f32;
    2.0 * SEGMENT_GROUP_PADDING + labels_width + gaps
}

/// Draw the frame that groups a row of segments and let the caller add them.
pub fn segmented_group<R>(ui: &mut egui::Ui, add_segments: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let fill = translucent(theme::tokens(ui.ctx()).fg, theme::HOVER_MIX);

    egui::Frame::NONE
        .inner_margin(SEGMENT_GROUP_PADDING)
        .corner_radius(SEGMENT_GROUP_RADIUS)
        .fill(fill)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = SEGMENT_GAP;
                add_segments(ui)
            })
            .inner
        })
        .inner
}

/// Draw one segment of a segmented control and report how the user interacted with it.
pub fn segment(ui: &mut egui::Ui, selected: bool, label: &str) -> egui::Response {
    let tokens = theme::tokens(ui.ctx());
    let font = segment_font(ui);
    let label_width = segment_label_width(ui, &font, label);
    let size = Vec2::new(label_width + 2.0 * SEGMENT_PADDING, SEGMENT_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());

    let fill = if selected {
        tokens.seg_active
    } else if response.hovered() {
        translucent(tokens.fg, theme::HOVER_MIX)
    } else {
        Color32::TRANSPARENT
    };

    let painter = ui.painter();
    painter.rect_filled(rect, SEGMENT_RADIUS, fill);
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        font,
        tokens.fg,
    );
    focus_ring(ui, &response, SEGMENT_RADIUS);

    response
}

/// Draw a titled frame that groups form rows and report the painted frame rect.
pub(crate) fn form_group(
    ui: &mut egui::Ui,
    title: &str,
    add: impl FnOnce(&mut egui::Ui),
) -> egui::Rect {
    let tokens = theme::tokens(ui.ctx());

    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = FORM_TITLE_GAP;
        ui.add(
            egui::Label::new(
                egui::RichText::new(title)
                    .size(FORM_TITLE_SIZE)
                    .strong()
                    .color(tokens.muted),
            )
            .selectable(false),
        );

        egui::Frame::NONE
            .fill(tokens.surface)
            .stroke(Stroke::new(FORM_GROUP_BORDER_WIDTH, tokens.border))
            .corner_radius(theme::RADIUS_LG)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 0.0;
                add(ui);
            })
            .response
            .rect
    })
    .inner
}

/// Draw one full-width grouped-form row and report its response.
///
/// The row has no label column. A non-first row carries the same top hairline
/// as [`form_row`].
pub(crate) fn form_block<R>(
    ui: &mut egui::Ui,
    first: bool,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    let row = egui::Frame::NONE
        .inner_margin(egui::Margin::symmetric(
            FORM_ROW_SIDE_PADDING,
            FORM_ROW_VERTICAL_PADDING,
        ))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add(ui)
        });

    if !first {
        ui.painter().hline(
            row.response.rect.x_range(),
            row.response.rect.top(),
            Stroke::new(FORM_ROW_DIVIDER_WIDTH, theme::tokens(ui.ctx()).border),
        );
    }

    row
}

/// Draw one grouped-form row with a leading label and report the label response.
///
/// The label takes a fixed column beside the controls on wide windows and
/// stacks above them at [`FORM_STACK_WIDTH`] or narrower.
pub(crate) fn form_row(
    ui: &mut egui::Ui,
    label: &str,
    first: bool,
    add: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    let stacked = ui.ctx().screen_rect().width() <= FORM_STACK_WIDTH;

    form_block(ui, first, |ui| {
        if stacked {
            let label_response = form_label(ui, label);
            ui.add_space(FORM_STACKED_GAP);
            form_controls(ui, add);
            label_response
        } else {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                // Claim the whole column so a short label does not pull its
                // controls left of the controls in the other rows.
                let label_response = ui
                    .allocate_ui_with_layout(
                        Vec2::new(FORM_LABEL_WIDTH, theme::CONTROL_HEIGHT),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.set_min_width(FORM_LABEL_WIDTH);
                            form_label(ui, label)
                        },
                    )
                    .inner;
                ui.add_space(FORM_LABEL_GAP);
                form_controls(ui, add);
                label_response
            })
            .inner
        }
    })
    .inner
}

/// Draw the leading label of a form row.
fn form_label(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(egui::Label::new(label).selectable(false))
}

/// Draw the controls of a form row in a wrapping row of the available width.
fn form_controls(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let width = ui.available_width().max(0.0);
    ui.allocate_ui_with_layout(
        Vec2::new(width, theme::CONTROL_HEIGHT),
        Layout::left_to_right(Align::Center).with_main_wrap(true),
        |ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(FORM_CONTROL_GAP);
            add(ui);
        },
    );
}

/// The color at the given opacity, for a fill laid over whatever is behind it.
fn translucent(color: Color32, amount: f32) -> Color32 {
    let alpha = (amount.clamp(0.0, 1.0) * f32::from(u8::MAX)).round() as u8;
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

/// Centre single-line text with margins because egui 0.31 hit-tests a
/// `vertical_align`ed galley from the top of the inner rect.
pub(crate) fn centred_field_margin(
    ui: &egui::Ui,
    font_id: &FontId,
    horizontal: i8,
) -> egui::Margin {
    let row_height = ui.fonts(|fonts| fonts.row_height(font_id));
    let vertical = ((theme::CONTROL_HEIGHT - row_height) / 2.0)
        .floor()
        .max(0.0) as i8;
    egui::Margin::symmetric(horizontal, vertical)
}

/// Draw the keyboard focus ring around a control with the given corner radius.
pub(crate) fn focus_ring(ui: &egui::Ui, response: &egui::Response, radius: u8) {
    if !response.has_focus() {
        return;
    }

    ui.painter().rect_stroke(
        response.rect.expand(theme::FOCUS_RING_GAP),
        CornerRadius::same(radius.saturating_add(theme::FOCUS_RING_GAP as u8)),
        Stroke::new(theme::FOCUS_RING_WIDTH, theme::tokens(ui.ctx()).accent),
        StrokeKind::Outside,
    );
}

/// Whether a press at `press_origin` landed on a window's own background.
///
/// `background_id` is the widget that covers the background. The layer must be
/// topmost at the press origin, and the previous pass is read so a press and a
/// move in the same frame still counts. A disabled control is not interactive
/// and counts as background.
fn press_started_on_background(
    ctx: &egui::Context,
    layer_id: egui::LayerId,
    background_id: egui::Id,
    press_origin: egui::Pos2,
) -> bool {
    if ctx.layer_id_at(press_origin) != Some(layer_id) {
        return false;
    }
    let origin = ctx
        .layer_transform_from_global(layer_id)
        .map_or(press_origin, |to_local| to_local * press_origin);
    ctx.viewport(|viewport| {
        viewport
            .prev_pass
            .widgets
            .get_layer(layer_id)
            .filter(|widget| widget.enabled)
            .filter(|widget| widget.sense.senses_click() || widget.sense.senses_drag())
            .filter(|widget| widget.interact_rect.contains(origin))
            .last()
            .is_none_or(|widget| widget.id == background_id)
    })
}

/// Whether a press that began on a window's background has become a drag.
///
/// `background` is the widget that covers the background of the window in
/// `layer_id`. The result is true in a single frame per press, so the caller
/// sends one [`egui::ViewportCommand::StartDrag`] and a press that started on a
/// control never moves the window.
pub(crate) fn background_drag_started(
    ctx: &egui::Context,
    layer_id: egui::LayerId,
    background: egui::Id,
) -> bool {
    let (pressed, press_origin, pointer_down, could_be_click) = ctx.input(|input| {
        (
            input.pointer.button_pressed(egui::PointerButton::Primary),
            input.pointer.press_origin(),
            input.pointer.button_down(egui::PointerButton::Primary),
            input.pointer.could_any_button_be_click(),
        )
    });
    let allowed_now = pressed
        && press_origin
            .is_some_and(|origin| press_started_on_background(ctx, layer_id, background, origin));
    let allowed_id = background.with("drag_allowed");
    let sent_id = background.with("drag_sent");
    ctx.data_mut(|data| {
        if pressed {
            data.insert_temp(allowed_id, allowed_now);
            data.insert_temp(sent_id, false);
        }
        if !pointer_down {
            data.insert_temp(sent_id, false);
        }
        let allowed = data.get_temp::<bool>(allowed_id).unwrap_or(false);
        let sent = data.get_temp::<bool>(sent_id).unwrap_or(false);
        let start = allowed && pointer_down && !could_be_click && !sent;
        if start {
            data.insert_temp(sent_id, true);
        }
        start
    })
}

/// Draw one bar of a window; `leading` is the x offset of its first row inside the panel.
fn bar<R>(
    ctx: &egui::Context,
    id: &'static str,
    top: bool,
    leading: f32,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let panel = if top {
        egui::TopBottomPanel::top(id)
    } else {
        egui::TopBottomPanel::bottom(id)
    };
    let fill = theme::tokens(ctx).chrome;

    panel
        .frame(egui::Frame::NONE.fill(fill))
        .default_height(theme::BAR_HEIGHT)
        .show(ctx, |ui| {
            let panel_rect = ui.max_rect();
            let bar = ui.scope_builder(
                UiBuilder::new()
                    .max_rect(panel_rect)
                    .sense(Sense::CLICK | Sense::DRAG)
                    .layout(Layout::top_down(Align::Min)),
                |ui| {
                    let row_top = panel_rect.top() + BAR_VERTICAL_PADDING;
                    let row_rect = Rect::from_min_max(
                        egui::pos2(panel_rect.left() + theme::SPACE_MD, row_top),
                        egui::pos2(
                            panel_rect.right() - theme::SPACE_MD,
                            row_top + theme::CONTROL_HEIGHT,
                        ),
                    );
                    let row = ui.scope_builder(
                        UiBuilder::new()
                            .max_rect(row_rect)
                            .layout(Layout::left_to_right(Align::Center).with_main_wrap(true)),
                        |ui| {
                            ui.spacing_mut().interact_size.y = theme::CONTROL_HEIGHT;
                            ui.spacing_mut().item_spacing = Vec2::splat(theme::SPACE_SM);
                            if top {
                                ui.add_space(leading - theme::SPACE_MD);
                            }
                            add_contents(ui)
                        },
                    );
                    ui.expand_to_include_rect(Rect::from_min_max(
                        panel_rect.min,
                        egui::pos2(
                            panel_rect.right(),
                            row.response.rect.bottom() + BAR_VERTICAL_PADDING,
                        ),
                    ));
                    row.inner
                },
            );

            let start_drag =
                top && background_drag_started(ctx, bar.response.layer_id, bar.response.id);

            if start_drag {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }

            bar.inner
        })
        .inner
}

#[cfg(test)]
#[path = "widgets_tests.rs"]
mod tests;
