use super::*;
use minisnap_core::render::contrast_edge;

#[test]
fn test_color_swatches_get_a_dark_edge_only_for_yellow_and_white() {
    let dark = [20, 22, 24, 255];
    let light = [255, 255, 255, 255];

    for (name, color) in COLOR_SWATCHES {
        let expected = if name == "Yellow" || name == "White" {
            dark
        } else {
            light
        };
        assert_eq!(
            contrast_edge(color),
            expected,
            "the {name} swatch got the wrong edge color"
        );
    }
}
