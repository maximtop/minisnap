use crate::document::*;

use crate::document::test_helpers::*;

use crate::render::flatten_document;
use image::imageops;
use image::{Rgba, RgbaImage};

#[test]
fn test_growth_pads_each_side_with_exact_size_and_offset() {
    let cases = [
        ("left", vec![[-3.2, 5.0], [5.0, 5.0]], [24, 16], [4, 0]),
        ("right", vec![[5.0, 5.0], [23.2, 5.0]], [24, 16], [0, 0]),
        ("top", vec![[5.0, -3.2], [5.0, 5.0]], [20, 20], [0, 4]),
        ("bottom", vec![[5.0, 5.0], [5.0, 19.2]], [20, 20], [0, 0]),
    ];

    for (side, points, expected_size, expected_offset) in cases {
        let mut doc = ImageDocument::new(test_image(20, 16));
        let edit = doc
            .apply(EditCommand::AddAnnotation(thin_highlight(points)))
            .unwrap_or_else(|err| panic!("growing to the {side} fails: {err}"));

        assert_eq!(
            (doc.width(), doc.height()),
            (expected_size[0], expected_size[1]),
            "the {side} annotation must set the size"
        );
        assert!(edit.size_changed, "the {side} growth changes the size");
        assert_eq!(edit.offset, expected_offset, "the {side} offset is wrong");
    }
}

#[test]
fn test_combined_growth_pads_thirty_by_twenty_four() {
    let original = gradient_image(20, 16);
    let mut doc = ImageDocument::new(original.clone());
    doc.apply(EditCommand::AddAnnotation(arrow([3.0, 3.0], [8.0, 6.0])))
        .expect("adding an interior arrow succeeds");

    let highlight = Annotation::Highlight {
        points: vec![[-2.25, -1.5], [22.25, 17.5]],
        color: [255, 255, 0, 128],
        stroke_width: 4.0,
    };
    let edit = doc
        .apply(EditCommand::AddAnnotation(highlight.clone()))
        .expect("the combined growth succeeds");

    assert_eq!(edit.offset, [5, 4]);
    assert!(edit.size_changed);
    assert_eq!((doc.width(), doc.height()), (30, 24));

    for y in 0..original.height() {
        for x in 0..original.width() {
            assert_eq!(
                composed(&doc).get_pixel(x + 5, y + 4),
                original.get_pixel(x, y),
                "the source pixel ({x}, {y}) must keep its bytes at the offset"
            );
        }
    }
    for (x, y) in [(0, 0), (4, 0), (0, 3)] {
        assert_eq!(
            composed(&doc).get_pixel(x, y).0,
            [0, 0, 0, 0],
            "the padding pixel ({x}, {y}) must be transparent"
        );
    }

    match &doc.annotations[0] {
        Annotation::Arrow { start, end, .. } => {
            assert_eq!(*start, [8.0, 7.0]);
            assert_eq!(*end, [13.0, 10.0]);
        }
        other => panic!("expected the shifted arrow, got {other:?}"),
    }
    match &doc.annotations[1] {
        Annotation::Highlight { points, .. } => {
            assert_eq!(*points, vec![[2.75, 2.5], [27.25, 21.5]]);
        }
        other => panic!("expected the new highlight, got {other:?}"),
    }
}

#[test]
fn test_growth_caps_the_width_and_gives_left_padding_priority() {
    let original = test_image(16380, 2);
    let mut doc = ImageDocument::new(original.clone());

    let edit = doc
        .apply(EditCommand::AddAnnotation(thin_highlight(vec![
            [-10.0, 0.5],
            [20_000.0, 0.5],
        ])))
        .expect("the capped growth succeeds");

    assert_eq!((doc.width(), doc.height()), (MAX_IMAGE_DIM, 2));
    assert!(edit.size_changed);
    assert_eq!(
        edit.offset,
        [4, 0],
        "left padding wins the remaining capacity"
    );
    assert_eq!(composed(&doc).get_pixel(4, 0), original.get_pixel(0, 0));
    assert_eq!(
        composed(&doc).get_pixel(MAX_IMAGE_DIM - 1, 1),
        original.get_pixel(original.width() - 1, 1)
    );
}

#[test]
fn test_growth_caps_the_height_and_gives_top_padding_priority() {
    let original = test_image(2, 16380);
    let mut doc = ImageDocument::new(original.clone());

    let edit = doc
        .apply(EditCommand::AddAnnotation(thin_highlight(vec![
            [0.5, -10.0],
            [0.5, 20_000.0],
        ])))
        .expect("the capped growth succeeds");

    assert_eq!((doc.width(), doc.height()), (2, MAX_IMAGE_DIM));
    assert!(edit.size_changed);
    assert_eq!(
        edit.offset,
        [0, 4],
        "top padding wins the remaining capacity"
    );
    assert_eq!(composed(&doc).get_pixel(0, 4), original.get_pixel(0, 0));
    assert_eq!(
        composed(&doc).get_pixel(1, MAX_IMAGE_DIM - 1),
        original.get_pixel(1, original.height() - 1)
    );
}

#[test]
fn test_annotation_on_an_oversized_base_does_not_underflow_the_cap() {
    let mut doc = ImageDocument::new(test_image(MAX_IMAGE_DIM + 1, 1));

    let edit = doc
        .apply(EditCommand::AddAnnotation(thin_highlight(vec![
            [10.0, 0.5],
            [100.0, 0.5],
        ])))
        .expect("an interior annotation on an oversized base succeeds");

    assert_eq!(edit.offset, [0, 0]);
    assert!(!edit.size_changed);
    assert_eq!((doc.width(), doc.height()), (MAX_IMAGE_DIM + 1, 1));
}

#[test]
fn test_interior_annotation_keeps_the_size_and_records_annotations_only() {
    let mut doc = ImageDocument::new(test_image(20, 16));
    let base_pointer = doc.layers[0].pixels.as_raw().as_ptr();

    let edit = doc
        .apply(EditCommand::AddAnnotation(arrow([5.0, 5.0], [10.0, 8.0])))
        .expect("adding an interior arrow succeeds");

    assert_eq!(edit.offset, [0, 0]);
    assert!(!edit.size_changed);
    assert_eq!((doc.width(), doc.height()), (20, 16));
    assert_eq!(doc.layers[0].pixels.as_raw().as_ptr(), base_pointer);

    assert_eq!(doc.undo(), HistoryStep::Annotations);
    assert!(doc.annotations.is_empty());
    assert_eq!(
        doc.layers[0].pixels.as_raw().as_ptr(),
        base_pointer,
        "undoing an interior annotation must not copy the pixel buffer"
    );
}

#[test]
fn test_growth_for_multiline_text_covers_the_last_line() {
    let mut doc = ImageDocument::new(RgbaImage::from_pixel(120, 80, Rgba([255, 255, 255, 255])));
    let annotation = Annotation::Text {
        position: [10.0, 40.0],
        content: "AA\nBB".to_string(),
        color: [0, 0, 0, 255],
        font_size: 48.0,
        rotation_radians: 0.0,
    };

    let edit = doc
        .apply(EditCommand::AddAnnotation(annotation.clone()))
        .expect("the multi-line text is added");

    assert!(edit.size_changed, "the last line must grow the canvas");
    assert!(doc.height() > 80, "the bottom edge must grow");
    let flattened = flatten_document(&doc).expect("flattening succeeds");
    let last_line = flattened
        .enumerate_pixels()
        .any(|(x, y, pixel)| y >= 80 && x < 120 && pixel[0] < 96 && pixel[1] < 96 && pixel[2] < 96);
    assert!(
        last_line,
        "the exported last line must sit below the original bottom edge"
    );
}

#[test]
fn test_rotated_text_growth_preserves_outer_ink() {
    let width = 200;
    let height = 100;
    let position = [10.0, 10.0];
    let annotation = |position: [f32; 2]| Annotation::Text {
        position,
        content: "HHHHHHHH".to_string(),
        color: [0, 0, 0, 255],
        font_size: 40.0,
        rotation_radians: std::f32::consts::FRAC_PI_2,
    };

    let base = RgbaImage::from_pixel(width, height, Rgba([255, 255, 255, 255]));
    let mut doc = ImageDocument::new(base.clone());
    let edit = doc
        .apply(EditCommand::AddAnnotation(annotation(position)))
        .expect("adding the rotated label succeeds");
    assert!(edit.size_changed, "the rotated label crosses an edge");
    assert!(
        doc.height() > height,
        "the quarter-turned label must grow the crossed top or bottom side"
    );
    assert_eq!(
        doc.width(),
        width,
        "the rotated label stays inside the left and right edges"
    );

    let padding = 200;
    let reference_position = [position[0] + padding as f32, position[1] + padding as f32];
    let mut reference_base = RgbaImage::new(width + 2 * padding, height + 2 * padding);
    imageops::replace(
        &mut reference_base,
        &base,
        i64::from(padding),
        i64::from(padding),
    );
    let mut reference = ImageDocument::new(reference_base);
    reference
        .apply(EditCommand::AddAnnotation(annotation(reference_position)))
        .expect("adding the padded reference label succeeds");
    let reference = flatten_document(&reference).expect("flattening the reference succeeds");
    let expected = imageops::crop_imm(
        &reference,
        padding - edit.offset[0] as u32,
        padding - edit.offset[1] as u32,
        doc.width(),
        doc.height(),
    )
    .to_image();

    let flattened = flatten_document(&doc).expect("flattening the grown image succeeds");
    let difference = max_channel_difference(&flattened, &expected);
    assert_eq!(
        difference, 0,
        "the ink in the grown strip must match the same label on a padded canvas"
    );
}

#[test]
fn test_effect_rect_outside_the_image_leaves_the_size_alone() {
    let mut doc = ImageDocument::new(test_image(40, 40));
    let edit = doc
        .apply(EditCommand::AddAnnotation(Annotation::Blur {
            rect: rect([-50.0, -50.0], [-10.0, -10.0]),
            strength: 3.0,
        }))
        .expect("adding the outside blur succeeds");
    assert!(!edit.size_changed);
    assert_eq!((doc.width(), doc.height()), (40, 40));
    assert_eq!(edit.offset, [0, 0]);
}

#[test]
fn test_growth_pads_the_frozen_ink_layer_with_the_base() {
    let mut doc = ImageDocument::new(RgbaImage::from_pixel(100, 80, Rgba([255, 255, 255, 255])));
    doc.apply(EditCommand::AddAnnotation(arrow(
        [10.0, 40.0],
        [70.0, 20.0],
    )))
    .expect("adding the crossing arrow succeeds");
    doc.apply(EditCommand::Crop(CropRect {
        x: 20,
        y: 20,
        width: 50,
        height: 40,
    }))
    .expect("cropping succeeds");
    let frozen_before = crate::render::compose_document_pixels(
        &composed(&doc),
        doc.frozen_ink.as_deref(),
        &doc.annotations,
    );

    let edit = doc
        .apply(EditCommand::AddAnnotation(Annotation::Highlight {
            points: vec![[-5.0, 10.0], [10.0, 10.0]],
            color: [255, 255, 0, 255],
            stroke_width: 4.0,
        }))
        .expect("the growth succeeds");
    assert_eq!(edit.offset[1], 0);
    assert!(edit.offset[0] > 0, "the strip is added on the left");

    let frozen_after = crate::render::compose_document_pixels(
        &composed(&doc),
        doc.frozen_ink.as_deref(),
        &doc.annotations,
    );
    let difference = max_channel_difference_between_regions(
        &frozen_before,
        &frozen_after,
        edit.offset[0] as u32,
        edit.offset[1] as u32,
    );
    assert!(
        difference <= 1,
        "the frozen ink moves with the padded base, difference {difference}"
    );
    assert_eq!(
        composed(&doc).get_pixel(0, 0).0,
        [0, 0, 0, 0],
        "the new strip is transparent in the base"
    );
}
