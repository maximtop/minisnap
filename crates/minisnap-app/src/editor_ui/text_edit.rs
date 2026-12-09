use egui::{Color32, Pos2, Rect, Shape, Stroke, Vec2};
use minisnap_core::render::{TextLayout, egui_text_size, layout_text, rotate_about};

use crate::editor_state::{
    ActiveDraft, EditorState, InlinePointerDrag, TextDraft, TextPlacement, ViewportTransform,
};

use super::fonts::annotation_font;
use super::pointer::{press_pointer_pos, release_pointer_pos};
use super::resize::{resize_height_input_id, resize_width_input_id};

pub(super) fn inline_text_id() -> egui::Id {
    egui::Id::new("minisnap_inline_text")
}

/// The post-input layout of the open text draft, if any.
pub(super) fn inline_draft_layout(state: &EditorState) -> Option<TextLayout> {
    let ActiveDraft::Text(draft) = state.active_draft.as_ref()? else {
        return None;
    };
    inline_placement_layout(draft, inline_label_size(state))
}

/// Layout that places a live text draft.
///
/// An empty callout draft shows the hint in place of its text, so the hint
/// measures the box that is centred on the anchor and carries the arrow tail.
/// Every other draft, including an empty plain label, measures its content.
fn inline_placement_layout(draft: &TextDraft, font_size: f32) -> Option<TextLayout> {
    if draft.content.is_empty() && draft.callout().is_some() {
        layout_text(INLINE_HINT_TEXT, font_size)
    } else {
        layout_text(&draft.content, font_size)
    }
}

/// Height of the inline label editor, in logical points.
const INLINE_TEXT_HEIGHT: f32 = 26.0;

/// Width of the hidden inline field, wide enough for any label to stay on one
/// visual row per LF.
const INLINE_FIELD_WIDTH: f32 = 100_000.0;

/// Hint painted at an empty inline draft before the user types.
const INLINE_HINT_TEXT: &str = "Text";

fn inline_enter_committed_id() -> egui::Id {
    egui::Id::new("minisnap_inline_enter_committed")
}

fn mark_inline_enter_committed(ctx: &egui::Context) {
    ctx.data_mut(|data| data.insert_temp(inline_enter_committed_id(), true));
}

pub(super) fn take_inline_enter_committed(ctx: &egui::Context) -> bool {
    let committed = ctx
        .data(|data| data.get_temp::<bool>(inline_enter_committed_id()))
        .unwrap_or(false);
    ctx.data_mut(|data| data.remove::<bool>(inline_enter_committed_id()));
    committed
}

/// Replace CRLF and lone CR with LF before the field counts characters.
fn normalize_line_endings(events: &mut [egui::Event]) {
    for event in events {
        let text = match event {
            egui::Event::Text(text) | egui::Event::Paste(text) => text,
            _ => continue,
        };
        if text.contains('\r') {
            *text = text.replace("\r\n", "\n").replace('\r', "\n");
        }
    }
}

/// Index of the Enter that commits the draft.
///
/// An Enter only commits when it comes after the last IME event; winit swallows
/// the Enter that confirms a composition, so a later plain Enter is a commit.
fn enter_commit_index(events: &[egui::Event]) -> Option<usize> {
    let mut follows_ime_commit = false;
    for (index, event) in events.iter().enumerate() {
        if matches!(
            event,
            egui::Event::Key {
                key: egui::Key::Enter,
                pressed: true,
                ..
            }
        ) {
            if follows_ime_commit {
                follows_ime_commit = false;
                continue;
            }
            return Some(index);
        }
        follows_ime_commit = matches!(event, egui::Event::Ime(egui::ImeEvent::Commit(_)));
    }
    None
}

/// Character range of the word under a caret index.
///
/// Mirrors egui's private word selection with its public boundary helpers.
fn inline_word_range(content: &str, caret: usize) -> egui::text::CCursorRange {
    use egui::text_selection::text_cursor_state::{
        ccursor_next_word, ccursor_previous_word, is_word_char,
    };

    let ccursor = egui::text::CCursor::new(caret);
    if caret == 0 {
        return egui::text::CCursorRange::two(ccursor, ccursor_next_word(content, ccursor));
    }
    let it = content.chars();
    let mut it = it.skip(caret - 1);
    let Some(before) = it.next() else {
        return egui::text::CCursorRange::two(ccursor, ccursor_next_word(content, ccursor));
    };
    let Some(after) = it.next() else {
        return egui::text::CCursorRange::two(ccursor_previous_word(content, ccursor), ccursor);
    };
    if is_word_char(before) && is_word_char(after) {
        let min = ccursor_previous_word(content, egui::text::CCursor::new(caret + 1));
        let max = ccursor_next_word(content, min);
        egui::text::CCursorRange::two(min, max)
    } else if is_word_char(before) {
        let min = ccursor_previous_word(content, ccursor);
        let max = ccursor_next_word(content, min);
        egui::text::CCursorRange::two(min, max)
    } else if is_word_char(after) {
        let max = ccursor_next_word(content, ccursor);
        egui::text::CCursorRange::two(ccursor, max)
    } else {
        let min = ccursor_previous_word(content, ccursor);
        let max = ccursor_next_word(content, ccursor);
        egui::text::CCursorRange::two(min, max)
    }
}

/// Font size of the label open in the inline field.
fn inline_label_size(state: &EditorState) -> f32 {
    match &state.active_draft {
        Some(ActiveDraft::Text(draft)) => {
            let default = match draft.placement {
                TextPlacement::Callout { .. } => state.callout_font_size,
                TextPlacement::Label { .. } => state.font_size,
            };
            draft
                .editing
                .as_ref()
                .map_or(default, |edit| edit.font_size)
        }
        _ => state.font_size,
    }
}

/// Local point of a screen position on the draft's unrotated label.
fn inline_local_point(
    draft: &TextDraft,
    layout: &TextLayout,
    transform: &ViewportTransform,
    pointer: Pos2,
) -> [f32; 2] {
    let position = draft.top_left(layout);
    let pivot = layout.bounds.pivot_at(position);
    let image = transform.screen_to_image([pointer.x, pointer.y]);
    let local = rotate_about(image, pivot, -draft.rotation_radians());
    [local[0] - position[0], local[1] - position[1]]
}

/// Caret index of a screen position, clamped to the nearest line stop.
fn inline_caret_index(
    draft: &TextDraft,
    layout: &TextLayout,
    transform: &ViewportTransform,
    pointer: Pos2,
) -> usize {
    if draft.content.is_empty() {
        // An empty draft has one caret stop, however wide its hint box is.
        return 0;
    }
    layout.nearest_caret(inline_local_point(draft, layout, transform, pointer))
}

/// Width of the empty draft's hint in image pixels.
fn inline_hint_width(ui: &egui::Ui, state: &EditorState, transform: &ViewportTransform) -> f32 {
    let font_size = inline_label_size(state);
    let size = (egui_text_size(font_size) * transform.points_per_pixel()).max(1.0);
    let width = ui
        .painter()
        .layout_no_wrap(
            INLINE_HINT_TEXT.to_owned(),
            annotation_font(size),
            Color32::TRANSPARENT,
        )
        .size()
        .x;
    width / transform.points_per_pixel().max(f32::EPSILON)
}

/// Caret index under `pointer`, or `None` when the pointer is outside the label.
fn inline_hit_caret(
    draft: &TextDraft,
    layout: &TextLayout,
    transform: &ViewportTransform,
    pointer: Pos2,
    hint_width: f32,
) -> Option<usize> {
    let local = inline_local_point(draft, layout, transform, pointer);
    let width = if draft.content.is_empty() {
        if draft.callout().is_some() {
            layout.bounds.size[0]
        } else {
            hint_width
        }
    } else {
        layout.bounds.size[0]
    };
    let inside = local[0] >= 0.0
        && local[0] <= width
        && local[1] >= 0.0
        && local[1] <= layout.bounds.size[1];
    inside.then(|| {
        if draft.content.is_empty() {
            0
        } else {
            layout.nearest_caret(local)
        }
    })
}

/// Caret index under `pointer` on the open label, or `None` when there is no
/// label or the pointer is outside it.
pub(super) fn inline_label_hit(
    ui: &egui::Ui,
    state: &EditorState,
    transform: &ViewportTransform,
    pointer: Pos2,
) -> Option<usize> {
    let Some(ActiveDraft::Text(draft)) = &state.active_draft else {
        return None;
    };
    let layout = inline_placement_layout(draft, inline_label_size(state))?;
    inline_hit_caret(
        draft,
        &layout,
        transform,
        pointer,
        inline_hint_width(ui, state, transform),
    )
}

/// Select the word under `pointer` in the open label.
pub(super) fn select_inline_word(
    ui: &egui::Ui,
    state: &mut EditorState,
    transform: &ViewportTransform,
    pointer: Pos2,
) -> bool {
    let Some(index) = inline_label_hit(ui, state, transform, pointer) else {
        return false;
    };
    let Some(ActiveDraft::Text(draft)) = &state.active_draft else {
        return false;
    };
    store_inline_range(ui.ctx(), inline_word_range(&draft.content, index));
    state.gestures.clear_inline_drag();
    ui.ctx()
        .memory_mut(|memory| memory.request_focus(inline_text_id()));
    true
}

/// Character range to store in the hidden field.
fn store_inline_range(ctx: &egui::Context, range: egui::text::CCursorRange) {
    let mut state =
        egui::widgets::text_edit::TextEditState::load(ctx, inline_text_id()).unwrap_or_default();
    state.cursor.set_char_range(Some(range));
    state.store(ctx, inline_text_id());
}

/// Handle a pointer press or drag on the open label.
///
/// Returns whether the inline label owns this frame's pointer gesture.
pub(super) fn handle_inline_pointer(
    ui: &egui::Ui,
    state: &mut EditorState,
    transform: &ViewportTransform,
) -> bool {
    let ctx = ui.ctx();
    let primary_down = ctx.input(|input| input.pointer.primary_down());

    if let Some(drag) = state.gestures.inline_drag() {
        if let Some(ActiveDraft::Text(draft)) = &state.active_draft
            && let Some(layout) = inline_placement_layout(draft, inline_label_size(state))
            && let Some(pointer) =
                release_pointer_pos(ctx).or_else(|| ctx.input(|input| input.pointer.latest_pos()))
        {
            let primary = inline_caret_index(draft, &layout, transform, pointer);
            store_inline_range(
                ctx,
                egui::text::CCursorRange {
                    primary: egui::text::CCursor::new(primary),
                    secondary: egui::text::CCursor::new(drag.anchor),
                },
            );
        }
        if !primary_down {
            state.gestures.clear_inline_drag();
        }
        ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
        return true;
    }

    if !ctx.input(|input| input.pointer.primary_pressed()) {
        return false;
    }
    let Some(pointer) = press_pointer_pos(ctx) else {
        return false;
    };
    let Some(ActiveDraft::Text(draft)) = &state.active_draft else {
        return false;
    };
    let Some(layout) = inline_placement_layout(draft, inline_label_size(state)) else {
        return false;
    };
    let Some(index) = inline_hit_caret(
        draft,
        &layout,
        transform,
        pointer,
        inline_hint_width(ui, state, transform),
    ) else {
        return false;
    };

    let shift = ctx.input(|input| input.modifiers.shift);
    let secondary = if shift {
        egui::widgets::text_edit::TextEditState::load(ctx, inline_text_id())
            .and_then(|state| state.cursor.char_range())
            .map_or(index, |range| range.secondary.index)
    } else {
        index
    };
    let primary_down = ctx.input(|input| input.pointer.primary_down());
    let primary = if primary_down {
        index
    } else {
        ctx.input(|input| input.pointer.latest_pos())
            .map_or(index, |pointer| {
                inline_caret_index(draft, &layout, transform, pointer)
            })
    };
    store_inline_range(
        ctx,
        egui::text::CCursorRange {
            primary: egui::text::CCursor::new(primary),
            secondary: egui::text::CCursor::new(secondary),
        },
    );
    state.gestures.mark_inline_press();
    if primary_down {
        state
            .gestures
            .set_inline_drag(InlinePointerDrag { anchor: secondary });
    } else {
        state.gestures.clear_inline_drag();
    }
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    true
}

/// Screen bounds of a local caret position, rotated with the label.
fn inline_caret_rect(
    transform: &ViewportTransform,
    position: [f32; 2],
    layout: &TextLayout,
    rotation_radians: f32,
    local: [f32; 2],
) -> Rect {
    let top = inline_world_point(transform, position, layout, rotation_radians, local);
    let bottom = inline_world_point(
        transform,
        position,
        layout,
        rotation_radians,
        [local[0], local[1] + layout.font_size],
    );
    Rect::from_two_pos(top, bottom)
}

/// Screen point of a local label point, rotated with the label.
fn inline_world_point(
    transform: &ViewportTransform,
    position: [f32; 2],
    layout: &TextLayout,
    rotation_radians: f32,
    local: [f32; 2],
) -> Pos2 {
    let pivot = layout.bounds.pivot_at(position);
    Pos2::from(transform.image_to_screen(rotate_about(
        [position[0] + local[0], position[1] + local[1]],
        pivot,
        rotation_radians,
    )))
}

/// Paint the weak hint at an empty inline draft.
pub(super) fn paint_inline_hint(
    painter: &egui::Painter,
    transform: &ViewportTransform,
    position: [f32; 2],
    layout: &TextLayout,
    rotation_radians: f32,
) {
    let tokens = crate::theme::tokens(painter.ctx());
    let size = (egui_text_size(layout.font_size) * transform.points_per_pixel()).max(1.0);
    let pivot = layout.bounds.pivot_at(position);
    let origin = transform.image_to_screen(rotate_about(position, pivot, rotation_radians));
    let galley = painter.layout_no_wrap(
        INLINE_HINT_TEXT.to_owned(),
        annotation_font(size),
        tokens.muted,
    );
    let mut shape = egui::epaint::TextShape::new(Pos2::from(origin), galley, tokens.muted);
    shape.angle = rotation_radians;
    painter.add(Shape::Text(shape));
}

/// Caret visibility and the delay until its next visibility change.
fn inline_caret_blink(now: f64, style: &egui::style::TextCursorStyle) -> (bool, f64) {
    let on_duration = f64::from(style.on_duration);
    let period = f64::from(style.on_duration + style.off_duration).max(f64::EPSILON);
    let phase = now % period;
    let visible = !style.blink || phase < on_duration;
    let next_change = if !style.blink {
        0.0
    } else if visible {
        on_duration - phase
    } else {
        period - phase
    };
    (visible, next_change)
}

/// Paint the draft's selection quads and its blinking caret.
pub(super) fn paint_inline_cursor(
    painter: &egui::Painter,
    transform: &ViewportTransform,
    position: [f32; 2],
    layout: &TextLayout,
    rotation_radians: f32,
    range: egui::text::CCursorRange,
    tokens: &crate::theme::Tokens,
) {
    let fill = crate::theme::inline_selection_fill(tokens);
    let caret_stroke = crate::theme::inline_caret_stroke(tokens);
    let [start, end] = range.sorted().map(|cursor| cursor.index);
    let quad = |corners: [[f32; 2]; 4]| {
        let corners = corners
            .map(|local| inline_world_point(transform, position, layout, rotation_radians, local))
            .to_vec();
        Shape::convex_polygon(corners, fill, Stroke::NONE)
    };

    for (line_index, line) in layout.lines.iter().enumerate() {
        let segment_start = start.max(line.start);
        let segment_end = end.min(line.end);
        if segment_start < segment_end {
            let y = layout.line_top(line_index);
            let x0 = layout.caret_at(segment_start)[0];
            let x1 = layout.caret_at(segment_end)[0];
            painter.add(quad([
                [x0, y],
                [x1, y],
                [x1, y + layout.font_size],
                [x0, y + layout.font_size],
            ]));
        }
        if line_index + 1 < layout.lines.len() && start <= line.end && end > line.end {
            let top = inline_world_point(
                transform,
                position,
                layout,
                rotation_radians,
                [line.width, layout.line_top(line_index)],
            );
            let bottom = inline_world_point(
                transform,
                position,
                layout,
                rotation_radians,
                [line.width, layout.line_top(line_index) + layout.font_size],
            );
            painter.line_segment(
                [top, bottom],
                Stroke::new(crate::theme::INLINE_CARET_WIDTH, fill),
            );
        }
    }

    let ctx = painter.ctx();
    let window_focused = ctx.input(|input| input.focused);
    if !window_focused || !ctx.memory(|memory| memory.has_focus(inline_text_id())) {
        return;
    }
    let cursor_style = ctx.style().visuals.text_cursor.clone();
    let now = ctx.input(|input| input.time);
    let (visible, next_change) = inline_caret_blink(now, &cursor_style);
    if visible {
        let local = layout.caret_at(range.primary.index);
        let top = inline_world_point(transform, position, layout, rotation_radians, local);
        let bottom = inline_world_point(
            transform,
            position,
            layout,
            rotation_radians,
            [local[0], local[1] + layout.font_size],
        );
        painter.line_segment([top, bottom], caret_stroke);
    }
    if cursor_style.blink {
        ctx.request_repaint_after(std::time::Duration::from_secs_f32(next_change as f32));
    }
}

/// Place egui's IME candidate window at the visible caret.
pub(super) fn update_inline_ime_cursor(
    ctx: &egui::Context,
    state: &EditorState,
    transform: &ViewportTransform,
    layout: Option<&TextLayout>,
    range: Option<egui::text::CCursorRange>,
) {
    let Some(range) = range else {
        return;
    };
    let Some(ActiveDraft::Text(draft)) = &state.active_draft else {
        return;
    };
    let Some(layout) = layout else {
        return;
    };
    let local = layout.caret_at(range.primary.index);
    let position = draft.top_left(layout);
    let rect = inline_caret_rect(transform, position, layout, draft.rotation_radians(), local);
    let rect = rect.expand2(Vec2::new(crate::theme::INLINE_CARET_WIDTH / 2.0, 0.0));
    ctx.output_mut(|output| {
        output.ime = Some(egui::output::IMEOutput {
            rect,
            cursor_rect: rect,
        });
    });
}

/// Run the hidden multiline field and return the range it selected.
pub(super) fn draw_inline_text(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    transform: &ViewportTransform,
) -> Option<egui::text::CCursorRange> {
    let mut cancel = false;
    let mut commit = false;
    let enter_commit;
    let range;
    let default_font_size = inline_label_size(state);
    let pressed_now = state.gestures.inline_press_active();
    state.gestures.clear_inline_press();

    {
        let Some(ActiveDraft::Text(draft)) = state.active_draft.as_mut() else {
            return None;
        };
        let label_size = default_font_size;
        let field_size = (egui_text_size(label_size) * transform.points_per_pixel()).max(1.0);
        if draft.field_needs_reset {
            draft.field_needs_reset = false;
            ui.ctx().data_mut(|data| {
                data.remove::<egui::widgets::text_edit::TextEditState>(inline_text_id());
            });
            ui.memory_mut(|memory| memory.request_focus(inline_text_id()));
        }

        // The field sits entirely off the canvas, wide enough for any label to
        // keep one visual row per LF. Its unrotated galley never chooses the
        // caret and it cannot take a canvas click; the canvas paints the
        // visible text, selection, and caret from the core layout.
        let hidden_rect = Rect::from_min_size(
            Pos2::new(-INLINE_FIELD_WIDTH, -INLINE_TEXT_HEIGHT),
            Vec2::new(INLINE_FIELD_WIDTH, INLINE_TEXT_HEIGHT),
        );
        ui.ctx()
            .input_mut(|input| normalize_line_endings(&mut input.events));
        let enter_index = ui.ctx().input(|input| enter_commit_index(&input.events));
        let trailing = enter_index.map(|index| {
            ui.ctx()
                .input_mut(|input| input.events.split_off(index + 1))
        });
        let previous_selection = ui.visuals().selection;
        let previous_cursor = ui.visuals().text_cursor.clone();
        ui.visuals_mut().selection.bg_fill = Color32::TRANSPARENT;
        ui.visuals_mut().selection.stroke = Stroke::NONE;
        ui.visuals_mut().text_cursor.stroke = Stroke::NONE;
        ui.visuals_mut().text_cursor.preview = false;
        ui.visuals_mut().text_cursor.blink = false;
        let text_font = annotation_font(field_size);
        let layouter_font = text_font.clone();
        let mut layouter = |ui: &egui::Ui, text: &str, _wrap_width: f32| {
            ui.fonts(|fonts| {
                fonts.layout(
                    text.to_owned(),
                    layouter_font.clone(),
                    Color32::TRANSPARENT,
                    f32::INFINITY,
                )
            })
        };
        let response = ui.put(
            hidden_rect,
            egui::TextEdit::multiline(&mut draft.content)
                .id(inline_text_id())
                .font(text_font)
                .text_color(Color32::TRANSPARENT)
                .frame(false)
                .margin(egui::Margin::ZERO)
                .desired_width(f32::INFINITY)
                .layouter(&mut layouter)
                .return_key(None),
        );
        ui.visuals_mut().selection = previous_selection;
        ui.visuals_mut().text_cursor = previous_cursor;
        if let Some(trailing) = trailing {
            ui.ctx().input_mut(|input| input.events = trailing);
        }

        range = egui::widgets::text_edit::TextEditState::load(ui.ctx(), inline_text_id())
            .and_then(|state| state.cursor.char_range());
        // egui surrenders focus while the widget is not in the previous
        // pass's widget list, so the first frame of a draft needs one more
        // request. An inside-label gesture keeps its focus even though the
        // canvas took the press; a deliberate loss (a toolbar click) keeps
        // the loss.
        let inside_gesture = state.gestures.inline_drag().is_some() || pressed_now;
        if inside_gesture || (!response.has_focus() && !response.lost_focus()) {
            response.request_focus();
        }
        let ime_event = ui.ctx().input(|input| {
            input
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::Ime(_)))
        });
        let escape = ui.ctx().input(|input| input.key_pressed(egui::Key::Escape)) && !ime_event;
        let enter = enter_index.is_some();
        enter_commit = enter;

        if escape {
            cancel = true;
        } else if enter || (response.lost_focus() && !inside_gesture) {
            commit = true;
        }
    }

    if cancel {
        state.cancel_draft();
        ui.memory_mut(|memory| memory.surrender_focus(inline_text_id()));
        None
    } else if commit {
        state.commit_text();
        if enter_commit {
            mark_inline_enter_committed(ui.ctx());
        }
        ui.memory_mut(|memory| memory.surrender_focus(inline_text_id()));
        None
    } else {
        range
    }
}

/// The editor text field that owns keyboard focus, if any.
pub(super) fn focused_text_field(ctx: &egui::Context) -> Option<egui::Id> {
    ctx.memory(|memory| {
        [
            inline_text_id(),
            resize_width_input_id(),
            resize_height_input_id(),
        ]
        .into_iter()
        .find(|id| memory.has_focus(*id))
    })
}

#[cfg(test)]
#[path = "text_edit_tests.rs"]
mod tests;
