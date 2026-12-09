use crate::document::*;

use crate::document::test_helpers::*;

use image::imageops::{self, FilterType};
use image::{Rgba, RgbaImage};

#[test]
fn test_compute_import_size_accepts_an_image_at_the_limit() {
    assert_eq!(compute_import_size(16384, 16384), ImportSize::Fits);
    assert_eq!(compute_import_size(1920, 1080), ImportSize::Fits);
    assert_eq!(compute_import_size(1, 1), ImportSize::Fits);
}

#[test]
fn test_compute_import_size_keeps_a_thin_image_at_one_pixel() {
    assert_eq!(
        compute_import_size(1, 40000),
        ImportSize::Downscale {
            width: 1,
            height: 16384
        }
    );
    assert_eq!(
        compute_import_size(40000, 1),
        ImportSize::Downscale {
            width: 16384,
            height: 1
        }
    );
}

#[test]
fn test_compute_import_size_rejects_a_zero_side() {
    assert_eq!(compute_import_size(0, 100), ImportSize::Invalid);
    assert_eq!(compute_import_size(100, 0), ImportSize::Invalid);
    assert_eq!(compute_import_size(0, 0), ImportSize::Invalid);
}

#[test]
fn test_compute_import_size_scales_the_longer_side_to_the_limit() {
    assert_eq!(
        compute_import_size(1200, 20000),
        ImportSize::Downscale {
            width: 983,
            height: 16384
        }
    );
    assert_eq!(
        compute_import_size(20000, 1200),
        ImportSize::Downscale {
            width: 16384,
            height: 983
        }
    );
}

#[test]
fn test_compute_locked_resize_preserves_aspect_ratio_and_clamps_bounds() {
    assert_eq!(
        compute_locked_resize(1920, 1080, ResizeAxis::Width, 960),
        (960, 540)
    );
    assert_eq!(
        compute_locked_resize(1920, 1080, ResizeAxis::Height, 540),
        (960, 540)
    );
    assert_eq!(
        compute_locked_resize(1000, 1000, ResizeAxis::Width, 333),
        (333, 333)
    );
    assert_eq!(
        compute_locked_resize(1920, 1080, ResizeAxis::Width, 99_999),
        (16384, 9216)
    );
    assert_eq!(
        compute_locked_resize(1920, 1080, ResizeAxis::Height, 0),
        (2, 1)
    );
    assert_eq!(
        compute_locked_resize(1, 1000, ResizeAxis::Height, 1),
        (1, 1)
    );
}

#[test]
fn test_compute_locked_resize_scales_both_axes_when_the_longer_side_overflows() {
    assert_eq!(
        compute_locked_resize(300, 6000, ResizeAxis::Width, 16384),
        (819, 16384),
        "an extreme aspect ratio must scale down proportionally instead of clamping to 16384x16384"
    );
    assert_eq!(
        compute_locked_resize(6000, 300, ResizeAxis::Height, 16384),
        (16384, 819)
    );
}

#[test]
fn test_effect_edits_report_a_texture_change_and_ink_edits_do_not() {
    let mut doc = ImageDocument::new(test_image(60, 60));
    let ink = doc
        .apply(EditCommand::AddAnnotation(arrow([5.0, 5.0], [20.0, 20.0])))
        .expect("adding the arrow succeeds");
    assert!(!ink.texture_changed, "a plain ink add keeps the texture");

    let blur = doc
        .apply(EditCommand::AddAnnotation(Annotation::Blur {
            rect: rect([2.0, 2.0], [30.0, 30.0]),
            strength: 4.0,
        }))
        .expect("adding the blur succeeds");
    assert!(blur.texture_changed, "a blur changes the texture");
    assert!(!blur.size_changed, "an effect never grows the canvas");

    assert_eq!(doc.undo(), HistoryStep::Effects);
    assert_eq!(doc.undo(), HistoryStep::Annotations);
    assert_eq!(doc.redo(), HistoryStep::Annotations);
    assert_eq!(doc.redo(), HistoryStep::Effects);
}

#[test]
fn test_nonuniform_resize_scales_shape_fields_and_blur_strength() {
    let mut doc = ImageDocument::new(test_image(100, 100));
    doc.apply(EditCommand::AddAnnotation(Annotation::Rectangle {
        rect: rect([20.0, 20.0], [40.0, 60.0]),
        color: [1, 2, 3, 255],
        stroke_width: 4.0,
        filled: true,
    }))
    .expect("adding the rectangle succeeds");
    doc.apply(EditCommand::AddAnnotation(Annotation::Blur {
        rect: rect([10.0, 10.0], [30.0, 30.0]),
        strength: 8.0,
    }))
    .expect("adding the blur succeeds");
    doc.apply(EditCommand::AddAnnotation(Annotation::Callout {
        anchor: [50.0, 50.0],
        head: [80.0, 20.0],
        content: "hi".to_string(),
        color: [4, 5, 6, 255],
        font_size: 12.0,
    }))
    .expect("adding the callout succeeds");

    doc.apply(EditCommand::Resize(ResizeSpec {
        width: 200,
        height: 50,
    }))
    .expect("resizing succeeds");

    match &doc.annotations[0] {
        Annotation::Rectangle {
            rect,
            stroke_width,
            filled,
            ..
        } => {
            assert_eq!(rect.min, [40.0, 10.0]);
            assert_eq!(rect.max, [80.0, 30.0]);
            assert!(
                (*stroke_width - 5.0).abs() < f32::EPSILON,
                "stroke scales by the mean"
            );
            assert!(*filled, "resize preserves the fill");
        }
        other => panic!("expected a rectangle, got {other:?}"),
    }
    match &doc.annotations[1] {
        Annotation::Blur { strength, .. } => {
            assert!(
                (*strength - 8.0).abs() < f32::EPSILON,
                "blur strength scales by the geometric mean"
            );
        }
        other => panic!("expected a blur, got {other:?}"),
    }
    match &doc.annotations[2] {
        Annotation::Callout {
            anchor,
            head,
            font_size,
            ..
        } => {
            assert_eq!(*anchor, [100.0, 25.0]);
            assert_eq!(*head, [160.0, 10.0]);
            assert!((*font_size - 15.0).abs() < f32::EPSILON);
        }
        other => panic!("expected a callout, got {other:?}"),
    }
}

#[test]
fn test_resample_image_keeps_colour_of_translucent_edges() {
    let mut image = RgbaImage::from_pixel(4, 1, Rgba([0, 0, 0, 0]));
    image.put_pixel(0, 0, Rgba([255, 0, 0, 255]));
    image.put_pixel(1, 0, Rgba([255, 0, 0, 255]));

    let resampled = resample_image(&image, 2, 1);

    let covered: Vec<_> = resampled.pixels().filter(|pixel| pixel[3] > 0).collect();
    assert!(
        !covered.is_empty(),
        "the resampled image must keep coverage"
    );
    for pixel in covered {
        assert!(
            pixel[0].abs_diff(255) <= 1 && pixel[1] <= 1 && pixel[2] <= 1,
            "a translucent pixel must stay red, got {pixel:?}"
        );
    }
}

#[test]
fn test_resample_image_keeps_opaque_images_close_to_plain_resize() {
    let original = gradient_image(80, 60);

    let resampled = resample_image(&original, 37, 23);
    let plain = imageops::resize(&original, 37, 23, FilterType::Lanczos3);

    assert!(
        max_channel_difference(&resampled, &plain) <= 1,
        "premultiplied resampling must stay close to a plain resize"
    );
}

#[test]
fn test_resize_rejects_out_of_bounds_dimensions() {
    let mut doc = ImageDocument::new(test_image(10, 10));

    for (width, height) in [(0, 10), (10, 0), (10, 16385), (16385, 10)] {
        let result = doc.apply(EditCommand::Resize(ResizeSpec { width, height }));
        assert!(
            matches!(result, Err(DocumentError::InvalidResizeDimensions { .. })),
            "{width}x{height} must be rejected"
        );
    }

    assert!(!doc.can_undo());
    assert_eq!((doc.width(), doc.height()), (10, 10));
}

#[test]
fn test_resize_resamples_frozen_ink_on_the_document_grid() {
    let mut doc = ImageDocument::new(RgbaImage::from_pixel(100, 80, Rgba([255, 255, 255, 255])));
    doc.apply(EditCommand::AddAnnotation(arrow(
        [10.0, 40.0],
        [70.0, 40.0],
    )))
    .expect("adding the arrow succeeds");
    doc.apply(EditCommand::Crop(CropRect {
        x: 20,
        y: 20,
        width: 40,
        height: 40,
    }))
    .expect("cropping freezes the arrow");
    let before = doc.frozen_ink.clone().expect("the arrow is frozen");

    doc.apply(EditCommand::Resize(ResizeSpec {
        width: 133,
        height: 101,
    }))
    .expect("the fractional resize succeeds");

    assert_eq!(
        doc.frozen_ink.as_deref().expect("the frozen layer stays"),
        &resample_image(&before, 133, 101),
        "the frozen layer must use the screenshot's sampling grid"
    );
}

#[test]
fn test_resize_round_trip_does_not_inflate_blur_strength() {
    let mut doc = ImageDocument::new(test_image(256, 16));
    doc.apply(EditCommand::AddAnnotation(Annotation::Blur {
        rect: rect([0.0, 0.0], [256.0, 16.0]),
        strength: 8.0,
    }))
    .expect("adding the blur succeeds");

    doc.apply(EditCommand::Resize(ResizeSpec {
        width: 16,
        height: 256,
    }))
    .expect("the first resize succeeds");
    doc.apply(EditCommand::Resize(ResizeSpec {
        width: 256,
        height: 16,
    }))
    .expect("the round-trip resize succeeds");

    match &doc.annotations[0] {
        Annotation::Blur { strength, .. } => assert!(
            (*strength - 8.0).abs() < 0.01,
            "a non-uniform round trip must not grow the strength, got {strength}"
        ),
        other => panic!("expected a blur, got {other:?}"),
    }
}

#[test]
fn test_resize_scales_image_and_annotations_proportionally() {
    let original = gradient_image(80, 60);
    let mut doc = ImageDocument::new(original.clone());
    doc.apply(EditCommand::AddAnnotation(arrow(
        [10.0, 10.0],
        [20.0, 20.0],
    )))
    .expect("adding an arrow succeeds");
    doc.apply(EditCommand::AddAnnotation(text([5.0, 5.0])))
        .expect("adding text succeeds");

    doc.apply(EditCommand::Resize(ResizeSpec {
        width: 160,
        height: 120,
    }))
    .expect("a doubling resize is valid");

    assert_eq!((doc.width(), doc.height()), (160, 120));
    assert_eq!(composed(&doc), resample_image(&original, 160, 120));

    match &doc.annotations[0] {
        Annotation::Arrow {
            start,
            end,
            stroke_width,
            ..
        } => {
            assert_eq!(*start, [20.0, 20.0]);
            assert_eq!(*end, [40.0, 40.0]);
            assert_eq!(*stroke_width, 8.0);
        }
        other => panic!("expected an arrow, got {other:?}"),
    }

    match &doc.annotations[1] {
        Annotation::Text {
            position,
            font_size,
            ..
        } => {
            assert_eq!(*position, [10.0, 10.0]);
            assert_eq!(*font_size, 40.0);
        }
        other => panic!("expected text, got {other:?}"),
    }
}

#[test]
fn test_zero_area_and_nonfinite_shapes_are_rejected() {
    let mut doc = ImageDocument::new(test_image(20, 20));
    assert!(matches!(
        doc.apply(EditCommand::AddAnnotation(Annotation::Rectangle {
            rect: rect([5.0, 5.0], [5.0, 9.0]),
            color: [0, 0, 0, 255],
            stroke_width: 2.0,
            filled: false,
        })),
        Err(DocumentError::InvalidAnnotationGeometry)
    ));
    assert!(matches!(
        doc.apply(EditCommand::AddAnnotation(Annotation::Spotlight {
            rect: AnnotationRect {
                min: [f32::NAN, 0.0],
                max: [10.0, 10.0],
            },
        })),
        Err(DocumentError::InvalidAnnotationGeometry)
    ));
}
