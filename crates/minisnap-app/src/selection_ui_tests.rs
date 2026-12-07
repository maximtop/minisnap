use super::*;
use crate::test_support::{
    click_widget, find_text_shape, frame_shapes, frame_texts, pointer_button, press_key, run_frame,
    run_frame_with_platform_output, widget_id, widget_rect,
};

fn display() -> ScreenRect {
    ScreenRect {
        x: -100,
        y: -50,
        width: 900,
        height: 700,
    }
}

fn screen() -> Rect {
    Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 700.0))
}

fn draw(ctx: &egui::Context, state: &mut SelectionState) -> SelectionAction {
    draw_selection(ctx, state)
}

fn drag(ctx: &egui::Context, state: &mut SelectionState, from: Pos2, to: Pos2) -> SelectionAction {
    run_frame(
        ctx,
        vec![
            egui::Event::PointerMoved(from),
            pointer_button(from, egui::PointerButton::Primary, true),
        ],
        |ctx| draw(ctx, state),
    );
    run_frame(
        ctx,
        vec![pointer_button(to, egui::PointerButton::Primary, false)],
        |ctx| draw(ctx, state),
    )
}

fn chosen_rect() -> ScreenRect {
    ScreenRect {
        x: 0,
        y: 50,
        width: 200,
        height: 150,
    }
}

fn chosen_state() -> SelectionState {
    let mut state = SelectionState::new(display(), None);
    state.chosen = Some(chosen_rect());
    state
}

fn area(rect: Rect) -> f32 {
    rect.width().max(0.0) * rect.height().max(0.0)
}

/// Pill painted behind a readout placed at `position`, as `paint_readout` does.
fn readout_pill(position: Pos2, align: egui::Align2, text_size: Vec2) -> Rect {
    align.anchor_size(position, text_size).expand2(PILL_PADDING)
}

/// Whether two line segments cross at the reticle hot spot.
fn has_reticle_at(shapes: &[egui::Shape], center: Pos2) -> bool {
    fn walk(shapes: &[egui::Shape], center: Pos2, horizontal: &mut bool, vertical: &mut bool) {
        for shape in shapes {
            match shape {
                egui::Shape::LineSegment { points, .. } => {
                    let [a, b] = points;
                    if (a.y - center.y).abs() < 1.0
                        && (b.y - center.y).abs() < 1.0
                        && a.x <= center.x
                        && b.x >= center.x
                    {
                        *horizontal = true;
                    }
                    if (a.x - center.x).abs() < 1.0
                        && (b.x - center.x).abs() < 1.0
                        && a.y <= center.y
                        && b.y >= center.y
                    {
                        *vertical = true;
                    }
                }
                egui::Shape::Vec(children) => walk(children, center, horizontal, vertical),
                _ => {}
            }
        }
    }

    let mut horizontal = false;
    let mut vertical = false;
    walk(shapes, center, &mut horizontal, &mut vertical);
    horizontal && vertical
}

#[test]
fn test_drag_release_keeps_the_overlay_open_with_the_rectangle_chosen() {
    let ctx = egui::Context::default();
    let mut state = SelectionState::new(display(), None);

    let action = drag(
        &ctx,
        &mut state,
        egui::pos2(100.0, 100.0),
        egui::pos2(300.0, 250.0),
    );

    assert_eq!(
        action,
        SelectionAction::None,
        "a release keeps the overlay open instead of starting the recording"
    );
    assert_eq!(state.chosen, Some(chosen_rect()));
}

#[test]
fn test_start_button_returns_the_chosen_rectangle() {
    let ctx = egui::Context::default();
    let mut state = SelectionState::new(display(), None);
    drag(
        &ctx,
        &mut state,
        egui::pos2(100.0, 100.0),
        egui::pos2(300.0, 250.0),
    );

    let action = click_widget(&ctx, "selection_start", |ctx| draw(ctx, &mut state));

    assert_eq!(action, SelectionAction::Selected(chosen_rect()));
}

#[test]
fn test_enter_returns_the_chosen_rectangle() {
    let ctx = egui::Context::default();
    let mut state = SelectionState::new(display(), None);
    drag(
        &ctx,
        &mut state,
        egui::pos2(100.0, 100.0),
        egui::pos2(300.0, 250.0),
    );

    let action = press_key(&ctx, egui::Key::Enter, |ctx| draw(ctx, &mut state));

    assert_eq!(action, SelectionAction::Selected(chosen_rect()));
}

#[test]
fn test_cancel_button_returns_cancel() {
    let ctx = egui::Context::default();
    let mut state = SelectionState::new(display(), None);
    drag(
        &ctx,
        &mut state,
        egui::pos2(100.0, 100.0),
        egui::pos2(300.0, 250.0),
    );

    let action = click_widget(&ctx, "selection_cancel", |ctx| draw(ctx, &mut state));

    assert_eq!(action, SelectionAction::Cancel);
}

#[test]
fn test_new_drag_replaces_the_chosen_rectangle() {
    let ctx = egui::Context::default();
    let mut state = SelectionState::new(display(), None);
    drag(
        &ctx,
        &mut state,
        egui::pos2(100.0, 100.0),
        egui::pos2(300.0, 250.0),
    );

    let action = drag(
        &ctx,
        &mut state,
        egui::pos2(400.0, 300.0),
        egui::pos2(600.0, 450.0),
    );

    assert_eq!(action, SelectionAction::None);
    assert_eq!(
        state.chosen,
        Some(ScreenRect {
            x: 300,
            y: 250,
            width: 200,
            height: 150,
        }),
        "a press outside the bar starts a new drag over the old rectangle"
    );
}

#[test]
fn test_new_drag_may_end_over_the_old_bar() {
    let ctx = egui::Context::default();
    let mut state = SelectionState::new(display(), None);
    drag(
        &ctx,
        &mut state,
        egui::pos2(100.0, 100.0),
        egui::pos2(300.0, 250.0),
    );
    let bar = chosen_placement(
        local_selection(display(), chosen_rect()),
        screen(),
        confirm_bar_size(),
        Vec2::new(40.0, 14.0),
    )
    .2;

    let action = drag(&ctx, &mut state, egui::pos2(10.0, 10.0), bar.center());

    assert_eq!(action, SelectionAction::None);
    assert_eq!(
        state.chosen,
        selection_rect(
            display(),
            [10.0, 10.0],
            [f64::from(bar.center().x), f64::from(bar.center().y)]
        ),
        "a release over the old bar belongs to the drag that started outside it"
    );
}

#[test]
fn test_enter_does_not_confirm_a_rectangle_released_in_the_same_frame() {
    let ctx = egui::Context::default();
    let mut state = SelectionState::new(display(), None);
    run_frame(
        &ctx,
        vec![
            egui::Event::PointerMoved(egui::pos2(100.0, 100.0)),
            pointer_button(egui::pos2(100.0, 100.0), egui::PointerButton::Primary, true),
        ],
        |ctx| draw(ctx, &mut state),
    );

    let action = run_frame(
        &ctx,
        vec![
            pointer_button(
                egui::pos2(300.0, 250.0),
                egui::PointerButton::Primary,
                false,
            ),
            egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::default(),
            },
        ],
        |ctx| draw(ctx, &mut state),
    );

    assert_eq!(
        action,
        SelectionAction::None,
        "Enter held while the mouse is released does not start the recording"
    );
    assert_eq!(state.chosen, Some(chosen_rect()));
}

#[test]
fn test_focused_start_does_not_confirm_a_rectangle_chosen_in_the_same_frame() {
    let ctx = egui::Context::default();
    let mut state = SelectionState::new(display(), None);
    drag(
        &ctx,
        &mut state,
        egui::pos2(100.0, 100.0),
        egui::pos2(200.0, 200.0),
    );
    let start = widget_id("selection_start").expect("the Start button is drawn");
    ctx.memory_mut(|memory| memory.request_focus(start));

    let action = run_frame(
        &ctx,
        vec![
            pointer_button(egui::pos2(400.0, 300.0), egui::PointerButton::Primary, true),
            pointer_button(
                egui::pos2(600.0, 450.0),
                egui::PointerButton::Primary,
                false,
            ),
            egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::default(),
            },
        ],
        |ctx| draw(ctx, &mut state),
    );

    assert_eq!(
        action,
        SelectionAction::None,
        "a focused Start button does not confirm a rectangle this frame created"
    );
    assert_eq!(
        state.chosen,
        Some(ScreenRect {
            x: 300,
            y: 250,
            width: 200,
            height: 150,
        })
    );
}

#[test]
fn test_enter_does_not_confirm_a_resize_that_reproduces_the_old_rectangle() {
    let ctx = egui::Context::default();
    let mut state = SelectionState::new(display(), None);
    drag(
        &ctx,
        &mut state,
        egui::pos2(100.0, 100.0),
        egui::pos2(300.0, 250.0),
    );

    let action = run_frame(
        &ctx,
        vec![
            pointer_button(egui::pos2(300.0, 250.0), egui::PointerButton::Primary, true),
            pointer_button(
                egui::pos2(300.0, 250.0),
                egui::PointerButton::Primary,
                false,
            ),
            egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::default(),
            },
        ],
        |ctx| draw(ctx, &mut state),
    );

    assert_eq!(
        action,
        SelectionAction::None,
        "a gesture does not become confirmable even when it reproduces the old rectangle"
    );
    assert_eq!(state.chosen, Some(chosen_rect()));
}

#[test]
fn test_release_then_press_in_one_frame_keeps_the_new_drag() {
    let ctx = egui::Context::default();
    let mut state = SelectionState::new(display(), None);
    run_frame(
        &ctx,
        vec![
            egui::Event::PointerMoved(egui::pos2(100.0, 100.0)),
            pointer_button(egui::pos2(100.0, 100.0), egui::PointerButton::Primary, true),
        ],
        |ctx| draw(ctx, &mut state),
    );

    let action = run_frame(
        &ctx,
        vec![
            pointer_button(
                egui::pos2(300.0, 250.0),
                egui::PointerButton::Primary,
                false,
            ),
            pointer_button(egui::pos2(50.0, 50.0), egui::PointerButton::Primary, true),
        ],
        |ctx| draw(ctx, &mut state),
    );

    assert_eq!(action, SelectionAction::None);
    assert_eq!(
        state.chosen, None,
        "a release does not restore the rectangle that a later press replaced"
    );
    assert_eq!(
        state.drag,
        Some(CropDrag::New {
            anchor: [50.0, 50.0]
        })
    );
}

#[test]
fn test_press_and_enter_in_one_frame_do_not_confirm_the_old_rectangle() {
    let ctx = egui::Context::default();
    let mut state = SelectionState::new(display(), None);
    drag(
        &ctx,
        &mut state,
        egui::pos2(100.0, 100.0),
        egui::pos2(300.0, 250.0),
    );

    let action = run_frame(
        &ctx,
        vec![
            pointer_button(egui::pos2(50.0, 50.0), egui::PointerButton::Primary, true),
            egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::default(),
            },
        ],
        |ctx| draw(ctx, &mut state),
    );

    assert_eq!(action, SelectionAction::None);
    assert_eq!(
        state.chosen, None,
        "a press outside the bar replaces the old rectangle"
    );
}

#[test]
fn test_confirm_bar_goes_under_the_readout_of_a_centred_selection() {
    let screen = screen();
    let selection = Rect::from_min_size(egui::pos2(100.0, 100.0), Vec2::new(200.0, 150.0));
    let bar_size = confirm_bar_size();
    let text_size = Vec2::new(40.0, 14.0);

    let (readout, align, bar) = chosen_placement(selection, screen, bar_size, text_size);

    assert_eq!(align, egui::Align2::LEFT_TOP);
    assert_eq!(
        readout,
        egui::pos2(selection.left(), selection.bottom() + READOUT_GAP)
    );
    assert!(
        bar.top() >= readout.y + text_size.y + CONFIRM_BAR_GAP,
        "the readout and the bar do not overlap"
    );
    assert_eq!(
        bar.center().x,
        selection.center().x,
        "the bar is centred on the selection"
    );
}

#[test]
fn test_confirm_bar_goes_above_a_selection_at_the_bottom_edge() {
    let screen = screen();
    let selection = Rect::from_min_size(egui::pos2(100.0, 450.0), Vec2::new(200.0, 200.0));
    let bar_size = confirm_bar_size();
    let text_size = Vec2::new(40.0, 14.0);

    let (readout, align, bar) = chosen_placement(selection, screen, bar_size, text_size);

    assert_eq!(align, egui::Align2::LEFT_BOTTOM);
    assert_eq!(bar.bottom(), selection.top() - CONFIRM_BAR_GAP);
    assert_eq!(readout.y, bar.top() - CONFIRM_BAR_GAP);
}

#[test]
fn test_confirm_bar_goes_inside_a_full_height_selection() {
    let screen = screen();
    let selection = Rect::from_min_size(egui::pos2(100.0, 0.0), Vec2::new(200.0, 700.0));
    let bar_size = confirm_bar_size();
    let text_size = Vec2::new(40.0, 14.0);

    let (readout, align, bar) = chosen_placement(selection, screen, bar_size, text_size);
    let pill = readout_pill(readout, align, text_size);

    assert_eq!(align, egui::Align2::LEFT_TOP);
    assert!(
        bar.top() >= selection.top() && bar.bottom() <= selection.bottom(),
        "the bar sits inside the selection"
    );
    assert!(
        !covers_a_corner(selection, bar),
        "the bar inside the selection keeps the corner handles clear"
    );
    assert!(
        pill.top() >= selection.top() && pill.bottom() < bar.top(),
        "the readout sits inside the top edge and clear of the bar"
    );
    assert!(
        !covers_a_corner(selection, pill),
        "the readout inside the selection keeps the corner handles clear"
    );
}

#[test]
fn test_confirm_bar_keeps_a_full_height_narrow_selection_corners_reachable() {
    let screen = screen();
    let selection = Rect::from_min_size(egui::pos2(100.0, 0.0), Vec2::new(32.0, 698.0));

    let (_, _, bar) =
        chosen_placement(selection, screen, confirm_bar_size(), Vec2::new(40.0, 14.0));

    assert!(
        !covers_a_corner(selection, bar),
        "the bar avoids every corner hit area of a tall narrow selection"
    );
    for corner in [
        selection.left_top(),
        selection.right_top(),
        selection.left_bottom(),
        selection.right_bottom(),
    ] {
        assert!(
            !bar.contains(corner),
            "the bar leaves the corner at {corner:?} reachable"
        );
    }
}

#[test]
fn test_confirm_bar_is_clamped_to_the_display() {
    let screen = screen();
    let selection = Rect::from_min_size(egui::pos2(850.0, 100.0), Vec2::new(40.0, 80.0));
    let bar_size = confirm_bar_size();
    let text_size = Vec2::new(40.0, 14.0);

    let (_, _, bar) = chosen_placement(selection, screen, bar_size, text_size);

    assert_eq!(bar.right(), screen.right(), "the bar stays on the display");
}

#[test]
fn test_size_readout_stays_on_the_display_for_a_narrow_selection() {
    let screen = screen();
    let selection = Rect::from_min_size(egui::pos2(850.0, 100.0), Vec2::new(40.0, 80.0));
    let text_size = Vec2::new(60.0, 14.0);

    let (readout, _, _) = chosen_placement(selection, screen, confirm_bar_size(), text_size);

    assert!(
        readout.x + text_size.x <= screen.right(),
        "the size readout stays on the display"
    );
}

#[test]
fn test_size_readout_pill_stays_on_the_display_at_the_left_edge() {
    let screen = screen();
    let selection = Rect::from_min_size(egui::pos2(screen.left(), 100.0), Vec2::new(200.0, 150.0));
    let text_size = Vec2::new(40.0, 14.0);

    let (readout, align, _) = chosen_placement(selection, screen, confirm_bar_size(), text_size);
    let pill = readout_pill(readout, align, text_size);

    assert!(
        screen.contains_rect(pill),
        "the whole pill stays on the display when the selection touches the left edge"
    );
}

#[test]
fn test_size_readout_pill_avoids_a_full_height_selection_corners() {
    let screen = screen();
    let selection = Rect::from_min_size(egui::pos2(100.0, 0.0), Vec2::new(200.0, 700.0));
    let text_size = Vec2::new(40.0, 14.0);

    let (readout, align, bar) = chosen_placement(selection, screen, confirm_bar_size(), text_size);
    let pill = readout_pill(readout, align, text_size);

    assert!(
        screen.contains_rect(pill),
        "the whole pill stays on the display inside a full-height selection"
    );
    assert!(
        !covers_a_corner(selection, pill),
        "the pill stays clear of the corner hit areas of a full-height selection"
    );
    assert!(
        pill.bottom() < bar.top(),
        "the pill stays clear of the bar inside a full-height selection"
    );
}

#[test]
fn test_idle_overlay_paints_both_hint_lines() {
    let ctx = egui::Context::default();
    let mut state = SelectionState::new(display(), None);

    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        draw(ctx, &mut state);
    });

    assert!(
        texts.iter().any(|text| text == HINT_TITLE),
        "the idle overlay shows the drag hint"
    );
    assert!(
        texts.iter().any(|text| text == HINT_CANCEL),
        "the idle overlay shows the cancel hint"
    );
}

#[test]
fn test_hint_is_absent_during_a_drag() {
    let ctx = egui::Context::default();
    let mut state = SelectionState::new(display(), Some([100.0, 100.0]));
    state.drag = Some(CropDrag::New {
        anchor: [100.0, 100.0],
    });
    state.pointer = Some([300.0, 250.0]);

    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        draw(ctx, &mut state);
    });

    assert!(
        texts
            .iter()
            .all(|text| text != HINT_TITLE && text != HINT_CANCEL),
        "the hint goes away as soon as the drag starts"
    );
}

#[test]
fn test_hint_is_absent_while_a_selection_is_chosen() {
    let ctx = egui::Context::default();
    let mut state = SelectionState::new(display(), None);
    state.chosen = Some(chosen_rect());

    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        draw(ctx, &mut state);
    });

    assert!(
        texts
            .iter()
            .all(|text| text != HINT_TITLE && text != HINT_CANCEL),
        "the hint stays away while a rectangle is chosen"
    );
}

#[test]
fn test_press_on_the_hint_starts_a_drag() {
    let ctx = egui::Context::default();
    let mut state = SelectionState::new(display(), None);
    let centre = screen().center();
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        draw(ctx, &mut state);
    });
    assert!(
        texts.iter().any(|text| text == HINT_TITLE),
        "the hint is on screen before the press"
    );

    let action = run_frame(
        &ctx,
        vec![
            egui::Event::PointerMoved(centre),
            pointer_button(centre, egui::PointerButton::Primary, true),
        ],
        |ctx| draw(ctx, &mut state),
    );

    assert_eq!(
        action,
        SelectionAction::None,
        "the press on the hint does not confirm anything"
    );
    assert_eq!(
        state.drag,
        Some(CropDrag::New {
            anchor: [centre.x, centre.y]
        }),
        "the press on the hint starts a drag like anywhere else"
    );
}

#[test]
fn test_idle_overlay_hides_the_cursor_for_the_reticle() {
    let ctx = egui::Context::default();
    let mut state = SelectionState::new(display(), Some([100.0, 100.0]));

    let (_, output) = run_frame_with_platform_output(&ctx, Vec::new(), |ctx| {
        draw(ctx, &mut state);
    });

    assert_eq!(
        output.cursor_icon,
        CursorIcon::None,
        "the idle overlay hides the hardware cursor under the reticle"
    );
}

#[test]
fn test_corner_drag_resizes_with_the_opposite_corner_fixed() {
    let ctx = egui::Context::default();
    let mut state = chosen_state();

    let action = drag(
        &ctx,
        &mut state,
        egui::pos2(300.0, 250.0),
        egui::pos2(350.0, 300.0),
    );

    assert_eq!(action, SelectionAction::None);
    assert_eq!(
        state.chosen,
        Some(ScreenRect {
            x: 0,
            y: 50,
            width: 250,
            height: 200,
        }),
        "the opposite corner stays put while the dragged one follows the pointer"
    );
}

#[test]
fn test_inside_drag_moves_the_selection() {
    let ctx = egui::Context::default();
    let mut state = chosen_state();

    let action = drag(
        &ctx,
        &mut state,
        egui::pos2(200.0, 175.0),
        egui::pos2(250.0, 205.0),
    );

    assert_eq!(action, SelectionAction::None);
    assert_eq!(
        state.chosen,
        Some(ScreenRect {
            x: 50,
            y: 80,
            width: 200,
            height: 150,
        }),
        "a drag inside the selection moves it without changing its size"
    );
}

#[test]
fn test_move_and_resize_stay_on_the_display() {
    let ctx = egui::Context::default();
    let mut moved = chosen_state();
    drag(
        &ctx,
        &mut moved,
        egui::pos2(200.0, 175.0),
        egui::pos2(1000.0, 800.0),
    );
    assert_eq!(
        moved.chosen,
        Some(ScreenRect {
            x: 600,
            y: 500,
            width: 200,
            height: 150,
        }),
        "a move stops at the display edge without changing its size"
    );

    let mut resized = chosen_state();
    drag(
        &ctx,
        &mut resized,
        egui::pos2(300.0, 250.0),
        egui::pos2(2000.0, 2000.0),
    );
    assert_eq!(
        resized.chosen,
        Some(ScreenRect {
            x: 0,
            y: 50,
            width: 800,
            height: 600,
        }),
        "a resize stops at the display edge"
    );
}

#[test]
fn test_resize_stops_at_the_minimum_size() {
    let ctx = egui::Context::default();
    let mut state = chosen_state();

    let action = drag(
        &ctx,
        &mut state,
        egui::pos2(300.0, 250.0),
        egui::pos2(105.0, 105.0),
    );

    assert_eq!(action, SelectionAction::None);
    assert_eq!(
        state.chosen,
        Some(ScreenRect {
            x: 0,
            y: 50,
            width: 16,
            height: 16,
        }),
        "a resize stops at the minimum area instead of cancelling"
    );
}

#[test]
fn test_press_outside_a_chosen_selection_starts_a_new_one() {
    let ctx = egui::Context::default();
    let mut state = chosen_state();

    let action = drag(
        &ctx,
        &mut state,
        egui::pos2(10.0, 10.0),
        egui::pos2(150.0, 120.0),
    );

    assert_eq!(action, SelectionAction::None);
    assert_eq!(
        state.chosen,
        selection_rect(display(), [10.0, 10.0], [150.0, 120.0]),
        "a press outside the selection and the bar starts a new selection"
    );
}

#[test]
fn test_click_on_a_handle_or_inside_changes_nothing() {
    for point in [egui::pos2(300.0, 250.0), egui::pos2(200.0, 175.0)] {
        let ctx = egui::Context::default();
        let mut state = chosen_state();

        let action = drag(&ctx, &mut state, point, point);

        assert_eq!(action, SelectionAction::None);
        assert_eq!(
            state.chosen,
            Some(chosen_rect()),
            "a click at {point:?} changes neither the rectangle nor the overlay"
        );
    }
}

#[test]
fn test_bar_is_hidden_during_a_resize_and_back_after_release() {
    let ctx = egui::Context::default();
    let mut state = chosen_state();

    run_frame(
        &ctx,
        vec![
            egui::Event::PointerMoved(egui::pos2(300.0, 250.0)),
            pointer_button(egui::pos2(300.0, 250.0), egui::PointerButton::Primary, true),
            egui::Event::PointerMoved(egui::pos2(350.0, 300.0)),
        ],
        |ctx| draw(ctx, &mut state),
    );
    let during = frame_texts(&ctx, Vec::new(), |ctx| {
        draw(ctx, &mut state);
    });
    assert!(
        during.iter().all(|text| text != "Start Recording"),
        "the confirmation bar is hidden during a resize"
    );
    assert!(
        during.iter().any(|text| text == "250 × 200"),
        "the size readout stays and updates during a resize"
    );

    let action = run_frame(
        &ctx,
        vec![pointer_button(
            egui::pos2(350.0, 300.0),
            egui::PointerButton::Primary,
            false,
        )],
        |ctx| draw(ctx, &mut state),
    );
    assert_eq!(action, SelectionAction::None);
    let after = frame_texts(&ctx, Vec::new(), |ctx| {
        draw(ctx, &mut state);
    });
    assert!(
        after.iter().any(|text| text == "Start Recording"),
        "the confirmation bar comes back after the release"
    );
}

#[test]
fn test_bar_is_hidden_during_a_move_and_back_after_release() {
    let ctx = egui::Context::default();
    let mut state = chosen_state();

    run_frame(
        &ctx,
        vec![
            egui::Event::PointerMoved(egui::pos2(200.0, 175.0)),
            pointer_button(egui::pos2(200.0, 175.0), egui::PointerButton::Primary, true),
            egui::Event::PointerMoved(egui::pos2(250.0, 205.0)),
        ],
        |ctx| draw(ctx, &mut state),
    );
    let during = frame_texts(&ctx, Vec::new(), |ctx| {
        draw(ctx, &mut state);
    });
    assert!(
        during.iter().all(|text| text != "Start Recording"),
        "the confirmation bar is hidden during a move"
    );

    run_frame(
        &ctx,
        vec![pointer_button(
            egui::pos2(250.0, 205.0),
            egui::PointerButton::Primary,
            false,
        )],
        |ctx| draw(ctx, &mut state),
    );
    let after = frame_texts(&ctx, Vec::new(), |ctx| {
        draw(ctx, &mut state);
    });
    assert!(
        after.iter().any(|text| text == "Start Recording"),
        "the confirmation bar comes back after the move"
    );
}

#[test]
fn test_enter_does_nothing_during_a_resize() {
    let ctx = egui::Context::default();
    let mut state = chosen_state();
    state.drag = Some(CropDrag::Resize {
        corner: Corner::BottomRight,
        anchor: [100.0, 100.0],
        grab: [0.0, 0.0],
    });
    state.pointer = Some([350.0, 300.0]);

    let action = press_key(&ctx, egui::Key::Enter, |ctx| draw(ctx, &mut state));

    assert_eq!(
        action,
        SelectionAction::None,
        "Enter does not start the recording while a resize runs"
    );
}

#[test]
fn test_cursor_matches_the_zone() {
    let ctx = egui::Context::default();
    let mut idle = SelectionState::new(display(), Some([100.0, 100.0]));
    let (_, idle_output) =
        run_frame_with_platform_output(&ctx, Vec::new(), |ctx| draw(ctx, &mut idle));
    assert_eq!(
        idle_output.cursor_icon,
        CursorIcon::None,
        "the idle overlay hides the cursor under the reticle"
    );

    let mut state = chosen_state();
    let cases = [
        (egui::pos2(10.0, 10.0), CursorIcon::None, "outside"),
        (
            egui::pos2(300.0, 250.0),
            CursorIcon::ResizeNwSe,
            "bottom-right handle",
        ),
        (
            egui::pos2(300.0, 100.0),
            CursorIcon::ResizeNeSw,
            "top-right handle",
        ),
        (egui::pos2(200.0, 175.0), CursorIcon::Move, "inside"),
    ];
    for (point, expected, zone) in cases {
        let (_, output) =
            run_frame_with_platform_output(&ctx, vec![egui::Event::PointerMoved(point)], |ctx| {
                draw(ctx, &mut state)
            });
        assert_eq!(output.cursor_icon, expected, "the cursor over the {zone}");
    }

    let start = widget_rect("selection_start").expect("the Start button is drawn");
    let (_, bar) = run_frame_with_platform_output(
        &ctx,
        vec![egui::Event::PointerMoved(start.center())],
        |ctx| draw(ctx, &mut state),
    );
    assert_eq!(
        bar.cursor_icon,
        CursorIcon::Default,
        "the bar shows the arrow"
    );

    let padding = egui::pos2(start.left() - CONFIRM_BAR_PADDING / 2.0, start.center().y);
    let (_, edge) =
        run_frame_with_platform_output(&ctx, vec![egui::Event::PointerMoved(padding)], |ctx| {
            draw(ctx, &mut state)
        });
    assert_eq!(
        edge.cursor_icon,
        CursorIcon::Default,
        "the bar padding beside a button shows the arrow too"
    );
}

#[test]
fn test_idle_overlay_paints_the_reticle_and_the_capture_coordinates() {
    let ctx = egui::Context::default();
    let mut state = SelectionState::new(display(), Some([123.0, 234.0]));
    let pointer = egui::pos2(123.0, 234.0);

    let shapes = frame_shapes(&ctx, Vec::new(), |ctx| {
        draw(ctx, &mut state);
    });
    assert!(
        has_reticle_at(&shapes, pointer),
        "the idle overlay paints the reticle at the pointer"
    );

    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        draw(ctx, &mut state);
    });
    assert!(
        texts.iter().any(|text| text == "23"),
        "the x capture coordinate"
    );
    assert!(
        texts.iter().any(|text| text == "184"),
        "the y capture coordinate"
    );
}

#[test]
fn test_first_frame_paints_the_reticle_from_the_initial_pointer() {
    let ctx = egui::Context::default();
    let mut state = SelectionState::new(display(), Some([123.0, 234.0]));

    let (_, output) = run_frame_with_platform_output(&ctx, Vec::new(), |ctx| {
        draw(ctx, &mut state);
    });
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        draw(ctx, &mut state);
    });

    assert_eq!(output.cursor_icon, CursorIcon::None);
    assert!(texts.iter().any(|text| text == "23"));
    assert!(texts.iter().any(|text| text == "184"));
}

#[test]
fn test_new_drag_keeps_the_rectangle_unchosen_until_release() {
    let ctx = egui::Context::default();
    let mut state = SelectionState::new(display(), None);

    run_frame(
        &ctx,
        vec![
            egui::Event::PointerMoved(egui::pos2(100.0, 100.0)),
            pointer_button(egui::pos2(100.0, 100.0), egui::PointerButton::Primary, true),
            egui::Event::PointerMoved(egui::pos2(300.0, 250.0)),
        ],
        |ctx| draw(ctx, &mut state),
    );

    assert_eq!(
        state.chosen, None,
        "a running new drag has no chosen rectangle yet"
    );
    let during = frame_texts(&ctx, Vec::new(), |ctx| {
        draw(ctx, &mut state);
    });
    assert!(
        during.iter().all(|text| text != "Start Recording"),
        "the confirmation bar waits for the release"
    );
    assert!(
        during.iter().all(|text| text != "200 × 150"),
        "the cursor label replaces the size readout during the drag"
    );

    run_frame(
        &ctx,
        vec![egui::Event::PointerMoved(egui::pos2(105.0, 105.0))],
        |ctx| draw(ctx, &mut state),
    );
    assert_eq!(
        state.chosen, None,
        "a new drag below the minimum leaves no stale rectangle"
    );

    let action = run_frame(
        &ctx,
        vec![pointer_button(
            egui::pos2(105.0, 105.0),
            egui::PointerButton::Primary,
            false,
        )],
        |ctx| draw(ctx, &mut state),
    );
    assert_eq!(action, SelectionAction::Cancel);
}

#[test]
fn test_new_drag_shows_its_size_in_the_cursor_label_instead_of_the_readout() {
    let ctx = egui::Context::default();
    let mut state = SelectionState::new(display(), Some([300.0, 250.0]));
    state.drag = Some(CropDrag::New {
        anchor: [100.0, 100.0],
    });

    let shapes = frame_shapes(&ctx, Vec::new(), |ctx| {
        draw(ctx, &mut state);
    });
    assert!(
        has_reticle_at(&shapes, egui::pos2(300.0, 250.0)),
        "the new drag paints the reticle at the pointer"
    );
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        draw(ctx, &mut state);
    });
    assert!(texts.iter().any(|text| text == "200"), "the width line");
    assert!(texts.iter().any(|text| text == "150"), "the height line");
    assert!(
        texts.iter().all(|text| text != "200 × 150"),
        "the cursor label replaces the size readout during a new drag"
    );
}

#[test]
fn test_reticle_label_pill_stays_on_the_display_near_the_edges() {
    let screen = screen();
    let pill = Vec2::new(40.0, 30.0);
    let cases = [
        (egui::pos2(880.0, 300.0), true, false, "right edge"),
        (egui::pos2(300.0, 680.0), false, true, "bottom edge"),
        (egui::pos2(880.0, 680.0), true, true, "bottom-right corner"),
    ];

    for (hot, left_of_hot, above_hot, zone) in cases {
        let rect = reticle_label_rect(hot, pill, screen);

        assert_eq!(rect.size(), pill, "the pill keeps its size at the {zone}");
        assert!(
            screen.contains_rect(rect),
            "the whole pill stays on the display at the {zone}"
        );
        assert_eq!(
            rect.right() <= hot.x,
            left_of_hot,
            "the pill flips to the other side of the hot spot at the {zone}"
        );
        assert_eq!(
            rect.bottom() <= hot.y,
            above_hot,
            "the pill flips above the hot spot at the {zone}"
        );
        assert!(
            rect.left() >= hot.x + RETICLE_LABEL_GAP.x
                || rect.right() + RETICLE_LABEL_GAP.x <= hot.x,
            "the pill keeps its gap to the ring at the {zone}"
        );
    }
}

#[test]
fn test_dim_rects_cover_the_display_without_the_selection() {
    let screen = screen();
    let selection = Rect::from_min_size(egui::pos2(100.0, 100.0), Vec2::new(200.0, 150.0));

    let rects = dim_rects(screen, Some(selection));

    let covered: f32 = rects.iter().map(|rect| area(*rect)).sum();
    assert!(
        (covered - (area(screen) - area(selection))).abs() <= f32::EPSILON,
        "the dim covers exactly the display minus the selection"
    );
    for (index, rect) in rects.iter().enumerate() {
        for other in &rects[index + 1..] {
            assert!(
                area(rect.intersect(*other)) == 0.0,
                "the dim rectangles never overlap"
            );
        }
    }
}

#[test]
fn test_dim_rects_cover_a_display_with_no_selection() {
    let screen = screen();

    let rects = dim_rects(screen, None);

    assert_eq!(rects[0], screen);
    assert!(rects[1..].iter().all(|rect| !rect.is_positive()));
}

#[test]
fn test_escape_cancels_the_selection() {
    let ctx = egui::Context::default();
    let mut state = SelectionState::new(display(), None);

    let action = press_key(&ctx, egui::Key::Escape, |ctx| draw(ctx, &mut state));

    assert_eq!(action, SelectionAction::Cancel);
}

#[test]
fn test_tiny_drag_release_cancels_the_selection() {
    let ctx = egui::Context::default();
    let mut state = SelectionState::new(display(), None);

    let action = drag(
        &ctx,
        &mut state,
        egui::pos2(100.0, 100.0),
        egui::pos2(105.0, 105.0),
    );

    assert_eq!(action, SelectionAction::Cancel);
}

#[test]
fn test_enter_with_focus_on_cancel_cancels_the_selection() {
    let ctx = egui::Context::default();
    let mut state = SelectionState::new(display(), None);
    drag(
        &ctx,
        &mut state,
        egui::pos2(100.0, 100.0),
        egui::pos2(300.0, 250.0),
    );
    let cancel = widget_id("selection_cancel").expect("the Cancel button is drawn");
    ctx.memory_mut(|memory| memory.request_focus(cancel));

    let action = press_key(&ctx, egui::Key::Enter, |ctx| draw(ctx, &mut state));

    assert_eq!(
        action,
        SelectionAction::Cancel,
        "a focused Cancel takes Enter instead of starting the recording"
    );
}

#[test]
fn test_enter_with_focus_on_start_starts_the_recording() {
    let ctx = egui::Context::default();
    let mut state = SelectionState::new(display(), None);
    drag(
        &ctx,
        &mut state,
        egui::pos2(100.0, 100.0),
        egui::pos2(300.0, 250.0),
    );
    let start = widget_id("selection_start").expect("the Start button is drawn");
    ctx.memory_mut(|memory| memory.request_focus(start));

    let action = press_key(&ctx, egui::Key::Enter, |ctx| draw(ctx, &mut state));

    assert_eq!(
        action,
        SelectionAction::Selected(chosen_rect()),
        "a focused Start button takes Enter"
    );
}

/// Whether a filled surface rect sits behind the readout text in `shapes`.
fn readout_has_pill(ctx: &egui::Context, shapes: &[egui::Shape], text: &str) -> bool {
    fn has_surface_rect(shapes: &[egui::Shape], area: Rect, surface: Color32) -> bool {
        shapes.iter().any(|shape| match shape {
            egui::Shape::Rect(rect) => rect.fill == surface && rect.rect.contains_rect(area),
            egui::Shape::Vec(children) => has_surface_rect(children, area, surface),
            _ => false,
        })
    }

    let Some(text_shape) = find_text_shape(shapes, |shape| shape.galley.text() == text) else {
        return false;
    };
    let text_rect = Rect::from_min_size(text_shape.pos, text_shape.galley.size());
    has_surface_rect(shapes, text_rect, theme::tokens(ctx).surface)
}

#[test]
fn test_size_readout_has_a_pill_in_every_chosen_placement() {
    let cases = [
        (
            "below",
            ScreenRect {
                x: 0,
                y: 50,
                width: 200,
                height: 150,
            },
        ),
        (
            "above",
            ScreenRect {
                x: 0,
                y: 500,
                width: 200,
                height: 150,
            },
        ),
        (
            "inside",
            ScreenRect {
                x: 0,
                y: -50,
                width: 200,
                height: 700,
            },
        ),
    ];

    for (placement, chosen) in cases {
        let ctx = egui::Context::default();
        let mut state = SelectionState::new(display(), None);
        state.chosen = Some(chosen);
        let shapes = frame_shapes(&ctx, Vec::new(), |ctx| {
            draw_selection(ctx, &mut state);
        });
        let text = format!("{} × {}", chosen.width, chosen.height);
        assert!(
            readout_has_pill(&ctx, &shapes, &text),
            "the readout keeps a filled pill behind it when placed {placement}"
        );
    }
}

/// Every color painted into the row meshes of the text shapes holding `text`.
fn text_colors(shapes: &[egui::Shape], text: &str) -> Vec<Color32> {
    fn walk(shapes: &[egui::Shape], text: &str, colors: &mut Vec<Color32>) {
        for shape in shapes {
            match shape {
                egui::Shape::Text(text_shape) if text_shape.galley.text() == text => {
                    colors.extend(crate::test_support::text_vertex_colors(text_shape));
                }
                egui::Shape::Vec(children) => walk(children, text, colors),
                _ => {}
            }
        }
    }

    let mut colors = Vec::new();
    walk(shapes, text, &mut colors);
    colors
}

/// Leaf shapes of a frame in paint order.
fn leaf_shapes<'a>(shapes: &'a [egui::Shape], leaves: &mut Vec<&'a egui::Shape>) {
    for shape in shapes {
        match shape {
            egui::Shape::Vec(children) => leaf_shapes(children, leaves),
            _ => leaves.push(shape),
        }
    }
}

/// Position in paint order of the first text shape holding `text`.
fn text_position(shapes: &[egui::Shape], text: &str) -> Option<usize> {
    let mut leaves = Vec::new();
    leaf_shapes(shapes, &mut leaves);
    leaves.iter().position(|shape| match shape {
        egui::Shape::Text(text_shape) => text_shape.galley.text() == text,
        _ => false,
    })
}

#[test]
fn test_reticle_label_sits_on_one_readout_pill() {
    let ctx = egui::Context::default();
    let mut state = SelectionState::new(display(), Some([123.0, 234.0]));
    let tokens = theme::tokens(&ctx);

    let shapes = frame_shapes(&ctx, Vec::new(), |ctx| {
        draw(ctx, &mut state);
    });
    let mut leaves = Vec::new();
    leaf_shapes(&shapes, &mut leaves);

    let lines: Vec<Rect> = leaves
        .iter()
        .filter_map(|shape| match shape {
            egui::Shape::Text(text)
                if text.galley.text() == "23" || text.galley.text() == "184" =>
            {
                Some(Rect::from_min_size(text.pos, text.galley.size()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(lines.len(), 2, "each coordinate line is painted once");

    let pills: Vec<Rect> = leaves
        .iter()
        .filter_map(|shape| match shape {
            egui::Shape::Rect(rect)
                if rect.fill == tokens.surface
                    && rect.corner_radius == egui::CornerRadius::same(PILL_RADIUS) =>
            {
                Some(rect.rect)
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        pills.len(),
        1,
        "both coordinate lines sit on one pill in the size readout's colours"
    );
    assert!(
        pills[0].contains_rect(lines[0]) && pills[0].contains_rect(lines[1]),
        "the pill holds both coordinate lines"
    );
    for line in ["23", "184"] {
        assert!(
            text_colors(&shapes, line)
                .iter()
                .all(|color| *color == tokens.fg),
            "the {line} line uses the size readout's text colour"
        );
    }
}

#[test]
fn test_reticle_label_paints_above_the_confirmation_bar() {
    let ctx = egui::Context::default();
    let mut state = chosen_state();
    state.pointer = Some([200.0, 265.0]);

    run_frame(&ctx, Vec::new(), |ctx| draw(ctx, &mut state));
    let shapes = frame_shapes(&ctx, Vec::new(), |ctx| {
        draw(ctx, &mut state);
    });
    let bar = text_position(&shapes, "Start Recording").expect("the confirmation bar is painted");
    let label = text_position(&shapes, "100").expect("the reticle paints its x coordinate");

    assert!(
        label > bar,
        "the coordinate label paints above the opaque bar"
    );
}

#[test]
fn test_lost_release_ends_a_resize_and_a_hover_keeps_the_area() {
    let ctx = egui::Context::default();
    let mut state = chosen_state();
    let resized = ScreenRect {
        x: 0,
        y: 50,
        width: 220,
        height: 170,
    };

    run_frame(
        &ctx,
        vec![
            egui::Event::PointerMoved(egui::pos2(300.0, 250.0)),
            pointer_button(egui::pos2(300.0, 250.0), egui::PointerButton::Primary, true),
            egui::Event::PointerMoved(egui::pos2(320.0, 270.0)),
        ],
        |ctx| draw(ctx, &mut state),
    );
    assert_eq!(state.chosen, Some(resized));

    run_frame(&ctx, vec![egui::Event::PointerGone], |ctx| {
        draw(ctx, &mut state)
    });
    assert_eq!(state.drag, None, "a lost release ends the resize");
    assert_eq!(
        state.chosen,
        Some(resized),
        "the area stays as it was when the release was lost"
    );

    run_frame(
        &ctx,
        vec![egui::Event::PointerMoved(egui::pos2(400.0, 400.0))],
        |ctx| draw(ctx, &mut state),
    );
    assert_eq!(
        state.chosen,
        Some(resized),
        "a hover after the lost release does not move the area"
    );

    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        draw(ctx, &mut state);
    });
    assert!(
        texts.iter().any(|text| text == "Start Recording"),
        "the confirmation bar comes back after the lost release"
    );
}

#[test]
fn test_lost_release_ends_a_move_and_a_hover_keeps_the_area() {
    let ctx = egui::Context::default();
    let mut state = chosen_state();
    let moved = ScreenRect {
        x: 50,
        y: 80,
        width: 200,
        height: 150,
    };

    run_frame(
        &ctx,
        vec![
            egui::Event::PointerMoved(egui::pos2(200.0, 175.0)),
            pointer_button(egui::pos2(200.0, 175.0), egui::PointerButton::Primary, true),
            egui::Event::PointerMoved(egui::pos2(250.0, 205.0)),
        ],
        |ctx| draw(ctx, &mut state),
    );
    assert_eq!(state.chosen, Some(moved));

    run_frame(&ctx, vec![egui::Event::PointerGone], |ctx| {
        draw(ctx, &mut state)
    });
    run_frame(
        &ctx,
        vec![egui::Event::PointerMoved(egui::pos2(150.0, 120.0))],
        |ctx| draw(ctx, &mut state),
    );

    assert_eq!(state.drag, None, "a lost release ends the move");
    assert_eq!(
        state.chosen,
        Some(moved),
        "the hover after the lost release leaves the moved area alone"
    );
}

#[test]
fn test_lower_corners_of_a_full_height_selection_resize() {
    let cases = [
        (
            egui::pos2(100.0, 698.0),
            egui::pos2(60.0, 698.0),
            ScreenRect {
                x: -40,
                y: -50,
                width: 72,
                height: 698,
            },
        ),
        (
            egui::pos2(132.0, 698.0),
            egui::pos2(172.0, 698.0),
            ScreenRect {
                x: 0,
                y: -50,
                width: 72,
                height: 698,
            },
        ),
    ];

    for (press, release, expected) in cases {
        let ctx = egui::Context::default();
        let mut state = SelectionState::new(display(), None);
        state.chosen = Some(ScreenRect {
            x: 0,
            y: -50,
            width: 32,
            height: 698,
        });

        let action = drag(&ctx, &mut state, press, release);

        assert_eq!(action, SelectionAction::None);
        assert_eq!(
            state.chosen,
            Some(expected),
            "the lower corner under {press:?} resizes instead of losing the press to the bar"
        );
    }
}

#[test]
fn test_a_press_on_a_corner_under_the_bar_resizes() {
    let ctx = egui::Context::default();
    let mut state = SelectionState::new(display(), None);
    state.chosen = Some(ScreenRect {
        x: 0,
        y: 400,
        width: 200,
        height: 200,
    });

    let action = drag(
        &ctx,
        &mut state,
        egui::pos2(102.0, 441.0),
        egui::pos2(60.0, 420.0),
    );

    assert_eq!(action, SelectionAction::None);
    assert_eq!(
        state.chosen,
        Some(ScreenRect {
            x: -42,
            y: 379,
            width: 242,
            height: 221,
        }),
        "a corner hit under the confirmation bar resizes instead of pressing the bar"
    );
}

#[test]
fn test_a_corner_hover_under_the_bar_shows_the_resize_cursor() {
    let ctx = egui::Context::default();
    let chosen = ScreenRect {
        x: 0,
        y: 400,
        width: 200,
        height: 200,
    };
    let mut state = SelectionState::new(display(), None);
    state.chosen = Some(chosen);
    let (_, _, bar) = chosen_placement(
        local_selection(display(), chosen),
        screen(),
        confirm_bar_size(),
        Vec2::new(40.0, 14.0),
    );
    let overlap = egui::pos2(102.0, 441.0);

    assert!(
        bar.contains(overlap),
        "the hover is where the bar covers the corner hit area"
    );
    let (_, output) =
        run_frame_with_platform_output(&ctx, vec![egui::Event::PointerMoved(overlap)], |ctx| {
            draw(ctx, &mut state)
        });

    assert_eq!(
        output.cursor_icon,
        CursorIcon::ResizeNwSe,
        "a corner hit under the bar shows the diagonal resize cursor"
    );
}

#[test]
fn test_a_click_with_a_jitter_below_the_click_threshold_keeps_the_area() {
    let cases = [
        (egui::pos2(200.0, 175.0), egui::pos2(200.5, 175.0)),
        (egui::pos2(300.0, 250.0), egui::pos2(300.0, 250.5)),
    ];

    for (press, release) in cases {
        let ctx = egui::Context::default();
        let mut state = chosen_state();

        let action = drag(&ctx, &mut state, press, release);

        assert_eq!(action, SelectionAction::None);
        assert_eq!(
            state.chosen,
            Some(chosen_rect()),
            "a click at {press:?} with half a point of motion keeps the area"
        );
        assert_eq!(state.drag, None);
    }
}

#[test]
fn test_sub_threshold_motion_while_pressed_keeps_the_area() {
    let cases = [
        (egui::pos2(200.0, 175.0), egui::pos2(200.5, 175.0), "a move"),
        (
            egui::pos2(300.0, 250.0),
            egui::pos2(300.0, 250.5),
            "a resize",
        ),
    ];

    for (press, held, gesture) in cases {
        let ctx = egui::Context::default();
        let mut state = chosen_state();

        run_frame(
            &ctx,
            vec![
                egui::Event::PointerMoved(press),
                pointer_button(press, egui::PointerButton::Primary, true),
            ],
            |ctx| draw(ctx, &mut state),
        );
        run_frame(&ctx, vec![egui::Event::PointerMoved(held)], |ctx| {
            draw(ctx, &mut state)
        });

        assert!(state.drag.is_some(), "{gesture} keeps running while held");
        assert_eq!(
            state.chosen,
            Some(chosen_rect()),
            "{gesture} does not adjust the area before the release"
        );

        run_frame(
            &ctx,
            vec![pointer_button(held, egui::PointerButton::Primary, false)],
            |ctx| draw(ctx, &mut state),
        );

        assert_eq!(state.drag, None, "the release ends {gesture}");
        assert_eq!(
            state.chosen,
            Some(chosen_rect()),
            "{gesture} with half a point of motion keeps the area after the release"
        );
    }
}

#[test]
fn test_press_in_the_release_frame_is_not_swallowed_by_the_hidden_bar() {
    let ctx = egui::Context::default();
    let mut state = chosen_state();
    let resized = ScreenRect {
        x: 0,
        y: 50,
        width: 220,
        height: 170,
    };

    run_frame(
        &ctx,
        vec![
            egui::Event::PointerMoved(egui::pos2(300.0, 250.0)),
            pointer_button(egui::pos2(300.0, 250.0), egui::PointerButton::Primary, true),
            egui::Event::PointerMoved(egui::pos2(320.0, 270.0)),
        ],
        |ctx| draw(ctx, &mut state),
    );
    assert_eq!(state.chosen, Some(resized));
    let hidden_bar = chosen_placement(
        local_selection(display(), resized),
        screen(),
        confirm_bar_size(),
        Vec2::new(40.0, 14.0),
    )
    .2;
    let press = hidden_bar.center();

    run_frame(
        &ctx,
        vec![
            pointer_button(
                egui::pos2(320.0, 270.0),
                egui::PointerButton::Primary,
                false,
            ),
            pointer_button(press, egui::PointerButton::Primary, true),
        ],
        |ctx| draw(ctx, &mut state),
    );

    assert_eq!(
        state.drag,
        Some(CropDrag::New {
            anchor: [press.x, press.y]
        }),
        "a press where the hidden bar would be starts its own gesture"
    );
}

#[test]
fn test_held_enter_repeat_does_not_confirm_after_a_resize_release() {
    let ctx = egui::Context::default();
    let mut state = chosen_state();
    // Enter goes down while the resize runs, as a held key does.
    run_frame(
        &ctx,
        vec![
            egui::Event::PointerMoved(egui::pos2(300.0, 250.0)),
            pointer_button(egui::pos2(300.0, 250.0), egui::PointerButton::Primary, true),
            egui::Event::PointerMoved(egui::pos2(320.0, 270.0)),
            egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::default(),
            },
        ],
        |ctx| draw(ctx, &mut state),
    );
    run_frame(
        &ctx,
        vec![pointer_button(
            egui::pos2(320.0, 270.0),
            egui::PointerButton::Primary,
            false,
        )],
        |ctx| draw(ctx, &mut state),
    );

    // egui marks the second press of a key it still holds down as a repeat.
    let action = run_frame(
        &ctx,
        vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: true,
            modifiers: egui::Modifiers::default(),
        }],
        |ctx| draw(ctx, &mut state),
    );

    assert_eq!(
        action,
        SelectionAction::None,
        "a key repeat is not a new Enter press and does not start the recording"
    );
}

#[test]
fn test_every_corner_resizes_from_a_grab_and_clamps_to_the_display() {
    let cases = [
        (
            Corner::TopLeft,
            egui::pos2(97.0, 97.0),
            egui::pos2(50.0, 40.0),
            ScreenRect {
                x: -47,
                y: -7,
                width: 247,
                height: 207,
            },
        ),
        (
            Corner::TopRight,
            egui::pos2(303.0, 98.0),
            egui::pos2(350.0, 40.0),
            ScreenRect {
                x: 0,
                y: -8,
                width: 247,
                height: 208,
            },
        ),
        (
            Corner::BottomLeft,
            egui::pos2(98.0, 252.0),
            egui::pos2(50.0, 300.0),
            ScreenRect {
                x: -48,
                y: 50,
                width: 248,
                height: 198,
            },
        ),
        (
            Corner::BottomRight,
            egui::pos2(302.0, 253.0),
            egui::pos2(350.0, 300.0),
            ScreenRect {
                x: 0,
                y: 50,
                width: 248,
                height: 197,
            },
        ),
        (
            Corner::BottomRight,
            egui::pos2(302.0, 253.0),
            egui::pos2(50.0, 50.0),
            ScreenRect {
                x: 0,
                y: 50,
                width: 16,
                height: 16,
            },
        ),
        (
            Corner::TopLeft,
            egui::pos2(97.0, 97.0),
            egui::pos2(-50.0, -60.0),
            ScreenRect {
                x: -100,
                y: -50,
                width: 300,
                height: 250,
            },
        ),
    ];

    for (corner, press, release, expected) in cases {
        let ctx = egui::Context::default();
        let mut state = chosen_state();

        let action = drag(&ctx, &mut state, press, release);

        assert_eq!(action, SelectionAction::None);
        assert_eq!(
            state.chosen,
            Some(expected),
            "a drag of the {corner:?} corner from {press:?} to {release:?}"
        );
    }
}

#[test]
fn test_pointer_in_display_accepts_only_points_inside_the_display() {
    let mut state = SelectionState::new(display(), None);
    let cases = [
        (None, false),
        (Some([0.0, 0.0]), true),
        (Some([899.0, 699.0]), true),
        (Some([900.0, 10.0]), false),
        (Some([10.0, 700.0]), false),
        (Some([-0.5, 10.0]), false),
        (Some([10.0, -0.5]), false),
    ];

    for (pointer, inside) in cases {
        state.pointer = pointer;
        assert_eq!(
            state.pointer_in_display(),
            inside,
            "the pointer {pointer:?} lies inside the display"
        );
    }
}

#[test]
fn test_unknown_pointer_paints_no_reticle_and_leaves_the_cursor() {
    let ctx = egui::Context::default();
    let mut state = SelectionState::new(display(), None);

    let (_, output) = run_frame_with_platform_output(&ctx, Vec::new(), |ctx| {
        draw(ctx, &mut state);
    });
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        draw(ctx, &mut state);
    });

    assert_eq!(
        output.cursor_icon,
        CursorIcon::Default,
        "without a known pointer the overlay leaves the hardware cursor alone"
    );
    assert!(
        texts
            .iter()
            .all(|text| text == HINT_TITLE || text == HINT_CANCEL),
        "without a known pointer the overlay paints no coordinate label"
    );

    let shapes = frame_shapes(&ctx, Vec::new(), |ctx| {
        draw(ctx, &mut state);
    });
    let mut leaves = Vec::new();
    leaf_shapes(&shapes, &mut leaves);
    assert!(
        !leaves.iter().any(|shape| matches!(
            shape,
            egui::Shape::LineSegment { .. } | egui::Shape::Circle(_)
        )),
        "without a known pointer the overlay paints no reticle cross or ring"
    );
}

#[test]
fn test_enter_in_the_frame_that_ends_a_lost_gesture_does_not_confirm() {
    let ctx = egui::Context::default();
    let mut state = chosen_state();
    run_frame(
        &ctx,
        vec![
            egui::Event::PointerMoved(egui::pos2(300.0, 250.0)),
            pointer_button(egui::pos2(300.0, 250.0), egui::PointerButton::Primary, true),
            egui::Event::PointerMoved(egui::pos2(320.0, 270.0)),
        ],
        |ctx| draw(ctx, &mut state),
    );
    let resized = ScreenRect {
        x: 0,
        y: 50,
        width: 220,
        height: 170,
    };
    assert_eq!(state.chosen, Some(resized));

    let action = run_frame(
        &ctx,
        vec![
            egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::default(),
            },
            egui::Event::PointerGone,
        ],
        |ctx| draw(ctx, &mut state),
    );

    assert_eq!(
        action,
        SelectionAction::None,
        "Enter does not confirm the rectangle of the gesture that ends with the pointer"
    );
    assert_eq!(state.drag, None);
    assert_eq!(state.chosen, Some(resized));
}
