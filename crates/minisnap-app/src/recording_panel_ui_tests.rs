use std::time::Duration;

use super::*;
use crate::test_support;

/// A panel that started `elapsed` ago.
fn panel_started_ago(elapsed: Duration) -> PanelState {
    PanelState::new(
        Instant::now()
            .checked_sub(elapsed)
            .expect("the elapsed time stays within the process lifetime"),
    )
}

fn wants_start_drag(commands: &[egui::ViewportCommand]) -> bool {
    commands
        .iter()
        .any(|command| matches!(command, egui::ViewportCommand::StartDrag))
}

fn panel_press(position: egui::Pos2) -> egui::Event {
    test_support::pointer_button(position, egui::PointerButton::Primary, true)
}

#[test]
fn test_panel_shows_the_elapsed_time_as_minutes_and_seconds() {
    let ctx = egui::Context::default();
    let state = panel_started_ago(Duration::from_secs(65));

    let texts =
        test_support::frame_texts_with_screen(&ctx, RECORDING_PANEL_SIZE, Vec::new(), |ctx| {
            draw_recording_panel(ctx, &state);
        });

    assert!(
        texts.iter().any(|text| text == "1:05"),
        "the panel timer must show the whole elapsed time: {texts:?}"
    );
}

#[test]
fn test_panel_stop_button_returns_stop() {
    let ctx = egui::Context::default();
    let state = panel_started_ago(Duration::ZERO);

    let action = test_support::click_widget_with_screen(
        &ctx,
        RECORDING_PANEL_SIZE,
        "recording_panel_stop",
        |ctx| draw_recording_panel(ctx, &state),
    );

    assert_eq!(action, Some(PanelAction::Stop));
}

#[test]
fn test_panel_discard_button_returns_discard() {
    let ctx = egui::Context::default();
    let state = panel_started_ago(Duration::ZERO);

    let action = test_support::click_widget_with_screen(
        &ctx,
        RECORDING_PANEL_SIZE,
        "recording_panel_discard",
        |ctx| draw_recording_panel(ctx, &state),
    );

    assert_eq!(action, Some(PanelAction::Discard));
}

#[test]
fn test_panel_controls_fit_inside_the_panel() {
    let ctx = egui::Context::default();
    let state = panel_started_ago(Duration::ZERO);
    let panel = egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(RECORDING_PANEL_SIZE[0], RECORDING_PANEL_SIZE[1]),
    );

    test_support::run_frame_with_screen(&ctx, RECORDING_PANEL_SIZE, Vec::new(), |ctx| {
        draw_recording_panel(ctx, &state);
    });

    let timer = test_support::widget_rect("recording_panel_timer").expect("the timer is drawn");
    let stop = test_support::widget_rect("recording_panel_stop").expect("the Stop button is drawn");
    let discard =
        test_support::widget_rect("recording_panel_discard").expect("the Discard button is drawn");

    for (name, rect) in [("timer", timer), ("Stop", stop), ("Discard", discard)] {
        assert!(
            panel.contains_rect(rect),
            "the {name} control must stay inside the panel: {rect:?} in {panel:?}"
        );
    }
    assert!(
        timer.right() < discard.left() && discard.right() < stop.left(),
        "the timer, Discard, and Stop must not overlap: {timer:?} {discard:?} {stop:?}"
    );
}

#[test]
fn test_panel_drag_that_starts_on_a_button_does_not_move_the_window() {
    let ctx = egui::Context::default();
    let state = panel_started_ago(Duration::ZERO);
    let mut draw = |ctx: &egui::Context| {
        draw_recording_panel(ctx, &state);
    };

    test_support::frame_viewport_commands_with_screen(
        &ctx,
        RECORDING_PANEL_SIZE,
        Vec::new(),
        &mut draw,
    );
    let stop = test_support::widget_rect("recording_panel_stop").expect("the Stop button is drawn");
    let press = stop.center();
    let moved = press + egui::vec2(-40.0, 0.0);
    assert!(
        !stop.contains(moved),
        "the move must leave the button: {stop:?} -> {moved:?}"
    );

    let commands = test_support::frame_viewport_commands_with_screen(
        &ctx,
        RECORDING_PANEL_SIZE,
        vec![egui::Event::PointerMoved(press), panel_press(press)],
        &mut draw,
    );
    assert!(
        !wants_start_drag(&commands),
        "pressing the Stop button must not drag the window: {commands:?}"
    );

    for step in [moved, moved - egui::vec2(20.0, 0.0)] {
        let commands = test_support::frame_viewport_commands_with_screen(
            &ctx,
            RECORDING_PANEL_SIZE,
            vec![egui::Event::PointerMoved(step)],
            &mut draw,
        );
        assert!(
            !wants_start_drag(&commands),
            "a drag that starts on a button must not move the window: {commands:?}"
        );
    }
}

#[test]
fn test_panel_drag_that_starts_in_the_padding_moves_the_window() {
    let ctx = egui::Context::default();
    let state = panel_started_ago(Duration::ZERO);
    let mut draw = |ctx: &egui::Context| {
        draw_recording_panel(ctx, &state);
    };

    test_support::frame_viewport_commands_with_screen(
        &ctx,
        RECORDING_PANEL_SIZE,
        Vec::new(),
        &mut draw,
    );
    // The point sits in the frame padding, outside the content row.
    let padding = egui::pos2(2.0, 2.0);
    assert!(
        !test_support::widget_rect("recording_panel_timer")
            .expect("the timer is drawn")
            .contains(padding),
        "the press must land outside the content: {padding:?}"
    );

    let commands = test_support::frame_viewport_commands_with_screen(
        &ctx,
        RECORDING_PANEL_SIZE,
        vec![egui::Event::PointerMoved(padding), panel_press(padding)],
        &mut draw,
    );
    assert!(
        !wants_start_drag(&commands),
        "a press alone must not start the window drag: {commands:?}"
    );

    let moved = padding + egui::vec2(40.0, 20.0);
    let commands = test_support::frame_viewport_commands_with_screen(
        &ctx,
        RECORDING_PANEL_SIZE,
        vec![egui::Event::PointerMoved(moved)],
        &mut draw,
    );
    assert!(
        wants_start_drag(&commands),
        "dragging the panel padding must ask the window to start dragging: {commands:?}"
    );
}

#[test]
fn test_panel_frame_fits_the_window() {
    let ctx = egui::Context::default();
    let state = panel_started_ago(Duration::ZERO);
    let window = egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(RECORDING_PANEL_SIZE[0], RECORDING_PANEL_SIZE[1]),
    );

    let shapes =
        test_support::frame_shapes_with_screen(&ctx, RECORDING_PANEL_SIZE, Vec::new(), |ctx| {
            draw_recording_panel(ctx, &state);
        });

    let frame = shapes
        .iter()
        .filter_map(|shape| match shape {
            egui::Shape::Rect(rect) if rect.stroke.width > 0.0 => Some(rect.rect),
            _ => None,
        })
        .max_by(|left, right| left.area().total_cmp(&right.area()))
        .expect("the panel frame is painted");

    assert_eq!(
        frame, window,
        "the frame and its border must fill the window without being clipped"
    );

    let stop = test_support::widget_rect("recording_panel_stop").expect("the Stop button is drawn");
    assert_eq!(
        stop.top() - window.top(),
        window.bottom() - stop.bottom(),
        "the control row must sit centred between the two borders: {stop:?} in {window:?}"
    );
}

#[test]
fn test_panel_repaint_near_the_second_boundary_lands_past_it() {
    let ctx = egui::Context::default();
    let state = panel_started_ago(Duration::from_millis(990));
    // The first frame of a context always repaints at once while egui lays out
    // its fonts, so measure the second frame.
    test_support::run_frame(&ctx, Vec::new(), |ctx| {
        draw_recording_panel(ctx, &state);
    });

    let delay = test_support::frame_repaint_delay(&ctx, |ctx| {
        draw_recording_panel(ctx, &state);
    });

    assert!(
        !delay.is_zero(),
        "egui must wait past the boundary instead of repainting at once: {delay:?}"
    );
}

#[test]
fn test_panel_repaints_no_more_than_once_per_second() {
    let ctx = egui::Context::default();
    let state = panel_started_ago(Duration::from_millis(250));
    // The first frame of a context always repaints at once while egui lays out
    // its fonts, so measure the second frame.
    test_support::run_frame(&ctx, Vec::new(), |ctx| {
        draw_recording_panel(ctx, &state);
    });

    let delay = test_support::frame_repaint_delay(&ctx, |ctx| {
        draw_recording_panel(ctx, &state);
    });

    assert!(
        !delay.is_zero(),
        "the panel must wait for the next whole second instead of repainting at once"
    );
    assert!(
        delay <= Duration::from_secs(1),
        "the panel must not schedule a frame further than one second away: {delay:?}"
    );
}
