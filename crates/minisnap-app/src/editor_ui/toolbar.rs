use egui::{Color32, Rect, Stroke, Vec2};
use minisnap_core::document::Annotation;

use crate::editor_state::{
    ActiveDraft, COLOR_SWATCHES, EditorState, MIN_LAYERS_FOR_PANEL, ToolKind,
};
use crate::icons::Icon;

use super::pointer::release_pointer_pos;

/// The tools of the toolbar, each with its icon, key, label, and modifier hints.
pub(super) const TOOL_BINDINGS: [(ToolKind, Icon, egui::Key, &str, &str); 10] = [
    (ToolKind::Select, Icon::Select, egui::Key::V, "Select", ""),
    (ToolKind::Arrow, Icon::Arrow, egui::Key::A, "Arrow", ""),
    (
        ToolKind::Rectangle,
        Icon::Rectangle,
        egui::Key::R,
        "Rectangle",
        "⇧ Square\n⌘ Filled\n⌥ Spotlight",
    ),
    (
        ToolKind::Ellipse,
        Icon::Ellipse,
        egui::Key::O,
        "Ellipse",
        "⇧ Circle\n⌘ Filled",
    ),
    (
        ToolKind::Highlight,
        Icon::Highlight,
        egui::Key::H,
        "Highlight",
        "",
    ),
    (ToolKind::Text, Icon::Text, egui::Key::T, "Text", ""),
    (
        ToolKind::Callout,
        Icon::Callout,
        egui::Key::X,
        "Text with arrow",
        "⇧ Snap to 45°\n⌘ Start at arrowhead",
    ),
    (ToolKind::Blur, Icon::Blur, egui::Key::B, "Blur", "⇧ Square"),
    (ToolKind::Crop, Icon::Crop, egui::Key::C, "Crop", ""),
    (ToolKind::Resize, Icon::Resize, egui::Key::S, "Resize", ""),
];

/// Label, minimum, maximum, step and decimals of each tool's size control.
const SIZE_BINDINGS: [(ToolKind, &str, f32, f32, f32, usize); 7] = [
    (ToolKind::Arrow, "Stroke", 1.0, 32.0, 0.5, 1),
    (ToolKind::Rectangle, "Stroke", 1.0, 32.0, 0.5, 1),
    (ToolKind::Ellipse, "Stroke", 1.0, 32.0, 0.5, 1),
    (ToolKind::Highlight, "Width", 4.0, 64.0, 1.0, 0),
    (ToolKind::Text, "Font", 8.0, 96.0, 1.0, 0),
    (ToolKind::Callout, "Font", 8.0, 96.0, 1.0, 0),
    (ToolKind::Blur, "Strength", 1.0, 64.0, 1.0, 0),
];

/// Width of the tool buttons group, from the buttons it lays out.
pub(crate) const TOOLS_GROUP_WIDTH: f32 = TOOL_BINDINGS.len() as f32
    * crate::widgets::ICON_BUTTON_WIDTH
    + (TOOL_BINDINGS.len() - 1) as f32 * COMPACT_GAP;

/// Leading inset of the ink group, in points: 4, the selected swatch's ring
/// reach of 3.5 rounded up to a whole point. This keeps the ring at least four
/// points from the separator, the clearance the tool button keeps on the other
/// side.
pub(crate) const INK_GROUP_LEADING_INSET: f32 = crate::widgets::SWATCH_RING_REACH.ceil();

/// Width of the ink swatches group.
pub(crate) const INK_GROUP_WIDTH: f32 = INK_GROUP_LEADING_INSET
    + COLOR_SWATCHES.len() as f32 * crate::widgets::SWATCH_SIZE
    + (COLOR_SWATCHES.len() - 1) as f32 * crate::theme::SPACE_SM;

/// Width of the label, slider and output of one tool's size control.
pub(crate) const SIZE_GROUP_WIDTH: f32 = 210.0;

/// Width of the Undo and Redo group.
pub(crate) const HISTORY_GROUP_WIDTH: f32 = 66.0;

/// Width of the `Layers` toggle at the right edge of the toolbar.
pub(crate) const LAYERS_TOGGLE_WIDTH: f32 = 84.0;

/// Width needed by the whole toolbar on one row; one input to the editor's
/// minimum window width.
pub(crate) const TOOLBAR_SINGLE_ROW_WIDTH: f32 = crate::theme::TRAFFIC_LIGHTS_INSET
    + TOOLS_GROUP_WIDTH
    + INK_GROUP_WIDTH
    + SIZE_GROUP_WIDTH
    + HISTORY_GROUP_WIDTH
    + LAYERS_TOGGLE_WIDTH
    + 4.0 * crate::theme::SPACE_SM
    + crate::theme::SPACE_MD;

/// Gap between the tool buttons and between the history buttons.
const COMPACT_GAP: f32 = 2.0;

/// Width of the label of a size control.
const SIZE_LABEL_WIDTH: f32 = 42.0;

/// Width of the numeric readout of a size control.
const SIZE_OUTPUT_WIDTH: f32 = 32.0;

/// Height of the line that separates two toolbar groups.
const GROUP_SEPARATOR_HEIGHT: f32 = 20.0;

/// Width of the line that separates two toolbar groups.
const GROUP_SEPARATOR_WIDTH: f32 = 1.0;

/// Record key of a tool button.
fn tool_record_key(tool: ToolKind) -> &'static str {
    match tool {
        ToolKind::Select => "tool_select",
        ToolKind::Arrow => "tool_arrow",
        ToolKind::Rectangle => "tool_rectangle",
        ToolKind::Ellipse => "tool_ellipse",
        ToolKind::Highlight => "tool_highlight",
        ToolKind::Text => "tool_text",
        ToolKind::Callout => "tool_callout",
        ToolKind::Blur => "tool_blur",
        ToolKind::Crop => "tool_crop",
        ToolKind::Resize => "tool_resize",
    }
}

/// Record key of a color swatch.
fn swatch_record_key(name: &str) -> &'static str {
    match name {
        "Red" => "swatch_red",
        "Yellow" => "swatch_yellow",
        "Green" => "swatch_green",
        "Blue" => "swatch_blue",
        "Black" => "swatch_black",
        _ => "swatch_white",
    }
}

/// Paint the separator that sits in the gap before the ink group.
pub(super) fn paint_group_separator(ui: &egui::Ui, record_key: &'static str) {
    let x = ui.cursor().left() - ui.spacing().item_spacing.x / 2.0;
    let center = ui.cursor().center().y;
    crate::widget_record::record_widget_rect(
        record_key,
        Rect::from_center_size(
            egui::pos2(x, center),
            Vec2::new(GROUP_SEPARATOR_WIDTH, GROUP_SEPARATOR_HEIGHT),
        ),
    );
    ui.painter().line_segment(
        [
            egui::pos2(x, center - GROUP_SEPARATOR_HEIGHT / 2.0),
            egui::pos2(x, center + GROUP_SEPARATOR_HEIGHT / 2.0),
        ],
        Stroke::new(
            GROUP_SEPARATOR_WIDTH,
            crate::theme::tokens(ui.ctx()).border_strong,
        ),
    );
}

/// Style controls shown for the selected annotation.
#[derive(Debug, Clone, Copy, PartialEq)]
enum SelectedStyle {
    /// A selected arrow with its ink and stroke width.
    Arrow { color: [u8; 4], stroke_width: f32 },
    /// A selected rectangle with its ink and stroke width.
    Rectangle { color: [u8; 4], stroke_width: f32 },
    /// A selected ellipse with its ink and stroke width.
    Ellipse { color: [u8; 4], stroke_width: f32 },
    /// A selected text label with its ink and font size.
    Text { color: [u8; 4], font_size: f32 },
    /// A selected text-with-arrow with its ink and font size.
    Callout { color: [u8; 4], font_size: f32 },
    /// A selected blur with its strength; it has no colour.
    Blur { strength: f32 },
    /// A selected spotlight; it has no editable style.
    Spotlight,
}

impl SelectedStyle {
    fn color(self) -> Option<[u8; 4]> {
        match self {
            Self::Arrow { color, .. }
            | Self::Rectangle { color, .. }
            | Self::Ellipse { color, .. }
            | Self::Text { color, .. }
            | Self::Callout { color, .. } => Some(color),
            Self::Blur { .. } | Self::Spotlight => None,
        }
    }

    fn size(self) -> Option<f32> {
        match self {
            Self::Arrow { stroke_width, .. }
            | Self::Rectangle { stroke_width, .. }
            | Self::Ellipse { stroke_width, .. } => Some(stroke_width),
            Self::Text { font_size, .. } | Self::Callout { font_size, .. } => Some(font_size),
            Self::Blur { strength } => Some(strength),
            Self::Spotlight => None,
        }
    }

    /// Tool whose size binding describes this style.
    fn binding_tool(self) -> Option<ToolKind> {
        match self {
            Self::Arrow { .. } => Some(ToolKind::Arrow),
            Self::Rectangle { .. } => Some(ToolKind::Rectangle),
            Self::Ellipse { .. } => Some(ToolKind::Ellipse),
            Self::Text { .. } => Some(ToolKind::Text),
            Self::Callout { .. } => Some(ToolKind::Callout),
            Self::Blur { .. } => Some(ToolKind::Blur),
            Self::Spotlight => None,
        }
    }
}

pub(super) fn draw_toolbar(ctx: &egui::Context, state: &mut EditorState) -> Rect {
    crate::widgets::top_bar(ctx, "toolbar", |ui| {
        let mut resize_button = Rect::NOTHING;

        crate::widgets::bar_group(ui, TOOLS_GROUP_WIDTH, COMPACT_GAP, false, |ui| {
            for (tool, icon, key, label, hints) in TOOL_BINDINGS {
                let tooltip = if hints.is_empty() {
                    format!("{label} · {}", key.name())
                } else {
                    format!("{label} · {}\n{hints}", key.name())
                };
                let response =
                    crate::widgets::icon_button(ui, icon, &tooltip, state.active_tool == tool);
                crate::widget_record::record_widget(tool_record_key(tool), &response);
                if tool == ToolKind::Resize {
                    resize_button = response.rect;
                }
                if response.clicked() {
                    if tool == ToolKind::Resize && state.resize_popover.is_some() {
                        state.close_resize_popover();
                    } else {
                        state.select_tool(tool);
                    }
                }
            }
        });

        let selected_style = state
            .selected_annotation()
            .and_then(|annotation| match annotation {
                Annotation::Arrow {
                    color,
                    stroke_width,
                    ..
                } => Some(SelectedStyle::Arrow {
                    color: *color,
                    stroke_width: *stroke_width,
                }),
                Annotation::Rectangle {
                    color,
                    stroke_width,
                    ..
                } => Some(SelectedStyle::Rectangle {
                    color: *color,
                    stroke_width: *stroke_width,
                }),
                Annotation::Ellipse {
                    color,
                    stroke_width,
                    ..
                } => Some(SelectedStyle::Ellipse {
                    color: *color,
                    stroke_width: *stroke_width,
                }),
                Annotation::Text {
                    color, font_size, ..
                } => Some(SelectedStyle::Text {
                    color: *color,
                    font_size: *font_size,
                }),
                Annotation::Callout {
                    color, font_size, ..
                } => Some(SelectedStyle::Callout {
                    color: *color,
                    font_size: *font_size,
                }),
                Annotation::Blur { strength, .. } => Some(SelectedStyle::Blur {
                    strength: *strength,
                }),
                Annotation::Spotlight { .. } => Some(SelectedStyle::Spotlight),
                Annotation::Highlight { .. } => None,
            });
        let spotlight_draft = state.drawing_spotlight();
        let tool_has_size = matches!(
            state.active_tool,
            ToolKind::Arrow
                | ToolKind::Rectangle
                | ToolKind::Ellipse
                | ToolKind::Highlight
                | ToolKind::Text
                | ToolKind::Callout
                | ToolKind::Blur
        ) && !spotlight_draft;
        let shows_size = selected_style.and_then(SelectedStyle::size).is_some()
            || (state.selected_annotation_index().is_none() && tool_has_size);
        if shows_size {
            let active_has_color = matches!(
                state.active_tool,
                ToolKind::Arrow
                    | ToolKind::Rectangle
                    | ToolKind::Ellipse
                    | ToolKind::Highlight
                    | ToolKind::Text
                    | ToolKind::Callout
            ) && !spotlight_draft;
            let shown_color = selected_style.and_then(SelectedStyle::color).or_else(|| {
                (state.selected_annotation_index().is_none() && active_has_color)
                    .then_some(state.active_color)
            });
            if let Some(shown_color) = shown_color {
                paint_group_separator(ui, "toolbar_separator");
                crate::widgets::bar_group(
                    ui,
                    INK_GROUP_WIDTH,
                    crate::theme::SPACE_SM,
                    false,
                    |ui| {
                        ui.add_space(INK_GROUP_LEADING_INSET);
                        for (name, color) in COLOR_SWATCHES {
                            let ink = Color32::from_rgba_unmultiplied(
                                color[0], color[1], color[2], color[3],
                            );
                            let response =
                                crate::widgets::swatch(ui, ink, shown_color == color, name);
                            crate::widget_record::record_widget(swatch_record_key(name), &response);
                            if response.clicked()
                                && let Err(err) = state.set_color(color)
                            {
                                state.set_status(err.to_string(), true);
                            }
                        }
                    },
                );
            }

            draw_size_group(ui, state, selected_style);
        } else if state.active_tool == ToolKind::Crop {
            crate::widgets::bar_group(ui, SIZE_GROUP_WIDTH, crate::theme::SPACE_SM, false, |ui| {
                ui.add_sized(
                    Vec2::new(SIZE_GROUP_WIDTH, crate::theme::CONTROL_HEIGHT),
                    egui::Label::new(
                        egui::RichText::new("Drag to select the area to keep")
                            .color(crate::theme::tokens(ui.ctx()).muted),
                    )
                    .selectable(false)
                    .wrap_mode(egui::TextWrapMode::Extend),
                );
            });
        }

        let has_layers = state.document.layers().len() >= MIN_LAYERS_FOR_PANEL;
        crate::widgets::bar_group(ui, HISTORY_GROUP_WIDTH, COMPACT_GAP, !has_layers, |ui| {
            let undo = ui.add_enabled(state.document.can_undo(), |ui: &mut egui::Ui| {
                crate::widgets::icon_button(ui, Icon::Undo, "Undo · ⌘Z", false)
            });
            crate::widget_record::record_widget("undo", &undo);
            if undo.clicked() {
                state.undo();
            }
            let redo = ui.add_enabled(state.document.can_redo(), |ui: &mut egui::Ui| {
                crate::widgets::icon_button(ui, Icon::Redo, "Redo · ⇧⌘Z", false)
            });
            crate::widget_record::record_widget("redo", &redo);
            if redo.clicked() {
                state.redo();
            }
        });

        if has_layers {
            crate::widgets::bar_group(ui, LAYERS_TOGGLE_WIDTH, COMPACT_GAP, true, |ui| {
                let response = crate::widgets::icon_text_button(
                    ui,
                    crate::widgets::ButtonKind::Default,
                    Icon::Layers,
                    "Layers",
                    "",
                    LAYERS_TOGGLE_WIDTH,
                )
                .on_hover_text("Layers · L");
                crate::widget_record::record_widget("layers_toggle", &response);
                if response.clicked() {
                    state.layers_panel_open = !state.layers_panel_open;
                }
            });
        }

        resize_button
    })
}

/// Draw the size label, slider and readout of the selected tool or annotation.
fn draw_size_group(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    selected_style: Option<SelectedStyle>,
) {
    let binding_for = |tool| {
        SIZE_BINDINGS
            .iter()
            .find(|(candidate, ..)| *candidate == tool)
            .copied()
    };
    let binding = selected_style
        .and_then(|style| style.binding_tool().and_then(binding_for))
        .or_else(|| binding_for(state.active_tool));
    let Some(binding) = binding else {
        return;
    };
    let (_, label, min, max, step, precision) = binding;
    let mut value = match selected_style.and_then(SelectedStyle::size) {
        Some(value) => value,
        None => match state.active_tool {
            ToolKind::Arrow => state.stroke_width,
            ToolKind::Rectangle => state.rectangle_stroke_width,
            ToolKind::Ellipse => state.ellipse_stroke_width,
            ToolKind::Highlight => state.highlight_width,
            ToolKind::Text => state.font_size,
            ToolKind::Callout => state.callout_font_size,
            ToolKind::Blur => state.blur_strength,
            ToolKind::Select | ToolKind::Crop | ToolKind::Resize => return,
        },
    };
    // A resize can scale an arrow's width outside the tool's range. Widen the
    // range to hold it, so the first touch does not clamp and shrink the arrow.
    let min = min.min(value);
    let max = max.max(value);

    let stale = state.gestures.size_slider_stale();
    let stale = if stale && ui.ctx().input(|input| input.pointer.primary_pressed()) {
        state.gestures.clear_stale_size_slider();
        false
    } else {
        stale
    };
    let suppressed = state.gestures.gesture_suppressed();
    let escape = ui.ctx().input(|input| input.key_pressed(egui::Key::Escape));
    let primary_down = ui.ctx().input(|input| input.pointer.primary_down());
    let cancelled = escape
        && (matches!(state.active_draft, Some(ActiveDraft::SizeEdit { .. }))
            || (state.selected_annotation_index().is_some() && primary_down));
    if cancelled {
        state.clear_selection();
        state.gestures.suppress_gesture_until_release();
    }

    crate::widgets::bar_group(ui, SIZE_GROUP_WIDTH, crate::theme::SPACE_SM, false, |ui| {
        let tokens = crate::theme::tokens(ui.ctx());
        let size_label = ui.add_sized(
            Vec2::new(SIZE_LABEL_WIDTH, crate::theme::CONTROL_HEIGHT),
            egui::Label::new(egui::RichText::new(label).color(tokens.muted)).selectable(false),
        );
        crate::widget_record::record_widget("size_label", &size_label);
        let response = crate::widgets::size_slider(
            ui,
            egui::Id::new("editor_size_slider"),
            &mut value,
            min..=max,
            step,
        );
        crate::widget_record::record_widget("size_slider", &response);
        let size_value = ui.add_sized(
            Vec2::new(SIZE_OUTPUT_WIDTH, crate::theme::CONTROL_HEIGHT),
            egui::Label::new(
                egui::RichText::new(format!("{:.*}", precision, value))
                    .monospace()
                    .color(tokens.muted),
            )
            .selectable(false),
        );
        crate::widget_record::record_widget("size_value", &size_value);

        if suppressed || cancelled || stale {
            return;
        }

        if let Some(style) = selected_style {
            apply_selected_size(ui.ctx(), state, &response, value, style);
        } else {
            match state.active_tool {
                ToolKind::Arrow => state.stroke_width = value,
                ToolKind::Rectangle => state.rectangle_stroke_width = value,
                ToolKind::Ellipse => state.ellipse_stroke_width = value,
                ToolKind::Highlight => state.highlight_width = value,
                ToolKind::Text => state.font_size = value,
                ToolKind::Callout => state.callout_font_size = value,
                ToolKind::Blur => state.blur_strength = value,
                ToolKind::Select | ToolKind::Crop | ToolKind::Resize => {}
            }
        }
    });
}

/// Preview a slider change on the selected annotation and commit it on release.
fn apply_selected_size(
    ctx: &egui::Context,
    state: &mut EditorState,
    response: &egui::Response,
    value: f32,
    style: SelectedStyle,
) {
    if response.changed() {
        match style {
            SelectedStyle::Text { .. } | SelectedStyle::Callout { .. } => {
                state.preview_font_size(value);
            }
            SelectedStyle::Blur { .. } => state.preview_strength(value),
            SelectedStyle::Arrow { .. }
            | SelectedStyle::Rectangle { .. }
            | SelectedStyle::Ellipse { .. } => state.preview_stroke(value),
            SelectedStyle::Spotlight => {}
        }
    }

    let keyboard_adjusted = response.has_focus()
        && ctx.input(|input| {
            input.num_presses(egui::Key::ArrowLeft) > 0
                || input.num_presses(egui::Key::ArrowRight) > 0
        });
    // A fast drag can deliver the last move and the release in one frame, where
    // egui reports no drag stop. The release event still has to end the edit.
    // Only the size preview belongs here: the canvas owns its own drag.
    let released = release_pointer_pos(ctx).is_some();
    let stroke_armed = matches!(state.active_draft, Some(ActiveDraft::SizeEdit { .. }));
    if stroke_armed
        && (keyboard_adjusted || released)
        && let Err(err) = state.finish_annotation_edit()
    {
        state.set_status(err.to_string(), true);
    }
}

#[cfg(test)]
#[path = "toolbar_tests.rs"]
mod tests;
