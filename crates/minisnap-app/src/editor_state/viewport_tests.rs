use super::super::test_helpers::{close_point, editor};
use super::*;

#[test]
fn test_viewport_transform_maps_100_percent_zoom_to_retina_logical_scale() {
    assert_eq!(ViewportTransform::logical_scale_at_100_percent(2.0), 0.5);
    assert_eq!(ViewportTransform::logical_scale_at_100_percent(1.0), 1.0);

    let transform = ViewportTransform::new(
        [10.0, 20.0],
        [1000.0, 800.0],
        [400, 300],
        1.0,
        [0.0, 0.0],
        2.0,
    );
    assert_eq!(transform.logical_image_size(), [200.0, 150.0]);
    assert_eq!(transform.origin, [410.0, 345.0]);
    assert_eq!(transform.image_to_screen([0.0, 0.0]), [410.0, 345.0]);
    assert_eq!(transform.image_to_screen([400.0, 300.0]), [610.0, 495.0]);

    let screen = transform.image_to_screen([123.0, 45.0]);
    let round_trip = transform.screen_to_image(screen);
    assert!((round_trip[0] - 123.0).abs() < f32::EPSILON);
    assert!((round_trip[1] - 45.0).abs() < f32::EPSILON);

    let panned = ViewportTransform::new(
        [0.0, 0.0],
        [1000.0, 800.0],
        [400, 300],
        2.0,
        [15.0, -25.0],
        2.0,
    );
    assert_eq!(panned.logical_image_size(), [400.0, 300.0]);
    assert_eq!(panned.origin, [315.0, 225.0]);

    assert!((ViewportTransform::fit_zoom([4000, 3000], [1000.0, 800.0], 2.0) - 0.5).abs() < 1e-6);
    assert_eq!(
        ViewportTransform::fit_zoom([10, 10], [1000.0, 800.0], 1.0),
        MAX_ZOOM
    );
    assert_eq!(
        ViewportTransform::fit_zoom([16384, 16384], [100.0, 100.0], 1.0),
        MIN_FIT_ZOOM
    );
}

#[test]
fn test_fit_zoom_fits_a_100_by_16384_image_at_both_scale_factors() {
    let image = [100_u32, 16384_u32];
    let canvas = [800.0_f32, 268.0];

    for scale_factor in [1.0_f32, 2.0] {
        let zoom = ViewportTransform::fit_zoom(image, canvas, scale_factor);
        assert!(
            zoom < MIN_ZOOM,
            "a tall image must fit below 10% at {scale_factor}x, got {zoom}"
        );
        assert!(
            zoom >= MIN_FIT_ZOOM,
            "Fit must stay above {MIN_FIT_ZOOM} at {scale_factor}x, got {zoom}"
        );

        let logical = ViewportTransform::logical_scale_at_100_percent(scale_factor);
        for (scaled, limit) in [
            (image[0] as f32 * logical * zoom, canvas[0]),
            (image[1] as f32 * logical * zoom, canvas[1]),
        ] {
            assert!(
                scaled <= limit + 1e-3,
                "the fit of {scaled} points must stay inside {limit} at {scale_factor}x"
            );
        }
    }
}

#[test]
fn test_manual_zoom_from_a_sub_ten_percent_fit_is_monotonic() {
    let mut state = editor(100, 16384);
    state.fit_to_canvas([800.0, 268.0], 1.0);
    let fit = state.zoom;
    assert!(
        fit < MIN_ZOOM,
        "the tall image must fit below 10%, got {fit}"
    );

    state.zoom_by(1.0 / 1.2);
    assert_eq!(
        state.zoom, fit,
        "zooming out from a sub-10% fit must not shrink the image further"
    );

    state.zoom_by(1.2);
    assert!(
        (state.zoom - fit * 1.2).abs() < 1e-6,
        "zooming in from a sub-10% fit must follow the zoom step, got {}",
        state.zoom
    );

    state.set_zoom(1.0);
    state.zoom_by(0.001);
    assert_eq!(
        state.zoom, MIN_ZOOM,
        "manual zoom out must stop at the 10% floor"
    );
}

#[test]
fn test_editor_state_clamps_zoom_and_updates_pan() {
    let mut state = editor(400, 300);

    assert_eq!(state.zoom, 1.0);
    state.set_zoom(100.0);
    assert_eq!(state.zoom, MAX_ZOOM);
    state.set_zoom(0.0);
    assert_eq!(state.zoom, MIN_ZOOM);

    state.zoom_by(4.0);
    assert_eq!(state.zoom, 0.4);
    state.zoom_by(100.0);
    assert_eq!(state.zoom, MAX_ZOOM);

    state.reset_zoom();
    assert_eq!(state.zoom, 1.0);

    state.pan_by([12.0, -8.0]);
    state.pan_by([-2.0, 3.0]);
    assert_eq!(state.pan, [10.0, -5.0]);

    state.fit_to_canvas([1000.0, 800.0], 2.0);
    assert!((state.zoom - 5.0).abs() < 1e-6);
    assert_eq!(state.pan, [0.0, 0.0]);
}

#[test]
fn test_initial_zoom_fits_a_large_document_to_the_canvas() {
    let mut state = editor(2000, 1500);

    assert!(state.apply_initial_zoom_if_pending([900.0, 600.0], 1.0));

    assert!(
        (state.zoom - 0.4).abs() < 1e-6,
        "a 2000 by 1500 image in a 900 by 600 canvas must open at 0.4, got {}",
        state.zoom
    );
    assert_eq!(state.pan, [0.0, 0.0]);
}

#[test]
fn test_initial_zoom_keeps_a_small_document_at_one_hundred_percent() {
    let mut state = editor(200, 100);

    assert!(state.apply_initial_zoom_if_pending([900.0, 600.0], 1.0));

    assert!(
        (state.zoom - 1.0).abs() < 1e-6,
        "a small image must open at 100%, got {}",
        state.zoom
    );
}

#[test]
fn test_initial_zoom_runs_only_once() {
    let mut state = editor(2000, 1500);
    assert!(state.apply_initial_zoom_if_pending([900.0, 600.0], 1.0));
    let zoom = state.zoom;

    assert!(!state.apply_initial_zoom_if_pending([100.0, 100.0], 1.0));

    assert_eq!(
        state.zoom, zoom,
        "a later frame must not re-apply the initial zoom"
    );
}

#[test]
fn test_initial_zoom_waits_for_a_canvas() {
    let mut state = editor(2000, 1500);

    assert!(!state.apply_initial_zoom_if_pending([0.0, 0.0], 1.0));
    assert!(!state.apply_initial_zoom_if_pending([f32::NAN, 600.0], 1.0));
    assert_eq!(state.zoom, 1.0);

    assert!(state.apply_initial_zoom_if_pending([900.0, 600.0], 1.0));
    assert!((state.zoom - 0.4).abs() < 1e-6);
}

#[test]
fn test_pan_after_growth_keeps_original_pixels_in_place() {
    let old = [20, 16];
    let new = [30, 24];
    let offset = [5, 4];
    let pan = [13.0, -7.0];
    let scale = 2.0;
    let zoom = 0.75;
    let points_per_pixel = ViewportTransform::logical_scale_at_100_percent(scale) * zoom;
    let adjusted = pan_after_growth(pan, old, new, offset, points_per_pixel);

    let canvas_origin = [10.0, 20.0];
    let canvas_size = [900.0, 600.0];
    let before = ViewportTransform::new(canvas_origin, canvas_size, old, zoom, pan, scale);
    let after = ViewportTransform::new(canvas_origin, canvas_size, new, zoom, adjusted, scale);

    for point in [[0.0, 0.0], [7.5, 3.25], [19.0, 15.0]] {
        close_point(
            before.image_to_screen(point),
            after.image_to_screen([point[0] + offset[0] as f32, point[1] + offset[1] as f32]),
            "the original pixel must keep its screen position",
        );
    }
}

#[test]
fn test_scroll_pan_leaves_a_fitting_image_still() {
    let pan = scroll_pan([12.0, -7.0], [30.0, -20.0], [100.0, 100.0], [80.0, 90.0]);
    assert_eq!(
        pan,
        [12.0, -7.0],
        "an axis where the image fits must not pan"
    );
}

#[test]
fn test_scroll_pan_moves_an_overflowing_axis_and_stops_at_the_edge() {
    let canvas = [100.0, 100.0];
    let scaled = [200.0, 100.0];

    let moved = scroll_pan([0.0, 0.0], [10.0, 0.0], canvas, scaled);
    assert_eq!(moved, [10.0, 0.0], "a scroll must pan the overflowing axis");

    let far_right = scroll_pan([0.0, 0.0], [1000.0, 0.0], canvas, scaled);
    assert_eq!(
        far_right,
        [50.0, 0.0],
        "the pan must stop at the right edge"
    );

    let far_left = scroll_pan([0.0, 0.0], [-1000.0, 0.0], canvas, scaled);
    assert_eq!(far_left, [-50.0, 0.0], "the pan must stop at the left edge");
}

#[test]
fn test_scroll_pan_does_not_push_an_outside_pan_further_or_snap_it() {
    let canvas = [100.0, 100.0];
    let scaled = [200.0, 100.0];

    let outward = scroll_pan([80.0, 0.0], [10.0, 0.0], canvas, scaled);
    assert_eq!(
        outward,
        [80.0, 0.0],
        "a scroll pointing outward must not push the pan further out"
    );

    let inward = scroll_pan([80.0, 0.0], [-5.0, 0.0], canvas, scaled);
    assert_eq!(
        inward,
        [75.0, 0.0],
        "a scroll toward the range must move the pan without snapping"
    );

    let capped = scroll_pan([80.0, 0.0], [-1000.0, 0.0], canvas, scaled);
    assert_eq!(
        capped,
        [50.0, 0.0],
        "a scroll toward the range must stop at the edge"
    );

    let outward_left = scroll_pan([-80.0, 0.0], [-10.0, 0.0], canvas, scaled);
    assert_eq!(outward_left, [-80.0, 0.0]);
    let inward_left = scroll_pan([-80.0, 0.0], [5.0, 0.0], canvas, scaled);
    assert_eq!(inward_left, [-75.0, 0.0]);
    let capped_left = scroll_pan([-80.0, 0.0], [1000.0, 0.0], canvas, scaled);
    assert_eq!(capped_left, [-50.0, 0.0]);
}
