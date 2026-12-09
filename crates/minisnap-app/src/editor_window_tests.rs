use super::*;
use crate::window_host::{MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH};

fn screen(x: f32, y: f32, width: f32, height: f32) -> ScreenRect {
    ScreenRect {
        x,
        y,
        width,
        height,
    }
}

fn primary_screen() -> ScreenRect {
    screen(0.0, 0.0, 1440.0, 900.0)
}

fn frame(x: f32, y: f32, width: f32, height: f32) -> EditorWindowFrame {
    EditorWindowFrame {
        x,
        y,
        width,
        height,
    }
}

#[test]
fn test_place_editor_window_centres_the_default_frame_on_the_primary_screen() {
    let primary = primary_screen();

    let placed = place_editor_window(None, &[primary], Some(primary), &[]);

    assert_eq!(placed, frame(170.0, 70.0, 1100.0, 760.0));
}

#[test]
fn test_place_editor_window_restores_the_remembered_frame() {
    let primary = primary_screen();
    let remembered = frame(200.0, 150.0, MIN_WINDOW_WIDTH, 700.0);

    let placed = place_editor_window(Some(remembered), &[primary], Some(primary), &[]);

    assert_eq!(placed, remembered);
}

#[test]
fn test_place_editor_window_keeps_a_frame_inside_the_secondary_screen() {
    let primary = primary_screen();
    let secondary = screen(1440.0, 0.0, 1920.0, 1080.0);
    let remembered = frame(1500.0, 100.0, MIN_WINDOW_WIDTH, 700.0);

    let placed = place_editor_window(Some(remembered), &[primary, secondary], Some(primary), &[]);

    assert_eq!(
        placed, remembered,
        "a frame inside the secondary screen must keep its origin there"
    );
}

#[test]
fn test_place_editor_window_ignores_a_non_finite_frame() {
    let primary = primary_screen();
    let expected = frame(170.0, 70.0, 1100.0, 760.0);

    for remembered in [
        frame(f32::NAN, 150.0, 900.0, 700.0),
        frame(200.0, f32::INFINITY, 900.0, 700.0),
        frame(200.0, 150.0, f32::NEG_INFINITY, 700.0),
        frame(200.0, 150.0, 900.0, f32::NAN),
        frame(200.0, 150.0, 0.0, 700.0),
        frame(200.0, 150.0, 900.0, -1.0),
    ] {
        let placed = place_editor_window(Some(remembered), &[primary], Some(primary), &[]);

        assert_eq!(
            placed, expected,
            "an unusable frame {remembered:?} must fall back to the default"
        );
    }
}

#[test]
fn test_place_editor_window_moves_an_off_screen_frame_to_the_primary_screen() {
    let primary = primary_screen();
    let secondary = screen(1440.0, 0.0, 1920.0, 1080.0);
    let remembered = frame(-5000.0, -5000.0, 800.0, 600.0);

    let placed = place_editor_window(Some(remembered), &[secondary, primary], Some(primary), &[]);

    let expected_width = crate::window_host::MIN_WINDOW_WIDTH;
    assert_eq!(
        placed,
        frame(
            (1440.0 - expected_width) / 2.0,
            150.0,
            expected_width,
            600.0
        ),
        "an off-screen frame must keep its size or grow to the minimum, and centre on the primary screen"
    );
}

#[test]
fn test_place_editor_window_clamps_the_size_and_keeps_the_frame_inside_the_screen() {
    let primary = primary_screen();
    let remembered = frame(1000.0, 500.0, 3000.0, 2000.0);

    let placed = place_editor_window(Some(remembered), &[primary], Some(primary), &[]);

    assert_eq!(placed, frame(0.0, 0.0, 1440.0, 900.0));
}

#[test]
fn test_place_editor_window_never_goes_below_the_minimum_size() {
    let primary = primary_screen();
    let remembered = frame(100.0, 100.0, 50.0, 40.0);

    let placed = place_editor_window(Some(remembered), &[primary], Some(primary), &[]);

    assert_eq!(
        placed,
        frame(100.0, 100.0, MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT)
    );
}

#[test]
fn test_place_editor_window_cascades_a_frame_on_another_editor() {
    let primary = primary_screen();
    let remembered = frame(170.0, 70.0, 1100.0, 760.0);

    let placed = place_editor_window(Some(remembered), &[primary], Some(primary), &[remembered]);

    assert_eq!(
        placed,
        frame(194.0, 94.0, 1100.0, 760.0),
        "the frame must move 24 pt down and to the right of the occupied one"
    );
}

#[test]
fn test_place_editor_window_cascades_past_two_occupied_editors() {
    let primary = primary_screen();
    let remembered = frame(170.0, 70.0, 1100.0, 760.0);
    let occupied = [
        frame(170.0, 70.0, 1100.0, 760.0),
        frame(194.0, 94.0, 1100.0, 760.0),
    ];

    let placed = place_editor_window(Some(remembered), &[primary], Some(primary), &occupied);

    assert_eq!(
        placed,
        frame(218.0, 118.0, 1100.0, 760.0),
        "the frame must move 24 pt past each occupied editor"
    );
}

#[test]
fn test_place_editor_window_does_not_cascade_past_the_screen_edge() {
    let primary = primary_screen();
    let remembered = frame(340.0, 140.0, 1100.0, 760.0);

    let placed = place_editor_window(Some(remembered), &[primary], Some(primary), &[remembered]);

    assert_eq!(
        placed, remembered,
        "a cascade that would leave the screen must not move the frame"
    );
}

#[test]
fn test_place_editor_window_uses_a_fallback_screen_when_none_is_reported() {
    let placed = place_editor_window(None, &[], None, &[]);

    assert_eq!(placed, frame(170.0, 70.0, 1100.0, 760.0));
}

#[test]
fn test_editor_frame_from_physical_converts_the_outer_position_and_inner_size() {
    let converted = editor_frame_from_physical([220, 140], [880, 700], 2.0);

    assert_eq!(converted, frame(110.0, 70.0, 440.0, 350.0));
}

#[test]
fn test_editor_frame_from_physical_guards_a_zero_scale() {
    let converted = editor_frame_from_physical([220, 140], [880, 700], 0.0);

    assert_eq!(converted, frame(220.0, 140.0, 880.0, 700.0));
}
