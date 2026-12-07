//! The transparent overlay that selects a recording area.

use egui::{Color32, CursorIcon, Pos2, Rect, Stroke, StrokeKind, Vec2};
use minisnap_core::document::CropRect;

use crate::editor_state::{
    Corner, CropDrag, CropHit, corner_inside_reach, crop_handle_side, crop_hit,
};
use crate::recording_state::{MIN_RECORD_AREA, ScreenRect, selection_rect};
use crate::theme;
use crate::widgets::{ButtonKind, CROP_HANDLE_OUTLINE, button_sized, paint_corner_handles};

/// Alpha of the dim layer painted around the selection.
const DIM_ALPHA: u8 = 64;
/// Width of the rectangle outline.
const OUTLINE_WIDTH: f32 = 1.5;
/// Display points per crop coordinate.
///
/// The overlay treats the display as an image measured in points, so one
/// logical display point is one crop coordinate for the press hit test and for
/// the cursor zone. This mapping is the overlay's own and does not depend on
/// the pixel density of the recorded video.
const POINTS_PER_PIXEL: f32 = 1.0;
/// Gap between the selection rectangle and its size readout.
const READOUT_GAP: f32 = 6.0;
/// Padding between a text block and the edge of its pill.
const PILL_PADDING: Vec2 = Vec2::new(4.0, 2.0);
/// Corner radius of a text pill.
const PILL_RADIUS: u8 = 4;
/// Font size of the size readout.
const READOUT_SIZE: f32 = 12.0;
/// First line of the hint shown before a drag.
const HINT_TITLE: &str = "Drag to select the area to record";
/// Second line of the hint shown before a drag.
const HINT_CANCEL: &str = "Esc to cancel";
/// Font size of both hint lines.
const HINT_SIZE: f32 = 13.0;
/// Gap between the two hint lines.
const HINT_LINE_GAP: f32 = 3.0;
/// Padding between the hint's text and the edge of its pill.
const HINT_PADDING: Vec2 = Vec2::new(12.0, 8.0);
/// Corner radius of the hint's pill.
const HINT_RADIUS: u8 = 6;
/// Key under which the confirmation bar stores its button ids for the next frame.
const CONFIRM_BUTTON_IDS: &str = "selection_confirm_button_ids";
/// Gap between the selection or its readout and the confirmation bar.
const CONFIRM_BAR_GAP: f32 = 8.0;
/// Padding between the confirmation bar's surface and its buttons.
const CONFIRM_BAR_PADDING: f32 = theme::SPACE_SM;
/// Gap between the two buttons of the confirmation bar.
const CONFIRM_BUTTON_GAP: f32 = theme::SPACE_SM;
/// Width of the **Start Recording** button.
const START_BUTTON_WIDTH: f32 = 140.0;
/// Width of the **Cancel** button.
const CANCEL_BUTTON_WIDTH: f32 = 80.0;
/// Half the length of the reticle cross, in points.
const RETICLE_ARM: f32 = 11.5;
/// Width of the reticle cross lines and ring stroke.
const RETICLE_LINE_WIDTH: f32 = 1.0;
/// Dark ink of the reticle.
const RETICLE_INK: [u8; 3] = [34, 31, 33];
/// Alpha of the reticle cross.
const RETICLE_CROSS_ALPHA: u8 = 194;
/// Outer radius of the reticle ring, in points.
const RETICLE_RING_OUTER_RADIUS: f32 = 6.0;
/// Alpha of the reticle ring stroke.
const RETICLE_RING_STROKE_ALPHA: u8 = 102;
/// Alpha of the reticle ring fill.
const RETICLE_RING_FILL_ALPHA: u8 = 38;
/// Font size of the two coordinate lines beside the reticle.
const RETICLE_LABEL_SIZE: f32 = 11.0;
/// Gap from the hot spot to the coordinate pill, clear of the ring.
const RETICLE_LABEL_GAP: Vec2 = Vec2::new(8.0, 6.0);
/// Gap between the two coordinate lines.
const RETICLE_LABEL_LINE_GAP: f32 = 1.0;

/// Where the current drag started and what it is doing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SelectionState {
    /// Display the overlay covers, in global points.
    pub display: ScreenRect,
    /// Gesture the primary button started, while it runs.
    pub drag: Option<CropDrag>,
    /// Local point under the pointer, seeded with the position read when the
    /// overlay opened and replaced by the first position egui reports.
    pub pointer: Option<[f64; 2]>,
    /// Selection kept after a release, in global points.
    pub chosen: Option<ScreenRect>,
    /// Where the primary button went down, while that press may still be a
    /// click; cleared once the pointer drags past egui's click threshold.
    press: Option<[f64; 2]>,
}

impl SelectionState {
    /// Start a selection on one display with no drag in progress.
    pub fn new(display: ScreenRect, pointer: Option<[f64; 2]>) -> Self {
        Self {
            display,
            drag: None,
            pointer,
            chosen: None,
            press: None,
        }
    }

    /// Whether the known pointer lies inside the display.
    ///
    /// A known pointer lets the overlay hide the hardware cursor and paint the
    /// reticle from its first frame.
    pub fn pointer_in_display(&self) -> bool {
        self.pointer.is_some_and(|pointer| {
            pointer[0] >= 0.0
                && pointer[1] >= 0.0
                && pointer[0] < f64::from(self.display.width)
                && pointer[1] < f64::from(self.display.height)
        })
    }
}

/// What the overlay wants the app loop to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionAction {
    /// The drag continues or the overlay waits for input.
    None,
    /// The user confirmed this rectangle.
    Selected(ScreenRect),
    /// The user cancelled the selection.
    Cancel,
}

/// Draw the overlay and report the selection the user confirmed this frame.
pub fn draw_selection(ctx: &egui::Context, state: &mut SelectionState) -> SelectionAction {
    let tokens = theme::tokens(ctx);
    let screen = ctx.screen_rect();
    let painter = ctx.layer_painter(egui::LayerId::background());
    let font = egui::FontId::proportional(READOUT_SIZE);
    let sample = painter
        .layout_no_wrap("0 × 0".to_string(), font.clone(), tokens.fg)
        .size();

    let chosen_local = state
        .chosen
        .map(|rect| local_selection(state.display, rect));
    // A bar hidden for the running gesture must not take this frame's press.
    let input_bar = if manipulating(state) {
        None
    } else {
        chosen_local
            .map(|selection| chosen_placement(selection, screen, confirm_bar_size(), sample).2)
    };

    let chosen_before = state.chosen;
    let (action, selection_changed) = read_input(ctx, state, input_bar);
    if !matches!(action, SelectionAction::None) {
        return action;
    }

    let chosen_local = state
        .chosen
        .map(|rect| local_selection(state.display, rect));
    let dragging = match (state.drag, state.pointer) {
        (Some(CropDrag::New { anchor }), Some(pointer)) => {
            Some(new_drag_preview_local(state.display, anchor, pointer).intersect(screen))
        }
        _ => None,
    };
    let selection = chosen_local.or(dragging);

    for rect in dim_rects(screen, selection) {
        if rect.is_positive() {
            painter.rect_filled(rect, 0.0, Color32::from_black_alpha(DIM_ALPHA));
        }
    }

    if selection.is_none() {
        paint_hint(&painter, screen, tokens);
    }

    if let Some(rect) = selection {
        painter.rect_stroke(
            rect,
            0.0,
            Stroke::new(OUTLINE_WIDTH, tokens.accent),
            StrokeKind::Inside,
        );
        let [red, green, blue, alpha] = CROP_HANDLE_OUTLINE;
        paint_corner_handles(
            &painter,
            rect,
            crop_handle_side(rect.width(), rect.height()),
            tokens.accent,
            Color32::from_rgba_unmultiplied(red, green, blue, alpha),
        );
    }

    let bar = if manipulating(state) {
        None
    } else {
        chosen_local
            .map(|selection| chosen_placement(selection, screen, confirm_bar_size(), sample).2)
    };
    let mut action = SelectionAction::None;
    if let (Some(chosen), Some(rect)) = (state.chosen, chosen_local) {
        let text = format!("{} × {}", chosen.width, chosen.height);
        let size = painter
            .layout_no_wrap(text.clone(), font.clone(), tokens.fg)
            .size();
        let (position, align, _) = chosen_placement(rect, screen, confirm_bar_size(), size);
        paint_readout(&painter, position, align, &text, font, tokens);
        if let Some(bar_rect) = bar {
            let confirmable = !selection_changed && chosen_before == Some(chosen);
            action = draw_confirm_bar(ctx, bar_rect, chosen, confirmable);
        }
    }

    if let Some(pointer) = state.pointer {
        let icon = cursor_icon(state, bar, pointer);
        if icon == CursorIcon::None {
            // The bar sits in a foreground layer, so the reticle and its label
            // go one order higher and the opaque bar never covers them.
            let reticle = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Tooltip,
                egui::Id::new("selection_reticle"),
            ));
            paint_reticle(&reticle, state, screen, ctx.pixels_per_point(), tokens);
        }
        ctx.set_cursor_icon(icon);
    }

    action
}

/// Whether a resize or move of the chosen rectangle runs.
fn manipulating(state: &SelectionState) -> bool {
    matches!(
        state.drag,
        Some(CropDrag::Resize { .. } | CropDrag::Move { .. })
    )
}

/// Size of the confirmation bar, matching what [`draw_confirm_bar`] paints.
fn confirm_bar_size() -> Vec2 {
    Vec2::new(
        2.0 * CONFIRM_BAR_PADDING + START_BUTTON_WIDTH + CONFIRM_BUTTON_GAP + CANCEL_BUTTON_WIDTH,
        theme::CONTROL_HEIGHT + 2.0 * CONFIRM_BAR_PADDING,
    )
}

/// Size of the size readout's pill for a laid-out text.
fn readout_pill_size(text_size: Vec2) -> Vec2 {
    text_size + 2.0 * PILL_PADDING
}

/// Fill the pill behind a block of text.
///
/// The size readout and the reticle label share the surface, the padding, and
/// the corner radius, so both keep their contrast over white content and inside
/// a selection as well as over the dim.
fn paint_pill(painter: &egui::Painter, pill: Rect, tokens: &theme::Tokens) {
    painter.rect_filled(pill, PILL_RADIUS, tokens.surface);
}

/// Draw the size readout on a filled pill of the given placement.
fn paint_readout(
    painter: &egui::Painter,
    position: Pos2,
    align: egui::Align2,
    text: &str,
    font: egui::FontId,
    tokens: &theme::Tokens,
) {
    let galley = painter.layout_no_wrap(text.to_owned(), font, tokens.fg);
    let text_rect = align.anchor_size(position, galley.size());
    paint_pill(painter, text_rect.expand2(PILL_PADDING), tokens);
    painter.galley(text_rect.min, galley, tokens.fg);
}

/// Draw the hint that waits for a drag, centred on the display.
///
/// The pill carries the surface and text tokens, like the size readout, so the
/// hint keeps its contrast over any content. It paints no widgets, so a press
/// on it reaches the overlay and starts a drag.
fn paint_hint(painter: &egui::Painter, screen: Rect, tokens: &theme::Tokens) {
    let font = egui::FontId::proportional(HINT_SIZE);
    let title = painter.layout_no_wrap(HINT_TITLE.to_owned(), font.clone(), tokens.fg);
    let cancel = painter.layout_no_wrap(HINT_CANCEL.to_owned(), font, tokens.muted);
    let text_size = Vec2::new(
        title.size().x.max(cancel.size().x),
        title.size().y + HINT_LINE_GAP + cancel.size().y,
    );
    let pill = Rect::from_center_size(screen.center(), text_size + 2.0 * HINT_PADDING);
    painter.rect_filled(pill, HINT_RADIUS, tokens.surface);
    let title_pos = Pos2::new(
        pill.center().x - title.size().x / 2.0,
        pill.center().y - text_size.y / 2.0,
    );
    painter.galley(title_pos, title, tokens.fg);
    painter.galley(
        Pos2::new(
            pill.center().x - cancel.size().x / 2.0,
            title_pos.y + text_size.y - cancel.size().y,
        ),
        cancel,
        tokens.muted,
    );
}

/// Draw **Start Recording** and **Cancel** on the bar at `rect`.
///
/// `confirmable` says the chosen rectangle was already chosen when the frame
/// began, so Enter and the buttons may act on it; a rectangle this frame
/// created or adjusted cannot be confirmed by input of the same frame.
fn draw_confirm_bar(
    ctx: &egui::Context,
    rect: Rect,
    chosen: ScreenRect,
    confirmable: bool,
) -> SelectionAction {
    let tokens = theme::tokens(ctx);
    let mut action = SelectionAction::None;
    let mut start_focused = false;
    let mut cancel_focused = false;
    let mut button_ids = None;
    let _ = egui::Area::new(egui::Id::new("selection_confirm_bar"))
        .order(egui::Order::Foreground)
        .fixed_pos(rect.min)
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(tokens.surface)
                .corner_radius(theme::RADIUS_LG)
                .inner_margin(CONFIRM_BAR_PADDING)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = CONFIRM_BUTTON_GAP;
                    ui.horizontal(|ui| {
                        let start = button_sized(
                            ui,
                            ButtonKind::Primary,
                            "Start Recording",
                            START_BUTTON_WIDTH,
                        );
                        start_focused = start.has_focus();
                        crate::widget_record::record_widget("selection_start", &start);
                        if confirmable && start.clicked() {
                            action = SelectionAction::Selected(chosen);
                        }

                        let cancel =
                            button_sized(ui, ButtonKind::Default, "Cancel", CANCEL_BUTTON_WIDTH);
                        cancel_focused = cancel.has_focus();
                        crate::widget_record::record_widget("selection_cancel", &cancel);
                        if confirmable && cancel.clicked() {
                            action = SelectionAction::Cancel;
                        }
                        button_ids = Some([start.id, cancel.id]);
                    });
                });
        });

    if let Some(ids) = button_ids {
        ctx.data_mut(|data| data.insert_temp(egui::Id::new(CONFIRM_BUTTON_IDS), ids));
    }
    if confirmable && fresh_key_press(ctx, egui::Key::Enter) {
        if start_focused {
            action = SelectionAction::Selected(chosen);
        } else if cancel_focused {
            action = SelectionAction::Cancel;
        }
    }

    action
}

/// Place the size readout and the confirmation bar around a chosen selection.
///
/// `readout_size` is the laid-out text; its pill adds [`PILL_PADDING`]. The
/// readout keeps [`READOUT_GAP`] below the rectangle and the bar goes under the
/// readout. Near the bottom the bar goes above the rectangle, and the readout
/// above the bar. When neither side has room, as with a full-height selection,
/// the readout sits inside the top edge, clear of the corner hit areas inside
/// the selection, and the bar inside the selection, clear of them where it
/// fits. A press on a corner beats the bar, so the handles stay reachable even
/// where the bar covers one. The whole pill of the readout and the whole bar
/// stay on the display.
fn chosen_placement(
    selection: Rect,
    screen: Rect,
    bar_size: Vec2,
    readout_size: Vec2,
) -> (Pos2, egui::Align2, Rect) {
    let pill_size = readout_pill_size(readout_size);
    let readout_x = readout_x(selection, screen, pill_size.x) + PILL_PADDING.x;
    let below = selection.bottom() + READOUT_GAP;
    let bar_top = below + readout_size.y + CONFIRM_BAR_GAP;
    if bar_top + bar_size.y <= screen.bottom() {
        let bar = centered_bar(selection, screen, bar_top, bar_size);
        return (Pos2::new(readout_x, below), egui::Align2::LEFT_TOP, bar);
    }

    let bar_top = selection.top() - CONFIRM_BAR_GAP - bar_size.y;
    let readout_bottom = bar_top - CONFIRM_BAR_GAP;
    if readout_bottom + PILL_PADDING.y - pill_size.y >= screen.top() {
        let bar = centered_bar(selection, screen, bar_top, bar_size);
        return (
            Pos2::new(readout_x, readout_bottom),
            egui::Align2::LEFT_BOTTOM,
            bar,
        );
    }

    // A corner that covers the centre rejects it, and a corner press beats the
    // bar, so the bottom of the selection is the remaining place near it.
    let bar = centered_bar(
        selection,
        screen,
        selection.center().y - bar_size.y / 2.0,
        bar_size,
    );
    let bar = if covers_a_corner(selection, bar) {
        centered_bar(selection, screen, selection.bottom() - bar_size.y, bar_size)
    } else {
        bar
    };
    let reach = corner_inside_reach(selection.width(), selection.height(), POINTS_PER_PIXEL);
    let pill_top = (selection.top() + reach[1] + READOUT_GAP).clamp(
        screen.top(),
        (screen.bottom() - pill_size.y).max(screen.top()),
    );
    (
        Pos2::new(readout_x, pill_top + PILL_PADDING.y),
        egui::Align2::LEFT_TOP,
        bar,
    )
}

/// Whether a rectangle covers one of the selection's corner hit areas.
fn covers_a_corner(selection: Rect, rect: Rect) -> bool {
    let reach = corner_inside_reach(selection.width(), selection.height(), POINTS_PER_PIXEL);
    let reach = Vec2::new(reach[0], reach[1]);
    [
        Rect::from_min_size(selection.min, reach),
        Rect::from_min_size(
            selection.min + Vec2::new(selection.width() - reach.x, 0.0),
            reach,
        ),
        Rect::from_min_size(
            selection.min + Vec2::new(0.0, selection.height() - reach.y),
            reach,
        ),
        Rect::from_min_size(selection.max - reach, reach),
    ]
    .into_iter()
    .any(|corner| rect.intersects(corner))
}

/// Left edge of a readout whose whole pill stays on the display.
fn readout_x(selection: Rect, screen: Rect, pill_width: f32) -> f32 {
    (selection.left() - PILL_PADDING.x).clamp(
        screen.left(),
        (screen.right() - pill_width).max(screen.left()),
    )
}

/// Centre a bar on the selection's width and clamp it to the display.
fn centered_bar(selection: Rect, screen: Rect, top: f32, size: Vec2) -> Rect {
    let left = selection.center().x - size.x / 2.0;
    let left = left.clamp(screen.left(), (screen.right() - size.x).max(screen.left()));
    let top = top.clamp(screen.top(), (screen.bottom() - size.y).max(screen.top()));
    Rect::from_min_size(Pos2::new(left, top), size)
}

/// The parts of the display the dim layer covers around a selection.
///
/// The four rectangles cover the display minus the selection and never
/// overlap, so no pixel gets the dim alpha twice. Without a selection the
/// whole display is dimmed.
fn dim_rects(screen: Rect, selection: Option<Rect>) -> [Rect; 4] {
    let Some(selection) = selection.map(|rect| rect.intersect(screen)) else {
        return [screen, Rect::NOTHING, Rect::NOTHING, Rect::NOTHING];
    };
    [
        Rect::from_min_max(screen.min, Pos2::new(screen.right(), selection.top())),
        Rect::from_min_max(Pos2::new(screen.left(), selection.bottom()), screen.max),
        Rect::from_min_max(
            Pos2::new(screen.left(), selection.top()),
            Pos2::new(selection.left(), selection.bottom()),
        ),
        Rect::from_min_max(
            Pos2::new(selection.right(), selection.top()),
            Pos2::new(screen.right(), selection.bottom()),
        ),
    ]
}

/// Turn this frame's pointer and keyboard input into an action.
///
/// A valid release keeps the overlay open with the rectangle chosen. A press
/// outside the confirmation bar starts a gesture: a new drag outside the
/// selection, a resize on a corner, or a move inside it; a press on a corner
/// handle resizes even where the bar covers it. The second value says whether
/// this frame changed the gesture: a press started one, a release ended one, or
/// the pointer left the overlay (`PointerGone`) ended one without a release.
/// Enter can confirm only a rectangle that was already chosen when the frame
/// began, and a focused bar button can take Enter only in that case.
fn read_input(
    ctx: &egui::Context,
    state: &mut SelectionState,
    bar: Option<Rect>,
) -> (SelectionAction, bool) {
    if fresh_key_press(ctx, egui::Key::Escape)
        || ctx.input(|input| input.pointer.secondary_clicked())
    {
        return (SelectionAction::Cancel, false);
    }

    let click_distance = f64::from(ctx.options(|options| options.input_options.max_click_dist));
    let chosen_before = state.chosen;
    let mut selection_changed = false;
    for event in ctx.input(|input| input.events.clone()) {
        match event {
            egui::Event::PointerButton {
                pos,
                button,
                pressed,
                ..
            } => {
                let point = overlay_point(pos);
                state.pointer = Some(point);
                if button != egui::PointerButton::Primary {
                    continue;
                }
                if pressed {
                    selection_changed |= press(state, bar, pos, point);
                } else {
                    let (released, action) = release(state, point, click_distance);
                    selection_changed |= released;
                    if let Some(action) = action {
                        return (action, selection_changed);
                    }
                }
            }
            egui::Event::PointerMoved(pos) => {
                let point = overlay_point(pos);
                state.pointer = Some(point);
                follow_pointer(state, point, click_distance);
            }
            egui::Event::PointerGone => {
                // A lost release never reaches the overlay, so the gesture ends
                // here and keeps the rectangle as it is at that moment. The bar
                // comes back and a bare hover no longer adjusts the area.
                selection_changed |= state.drag.is_some();
                state.pointer = None;
                state.drag = None;
                state.press = None;
            }
            _ => {}
        }
    }

    if !selection_changed
        && state.drag.is_none()
        && !bar_button_has_focus(ctx)
        && let Some(chosen) = chosen_before
        && fresh_key_press(ctx, egui::Key::Enter)
    {
        return (SelectionAction::Selected(chosen), false);
    }
    (SelectionAction::None, selection_changed)
}

/// Start the gesture a primary press asks for.
///
/// Returns whether the press started a gesture. A press on the confirmation bar
/// belongs to the bar, unless it lands on a corner handle the bar covers: a
/// corner hit stays reachable so the user can always resize.
fn press(state: &mut SelectionState, bar: Option<Rect>, pos: Pos2, point: [f64; 2]) -> bool {
    if bar.is_some_and(|bar| bar.contains(pos)) && !hits_corner(state, point) {
        return false;
    }
    let drag = CropDrag::begin(
        state
            .chosen
            .map(|chosen| chosen_crop(state.display, chosen)),
        [point[0] as f32, point[1] as f32],
        POINTS_PER_PIXEL,
    );
    if matches!(drag, CropDrag::New { .. }) {
        state.chosen = None;
    }
    state.drag = Some(drag);
    state.press = Some(point);
    true
}

/// End the running drag at a primary release.
///
/// Returns whether the frame released a gesture and, when a new selection ended
/// too small to keep, the cancel it asks for. A resize or move that never
/// passed egui's click threshold was a click and keeps its rectangle.
fn release(
    state: &mut SelectionState,
    point: [f64; 2],
    click_distance: f64,
) -> (bool, Option<SelectionAction>) {
    let click = still_a_click(state, point, click_distance);
    state.press = None;
    let Some(drag) = state.drag else {
        return (false, None);
    };
    state.drag = None;
    match drag {
        CropDrag::New { anchor } => {
            let released = selection_rect(
                state.display,
                [f64::from(anchor[0]), f64::from(anchor[1])],
                point,
            );
            match released {
                Some(rect) => {
                    state.chosen = Some(rect);
                    (true, None)
                }
                None => (true, Some(SelectionAction::Cancel)),
            }
        }
        CropDrag::Resize { .. } | CropDrag::Move { .. } => {
            if !click && let Some(adjustment) = Adjustment::of(drag) {
                state.chosen = Some(adjustment.rect(state.display, point));
            }
            (true, None)
        }
    }
}

/// Keep the chosen rectangle under the pointer of a running resize or move.
///
/// Nothing changes until the pointer is farther from the press than egui's
/// click threshold, so a click inside or on a handle leaves the rectangle where
/// it is.
fn follow_pointer(state: &mut SelectionState, pointer: [f64; 2], click_distance: f64) {
    let Some(adjustment) = state.drag.and_then(Adjustment::of) else {
        return;
    };
    if still_a_click(state, pointer, click_distance) {
        return;
    }
    state.press = None;
    state.chosen = Some(adjustment.rect(state.display, pointer));
}

/// Whether the running press may still turn out to be a click at `pointer`.
///
/// The press point is cleared once the pointer drags past egui's click
/// threshold, so a missing press point means the gesture is already a drag.
fn still_a_click(state: &SelectionState, pointer: [f64; 2], click_distance: f64) -> bool {
    state.press.is_some_and(|press| {
        let offset = [pointer[0] - press[0], pointer[1] - press[1]];
        offset[0] * offset[0] + offset[1] * offset[1] <= click_distance * click_distance
    })
}

/// Whether `point` falls on a corner handle of the chosen rectangle.
fn hits_corner(state: &SelectionState, point: [f64; 2]) -> bool {
    let Some(chosen) = state.chosen else {
        return false;
    };
    matches!(
        crop_hit(
            Some(chosen_crop(state.display, chosen)),
            [point[0] as f32, point[1] as f32],
            POINTS_PER_PIXEL,
        ),
        CropHit::Corner(_)
    )
}

/// Whether a fresh press of `key` arrived this frame, ignoring key repeats.
///
/// A key held down through a gesture repeats, and a repeat is not a new press.
fn fresh_key_press(ctx: &egui::Context, key: egui::Key) -> bool {
    ctx.input(|input| {
        input.events.iter().any(|event| {
            matches!(
                event,
                egui::Event::Key {
                    key: pressed,
                    pressed: true,
                    repeat: false,
                    ..
                } if *pressed == key
            )
        })
    })
}

/// A running gesture that adjusts the chosen rectangle instead of replacing it.
#[derive(Debug, Clone, Copy)]
enum Adjustment {
    /// A resize of `corner` with the opposite corner fixed at `anchor`.
    Resize {
        corner: Corner,
        anchor: [f32; 2],
        grab: [f32; 2],
    },
    /// A move of the selection `start` that pressed at `press`.
    Move { start: CropRect, press: [f32; 2] },
}

impl Adjustment {
    /// The adjustment a drag performs, or `None` for a new selection.
    fn of(drag: CropDrag) -> Option<Self> {
        match drag {
            CropDrag::Resize {
                corner,
                anchor,
                grab,
            } => Some(Self::Resize {
                corner,
                anchor,
                grab,
            }),
            CropDrag::Move { start, press } => Some(Self::Move { start, press }),
            CropDrag::New { .. } => None,
        }
    }

    /// Rectangle this adjustment shows for the pointer.
    fn rect(self, display: ScreenRect, pointer: [f64; 2]) -> ScreenRect {
        match self {
            Self::Resize {
                corner,
                anchor,
                grab,
            } => resized_selection(display, corner, anchor, grab, pointer),
            Self::Move { start, press } => moved_selection(display, start, press, pointer),
        }
    }
}

/// Rectangle of a resize where the dragged corner stops at the minimum size.
///
/// The dragged side stays on its original side of the fixed corner, so
/// crossing the opposite corner leaves the rectangle no smaller than
/// [`MIN_RECORD_AREA`] instead of flipping or cancelling.
fn resized_selection(
    display: ScreenRect,
    corner: Corner,
    anchor: [f32; 2],
    grab: [f32; 2],
    pointer: [f64; 2],
) -> ScreenRect {
    let width = f64::from(display.width);
    let height = f64::from(display.height);
    let min = MIN_RECORD_AREA;
    let current = [
        pointer[0] - f64::from(grab[0]),
        pointer[1] - f64::from(grab[1]),
    ];
    let anchor = [f64::from(anchor[0]), f64::from(anchor[1])];

    let x = match corner {
        Corner::TopLeft | Corner::BottomLeft => current[0].clamp(0.0, (anchor[0] - min).max(0.0)),
        Corner::TopRight | Corner::BottomRight => {
            current[0].clamp((anchor[0] + min).min(width), width)
        }
    };
    let y = match corner {
        Corner::TopLeft | Corner::TopRight => current[1].clamp(0.0, (anchor[1] - min).max(0.0)),
        Corner::BottomLeft | Corner::BottomRight => {
            current[1].clamp((anchor[1] + min).min(height), height)
        }
    };

    let left = anchor[0].min(x).round();
    let right = anchor[0].max(x).round();
    let top = anchor[1].min(y).round();
    let bottom = anchor[1].max(y).round();
    ScreenRect {
        x: display.x + left as i32,
        y: display.y + top as i32,
        width: (right - left) as u32,
        height: (bottom - top) as u32,
    }
}

/// Rectangle of a move `start` that pressed at `press`, clamped to the display
/// without changing its size.
fn moved_selection(
    display: ScreenRect,
    start: CropRect,
    press: [f32; 2],
    pointer: [f64; 2],
) -> ScreenRect {
    let draft = CropDrag::Move { start, press }.draft_at(
        [pointer[0] as f32, pointer[1] as f32],
        [display.width, display.height],
    );
    let left = draft.anchor[0].min(draft.current[0]).round();
    let right = draft.anchor[0].max(draft.current[0]).round();
    let top = draft.anchor[1].min(draft.current[1]).round();
    let bottom = draft.anchor[1].max(draft.current[1]).round();
    ScreenRect {
        x: display.x + left as i32,
        y: display.y + top as i32,
        width: (right - left) as u32,
        height: (bottom - top) as u32,
    }
}

/// Local rectangle a new drag paints from its anchor to the pointer.
fn new_drag_preview_local(display: ScreenRect, anchor: [f32; 2], pointer: [f64; 2]) -> Rect {
    let draft = CropDrag::New { anchor }.draft_at(
        [pointer[0] as f32, pointer[1] as f32],
        [display.width, display.height],
    );
    Rect::from_two_pos(
        Pos2::new(draft.anchor[0], draft.anchor[1]),
        Pos2::new(draft.current[0], draft.current[1]),
    )
}

/// Width and height a new drag shows, in whole points.
fn new_drag_size(display: ScreenRect, anchor: [f32; 2], pointer: [f64; 2]) -> (u32, u32) {
    let width = f64::from(display.width);
    let height = f64::from(display.height);
    let left = f64::from(anchor[0])
        .min(pointer[0])
        .clamp(0.0, width)
        .round();
    let right = f64::from(anchor[0])
        .max(pointer[0])
        .clamp(0.0, width)
        .round();
    let top = f64::from(anchor[1])
        .min(pointer[1])
        .clamp(0.0, height)
        .round();
    let bottom = f64::from(anchor[1])
        .max(pointer[1])
        .clamp(0.0, height)
        .round();
    ((right - left) as u32, (bottom - top) as u32)
}

/// Hardware cursor for the current zone.
///
/// A running gesture keeps its cursor even when the pointer leaves the handle
/// or the selection. A corner hit wins over the confirmation bar, because a
/// press there resizes. The bar takes the arrow, a chosen selection takes the
/// resize or move cursor, and everywhere else the reticle hides the hardware
/// cursor.
fn cursor_icon(state: &SelectionState, bar: Option<Rect>, pointer: [f64; 2]) -> CursorIcon {
    let point = [pointer[0] as f32, pointer[1] as f32];
    if let Some(drag) = state.drag {
        return match drag {
            CropDrag::New { .. } => CursorIcon::None,
            CropDrag::Resize { corner, .. } => resize_cursor(corner),
            CropDrag::Move { .. } => CursorIcon::Move,
        };
    }
    let hit = state.chosen.map(|chosen| {
        crop_hit(
            Some(chosen_crop(state.display, chosen)),
            point,
            POINTS_PER_PIXEL,
        )
    });
    if let Some(CropHit::Corner(corner)) = hit {
        return resize_cursor(corner);
    }
    if bar.is_some_and(|bar| bar.contains(Pos2::new(point[0], point[1]))) {
        return CursorIcon::Default;
    }
    match hit {
        Some(CropHit::Inside) => CursorIcon::Move,
        _ => CursorIcon::None,
    }
}

/// Diagonal resize cursor of one corner.
fn resize_cursor(corner: Corner) -> CursorIcon {
    match corner {
        Corner::TopLeft | Corner::BottomRight => CursorIcon::ResizeNwSe,
        Corner::TopRight | Corner::BottomLeft => CursorIcon::ResizeNeSw,
    }
}

/// Paint the reticle and its two coordinate lines over the overlay.
fn paint_reticle(
    painter: &egui::Painter,
    state: &SelectionState,
    screen: Rect,
    pixels_per_point: f32,
    tokens: &theme::Tokens,
) {
    let Some(pointer) = state.pointer else {
        return;
    };
    let label = match state.drag {
        Some(CropDrag::New { anchor }) => {
            let (width, height) = new_drag_size(state.display, anchor, pointer);
            [width.to_string(), height.to_string()]
        }
        _ => {
            let x = state.display.x + pointer[0].round() as i32;
            let y = state.display.y + pointer[1].round() as i32;
            [x.to_string(), y.to_string()]
        }
    };
    let hot = snap_point(
        Pos2::new(pointer[0] as f32, pointer[1] as f32),
        pixels_per_point,
    );
    let cross = reticle_color(RETICLE_CROSS_ALPHA);
    painter.line_segment(
        [
            Pos2::new(snap(hot.x - RETICLE_ARM, pixels_per_point), hot.y),
            Pos2::new(snap(hot.x + RETICLE_ARM, pixels_per_point), hot.y),
        ],
        Stroke::new(RETICLE_LINE_WIDTH, cross),
    );
    painter.line_segment(
        [
            Pos2::new(hot.x, snap(hot.y - RETICLE_ARM, pixels_per_point)),
            Pos2::new(hot.x, snap(hot.y + RETICLE_ARM, pixels_per_point)),
        ],
        Stroke::new(RETICLE_LINE_WIDTH, cross),
    );
    painter.circle_filled(
        hot,
        RETICLE_RING_OUTER_RADIUS,
        reticle_color(RETICLE_RING_FILL_ALPHA),
    );
    painter.circle_stroke(
        hot,
        RETICLE_RING_OUTER_RADIUS - RETICLE_LINE_WIDTH / 2.0,
        Stroke::new(RETICLE_LINE_WIDTH, reticle_color(RETICLE_RING_STROKE_ALPHA)),
    );
    paint_reticle_label(painter, hot, &label, screen, tokens);
}

/// Paint the two coordinate lines on a pill that matches the size readout.
///
/// The pill is placed below and to the right of the hot spot, clear of the
/// ring, and flips to the other side when the whole pill would leave the
/// display.
fn paint_reticle_label(
    painter: &egui::Painter,
    hot: Pos2,
    label: &[String; 2],
    screen: Rect,
    tokens: &theme::Tokens,
) {
    let font = egui::FontId::proportional(RETICLE_LABEL_SIZE);
    let first = painter.layout_no_wrap(label[0].clone(), font.clone(), tokens.fg);
    let second = painter.layout_no_wrap(label[1].clone(), font, tokens.fg);
    let text = Vec2::new(
        first.size().x.max(second.size().x),
        first.size().y + RETICLE_LABEL_LINE_GAP + second.size().y,
    );
    let pill = reticle_label_rect(hot, text + 2.0 * PILL_PADDING, screen);
    paint_pill(painter, pill, tokens);
    let top_left = Pos2::new(pill.left() + PILL_PADDING.x, pill.top() + PILL_PADDING.y);
    let first_height = first.size().y;
    painter.galley(top_left, first, tokens.fg);
    painter.galley(
        Pos2::new(
            top_left.x,
            top_left.y + first_height + RETICLE_LABEL_LINE_GAP,
        ),
        second,
        tokens.fg,
    );
}

/// Rectangle of the coordinate label's pill, flipped near the right and bottom
/// edges so the whole pill stays on the display.
fn reticle_label_rect(hot: Pos2, pill_size: Vec2, screen: Rect) -> Rect {
    let mut x = hot.x + RETICLE_LABEL_GAP.x;
    if x + pill_size.x > screen.right() {
        x = hot.x - RETICLE_LABEL_GAP.x - pill_size.x;
    }
    let mut y = hot.y + RETICLE_LABEL_GAP.y;
    if y + pill_size.y > screen.bottom() {
        y = hot.y - RETICLE_LABEL_GAP.y - pill_size.y;
    }
    x = x.clamp(
        screen.left(),
        (screen.right() - pill_size.x).max(screen.left()),
    );
    y = y.clamp(
        screen.top(),
        (screen.bottom() - pill_size.y).max(screen.top()),
    );
    Rect::from_min_size(Pos2::new(x, y), pill_size)
}

/// Reticle colour from its dark ink and an alpha.
fn reticle_color(alpha: u8) -> Color32 {
    color(RETICLE_INK, alpha)
}

/// Color from an RGB triple and an alpha.
fn color(rgb: [u8; 3], alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], alpha)
}

/// Snap one coordinate to the device pixel grid.
fn snap(value: f32, pixels_per_point: f32) -> f32 {
    if pixels_per_point > 0.0 {
        (value * pixels_per_point).round() / pixels_per_point
    } else {
        value
    }
}

/// Snap both coordinates of a point to the device pixel grid.
fn snap_point(point: Pos2, pixels_per_point: f32) -> Pos2 {
    Pos2::new(
        snap(point.x, pixels_per_point),
        snap(point.y, pixels_per_point),
    )
}

/// Whether one of the confirmation bar's buttons had keyboard focus last frame.
fn bar_button_has_focus(ctx: &egui::Context) -> bool {
    let Some(focused) = ctx.memory(|memory| memory.focused()) else {
        return false;
    };
    ctx.data(|data| {
        data.get_temp::<[egui::Id; 2]>(egui::Id::new(CONFIRM_BUTTON_IDS))
            .is_some_and(|ids| ids.contains(&focused))
    })
}

/// The overlay's local point of an egui position.
///
/// The overlay window covers the display, so egui already reports points from
/// the display's top-left corner.
fn overlay_point(pos: Pos2) -> [f64; 2] {
    [f64::from(pos.x), f64::from(pos.y)]
}

/// Convert a global selection to the overlay's local points.
fn local_selection(display: ScreenRect, rect: ScreenRect) -> Rect {
    Rect::from_min_size(
        Pos2::new((rect.x - display.x) as f32, (rect.y - display.y) as f32),
        Vec2::new(rect.width as f32, rect.height as f32),
    )
}

/// Convert a global selection to a local crop rectangle in whole points.
fn chosen_crop(display: ScreenRect, chosen: ScreenRect) -> CropRect {
    let local = local_selection(display, chosen);
    CropRect {
        x: local.left().round() as u32,
        y: local.top().round() as u32,
        width: local.width().round() as u32,
        height: local.height().round() as u32,
    }
}

#[cfg(test)]
#[path = "selection_ui_tests.rs"]
mod tests;
