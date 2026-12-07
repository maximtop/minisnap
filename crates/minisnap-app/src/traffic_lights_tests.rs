use super::*;
use crate::theme::{BAR_HEIGHT, SPACE_MD, TRAFFIC_LIGHTS_INSET, TRAFFIC_LIGHTS_LEADING_MARGIN};

#[test]
fn test_button_centres_match_first_toolbar_row() {
    for button_height in [14.0, 16.0] {
        for bar_height in [46.0, 60.0] {
            let layout = layout(
                bar_height,
                button_height,
                23.0,
                f64::from(TRAFFIC_LIGHTS_LEADING_MARGIN),
            );

            assert_eq!(
                layout.container_height, bar_height,
                "a {button_height} pt button must use the whole {bar_height} pt row"
            );
            for origin in layout.origins {
                let centre = origin[1] + button_height / 2.0;
                assert!(
                    (centre - bar_height / 2.0).abs() < f64::EPSILON,
                    "a {button_height} pt button at y = {} must be centred in {bar_height} pt",
                    origin[1]
                );
            }
        }
    }
}

#[test]
fn test_button_origins_preserve_leading_margin_and_native_step() {
    for step in [23.0, 22.5] {
        let layout = layout(46.0, 16.0, step, f64::from(TRAFFIC_LIGHTS_LEADING_MARGIN));

        assert_eq!(
            layout.origins[0][0],
            f64::from(TRAFFIC_LIGHTS_LEADING_MARGIN),
            "the close button must keep the leading margin"
        );
        for pair in layout.origins.windows(2) {
            let gap = pair[1][0] - pair[0][0];
            assert!(
                (gap - step).abs() < f64::EPSILON,
                "the gap {gap} must equal the supplied step {step}"
            );
        }
    }
}

#[test]
fn test_macos_26_zoom_button_leaves_toolbar_gap() {
    // Native buttons measured on macOS 26: 16 pt frames with a 23 pt step.
    const MEASURED_STEP: f64 = 23.0;
    const MEASURED_BUTTON_HEIGHT: f64 = 16.0;
    const MEASURED_BUTTON_WIDTH: f64 = 16.0;

    let layout = layout(
        f64::from(BAR_HEIGHT),
        MEASURED_BUTTON_HEIGHT,
        MEASURED_STEP,
        f64::from(TRAFFIC_LIGHTS_LEADING_MARGIN),
    );
    let zoom_right_edge = layout.origins[2][0] + MEASURED_BUTTON_WIDTH;

    assert!(
        zoom_right_edge + f64::from(SPACE_MD) <= f64::from(TRAFFIC_LIGHTS_INSET),
        "a {MEASURED_BUTTON_WIDTH} pt zoom button ending at {zoom_right_edge} must leave \
         {SPACE_MD} pt before the {TRAFFIC_LIGHTS_INSET} pt inset"
    );
}
