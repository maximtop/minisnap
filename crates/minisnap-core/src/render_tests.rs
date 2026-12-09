use super::*;
use crate::document::{
    Annotation, AnnotationRect, EditCommand, ImageDocument, ImageLayer, LayerId,
};
use ab_glyph::{Font, PxScale, ScaleFont, point};
use image::{Rgba, RgbaImage};
use std::sync::Arc;

fn white_image(width: u32, height: u32) -> RgbaImage {
    RgbaImage::from_pixel(width, height, Rgba([255, 255, 255, 255]))
}

fn gradient_image(width: u32, height: u32) -> RgbaImage {
    RgbaImage::from_fn(width, height, |x, y| {
        Rgba([(x % 256) as u8, (y % 256) as u8, ((x + y) % 256) as u8, 255])
    })
}

fn count_dark_pixels(image: &RgbaImage, x0: u32, y0: u32, x1: u32, y1: u32) -> usize {
    let mut count = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let pixel = image.get_pixel(x, y);
            if pixel[0] < 96 && pixel[1] < 96 && pixel[2] < 96 {
                count += 1;
            }
        }
    }
    count
}

#[test]
fn test_contrast_edge_is_dark_for_light_inks_and_white_for_the_rest() {
    let dark = [20, 22, 24, 255];
    let light = [255, 255, 255, 255];

    assert_eq!(
        contrast_edge([253, 216, 53, 255]),
        dark,
        "the yellow ink takes a dark edge"
    );
    assert_eq!(
        contrast_edge([255, 255, 255, 255]),
        dark,
        "the white ink takes a dark edge"
    );
    assert_eq!(
        contrast_edge([229, 57, 53, 255]),
        light,
        "the red ink takes a white edge"
    );
    assert_eq!(
        contrast_edge([67, 160, 71, 255]),
        light,
        "the green ink takes a white edge"
    );
    assert_eq!(
        contrast_edge([30, 136, 229, 255]),
        light,
        "the blue ink takes a white edge"
    );
    assert_eq!(
        contrast_edge([33, 33, 33, 255]),
        light,
        "the black ink takes a white edge"
    );
}

#[test]
fn test_contrast_edge_keeps_the_ink_alpha() {
    assert_eq!(
        contrast_edge([255, 255, 255, 128]),
        [20, 22, 24, 128],
        "a translucent white ink keeps its alpha on a dark edge"
    );
    assert_eq!(
        contrast_edge([0, 0, 0, 64]),
        [255, 255, 255, 64],
        "a translucent black ink keeps its alpha on a white edge"
    );
}

/// Compare seven arrow points against the expected ones within a thousandth.
fn assert_arrow_points(geometry: &ArrowGeometry, expected: [[f32; 2]; 7], context: &str) {
    for (index, (actual, expected)) in geometry.points.iter().zip(expected).enumerate() {
        assert!(
            (actual[0] - expected[0]).abs() < 1e-3 && (actual[1] - expected[1]).abs() < 1e-3,
            "{context}: point {index} is {actual:?}, expected {expected:?}"
        );
    }
}

fn arrow(start: [f32; 2], end: [f32; 2]) -> Annotation {
    Annotation::Arrow {
        start,
        end,
        color: [255, 0, 0, 255],
        stroke_width: 6.0,
    }
}

#[test]
fn test_arrow_shaft_and_head_hit() {
    let annotations = [arrow([10.0, 40.0], [110.0, 40.0])];

    assert_eq!(
        hit_test_annotations(&annotations, [40.0, 40.0], 2.0),
        Some(0),
        "a point on the shaft must hit"
    );
    assert_eq!(
        hit_test_annotations(&annotations, [95.0, 40.0], 2.0),
        Some(0),
        "a point inside the head must hit"
    );
    assert_eq!(
        hit_test_annotations(&annotations, [90.0, 32.0], 2.0),
        Some(0),
        "a point near the head wing must hit"
    );
}

#[test]
fn test_arrow_tolerance_edge_is_inclusive() {
    let annotations = [arrow([10.0, 40.0], [110.0, 40.0])];
    let tolerance = 2.0;
    let geometry =
        compute_arrow_geometry([10.0, 40.0], [110.0, 40.0], 6.0).expect("the arrow has geometry");
    let tail = [
        (geometry.points[0][0] + geometry.points[6][0]) / 2.0,
        (geometry.points[0][1] + geometry.points[6][1]) / 2.0,
    ];
    let half_width = (geometry.points[0][1] - geometry.points[6][1]).abs() / 2.0;
    let edge = [tail[0], tail[1] + half_width + tolerance];

    assert_eq!(
        hit_test_annotations(&annotations, edge, tolerance),
        Some(0),
        "the outer tolerance edge must count as a hit"
    );
}

#[test]
fn test_arrow_head_edge_hit_covers_the_contrast_outline() {
    let start = [10.0, 40.0];
    let end = [110.0, 40.0];
    let tolerance = 2.0;
    let annotations = [arrow(start, end)];
    let geometry = compute_arrow_geometry(start, end, 6.0).expect("the arrow has geometry");
    let from = geometry.points[2];
    let to = geometry.points[3];
    let midpoint = [(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0];
    let edge = [to[0] - from[0], to[1] - from[1]];
    let length = (edge[0] * edge[0] + edge[1] * edge[1]).sqrt();
    let mut normal = [-edge[1] / length, edge[0] / length];
    let inner = [
        geometry.points[1][0] - from[0],
        geometry.points[1][1] - from[1],
    ];
    if normal[0] * inner[0] + normal[1] * inner[1] > 0.0 {
        normal = [-normal[0], -normal[1]];
    }
    let outside = [midpoint[0] + normal[0] * 2.5, midpoint[1] + normal[1] * 2.5];

    assert_eq!(
        hit_test_annotations(&annotations, outside, tolerance),
        Some(0),
        "the drawn contrast edge of a thick head wing must count as a hit"
    );
}

#[test]
fn test_arrow_near_miss_is_skipped() {
    let annotations = [arrow([10.0, 40.0], [110.0, 40.0])];
    let tolerance = 2.0;
    let geometry =
        compute_arrow_geometry([10.0, 40.0], [110.0, 40.0], 6.0).expect("the arrow has geometry");
    let tail = [
        (geometry.points[0][0] + geometry.points[6][0]) / 2.0,
        (geometry.points[0][1] + geometry.points[6][1]) / 2.0,
    ];
    let half_width = (geometry.points[0][1] - geometry.points[6][1]).abs() / 2.0;
    let just_outside = [tail[0], tail[1] + half_width + tolerance + 0.5];

    assert_eq!(
        hit_test_annotations(&annotations, just_outside, tolerance),
        None,
        "a point just outside the tolerance edge must miss"
    );
    assert_eq!(
        hit_test_annotations(&annotations, [40.0, 60.0], tolerance),
        None,
        "a point away from the shaft and head must miss"
    );
}

#[test]
fn test_topmost_selectable_arrow_wins() {
    let annotations = [
        arrow([10.0, 40.0], [110.0, 40.0]),
        arrow([10.0, 42.0], [110.0, 42.0]),
    ];

    assert_eq!(
        hit_test_annotations(&annotations, [40.0, 41.0], 2.0),
        Some(1),
        "the arrow drawn last must win"
    );
}

#[test]
fn test_highlight_never_hits() {
    let annotations = [Annotation::Highlight {
        points: vec![[10.0, 40.0], [110.0, 40.0]],
        color: [255, 255, 0, 128],
        stroke_width: 24.0,
    }];

    assert_eq!(
        hit_test_annotations(&annotations, [40.0, 40.0], 10.0),
        None,
        "a highlight has no hit area"
    );

    let covered = [
        arrow([10.0, 40.0], [110.0, 40.0]),
        Annotation::Highlight {
            points: vec![[10.0, 40.0], [110.0, 40.0]],
            color: [255, 255, 0, 128],
            stroke_width: 24.0,
        },
    ];
    assert_eq!(
        hit_test_annotations(&covered, [40.0, 40.0], 2.0),
        Some(0),
        "a highlight above an arrow must not shadow it"
    );
}

#[test]
fn test_highlight_passes_hits_to_topmost_selectable_text() {
    let text = |content: &str, position: [f32; 2]| Annotation::Text {
        position,
        content: content.to_string(),
        color: [0, 0, 0, 255],
        font_size: 20.0,
        rotation_radians: 0.0,
    };
    let annotations = [
        text("note", [40.0, 30.0]),
        Annotation::Highlight {
            points: vec![[10.0, 40.0], [110.0, 40.0]],
            color: [255, 255, 0, 128],
            stroke_width: 24.0,
        },
    ];

    assert_eq!(
        hit_test_annotations(&annotations, [45.0, 40.0], 2.0),
        Some(0),
        "a highlight above a text label must pass the hit to the text"
    );

    let topmost = [text("first", [40.0, 30.0]), text("second", [40.0, 30.0])];
    assert_eq!(
        hit_test_annotations(&topmost, [45.0, 40.0], 2.0),
        Some(1),
        "the topmost selectable text wins"
    );
}

#[test]
fn test_degenerate_arrow_is_skipped() {
    let annotations = [arrow([50.0, 40.0], [50.0, 40.0])];

    assert_eq!(
        hit_test_annotations(&annotations, [50.0, 40.0], 5.0),
        None,
        "an arrow without geometry cannot be selected"
    );
}

#[test]
fn test_compute_arrow_geometry_returns_none_for_a_zero_length_arrow() {
    assert_eq!(
        compute_arrow_geometry([10.0, 10.0], [10.0, 10.0], 6.0),
        None,
        "a zero-length arrow has no geometry"
    );
}

#[test]
fn test_compute_arrow_geometry_pins_the_seven_points_of_a_horizontal_arrow() {
    let geometry = compute_arrow_geometry([10.0, 40.0], [110.0, 40.0], 6.0)
        .expect("a horizontal arrow has geometry");
    assert_arrow_points(
        &geometry,
        [
            [10.0, 38.8],
            [88.4, 35.2],
            [83.0, 26.5],
            [110.0, 40.0],
            [83.0, 53.5],
            [88.4, 44.8],
            [10.0, 41.2],
        ],
        "a horizontal arrow",
    );
}

#[test]
fn test_compute_arrow_geometry_turns_with_the_arrow_direction() {
    let geometry = compute_arrow_geometry([40.0, 10.0], [40.0, 110.0], 6.0)
        .expect("a vertical arrow has geometry");
    assert_arrow_points(
        &geometry,
        [
            [41.2, 10.0],
            [44.8, 88.4],
            [53.5, 83.0],
            [40.0, 110.0],
            [26.5, 83.0],
            [35.2, 88.4],
            [38.8, 10.0],
        ],
        "a vertical arrow",
    );
}

#[test]
fn test_compute_arrow_geometry_caps_the_head_at_seventy_percent_of_a_short_arrow() {
    let geometry =
        compute_arrow_geometry([0.0, 0.0], [10.0, 0.0], 6.0).expect("a short arrow has geometry");
    assert_arrow_points(
        &geometry,
        [
            [0.0, -1.2],
            [4.4, -1.575],
            [3.0, -3.5],
            [10.0, 0.0],
            [3.0, 3.5],
            [4.4, 1.575],
            [0.0, 1.2],
        ],
        "a short arrow",
    );
}

#[test]
fn test_compute_arrow_geometry_keeps_a_sixteen_pixel_head_on_a_thin_arrow() {
    let geometry =
        compute_arrow_geometry([0.0, 0.0], [100.0, 0.0], 1.0).expect("a thin arrow has geometry");
    assert_arrow_points(
        &geometry,
        [
            [0.0, -0.2],
            [87.2, -0.8],
            [84.0, -8.0],
            [100.0, 0.0],
            [84.0, 8.0],
            [87.2, 0.8],
            [0.0, 0.2],
        ],
        "a thin arrow",
    );
}

fn triangle_signed_area(points: &[[f32; 2]; 7], triangle: [u32; 3]) -> f32 {
    let [a, b, c] = triangle.map(|index| points[index as usize]);
    ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])) / 2.0
}

fn polygon_signed_area(points: &[[f32; 2]; 7]) -> f32 {
    let mut sum = 0.0;
    for index in 0..points.len() {
        let [x0, y0] = points[index];
        let [x1, y1] = points[(index + 1) % points.len()];
        sum += x0 * y1 - x1 * y0;
    }
    sum / 2.0
}

#[test]
fn test_arrow_triangles_cover_the_horizontal_and_the_short_arrow_without_overlap() {
    for (start, end, stroke_width, context) in [
        ([10.0, 40.0], [110.0, 40.0], 6.0, "the horizontal arrow"),
        ([0.0, 0.0], [10.0, 0.0], 6.0, "the short arrow"),
    ] {
        let geometry = compute_arrow_geometry(start, end, stroke_width)
            .expect("the tested arrows have geometry");
        let areas: Vec<f32> = ARROW_TRIANGLES
            .iter()
            .map(|&triangle| triangle_signed_area(&geometry.points, triangle))
            .collect();
        let first = areas[0];
        assert!(
            areas.iter().all(|area| area.signum() == first.signum()),
            "{context}: every triangle must wind the same way: {areas:?}"
        );

        let covered: f32 = areas.iter().sum();
        let polygon = polygon_signed_area(&geometry.points);
        assert!(
            (covered.abs() - polygon.abs()).abs() < 1e-2,
            "{context}: the triangles cover {covered} of the {polygon} polygon"
        );
    }
}

#[test]
fn test_arrow_edge_width_follows_the_stroke_and_keeps_a_floor() {
    for stroke_width in [1.0, 6.0] {
        assert!(
            (arrow_edge_width(stroke_width) - 1.5).abs() < 1e-4,
            "a {stroke_width} px stroke keeps the 1.5 px floor, got {}",
            arrow_edge_width(stroke_width)
        );
    }
    assert!(
        (arrow_edge_width(20.0) - 4.4).abs() < 1e-4,
        "a 20 px stroke shows a 4.4 px edge, got {}",
        arrow_edge_width(20.0)
    );
}

#[test]
fn test_arrow_edge_pass_width_adds_the_edge_on_both_sides_of_the_outline() {
    assert!(
        (arrow_edge_pass_width(6.0) - 4.0).abs() < 1e-4,
        "a 6 px stroke takes a 4 px edge pass, got {}",
        arrow_edge_pass_width(6.0)
    );
    assert!(
        (arrow_edge_pass_width(20.0) - 9.8).abs() < 1e-4,
        "a 20 px stroke takes a 9.8 px edge pass, got {}",
        arrow_edge_pass_width(20.0)
    );
}

#[test]
fn test_flatten_document_without_annotations_matches_base_image() {
    let doc = ImageDocument::new(gradient_image(16, 12));
    let flattened = flatten_document(&doc).expect("flattening succeeds");

    assert_eq!(flattened.dimensions(), doc.layers()[0].pixels.dimensions());
    assert_eq!(flattened, *doc.layers()[0].pixels);

    let composed = compose_layers(doc.layers(), [doc.width(), doc.height()]);
    assert_eq!(
        composed,
        *doc.layers()[0].pixels,
        "a single 1:1 layer must take the direct copy path"
    );

    let mut translucent = RgbaImage::from_pixel(6, 5, Rgba([200, 100, 50, 128]));
    translucent.put_pixel(0, 0, Rgba([255, 0, 0, 1]));
    translucent.put_pixel(5, 4, Rgba([255, 0, 0, 0]));
    let doc = ImageDocument::new(translucent.clone());
    let flattened = flatten_document(&doc).expect("flattening succeeds");

    assert_eq!(flattened, translucent);
}

/// One layer of a test document.
fn layer(pixels: RgbaImage, rect: AnnotationRect, visible: bool, name: &str) -> ImageLayer {
    ImageLayer {
        id: LayerId::next(),
        pixels: Arc::new(pixels),
        rect,
        visible,
        name: name.to_string(),
    }
}

fn rect(min: [f32; 2], max: [f32; 2]) -> AnnotationRect {
    AnnotationRect::from_corners(min, max).expect("the test corners are finite")
}

#[test]
fn test_compose_layers_resamples_scaled_and_blends_alpha_bottom_to_top() {
    let mut bottom = RgbaImage::from_pixel(8, 8, Rgba([255, 0, 0, 255]));
    bottom.put_pixel(0, 0, Rgba([0, 0, 0, 0]));
    let mut top = RgbaImage::from_pixel(4, 4, Rgba([0, 0, 255, 128]));
    top.put_pixel(0, 0, Rgba([0, 0, 0, 0]));
    let hidden = RgbaImage::from_pixel(8, 8, Rgba([0, 255, 0, 255]));

    let layers = vec![
        layer(bottom, rect([0.0, 0.0], [8.0, 8.0]), true, "Image 1"),
        layer(hidden, rect([0.0, 0.0], [8.0, 8.0]), false, "Image 2"),
        layer(top, rect([2.0, 2.0], [6.0, 6.0]), true, "Image 3"),
    ];

    let composed = compose_layers(&layers, [8, 8]);

    assert_eq!(
        composed.get_pixel(0, 0).0,
        [0, 0, 0, 0],
        "hidden layers stay out"
    );
    assert_eq!(
        composed.get_pixel(1, 1).0,
        [255, 0, 0, 255],
        "the bottom shows alone"
    );
    let blended = composed.get_pixel(4, 4).0;
    assert!(
        blended[2] > 100 && blended[0] > 100 && blended[3] == 255,
        "the translucent top must blend over the bottom, got {blended:?}"
    );
    let resampled = compose_layers(
        &[layer(
            RgbaImage::from_pixel(4, 4, Rgba([10, 20, 30, 255])),
            rect([0.0, 0.0], [8.0, 8.0]),
            true,
            "Image 1",
        )],
        [8, 8],
    );
    assert_eq!(
        resampled,
        crate::document::resample_image(
            &RgbaImage::from_pixel(4, 4, Rgba([10, 20, 30, 255])),
            8,
            8
        ),
        "a scaled layer resamples with the shared Lanczos3 helper"
    );
}

#[test]
fn test_compose_layers_region_matches_the_cropped_full_composition() {
    let layers = vec![
        layer(
            gradient_image(40, 30),
            rect([0.0, 0.0], [40.0, 30.0]),
            true,
            "Image 1",
        ),
        layer(
            gradient_image(10, 8),
            rect([6.0, 4.0], [30.0, 22.0]),
            true,
            "Image 2",
        ),
        layer(
            gradient_image(10, 10),
            rect([34.0, 0.0], [44.0, 10.0]),
            true,
            "Image 3",
        ),
    ];
    let canvas = [40, 30];
    let region = (8, 5, 15, 12);

    let full = compose_layers(&layers, canvas);
    let expected = imageops::crop_imm(&full, region.0, region.1, region.2, region.3).to_image();

    assert_eq!(
        compose_layers_region(&layers, canvas, region),
        expected,
        "a region compose must match the full composition cut to the same region"
    );
}

#[test]
fn test_flatten_document_renders_three_tiers_over_multiple_layers() {
    let mut doc = ImageDocument::new(white_image(80, 60));
    let mut second = RgbaImage::from_pixel(20, 20, Rgba([0, 0, 0, 255]));
    second.put_pixel(0, 0, Rgba([0, 0, 0, 255]));
    doc.apply(EditCommand::AddLayer {
        pixels: Arc::new(second),
        rect: rect([40.0, 20.0], [60.0, 40.0]),
        name: "Image 2".to_string(),
    })
    .expect("the second layer is added");
    doc.apply(EditCommand::AddAnnotation(Annotation::Blur {
        rect: rect([30.0, 10.0], [70.0, 50.0]),
        strength: 8.0,
    }))
    .expect("the blur is added");
    doc.apply(EditCommand::AddAnnotation(Annotation::Arrow {
        start: [10.0, 55.0],
        end: [70.0, 55.0],
        color: [255, 0, 0, 255],
        stroke_width: 6.0,
    }))
    .expect("the arrow is added");

    let flattened = flatten_document(&doc).expect("flattening succeeds");

    let blurred = (36..40).any(|x| flattened.get_pixel(x, 30)[0] < 250);
    assert!(
        blurred,
        "the blur must bleed the combined layers just outside the black square"
    );
    let sharp = flattened
        .pixels()
        .filter(|pixel| pixel[0] > 200 && pixel[1] < 80 && pixel[2] < 80)
        .count();
    assert!(sharp > 0, "the vector arrow stays sharp above the blur");
}

#[test]
fn test_flatten_document_draws_arrow_shaft_and_head() {
    let mut doc = ImageDocument::new(white_image(120, 80));
    doc.apply(EditCommand::AddAnnotation(Annotation::Arrow {
        start: [10.0, 40.0],
        end: [110.0, 40.0],
        color: [255, 0, 0, 255],
        stroke_width: 6.0,
    }))
    .expect("adding an arrow succeeds");

    let flattened = flatten_document(&doc).expect("flattening succeeds");

    for (x, y, part) in [(40, 40, "shaft"), (95, 40, "head"), (86, 30, "wing")] {
        let pixel = flattened.get_pixel(x, y);
        assert!(
            pixel[0] > 200 && pixel[1] < 80 && pixel[2] < 80,
            "the {part} pixel at ({x}, {y}) should be red, got {pixel:?}"
        );
    }

    let notch = flattened.get_pixel(84, 32);
    assert_eq!(
        *notch,
        Rgba([255, 255, 255, 255]),
        "the notch behind the head must stay unpainted"
    );

    let outside = flattened.get_pixel(40, 25);
    assert_eq!(*outside, Rgba([255, 255, 255, 255]));
}

#[test]
fn test_flatten_document_draws_white_edge_around_red_arrow_on_red() {
    let red = [229, 57, 53, 255];
    let mut doc = ImageDocument::new(RgbaImage::from_pixel(120, 80, Rgba(red)));
    doc.apply(EditCommand::AddAnnotation(Annotation::Arrow {
        start: [10.0, 40.0],
        end: [110.0, 40.0],
        color: red,
        stroke_width: 6.0,
    }))
    .expect("adding an arrow succeeds");

    let flattened = flatten_document(&doc).expect("flattening succeeds");

    let edge = flattened.get_pixel(50, 35);
    assert!(
        edge[0] > 230 && edge[1] > 230 && edge[2] > 230,
        "the pixel above the shaft should show the white edge, got {edge:?}"
    );

    let bright = flattened
        .pixels()
        .filter(|pixel| pixel[0] > 200 && pixel[1] > 200 && pixel[2] > 200)
        .count();
    assert!(
        bright > 50,
        "expected a white edge around the arrow, found {bright} bright pixels"
    );

    let ink = flattened.get_pixel(50, 40);
    assert_eq!(*ink, Rgba(red), "the shaft must stay the ink");
}

#[test]
fn test_flatten_document_draws_dark_edge_around_yellow_arrow() {
    let yellow = [253, 216, 53, 255];
    let mut doc = ImageDocument::new(white_image(120, 80));
    doc.apply(EditCommand::AddAnnotation(Annotation::Arrow {
        start: [10.0, 40.0],
        end: [110.0, 40.0],
        color: yellow,
        stroke_width: 6.0,
    }))
    .expect("adding an arrow succeeds");

    let flattened = flatten_document(&doc).expect("flattening succeeds");

    let edge = flattened.get_pixel(50, 35);
    assert!(
        edge[0] < 64 && edge[1] < 64 && edge[2] < 64,
        "the pixel above the shaft should show the dark edge, got {edge:?}"
    );

    let dark = count_dark_pixels(&flattened, 0, 0, 120, 80);
    assert!(
        dark > 50,
        "expected a dark edge around the arrow, found {dark} dark pixels"
    );

    let ink = flattened.get_pixel(50, 40);
    assert_eq!(*ink, Rgba(yellow), "the shaft must stay the ink");
}

#[test]
fn test_flatten_document_blends_highlight_with_translucent_alpha() {
    for alpha in [255_u8, 40] {
        let mut doc = ImageDocument::new(white_image(200, 100));
        doc.apply(EditCommand::AddAnnotation(Annotation::Highlight {
            points: vec![[20.0, 50.0], [180.0, 50.0]],
            color: [255, 0, 0, alpha],
            stroke_width: 24.0,
        }))
        .expect("adding a highlight succeeds");

        let flattened = flatten_document(&doc).expect("flattening succeeds");
        let pixel = flattened.get_pixel(100, 50);

        assert_eq!(pixel[3], 255, "highlight keeps the canvas opaque");
        assert_eq!(pixel[0], 255, "highlight keeps the red channel");
        assert_eq!(
            pixel[1], 153,
            "highlight blends at 40% opacity over white, got {pixel:?}"
        );
        assert_eq!(pixel[2], 153, "highlight stays translucent");
    }
}

#[test]
fn test_flatten_document_renders_text_glyphs_with_embedded_font() {
    let mut doc = ImageDocument::new(white_image(200, 80));
    doc.apply(EditCommand::AddAnnotation(Annotation::Text {
        position: [10.0, 10.0],
        content: "Hello".to_string(),
        color: [0, 0, 0, 255],
        font_size: 36.0,
        rotation_radians: 0.0,
    }))
    .expect("adding text succeeds");

    let flattened = flatten_document(&doc).expect("flattening succeeds");
    let dark = count_dark_pixels(&flattened, 10, 10, 190, 70);

    assert!(dark > 100, "expected glyph pixels, found {dark}");
}

fn text_document(base: RgbaImage, content: &str, color: [u8; 4], font_size: f32) -> ImageDocument {
    let mut doc = ImageDocument::new(base);
    doc.apply(EditCommand::AddAnnotation(Annotation::Text {
        position: [10.0, 10.0],
        content: content.to_string(),
        color,
        font_size,
        rotation_radians: 0.0,
    }))
    .expect("adding text succeeds");
    doc
}

#[test]
fn test_flatten_document_draws_white_edge_around_dark_text() {
    let doc = text_document(
        RgbaImage::from_pixel(200, 80, Rgba([0, 0, 0, 255])),
        "Hello",
        [0, 0, 0, 255],
        36.0,
    );

    let flattened = flatten_document(&doc).expect("flattening succeeds");
    let bright = flattened
        .pixels()
        .filter(|pixel| pixel[0] > 200 && pixel[1] > 200 && pixel[2] > 200)
        .count();

    assert!(
        bright > 100,
        "expected a white edge around the glyphs, found {bright} bright pixels"
    );
}

#[test]
fn test_flatten_document_draws_dark_edge_around_light_text() {
    let doc = text_document(white_image(200, 80), "Hello", [253, 216, 53, 255], 36.0);

    let flattened = flatten_document(&doc).expect("flattening succeeds");
    let dark = count_dark_pixels(&flattened, 0, 0, 200, 80);

    assert!(
        dark > 100,
        "expected a dark edge around the glyphs, found {dark} dark pixels"
    );
}

#[test]
fn test_flatten_document_keeps_text_ink_on_top_of_the_edge() {
    let black = flatten_document(&text_document(
        white_image(200, 80),
        "Waffle",
        [0, 0, 0, 255],
        48.0,
    ))
    .expect("flattening succeeds");
    let yellow = flatten_document(&text_document(
        white_image(200, 80),
        "Waffle",
        [253, 216, 53, 255],
        48.0,
    ))
    .expect("flattening succeeds");

    let mut ink = 0;
    for (x, y, pixel) in black.enumerate_pixels() {
        if pixel[0] > 2 || pixel[1] > 2 || pixel[2] > 2 {
            continue;
        }
        ink += 1;

        let inked = yellow.get_pixel(x, y);
        let expected = [253_i32, 216, 53];
        for channel in 0..3 {
            let difference = i32::from(inked[channel]) - expected[channel];
            assert!(
                difference.abs() <= 4,
                "the ink at ({x}, {y}) is covered by the edge: {inked:?}"
            );
        }
    }

    assert!(ink >= 50, "expected ink pixels, found {ink}");
}

#[test]
fn test_flatten_document_skips_text_without_outlines() {
    let base = white_image(200, 80);
    let doc = text_document(base.clone(), "   ", [0, 0, 0, 255], 36.0);

    let flattened = flatten_document(&doc).expect("flattening succeeds");

    assert_eq!(flattened, base, "spaces leave the image unchanged");
}

#[test]
fn test_flatten_document_places_glyphs_where_the_font_layout_puts_them() {
    let mut doc = ImageDocument::new(white_image(200, 80));
    doc.apply(EditCommand::AddAnnotation(Annotation::Text {
        position: [20.0, 10.0],
        content: "HH".to_string(),
        color: [0, 0, 0, 255],
        font_size: 36.0,
        rotation_radians: 0.0,
    }))
    .expect("adding text succeeds");
    let flattened = flatten_document(&doc).expect("flattening succeeds");

    let font = FontArc::try_from_slice(EMBEDDED_FONT_BYTES).expect("the embedded font loads");
    let scale = PxScale::from(36.0);
    let scaled = font.as_scaled(scale);
    let mut caret = point(20.0, 10.0 + scaled.ascent());
    let mut min = [f32::INFINITY; 2];
    let mut max = [f32::NEG_INFINITY; 2];
    for character in "HH".chars() {
        let glyph_id = font.glyph_id(character);
        let glyph = glyph_id.with_scale_and_position(scale, caret);
        let outlined = font
            .outline_glyph(glyph)
            .expect("the letter has an outline");
        let bounds = outlined.px_bounds();
        min[0] = min[0].min(bounds.min.x);
        min[1] = min[1].min(bounds.min.y);
        max[0] = max[0].max(bounds.max.x);
        max[1] = max[1].max(bounds.max.y);
        caret.x += scaled.h_advance(glyph_id);
    }

    let mut found: Option<[[u32; 2]; 2]> = None;
    for (x, y, pixel) in flattened.enumerate_pixels() {
        if pixel[0] >= 96 || pixel[1] >= 96 || pixel[2] >= 96 {
            continue;
        }
        match &mut found {
            Some(bounds) => {
                bounds[0][0] = bounds[0][0].min(x);
                bounds[0][1] = bounds[0][1].min(y);
                bounds[1][0] = bounds[1][0].max(x);
                bounds[1][1] = bounds[1][1].max(y);
            }
            None => found = Some([[x, y], [x, y]]),
        }
    }
    let [low, high] = found.expect("the glyphs have dark pixels");

    for axis in 0..2 {
        let first = low[axis] as f32;
        let last = high[axis] as f32;
        assert!(
            first >= min[axis] - 1.0 && last <= max[axis] + 1.0,
            "the ink on axis {axis} stays inside the glyph box, got {first}..={last} for {min:?}..{max:?}"
        );
        assert!(
            first <= min[axis] + 2.0 && last >= max[axis] - 2.0,
            "the ink on axis {axis} reaches both sides of the glyph box, got {first}..={last} for {min:?}..{max:?}"
        );
    }
}

#[test]
fn test_flatten_document_text_edge_reaches_as_far_as_the_edge_width() {
    let mut doc = ImageDocument::new(RgbaImage::from_pixel(120, 90, Rgba([128, 128, 128, 255])));
    doc.apply(EditCommand::AddAnnotation(Annotation::Text {
        position: [40.0, 20.0],
        content: "H".to_string(),
        color: [0, 0, 0, 255],
        font_size: 36.0,
        rotation_radians: 0.0,
    }))
    .expect("adding text succeeds");
    let flattened = flatten_document(&doc).expect("flattening succeeds");

    let font = FontArc::try_from_slice(EMBEDDED_FONT_BYTES).expect("the embedded font loads");
    let scale = PxScale::from(36.0);
    let scaled = font.as_scaled(scale);
    let caret = point(40.0, 20.0 + scaled.ascent());
    let glyph_id = font.glyph_id('H');
    let glyph = glyph_id.with_scale_and_position(scale, caret);
    let outlined = font
        .outline_glyph(glyph)
        .expect("the letter has an outline");
    let bounds = outlined.px_bounds();

    let left = bounds.min.x.floor() as u32;
    let y = ((bounds.min.y + bounds.max.y) / 2.0).floor() as u32;

    let edge = flattened.get_pixel(left - 2, y);
    assert!(
        edge[0] > 230 && edge[1] > 230 && edge[2] > 230,
        "the pixel at ({}, {y}) should show the white edge, got {edge:?}",
        left - 2
    );

    let background = flattened.get_pixel(left - 5, y);
    assert_eq!(
        *background,
        Rgba([128, 128, 128, 255]),
        "the pixel at ({}, {y}) stays the gray background",
        left - 5
    );
}

#[test]
fn test_text_edge_width_and_reach_follow_the_font_size() {
    assert!(
        (text_edge_width(36.0) - 5.76).abs() < 1e-4,
        "a 36 px label has a 5.76 px edge, got {}",
        text_edge_width(36.0)
    );
    assert!(
        (text_edge_reach(36.0) - 2.88).abs() < 1e-4,
        "a 36 px label shows 2.88 px of edge, got {}",
        text_edge_reach(36.0)
    );
}

/// Flatten one annotation and assert every inked pixel lies inside the
/// outward-rounded bounds that the annotation reports.
fn assert_bounds_contain_ink(image: &RgbaImage, annotation: &Annotation, context: &str) {
    let bounds = annotation_bounds(annotation)
        .expect("the annotation bounds compute")
        .unwrap_or_else(|| panic!("{context}: expected bounds"));
    let min = [bounds.left().floor(), bounds.top().floor()];
    let max = [bounds.right().ceil(), bounds.bottom().ceil()];

    let mut ink = 0;
    for (x, y, pixel) in image.enumerate_pixels() {
        if pixel[3] == 0 {
            continue;
        }
        ink += 1;
        let inside = (x as f32) >= min[0]
            && (x as f32) < max[0]
            && (y as f32) >= min[1]
            && (y as f32) < max[1];
        assert!(
            inside,
            "{context}: ink at ({x}, {y}) lies outside {min:?}..{max:?}"
        );
    }
    assert!(ink > 0, "{context}: expected visible ink");
}

#[test]
fn test_arrow_bounds_contain_every_painted_pixel() {
    let annotation = Annotation::Arrow {
        start: [40.6, 32.2],
        end: [120.4, 96.7],
        color: [255, 0, 0, 255],
        stroke_width: 6.0,
    };
    let mut doc = ImageDocument::new(RgbaImage::new(180, 140));
    doc.apply(EditCommand::AddAnnotation(annotation.clone()))
        .expect("adding the arrow succeeds");
    let flattened = flatten_document(&doc).expect("flattening succeeds");

    assert_bounds_contain_ink(&flattened, &annotation, "a fractional diagonal arrow");
}

#[test]
fn test_highlight_bounds_contain_its_round_cap() {
    let annotation = Annotation::Highlight {
        points: vec![[40.0, 40.0]],
        color: [255, 0, 0, 128],
        stroke_width: 20.0,
    };
    let mut doc = ImageDocument::new(RgbaImage::new(80, 80));
    doc.apply(EditCommand::AddAnnotation(annotation.clone()))
        .expect("adding the highlight succeeds");
    let flattened = flatten_document(&doc).expect("flattening succeeds");

    assert_bounds_contain_ink(&flattened, &annotation, "a single highlighter cap");
}

#[test]
fn test_text_bounds_contain_a_descender() {
    let annotation = Annotation::Text {
        position: [30.0, 25.0],
        content: "gy".to_string(),
        color: [0, 0, 0, 255],
        font_size: 48.0,
        rotation_radians: 0.0,
    };
    let mut doc = ImageDocument::new(RgbaImage::new(200, 120));
    doc.apply(EditCommand::AddAnnotation(annotation.clone()))
        .expect("adding the text succeeds");
    let flattened = flatten_document(&doc).expect("flattening succeeds");

    assert_bounds_contain_ink(&flattened, &annotation, "text with a descender");
}

#[test]
fn test_annotation_bounds_are_none_for_empty_geometry() {
    let empty_arrow = Annotation::Arrow {
        start: [10.0, 10.0],
        end: [10.0, 10.0],
        color: [255, 0, 0, 255],
        stroke_width: 4.0,
    };
    let empty_highlight = Annotation::Highlight {
        points: Vec::new(),
        color: [255, 0, 0, 128],
        stroke_width: 12.0,
    };
    let empty_text = Annotation::Text {
        position: [10.0, 10.0],
        content: "   ".to_string(),
        color: [0, 0, 0, 255],
        font_size: 24.0,
        rotation_radians: 0.0,
    };

    for (annotation, context) in [
        (empty_arrow, "a zero-length arrow"),
        (empty_highlight, "a highlight without points"),
        (empty_text, "text without glyphs"),
    ] {
        assert!(
            annotation_bounds(&annotation)
                .expect("the bounds compute")
                .is_none(),
            "{context} must not report bounds"
        );
    }
}

#[test]
fn test_text_box_includes_space_advances_and_centres_the_line() {
    let with_space = measure_text_box("A B", 40.0).expect("the bundled font loads");
    let without_space = measure_text_box("AB", 40.0).expect("the bundled font loads");

    assert!(
        with_space.size[0] > without_space.size[0] + 1.0,
        "a space must advance the line: {with_space:?} vs {without_space:?}"
    );
    assert!(with_space.size[1] > 0.0, "the line has a height");
    assert_eq!(
        with_space.centre,
        [with_space.size[0] / 2.0, with_space.size[1] / 2.0],
        "the centre is half of the logical box"
    );
}

#[test]
fn test_flatten_document_renders_a_missing_glyph_as_the_replacement() {
    let font_size = 36.0;
    let missing = flatten_text(Annotation::Text {
        position: [10.0, 10.0],
        content: "a\u{4E2D}b".to_string(),
        color: [0, 0, 0, 255],
        font_size,
        rotation_radians: 0.0,
    });
    let replacement = flatten_text(Annotation::Text {
        position: [10.0, 10.0],
        content: "a?b".to_string(),
        color: [0, 0, 0, 255],
        font_size,
        rotation_radians: 0.0,
    });

    assert_eq!(
        missing, replacement,
        "a missing glyph must export exactly as the replacement character"
    );
    assert!(
        count_dark_pixels(&missing, 0, 0, 400, 400) > 0,
        "the replacement must leave ink"
    );
}

#[test]
fn test_text_box_measures_a_missing_glyph_as_the_replacement() {
    let missing = measure_text_box("a\u{4E2D}b", 40.0).expect("the bundled font loads");
    let replacement = measure_text_box("a?b", 40.0).expect("the bundled font loads");
    let plain = measure_text_box("ab", 40.0).expect("the bundled font loads");

    assert_eq!(
        missing.size, replacement.size,
        "a missing glyph must measure as the replacement character"
    );
    assert!(
        missing.size[0] > plain.size[0] + 1.0,
        "the replacement must be wider than nothing: {missing:?} vs {plain:?}"
    );
}

#[test]
fn test_text_box_advances_a_tab_as_four_spaces() {
    let tab = measure_text_box("a\tb", 40.0).expect("the bundled font loads");
    let spaces = measure_text_box("a    b", 40.0).expect("the bundled font loads");
    let plain = measure_text_box("ab", 40.0).expect("the bundled font loads");

    assert!(
        (tab.size[0] - spaces.size[0]).abs() < 1e-4,
        "a tab must advance as four spaces: {tab:?} vs {spaces:?}"
    );
    assert!(
        tab.size[0] > plain.size[0] + 1.0,
        "the tab must widen the line: {tab:?} vs {plain:?}"
    );
}

#[test]
fn test_text_box_ignores_invisible_code_points() {
    let with_joiner = measure_text_box("a\u{2060}b", 40.0).expect("the bundled font loads");
    let plain = measure_text_box("ab", 40.0).expect("the bundled font loads");

    assert_eq!(
        with_joiner.size, plain.size,
        "an invisible code point must not add width"
    );
}

#[test]
fn test_bundled_face_has_no_glyph_for_the_primary_replacement() {
    let font = FontArc::try_from_slice(EMBEDDED_FONT_BYTES).expect("the embedded font loads");

    assert_eq!(
        font.glyph_id('\u{25FB}').0,
        0,
        "egui must keep falling back to the second replacement character"
    );
}

#[test]
fn test_text_box_advances_a_thin_space_as_the_shorter_of_em_sixth_and_half_a_space() {
    let font = FontArc::try_from_slice(EMBEDDED_FONT_BYTES).expect("the embedded font loads");
    let font_size = 40.0;
    let scaled = font.as_scaled(PxScale::from(font_size));
    let space_advance = scaled.h_advance(font.glyph_id(' '));
    let em_sixth = (scaled.ascent() - scaled.descent() + scaled.line_gap()) / 6.0;
    let half_space = space_advance * 0.5;
    let expected = em_sixth.min(half_space);

    let thin = measure_text_box("\u{2009}", font_size).expect("the bundled font loads");
    let space = measure_text_box(" ", font_size).expect("the bundled font loads");

    assert!(
        (thin.size[0] - expected).abs() < 1e-4,
        "a thin space must take the smaller of em/6 ({em_sixth}) and half a space ({half_space}), got {}",
        thin.size[0]
    );
    assert!(
        thin.size[0] < space.size[0],
        "a thin space must be narrower than a normal space"
    );
}

#[test]
fn test_layout_preserves_character_indices_and_line_ends() {
    let font_size = 40.0;
    let content = "AV\u{4E2D}\t\u{2060}x\r\nlast\n";
    let layout = layout_text(content, font_size).expect("the bundled font loads");
    let font = FontArc::try_from_slice(EMBEDDED_FONT_BYTES).expect("the embedded font loads");
    let scaled = font.as_scaled(PxScale::from(font_size));

    let line_ranges: Vec<_> = layout
        .lines
        .iter()
        .map(|line| (line.start, line.end))
        .collect();
    assert_eq!(
        line_ranges,
        vec![(0, 6), (8, 12), (13, 13)],
        "the separator characters stay out of the lines but count in the indices"
    );
    assert_eq!(
        layout.lines[2].width, 0.0,
        "a trailing empty line keeps a zero width"
    );
    assert_eq!(
        layout
            .glyphs
            .iter()
            .map(|glyph| glyph.char_index)
            .collect::<Vec<_>>(),
        vec![0, 1, 2, 3, 4, 5, 8, 9, 10, 11],
        "every source character that draws gets one placement in source order"
    );

    let kern = scaled.kern(font.glyph_id('A'), font.glyph_id('V'));
    assert!(
        (layout.glyphs[1].x - (scaled.h_advance(font.glyph_id('A')) + kern)).abs() < 1e-4,
        "the second placement starts after the previous advance and its kerning pair"
    );

    assert_eq!(
        layout.glyphs[2].display_char,
        Some(REPLACEMENT_CHARACTER),
        "a missing glyph previews as the replacement character"
    );
    assert_eq!(
        layout.glyphs[2].advance,
        scaled.h_advance(font.glyph_id(REPLACEMENT_CHARACTER)),
        "a missing glyph advances as its replacement"
    );

    let tab_advance = 4.0 * scaled.h_advance(font.glyph_id(' '));
    assert_eq!(
        layout.glyphs[3].display_char,
        Some(' '),
        "a tab keeps a whitespace placement"
    );
    assert!(
        (layout.glyphs[3].advance - tab_advance).abs() < 1e-4,
        "a tab advances as four spaces"
    );
    assert_eq!(
        layout.glyphs[4].display_char, None,
        "a word joiner draws nothing"
    );
    assert_eq!(layout.glyphs[4].advance, 0.0);

    let expected_height = 2.0 * text_line_height(font_size) + font_size;
    assert!(
        (layout.bounds.size[1] - expected_height).abs() < 1e-3,
        "three lines keep two full line steps plus the ascent-to-descent line"
    );
    let widest = layout
        .lines
        .iter()
        .map(|line| line.width)
        .fold(0.0, f32::max);
    assert_eq!(
        layout.bounds.size[0], widest,
        "the widest line sets the box width"
    );
}

#[test]
fn test_measured_box_pivot_matches_rotated_hit_geometry() {
    let content = "Hi\nthere";
    let font_size = 32.0;
    let position = [20.5, 33.25];
    let rotation_radians = 0.6;
    let layout = layout_text(content, font_size).expect("the bundled font loads");
    let measured = measure_text_box(content, font_size).expect("the bundled font loads");
    let pivot = measured.pivot_at(position);
    assert_eq!(
        pivot,
        layout.bounds.pivot_at(position),
        "the measured box and the layout share one pivot"
    );

    let annotation = Annotation::Text {
        position,
        content: content.to_string(),
        color: [0, 0, 0, 255],
        font_size,
        rotation_radians,
    };
    let annotations = [annotation];
    let width = measured.size[0];
    let height = measured.size[1];
    for (local, expected) in [
        ([width / 2.0, height / 2.0], Some(0)),
        ([0.5, height / 2.0], Some(0)),
        ([width - 0.5, height - 0.5], Some(0)),
        ([-1.0, height / 2.0], None),
        ([width + 1.0, height / 2.0], None),
        ([width / 2.0, height + 1.0], None),
    ] {
        let world = rotate_about(
            [position[0] + local[0], position[1] + local[1]],
            pivot,
            rotation_radians,
        );
        assert_eq!(
            hit_test_annotations(&annotations, world, 0.0),
            expected,
            "the rotated point for local {local:?} must hit only inside the box"
        );
    }
}

#[test]
fn test_caret_positions_follow_source_character_boundaries() {
    let empty = layout_text("", 24.0).expect("the bundled font loads");
    assert_eq!(empty.caret_at(0), [0.0, 0.0]);
    assert_eq!(
        empty.nearest_caret([200.0, 50.0]),
        0,
        "an empty label has one caret stop"
    );

    let layout = layout_text("ab\r\ncd\n", 24.0).expect("the bundled font loads");
    let width = layout.lines[0].width;
    let second_line = layout.line_top(1);
    assert_eq!(
        layout.caret_at(2)[0],
        width,
        "the caret before CR sits at the first line end"
    );
    assert_eq!(
        layout.caret_at(3)[0],
        width,
        "the LF maps to the same first line end"
    );
    assert_eq!(
        layout.caret_at(4),
        [0.0, second_line],
        "the boundary after LF starts the next line"
    );
    assert_eq!(
        layout.caret_at(6),
        [layout.lines[1].width, second_line],
        "the caret at the second line end uses its width"
    );
    assert_eq!(
        layout.caret_at(7),
        [0.0, layout.line_top(2)],
        "a trailing newline leaves an empty last line"
    );
    assert_eq!(
        layout.lines[1].end, 6,
        "the second line excludes its separator"
    );
    assert_eq!(
        layout.nearest_caret([layout.lines[1].width, second_line]),
        6,
        "a click at the second line end lands before its newline"
    );
    assert_eq!(
        layout.nearest_caret([0.0, layout.line_top(2)]),
        7,
        "a click on the trailing empty line lands at its only stop"
    );

    let reversed = layout_text("abcd", 24.0).expect("the bundled font loads");
    let first = reversed.caret_at(0)[0];
    let third = reversed.caret_at(3)[0];
    assert_eq!(
        reversed.nearest_caret([first, 0.0]),
        0,
        "the line start is a caret stop"
    );
    assert_eq!(
        reversed.nearest_caret([third, 0.0]),
        3,
        "an internal boundary uses the next glyph's kerned x"
    );
    assert_eq!(
        reversed.nearest_caret([reversed.lines[0].width, 0.0]),
        4,
        "the line end is a caret stop"
    );

    let blank = layout_text("a\n\nb", 24.0).expect("the bundled font loads");
    assert_eq!(
        blank.caret_at(2),
        [0.0, blank.line_top(1)],
        "the blank middle line keeps a caret at its start"
    );
    assert_eq!(
        blank.nearest_caret([0.0, blank.line_top(1)]),
        2,
        "the blank line still answers with its own index"
    );
}

#[test]
fn test_multiline_text_box_covers_every_line_and_hits_them() {
    let font_size = 40.0;
    let content = "H\nHH";
    let text_box = measure_text_box(content, font_size).expect("the bundled font loads");
    let widest = measure_text_box("HH", font_size).expect("the bundled font loads");
    let font = FontArc::try_from_slice(EMBEDDED_FONT_BYTES).expect("the embedded font loads");
    let scaled = font.as_scaled(PxScale::from(font_size));
    let line_height = text_line_height(font_size);
    let one_line = scaled.ascent() - scaled.descent();

    assert_eq!(
        text_box.size[0], widest.size[0],
        "the widest line sets the width"
    );
    assert!(
        (text_box.size[1] - (line_height + one_line)).abs() < 1e-4,
        "the height covers both lines and their gap"
    );

    let position = [10.0, 20.0];
    let annotation = Annotation::Text {
        position,
        content: content.to_string(),
        color: [0, 0, 0, 255],
        font_size,
        rotation_radians: 0.0,
    };
    let annotations = [annotation];
    let first_line = [position[0] + 2.0, position[1] + one_line / 2.0];
    let second_line = [
        position[0] + 2.0,
        position[1] + line_height + one_line / 2.0,
    ];
    assert_eq!(hit_test_annotations(&annotations, first_line, 0.0), Some(0));
    assert_eq!(
        hit_test_annotations(&annotations, second_line, 0.0),
        Some(0),
        "the second line is inside the measured box"
    );
    assert_eq!(
        hit_test_annotations(
            &annotations,
            [position[0] + 2.0, position[1] + text_box.size[1] + 5.0],
            0.0
        ),
        None,
        "a point below the box misses"
    );
}

#[test]
fn test_av_layout_uses_pair_kerning_and_export_matches_it() {
    let font = FontArc::try_from_slice(EMBEDDED_FONT_BYTES).expect("the embedded font loads");
    let font_size = 48.0;
    let scale = PxScale::from(font_size);
    let scaled = font.as_scaled(scale);
    let a = font.glyph_id('A');
    let v = font.glyph_id('V');
    let kern = scaled.kern(a, v);
    let unkerned = scaled.h_advance(a) + scaled.h_advance(v);
    let measured = measure_text_box("AV", font_size).expect("the bundled font loads");

    assert!(
        (measured.size[0] - (unkerned + kern)).abs() < 1e-4,
        "the box must equal the advances plus the font's kerning pairs"
    );

    let position = [10.0, 10.0];
    let baseline = position[1] + scaled.ascent();
    let glyph_bounds = |glyph_id: ab_glyph::GlyphId, x: f32| {
        let glyph = glyph_id.with_scale_and_position(scale, point(x, baseline));
        font.outline_glyph(glyph)
            .expect("the letter has an outline")
            .px_bounds()
    };
    let kerned_right = glyph_bounds(a, position[0]).max.x.max(
        glyph_bounds(v, position[0] + scaled.h_advance(a) + kern)
            .max
            .x,
    );
    let doc = flatten_text(Annotation::Text {
        position,
        content: "AV".to_string(),
        color: [0, 0, 0, 255],
        font_size,
        rotation_radians: 0.0,
    });
    let actual_right = dark_bounds(&doc)[1][0];

    assert!(
        (actual_right - kerned_right).abs() <= 2.0,
        "the export must use the same kerned layout: {actual_right} vs {kerned_right}"
    );
}

fn dark_bounds(image: &RgbaImage) -> [[f32; 2]; 2] {
    let mut min = [f32::INFINITY; 2];
    let mut max = [f32::NEG_INFINITY; 2];
    for (x, y, pixel) in image.enumerate_pixels() {
        if pixel[0] < 96 && pixel[1] < 96 && pixel[2] < 96 {
            min[0] = min[0].min(x as f32);
            min[1] = min[1].min(y as f32);
            max[0] = max[0].max(x as f32);
            max[1] = max[1].max(y as f32);
        }
    }
    [min, max]
}

fn text_label(position: [f32; 2], rotation_radians: f32) -> Annotation {
    Annotation::Text {
        position,
        content: "Rotated label".to_string(),
        color: [0, 0, 0, 255],
        font_size: 36.0,
        rotation_radians,
    }
}

fn flatten_text(annotation: Annotation) -> RgbaImage {
    let mut doc = ImageDocument::new(white_image(400, 400));
    doc.apply(EditCommand::AddAnnotation(annotation))
        .expect("adding text succeeds");
    flatten_document(&doc).expect("flattening succeeds")
}

#[test]
fn test_quarter_turn_text_swaps_ink_bounds_about_measured_centre() {
    let position = [150.0, 180.0];
    let text_box = measure_text_box("Rotated label", 36.0).expect("the bundled font loads");
    let centre = [
        position[0] + text_box.centre[0],
        position[1] + text_box.centre[1],
    ];

    let upright = flatten_text(text_label(position, 0.0));
    let turned = flatten_text(text_label(position, std::f32::consts::FRAC_PI_2));
    let upright_bounds = dark_bounds(&upright);
    let turned_bounds = dark_bounds(&turned);
    let upright_size = [
        upright_bounds[1][0] - upright_bounds[0][0],
        upright_bounds[1][1] - upright_bounds[0][1],
    ];
    let turned_size = [
        turned_bounds[1][0] - turned_bounds[0][0],
        turned_bounds[1][1] - turned_bounds[0][1],
    ];

    assert!(
        (turned_size[0] - upright_size[1]).abs() <= 2.0,
        "a quarter turn swaps the ink width and height: {upright_size:?} vs {turned_size:?}"
    );
    assert!(
        (turned_size[1] - upright_size[0]).abs() <= 2.0,
        "a quarter turn swaps the ink width and height: {upright_size:?} vs {turned_size:?}"
    );

    let upright_centre = [
        (upright_bounds[0][0] + upright_bounds[1][0]) / 2.0,
        (upright_bounds[0][1] + upright_bounds[1][1]) / 2.0,
    ];
    let expected_centre = rotate_about(upright_centre, centre, std::f32::consts::FRAC_PI_2);
    let turned_centre = [
        (turned_bounds[0][0] + turned_bounds[1][0]) / 2.0,
        (turned_bounds[0][1] + turned_bounds[1][1]) / 2.0,
    ];
    for axis in 0..2 {
        assert!(
            (turned_centre[axis] - expected_centre[axis]).abs() <= 2.0,
            "the quarter turn pivots around the measured centre on axis {axis}: \
             {turned_centre:?} vs {expected_centre:?}"
        );
    }
}

#[test]
fn test_rotated_text_hits_only_inside_the_box() {
    let position = [120.0, 140.0];
    let rotation_radians = std::f32::consts::FRAC_PI_4;
    let annotation = text_label(position, rotation_radians);
    let text_box = measure_text_box("Rotated label", 36.0).expect("the bundled font loads");
    let centre = [
        position[0] + text_box.centre[0],
        position[1] + text_box.centre[1],
    ];
    let corners = [
        [0.0, 0.0],
        [text_box.size[0], 0.0],
        [text_box.size[0], text_box.size[1]],
        [0.0, text_box.size[1]],
    ]
    .map(|corner| {
        rotate_about(
            [position[0] + corner[0], position[1] + corner[1]],
            centre,
            rotation_radians,
        )
    });
    let mut min = [f32::INFINITY; 2];
    let mut max = [f32::NEG_INFINITY; 2];
    for corner in corners {
        min[0] = min[0].min(corner[0]);
        min[1] = min[1].min(corner[1]);
        max[0] = max[0].max(corner[0]);
        max[1] = max[1].max(corner[1]);
    }

    let annotations = [annotation];
    assert_eq!(
        hit_test_annotations(&annotations, centre, 0.0),
        Some(0),
        "the measured centre lies inside the rotated box"
    );

    let envelope_corner = [max[0] - 0.5, max[1] - 0.5];
    assert!(
        envelope_corner[0] > centre[0] && envelope_corner[1] > centre[1],
        "the sampled point sits in the axis-aligned envelope"
    );
    assert_eq!(
        hit_test_annotations(&annotations, envelope_corner, 0.0),
        None,
        "the envelope corner is outside the rotated box"
    );
    assert_eq!(
        hit_test_annotations(&annotations, [min[0] - 10.0, min[1] - 10.0], 2.0),
        None,
        "a point outside the envelope misses"
    );
}

#[test]
fn test_encode_image_produces_valid_png_and_jpeg_bytes() {
    let image = gradient_image(32, 24);

    let png = encode_image(&image, ExportFormat::Png).expect("png encoding succeeds");
    assert!(png.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]));
    let decoded_png = image::load_from_memory(&png).expect("png bytes decode");
    assert_eq!(decoded_png.to_rgba8(), image);

    let jpeg =
        encode_image(&image, ExportFormat::Jpeg { quality: 90 }).expect("jpeg encoding succeeds");
    assert!(jpeg.starts_with(&[0xFF, 0xD8]));
    let decoded_jpeg = image::load_from_memory(&jpeg).expect("jpeg bytes decode");
    assert_eq!(decoded_jpeg.to_rgba8().dimensions(), (32, 24));

    let red = RgbaImage::from_pixel(16, 16, Rgba([255, 0, 0, 255]));
    let red_jpeg =
        encode_image(&red, ExportFormat::Jpeg { quality: 90 }).expect("jpeg encoding succeeds");
    let decoded_red = image::load_from_memory(&red_jpeg)
        .expect("jpeg bytes decode")
        .to_rgba8();
    let pixel = decoded_red.get_pixel(8, 8);
    assert!(
        pixel[0] > 200 && pixel[1] < 60 && pixel[2] < 60,
        "jpeg must keep RGB channel order, got {pixel:?}"
    );
}

#[test]
fn test_jpeg_composites_transparency_over_white() {
    let transparent = RgbaImage::from_pixel(24, 24, Rgba([255, 0, 0, 0]));
    let jpeg = encode_image(&transparent, ExportFormat::Jpeg { quality: 100 })
        .expect("jpeg encoding succeeds");
    let decoded = image::load_from_memory(&jpeg)
        .expect("jpeg bytes decode")
        .to_rgba8();
    for pixel in decoded.pixels() {
        assert!(
            pixel[0] > 250 && pixel[1] > 250 && pixel[2] > 250,
            "a transparent pixel must become white, got {pixel:?}"
        );
    }

    let half = RgbaImage::from_pixel(24, 24, Rgba([255, 0, 0, 128]));
    let jpeg =
        encode_image(&half, ExportFormat::Jpeg { quality: 100 }).expect("jpeg encoding succeeds");
    let decoded = image::load_from_memory(&jpeg)
        .expect("jpeg bytes decode")
        .to_rgba8();
    let pixel = decoded.get_pixel(12, 12);
    let expected = [255_i32, 127, 127];
    for channel in 0..3 {
        let difference = i32::from(pixel[channel]) - expected[channel];
        assert!(
            difference.abs() <= 6,
            "a half-transparent red must blend to {expected:?}, got {pixel:?}"
        );
    }
}

#[test]
fn test_png_keeps_exact_rgba_transparency() {
    let mut image = RgbaImage::new(3, 2);
    image.put_pixel(0, 0, Rgba([255, 0, 0, 0]));
    image.put_pixel(1, 0, Rgba([10, 20, 30, 128]));
    image.put_pixel(2, 0, Rgba([1, 2, 3, 255]));
    image.put_pixel(0, 1, Rgba([200, 100, 50, 1]));
    image.put_pixel(1, 1, Rgba([0, 255, 0, 64]));
    image.put_pixel(2, 1, Rgba([9, 8, 7, 200]));

    let png = encode_image(&image, ExportFormat::Png).expect("png encoding succeeds");
    let decoded = image::load_from_memory(&png)
        .expect("png bytes decode")
        .to_rgba8();

    assert_eq!(
        decoded, image,
        "png must keep every channel and alpha value"
    );
}

#[test]
fn test_flatten_document_exports_two_lines_at_the_shared_line_height() {
    let content = "HH\nHH";
    let mut doc = ImageDocument::new(white_image(200, 180));
    doc.apply(EditCommand::AddAnnotation(Annotation::Text {
        position: [20.0, 20.0],
        content: content.to_string(),
        color: [0, 0, 0, 255],
        font_size: 48.0,
        rotation_radians: 0.0,
    }))
    .expect("adding the text succeeds");
    let flattened = flatten_document(&doc).expect("flattening succeeds");

    let mut rows = Vec::new();
    for y in 0..flattened.height() {
        if (0..flattened.width()).any(|x| {
            let pixel = flattened.get_pixel(x, y);
            pixel[0] < 96 && pixel[1] < 96 && pixel[2] < 96
        }) {
            rows.push(y);
        }
    }
    let mut groups: Vec<[u32; 2]> = Vec::new();
    for y in rows {
        match groups.last_mut() {
            Some(group) if group[1] + 1 == y => group[1] = y,
            _ => groups.push([y, y]),
        }
    }

    assert_eq!(
        groups.len(),
        2,
        "two lines must export as two rows: {groups:?}"
    );
    let distance = groups[1][0] as f32 - groups[0][0] as f32;
    let expected = text_line_height(48.0);
    assert!(
        (distance - expected).abs() <= 1.0,
        "the rows sit {distance} px apart, expected {expected}"
    );
}

#[test]
fn test_text_bounds_cover_both_lines() {
    let annotation = Annotation::Text {
        position: [20.0, 20.0],
        content: "gy\nAW".to_string(),
        color: [0, 0, 0, 255],
        font_size: 48.0,
        rotation_radians: 0.0,
    };
    let mut doc = ImageDocument::new(RgbaImage::new(240, 200));
    doc.apply(EditCommand::AddAnnotation(annotation.clone()))
        .expect("adding the text succeeds");
    let flattened = flatten_document(&doc).expect("flattening succeeds");

    assert_bounds_contain_ink(&flattened, &annotation, "two lines of text");
}

fn shape_rect(min: [f32; 2], max: [f32; 2]) -> super::super::document::AnnotationRect {
    super::super::document::AnnotationRect::from_corners(min, max).expect("finite corners")
}

#[test]
fn test_annotation_rect_orders_reversed_corners_componentwise() {
    let rect = shape_rect([10.0, 5.0], [2.0, 1.0]);
    assert_eq!(rect.min, [2.0, 1.0]);
    assert_eq!(rect.max, [10.0, 5.0]);
}

#[test]
fn test_ellipse_contour_samples_a_thin_eccentric_ellipse() {
    let contour = ellipse_contour([50.0, 50.0], [100.0, 1.0]);
    assert!(
        contour.len() >= 16,
        "the contour keeps at least sixteen vertices"
    );
    assert_eq!(contour.len() % 4, 0, "the extrema are sampled");
    for point in &contour {
        let dx = (point[0] - 50.0) / 100.0;
        let dy = (point[1] - 50.0) / 1.0;
        assert!(
            (dx * dx + dy * dy - 1.0).abs() < 0.01,
            "every vertex sits on the ellipse"
        );
    }
    assert!(contour.iter().any(|point| point[0] > 149.0));
    assert!(contour.iter().any(|point| point[1] > 50.9));
}

#[test]
fn test_outline_rectangle_misses_the_centre_and_hits_near_the_stroke() {
    let outline = Annotation::Rectangle {
        rect: shape_rect([2.0, 2.0], [10.0, 10.0]),
        color: [0, 0, 0, 255],
        stroke_width: 2.0,
        filled: false,
    };
    let annotations = [outline];
    assert_eq!(hit_test_annotations(&annotations, [6.0, 6.0], 0.0), None);
    assert_eq!(hit_test_annotations(&annotations, [2.9, 6.0], 0.5), Some(0));
}

#[test]
fn test_filled_rectangle_hits_its_centre() {
    let filled = Annotation::Rectangle {
        rect: shape_rect([2.0, 2.0], [10.0, 10.0]),
        color: [0, 0, 0, 255],
        stroke_width: 2.0,
        filled: true,
    };
    assert_eq!(hit_test_annotations(&[filled], [6.0, 6.0], 0.0), Some(0));
}

#[test]
fn test_filled_ellipse_misses_the_bounding_box_corner() {
    let filled = Annotation::Ellipse {
        rect: shape_rect([2.0, 2.0], [10.0, 10.0]),
        color: [0, 0, 0, 255],
        stroke_width: 2.0,
        filled: true,
    };
    let annotations = [filled];
    assert_eq!(hit_test_annotations(&annotations, [2.2, 2.2], 0.0), None);
    assert_eq!(hit_test_annotations(&annotations, [6.0, 6.0], 0.0), Some(0));
    assert_eq!(
        hit_test_annotations(&annotations, [6.0, 2.0], 0.5),
        Some(0),
        "the outline stays selectable"
    );
}

#[test]
fn test_thin_shape_bounds_cover_the_one_pixel_export_stroke() {
    let shape = Annotation::Rectangle {
        rect: shape_rect([10.0, 10.0], [20.0, 20.0]),
        color: [0, 0, 0, 255],
        stroke_width: 0.4,
        filled: false,
    };
    let bounds = annotation_bounds(&shape)
        .expect("the bounds compute")
        .expect("the shape has bounds");

    assert!(
        (bounds.left() - 9.5).abs() < f32::EPSILON && (bounds.top() - 9.5).abs() < f32::EPSILON,
        "a downscaled stroke keeps the one-pixel export width, got {bounds:?}"
    );
}

#[test]
fn test_blur_and_spotlight_hit_inside_their_rect_only() {
    let blur = Annotation::Blur {
        rect: shape_rect([2.0, 2.0], [8.0, 8.0]),
        strength: 12.0,
    };
    let spotlight = Annotation::Spotlight {
        rect: shape_rect([4.0, 4.0], [12.0, 12.0]),
    };
    assert_eq!(
        hit_test_annotations(std::slice::from_ref(&blur), [5.0, 5.0], 0.0),
        Some(0)
    );
    assert_eq!(hit_test_annotations(&[blur], [9.0, 9.0], 0.0), None);
    assert_eq!(
        hit_test_annotations(std::slice::from_ref(&spotlight), [11.0, 11.0], 0.0),
        Some(0)
    );
    assert_eq!(hit_test_annotations(&[spotlight], [1.0, 1.0], 0.0), None);
}

#[test]
fn test_visible_ink_wins_the_hit_over_a_later_effect() {
    let arrow = Annotation::Arrow {
        start: [2.0, 6.0],
        end: [10.0, 6.0],
        color: [0, 0, 0, 255],
        stroke_width: 4.0,
    };
    let blur = Annotation::Blur {
        rect: shape_rect([0.0, 0.0], [12.0, 12.0]),
        strength: 12.0,
    };
    let annotations = [arrow, blur];

    assert_eq!(
        hit_test_annotations(&annotations, [6.0, 6.0], 2.0),
        Some(0),
        "the arrow drawn above the blur keeps the hit"
    );
    assert_eq!(
        hit_test_annotations(&annotations, [1.0, 1.0], 0.0),
        Some(1),
        "a point in the blur away from the ink still selects the effect"
    );
}

#[test]
fn test_callout_invisible_short_arrow_is_not_picked() {
    let anchor = [60.0, 60.0];
    let text_box = measure_text_box("wide label", 24.0).expect("the label measures");
    let edge = anchor[0] + text_box.size[0] * 0.5;
    let head = [edge + 0.5, anchor[1]];
    let callout = Annotation::Callout {
        anchor,
        head,
        content: "wide label".to_string(),
        color: [0, 0, 0, 255],
        font_size: 24.0,
    };

    assert_eq!(
        hit_test_annotations(std::slice::from_ref(&callout), [edge + 3.5, anchor[1]], 2.0),
        None,
        "a point beyond the text box must not hit an arrow too short to draw"
    );
}

#[test]
fn test_topmost_overlapping_shape_wins_the_hit() {
    let lower = Annotation::Ellipse {
        rect: shape_rect([2.0, 2.0], [12.0, 12.0]),
        color: [0, 0, 0, 255],
        stroke_width: 2.0,
        filled: true,
    };
    let upper = Annotation::Rectangle {
        rect: shape_rect([4.0, 4.0], [14.0, 14.0]),
        color: [0, 0, 0, 255],
        stroke_width: 2.0,
        filled: true,
    };
    assert_eq!(
        hit_test_annotations(&[lower, upper], [7.0, 7.0], 0.0),
        Some(1)
    );
}

#[test]
fn test_off_axis_multiline_callout_hits_text_and_shaft() {
    let anchor = [70.0, 90.0];
    let head = [160.0, 20.0];
    let geometry =
        callout_geometry(anchor, head, "Hello\nwide world", 28.0).expect("the callout lays out");
    let callout = Annotation::Callout {
        anchor,
        head,
        content: "Hello\nwide world".to_string(),
        color: [0, 0, 0, 255],
        font_size: 28.0,
    };
    let annotations = [callout];

    assert_eq!(
        hit_test_annotations(&annotations, anchor, 0.0),
        Some(0),
        "the text box is hit at its centre"
    );
    let shaft = geometry.tail;
    let toward_head = [head[0] - shaft[0], head[1] - shaft[1]];
    let length = (toward_head[0] * toward_head[0] + toward_head[1] * toward_head[1]).sqrt();
    let middle = [
        shaft[0] + toward_head[0] * 0.4,
        shaft[1] + toward_head[1] * 0.4,
    ];
    assert_eq!(
        hit_test_annotations(&annotations, middle, 2.0),
        Some(0),
        "the middle of the shaft is hit"
    );
    let normal = [-toward_head[1] / length, toward_head[0] / length];
    let away = [anchor[0] + normal[0] * 80.0, anchor[1] + normal[1] * 80.0];
    assert_eq!(
        hit_test_annotations(&annotations, away, 1.0),
        None,
        "a point beside the shaft and away from the text misses"
    );
}

#[test]
fn test_callout_bounds_contain_the_drawn_ink() {
    let annotation = Annotation::Callout {
        anchor: [60.0, 70.0],
        head: [150.0, 20.0],
        content: "Hello\nwide world".to_string(),
        color: [0, 0, 0, 255],
        font_size: 28.0,
    };
    let mut doc = ImageDocument::new(white_image(220, 140));
    doc.apply(EditCommand::AddAnnotation(annotation.clone()))
        .expect("adding the callout succeeds");
    let flattened = flatten_document(&doc).expect("flattening succeeds");
    let bounds = annotation_bounds(&annotation)
        .expect("measuring succeeds")
        .expect("the callout has bounds");

    let mut ink = 0;
    for (x, y, pixel) in flattened.enumerate_pixels() {
        if pixel[0] < 200 {
            ink += 1;
            let point = [x as f32 + 0.5, y as f32 + 0.5];
            assert!(
                point[0] >= bounds.left() - 1.0
                    && point[0] <= bounds.right() + 1.0
                    && point[1] >= bounds.top() - 1.0
                    && point[1] <= bounds.bottom() + 1.0,
                "ink at ({x}, {y}) lies outside the callout bounds"
            );
        }
    }
    assert!(ink > 0, "the callout draws ink");
}

#[test]
fn test_flatten_keeps_ink_sharp_above_a_blur_in_either_order() {
    let blur = Annotation::Blur {
        rect: shape_rect([10.0, 10.0], [110.0, 60.0]),
        strength: 20.0,
    };
    let arrow = Annotation::Arrow {
        start: [20.0, 30.0],
        end: [100.0, 30.0],
        color: [229, 57, 53, 255],
        stroke_width: 20.0,
    };

    let mut blur_first = ImageDocument::new(white_image(120, 80));
    blur_first
        .apply(EditCommand::AddAnnotation(blur.clone()))
        .expect("adding the blur succeeds");
    blur_first
        .apply(EditCommand::AddAnnotation(arrow.clone()))
        .expect("adding the arrow succeeds");
    let mut ink_first = ImageDocument::new(white_image(120, 80));
    ink_first
        .apply(EditCommand::AddAnnotation(arrow))
        .expect("adding the arrow succeeds");
    ink_first
        .apply(EditCommand::AddAnnotation(blur))
        .expect("adding the blur succeeds");

    let blur_first = flatten_document(&blur_first).expect("flattening succeeds");
    let ink_first = flatten_document(&ink_first).expect("flattening succeeds");
    assert_eq!(
        blur_first.get_pixel(60, 30).0[..3],
        [229, 57, 53],
        "the arrow ink stays sharp above the blur"
    );
    assert_eq!(
        blur_first.get_pixel(60, 30),
        ink_first.get_pixel(60, 30),
        "the insertion order does not change the result"
    );
}

#[test]
fn test_spotlight_dims_the_export_and_keeps_ink_sharp() {
    let spotlight = Annotation::Spotlight {
        rect: shape_rect([10.0, 10.0], [60.0, 50.0]),
    };
    let text = Annotation::Text {
        position: [70.0, 20.0],
        content: "A".to_string(),
        color: [229, 57, 53, 255],
        font_size: 24.0,
        rotation_radians: 0.0,
    };
    let mut doc = ImageDocument::new(white_image(90, 60));
    doc.apply(EditCommand::AddAnnotation(spotlight))
        .expect("adding the spotlight succeeds");
    doc.apply(EditCommand::AddAnnotation(text))
        .expect("adding the label succeeds");
    let flattened = flatten_document(&doc).expect("flattening succeeds");

    assert_eq!(flattened.get_pixel(20, 20).0, [255, 255, 255, 255]);
    assert_eq!(flattened.get_pixel(80, 10).0, [127, 127, 127, 255]);
    assert!(
        flattened
            .pixels()
            .any(|pixel| pixel[0] > 200 && pixel[1] < 100),
        "the red label stays above the dim"
    );
}

#[test]
fn test_callout_bounds_survive_a_head_inside_the_text() {
    let anchor = [60.0, 60.0];
    let head = [65.0, 60.0];
    let annotation = Annotation::Callout {
        anchor,
        head,
        content: "wide label".to_string(),
        color: [0, 0, 0, 255],
        font_size: 24.0,
    };
    let geometry =
        callout_geometry(anchor, head, "wide label", 24.0).expect("the callout lays out");
    assert!(geometry.arrow.is_none(), "an interior head has no arrow");
    let bounds = annotation_bounds(&annotation)
        .expect("measuring succeeds")
        .expect("the text alone still has bounds");
    assert!(
        anchor[0] >= bounds.left()
            && anchor[0] <= bounds.right()
            && anchor[1] >= bounds.top()
            && anchor[1] <= bounds.bottom(),
        "the text bounds cover the anchor, got {bounds:?}"
    );
}

#[test]
fn test_compose_layers_keeps_layers_thinner_than_a_pixel() {
    let thin = layer(
        RgbaImage::from_pixel(4, 4, Rgba([255, 0, 0, 255])),
        rect([0.4, 0.4], [0.8, 0.8]),
        true,
        "Image 1",
    );
    let composed = compose_layers(&[thin], [2, 2]);
    assert_eq!(
        composed.get_pixel(0, 0)[3],
        255,
        "a layer around the first pixel centre must cover it"
    );
    for (x, y) in [(1, 0), (0, 1), (1, 1)] {
        assert_eq!(
            composed.get_pixel(x, y)[3],
            0,
            "pixel ({x}, {y}) lies outside the thin layer"
        );
    }

    let wider = layer(
        RgbaImage::from_pixel(4, 4, Rgba([255, 0, 0, 255])),
        rect([0.4, 0.4], [1.6, 1.6]),
        true,
        "Image 1",
    );
    let composed = compose_layers(&[wider], [2, 2]);
    for y in 0..2 {
        for x in 0..2 {
            assert_eq!(
                composed.get_pixel(x, y)[3],
                255,
                "the layer covers the centre of pixel ({x}, {y})"
            );
        }
    }
}
