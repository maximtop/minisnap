use std::sync::Arc;

use super::*;
use crate::render::flatten_document;
use image::{Rgba, RgbaImage};

fn test_image(width: u32, height: u32) -> RgbaImage {
    RgbaImage::from_pixel(width, height, Rgba([10, 20, 30, 255]))
}

fn arrow(start: [f32; 2], end: [f32; 2]) -> Annotation {
    Annotation::Arrow {
        start,
        end,
        color: [255, 0, 0, 255],
        stroke_width: 4.0,
    }
}

fn highlight(points: Vec<[f32; 2]>) -> Annotation {
    Annotation::Highlight {
        points,
        color: [255, 255, 0, 128],
        stroke_width: 12.0,
    }
}

fn text(position: [f32; 2]) -> Annotation {
    Annotation::Text {
        position,
        content: "note".to_string(),
        color: [0, 0, 0, 255],
        font_size: 20.0,
        rotation_radians: 0.0,
    }
}

fn gradient_image(width: u32, height: u32) -> RgbaImage {
    RgbaImage::from_fn(width, height, |x, y| {
        Rgba([
            (x * 17 % 256) as u8,
            (y * 29 % 256) as u8,
            ((x + y) * 7 % 256) as u8,
            255,
        ])
    })
}

/// Largest per-channel difference between two same-sized images.
fn max_channel_difference(left: &RgbaImage, right: &RgbaImage) -> u32 {
    assert_eq!(
        left.dimensions(),
        right.dimensions(),
        "the compared images must have the same size"
    );
    left.pixels()
        .zip(right.pixels())
        .flat_map(|(a, b)| (0..4).map(move |i| u32::from(a[i].abs_diff(b[i]))))
        .max()
        .unwrap_or(0)
}

/// Compose the visible layers the way export and the canvas do.
fn composed(doc: &ImageDocument) -> RgbaImage {
    crate::render::compose_layers(&doc.layers, doc.canvas_size)
}

#[test]
fn test_add_annotation_undo_redo_restores_state() {
    let mut doc = ImageDocument::new(test_image(20, 16));
    let annotation = arrow([4.0, 4.0], [12.0, 8.0]);

    doc.apply(EditCommand::AddAnnotation(annotation.clone()))
        .expect("adding an annotation succeeds");

    assert_eq!(doc.annotations.len(), 1);
    assert!(doc.can_undo());

    assert_eq!(doc.undo(), HistoryStep::Annotations);
    assert!(doc.annotations.is_empty());
    assert!(!doc.can_undo());
    assert!(doc.can_redo());

    assert_eq!(doc.redo(), HistoryStep::Annotations);
    assert_eq!(doc.annotations, vec![annotation]);
    assert!(doc.can_undo());
    assert!(!doc.can_redo());
}

#[test]
fn test_without_history_keeps_pixels_ink_and_editable_annotations() {
    let mut document = ImageDocument::new(gradient_image(100, 80));
    document
        .apply(EditCommand::AddAnnotation(arrow(
            [10.0, 40.0],
            [70.0, 40.0],
        )))
        .expect("the crossing arrow is added");
    document
        .apply(EditCommand::Crop(CropRect {
            x: 20,
            y: 20,
            width: 40,
            height: 40,
        }))
        .expect("the crop freezes the crossing arrow");
    let annotation = arrow([8.0, 8.0], [24.0, 20.0]);
    document
        .apply(EditCommand::AddAnnotation(annotation.clone()))
        .expect("the arrow inside the crop is added");
    document
        .apply(EditCommand::RemoveAnnotation { index: 0 })
        .expect("the inside arrow is removed");
    assert_eq!(document.undo(), HistoryStep::Annotations);
    assert!(document.can_undo());
    assert!(document.can_redo());
    let pixels = composed(&document);
    let ink = document.frozen_ink.clone().expect("the crop froze ink");

    let mut reopened = document.without_history();

    assert_eq!(composed(&reopened), pixels);
    assert_eq!(reopened.frozen_ink, Some(ink));
    assert_eq!(reopened.annotations, vec![annotation.clone()]);
    assert!(!reopened.can_undo());
    assert!(!reopened.can_redo());

    let edited = arrow([8.0, 8.0], [25.0, 25.0]);
    reopened
        .apply(EditCommand::UpdateAnnotation {
            index: 0,
            annotation: edited.clone(),
        })
        .expect("the reopened arrow is editable");
    assert_eq!(reopened.annotations, vec![edited]);
    assert_eq!(reopened.undo(), HistoryStep::Annotations);
    assert_eq!(reopened.annotations, vec![annotation]);
    assert!(!reopened.can_undo());
}

#[test]
fn test_crop_clamps_to_image_edges_and_shifts_annotations() {
    let mut doc = ImageDocument::new(test_image(80, 60));
    doc.apply(EditCommand::AddAnnotation(arrow(
        [20.0, 10.0],
        [35.0, 20.0],
    )))
    .expect("adding an arrow succeeds");
    doc.apply(EditCommand::AddAnnotation(highlight(vec![
        [30.0, 15.0],
        [50.0, 30.0],
    ])))
    .expect("adding a highlight succeeds");
    doc.apply(EditCommand::AddAnnotation(text([10.0, 30.0])))
        .expect("adding text succeeds");

    doc.apply(EditCommand::Crop(CropRect {
        x: 5,
        y: 5,
        width: 999,
        height: 999,
    }))
    .expect("an oversized crop clamps to the image edges");

    assert_eq!(doc.width(), 75);
    assert_eq!(doc.height(), 55);

    match &doc.annotations[0] {
        Annotation::Arrow { start, end, .. } => {
            assert_eq!(*start, [15.0, 5.0]);
            assert_eq!(*end, [30.0, 15.0]);
        }
        other => panic!("expected an arrow, got {other:?}"),
    }

    match &doc.annotations[1] {
        Annotation::Highlight { points, .. } => {
            assert_eq!(*points, vec![[25.0, 10.0], [45.0, 25.0]]);
        }
        other => panic!("expected a highlight, got {other:?}"),
    }

    match &doc.annotations[2] {
        Annotation::Text { position, .. } => {
            assert_eq!(*position, [5.0, 25.0]);
        }
        other => panic!("expected text, got {other:?}"),
    }
}

#[test]
fn test_crop_rejects_zero_area_without_recording_undo() {
    let mut doc = ImageDocument::new(test_image(10, 8));

    let zero_width = doc.apply(EditCommand::Crop(CropRect {
        x: 0,
        y: 0,
        width: 0,
        height: 4,
    }));
    assert!(matches!(zero_width, Err(DocumentError::InvalidCrop)));

    let zero_height = doc.apply(EditCommand::Crop(CropRect {
        x: 0,
        y: 0,
        width: 4,
        height: 0,
    }));
    assert!(matches!(zero_height, Err(DocumentError::InvalidCrop)));

    let outside_origin = doc.apply(EditCommand::Crop(CropRect {
        x: 10,
        y: 0,
        width: 4,
        height: 4,
    }));
    assert!(matches!(outside_origin, Err(DocumentError::InvalidCrop)));

    let outside_origin_y = doc.apply(EditCommand::Crop(CropRect {
        x: 0,
        y: 8,
        width: 4,
        height: 4,
    }));
    assert!(matches!(outside_origin_y, Err(DocumentError::InvalidCrop)));

    assert!(!doc.can_undo());
    assert_eq!((doc.width(), doc.height()), (10, 8));
}

#[test]
fn test_crop_allows_minimum_one_by_one_region() {
    let mut doc = ImageDocument::new(test_image(10, 8));

    doc.apply(EditCommand::Crop(CropRect {
        x: 9,
        y: 7,
        width: 1,
        height: 1,
    }))
    .expect("a single pixel crop is valid");

    assert_eq!((doc.width(), doc.height()), (1, 1));
    assert!(doc.can_undo());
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
fn test_compute_import_size_accepts_an_image_at_the_limit() {
    assert_eq!(compute_import_size(16384, 16384), ImportSize::Fits);
    assert_eq!(compute_import_size(1920, 1080), ImportSize::Fits);
    assert_eq!(compute_import_size(1, 1), ImportSize::Fits);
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
fn test_annotation_undo_redo_keeps_the_base_image_allocation() {
    let mut doc = ImageDocument::new(test_image(16, 12));
    let base_pointer = doc.layers[0].pixels.as_raw().as_ptr();

    doc.apply(EditCommand::AddAnnotation(arrow([4.0, 6.0], [11.0, 6.0])))
        .expect("adding an annotation succeeds");
    assert_eq!(doc.layers[0].pixels.as_raw().as_ptr(), base_pointer);

    assert_eq!(doc.undo(), HistoryStep::Annotations);
    assert!(doc.annotations.is_empty());
    assert_eq!(
        doc.layers[0].pixels.as_raw().as_ptr(),
        base_pointer,
        "undoing an annotation must not copy the pixel buffer"
    );

    assert_eq!(doc.redo(), HistoryStep::Annotations);
    assert_eq!(doc.annotations.len(), 1);
    assert_eq!(
        doc.layers[0].pixels.as_raw().as_ptr(),
        base_pointer,
        "redoing an annotation must not copy the pixel buffer"
    );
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
fn test_undo_and_redo_across_annotation_crop_resize_and_growth() {
    let mut doc = ImageDocument::new(test_image(20, 10));
    let annotation = arrow([6.0, 3.0], [10.0, 5.0]);

    doc.apply(EditCommand::AddAnnotation(annotation.clone()))
        .expect("adding an annotation succeeds");
    doc.apply(EditCommand::Crop(CropRect {
        x: 2,
        y: 0,
        width: 10,
        height: 8,
    }))
    .expect("cropping succeeds");
    doc.apply(EditCommand::Resize(ResizeSpec {
        width: 20,
        height: 12,
    }))
    .expect("resizing succeeds");
    doc.apply(EditCommand::AddAnnotation(thin_highlight(vec![
        [-3.0, 3.0],
        [5.0, 5.0],
    ])))
    .expect("the growing annotation succeeds");

    assert_eq!((doc.width(), doc.height()), (24, 12));

    assert_eq!(doc.undo(), HistoryStep::Shifted { offset: [-4, 0] });
    assert_eq!((doc.width(), doc.height()), (20, 12));

    assert_eq!(doc.undo(), HistoryStep::Stationary);
    assert_eq!((doc.width(), doc.height()), (10, 8));

    assert_eq!(doc.undo(), HistoryStep::Stationary);
    assert_eq!((doc.width(), doc.height()), (20, 10));

    assert_eq!(doc.undo(), HistoryStep::Annotations);
    assert!(doc.annotations.is_empty());
    assert!(!doc.can_undo());

    assert_eq!(doc.redo(), HistoryStep::Annotations);
    assert_eq!(doc.annotations, vec![annotation]);

    assert_eq!(doc.redo(), HistoryStep::Stationary);
    assert_eq!((doc.width(), doc.height()), (10, 8));

    assert_eq!(doc.redo(), HistoryStep::Stationary);
    assert_eq!((doc.width(), doc.height()), (20, 12));

    assert_eq!(doc.redo(), HistoryStep::Shifted { offset: [4, 0] });
    assert_eq!((doc.width(), doc.height()), (24, 12));
    assert_eq!(doc.annotations.len(), 2);
    assert!(!doc.can_redo());
}

#[test]
fn test_update_annotation_round_trips() {
    let mut doc = ImageDocument::new(test_image(80, 60));
    let original = composed(&doc);
    let first = arrow([5.0, 5.0], [15.0, 10.0]);
    let second = highlight(vec![[10.0, 8.0], [20.0, 15.0]]);
    let third = text([5.0, 25.0]);
    for annotation in [first.clone(), second.clone(), third.clone()] {
        doc.apply(EditCommand::AddAnnotation(annotation))
            .expect("the annotation is added");
    }

    let replacement = arrow([20.0, 5.0], [35.0, 20.0]);
    doc.apply(EditCommand::UpdateAnnotation {
        index: 1,
        annotation: replacement.clone(),
    })
    .expect("the update succeeds");

    assert_eq!(
        doc.annotations,
        vec![first.clone(), replacement.clone(), third.clone()]
    );
    assert_eq!(
        composed(&doc),
        original,
        "an annotation edit keeps the pixels"
    );
    assert!(doc.can_undo());
    assert!(!doc.can_redo());

    assert_eq!(doc.undo(), HistoryStep::Annotations);
    assert_eq!(
        doc.annotations,
        vec![first.clone(), second.clone(), third.clone()]
    );
    assert_eq!(composed(&doc), original);

    assert_eq!(doc.redo(), HistoryStep::Annotations);
    assert_eq!(doc.annotations, vec![first, replacement, third]);
    assert_eq!(composed(&doc), original);
}

#[test]
fn test_remove_annotation_round_trips() {
    let mut doc = ImageDocument::new(test_image(80, 60));
    let original = composed(&doc);
    let first = arrow([5.0, 5.0], [15.0, 10.0]);
    let second = highlight(vec![[10.0, 8.0], [20.0, 15.0]]);
    let third = text([5.0, 25.0]);
    for annotation in [first.clone(), second.clone(), third.clone()] {
        doc.apply(EditCommand::AddAnnotation(annotation))
            .expect("the annotation is added");
    }

    doc.apply(EditCommand::RemoveAnnotation { index: 1 })
        .expect("the removal succeeds");

    assert_eq!(doc.annotations, vec![first.clone(), third.clone()]);
    assert_eq!(composed(&doc), original, "a removal keeps the pixels");
    assert!(doc.can_undo());
    assert!(!doc.can_redo());

    assert_eq!(doc.undo(), HistoryStep::Annotations);
    assert_eq!(doc.annotations, vec![first.clone(), second, third.clone()]);
    assert_eq!(composed(&doc), original);

    assert_eq!(doc.redo(), HistoryStep::Annotations);
    assert_eq!(doc.annotations, vec![first, third]);
    assert_eq!(composed(&doc), original);
}

#[test]
fn test_bad_annotation_index_preserves_history() {
    let mut doc = ImageDocument::new(test_image(80, 60));
    let first = arrow([5.0, 5.0], [10.0, 10.0]);
    let second = arrow([20.0, 20.0], [25.0, 25.0]);
    doc.apply(EditCommand::AddAnnotation(first.clone()))
        .expect("the first annotation is added");
    doc.apply(EditCommand::AddAnnotation(second.clone()))
        .expect("the second annotation is added");
    assert_eq!(doc.undo(), HistoryStep::Annotations, "seed the redo stack");
    assert!(doc.can_undo());
    assert!(doc.can_redo());

    let bad_index = 99;
    let update = doc.apply(EditCommand::UpdateAnnotation {
        index: bad_index,
        annotation: first.clone(),
    });
    assert!(matches!(
        update,
        Err(DocumentError::InvalidAnnotationIndex { index }) if index == bad_index
    ));

    let removal = doc.apply(EditCommand::RemoveAnnotation { index: bad_index });
    assert!(matches!(
        removal,
        Err(DocumentError::InvalidAnnotationIndex { index }) if index == bad_index
    ));

    assert_eq!(doc.annotations, vec![first.clone()]);
    assert!(doc.can_undo(), "the failed edits leave the undo stack");
    assert!(doc.can_redo(), "the failed edits leave the redo stack");

    assert_eq!(doc.undo(), HistoryStep::Annotations);
    assert!(doc.annotations.is_empty());
    assert_eq!(doc.redo(), HistoryStep::Annotations);
    assert_eq!(doc.annotations, vec![first.clone()]);
    assert_eq!(doc.redo(), HistoryStep::Annotations);
    assert_eq!(doc.annotations, vec![first, second]);
}

#[test]
fn test_new_edit_clears_redo_stack() {
    let mut doc = ImageDocument::new(test_image(8, 8));
    doc.apply(EditCommand::AddAnnotation(arrow([0.0, 0.0], [4.0, 4.0])))
        .expect("adding an annotation succeeds");
    assert_eq!(doc.undo(), HistoryStep::Shifted { offset: [-3, -3] });
    assert!(doc.can_redo());

    doc.apply(EditCommand::AddAnnotation(text([1.0, 1.0])))
        .expect("a new edit succeeds");

    assert!(!doc.can_redo());
    assert_eq!(doc.redo(), HistoryStep::Empty);
}

fn thin_highlight(points: Vec<[f32; 2]>) -> Annotation {
    Annotation::Highlight {
        points,
        color: [255, 255, 0, 255],
        stroke_width: 1.0,
    }
}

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
fn test_growth_undo_and_redo_restore_the_whole_document() {
    let original = gradient_image(20, 16);
    let mut doc = ImageDocument::new(original.clone());
    doc.apply(EditCommand::AddAnnotation(arrow([3.0, 3.0], [8.0, 6.0])))
        .expect("adding an interior arrow succeeds");
    let original_annotations = doc.annotations.clone();

    doc.apply(EditCommand::AddAnnotation(Annotation::Highlight {
        points: vec![[-2.25, -1.5], [22.25, 17.5]],
        color: [255, 255, 0, 128],
        stroke_width: 4.0,
    }))
    .expect("the combined growth succeeds");
    let grown_pixels = composed(&doc);
    let grown_annotations = doc.annotations.clone();
    assert!(
        matches!(doc.undo_stack.last(), Some(UndoSnapshot::Structural { .. })),
        "a growth snapshot must not hold a pixel buffer"
    );

    assert_eq!(doc.undo(), HistoryStep::Shifted { offset: [-5, -4] });
    assert_eq!((doc.width(), doc.height()), (20, 16));
    assert_eq!(composed(&doc), original);
    assert_eq!(doc.annotations, original_annotations);

    assert_eq!(doc.redo(), HistoryStep::Shifted { offset: [5, 4] });
    assert_eq!((doc.width(), doc.height()), (30, 24));
    assert_eq!(composed(&doc), grown_pixels);
    assert_eq!(doc.annotations, grown_annotations);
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
fn test_crop_bakes_an_arrow_that_crosses_the_edge() {
    let mut doc = ImageDocument::new(RgbaImage::new(100, 80));
    let crossing = arrow([10.0, 40.0], [90.0, 40.0]);

    doc.apply(EditCommand::AddAnnotation(crossing))
        .expect("adding the crossing arrow succeeds");
    let flattened = flatten_document(&doc).expect("flattening succeeds");
    let crop = CropRect {
        x: 20,
        y: 10,
        width: 50,
        height: 60,
    };
    let expected = imageops::crop_imm(&flattened, 20, 10, 50, 60).to_image();

    doc.apply(EditCommand::Crop(crop))
        .expect("cropping succeeds");

    assert_eq!((doc.width(), doc.height()), (50, 60));
    assert!(
        doc.annotations.is_empty(),
        "an annotation crossing the crop edge must be baked, not kept"
    );
    let max_diff = max_channel_difference(
        &flatten_document(&doc).expect("flattening the cropped document succeeds"),
        &expected,
    );
    assert!(
        max_diff <= 24,
        "the baked pixels must match the exported image cropped at the same origin, max channel difference {max_diff}"
    );

    doc.apply(EditCommand::AddAnnotation(thin_highlight(vec![
        [40.0, 5.0],
        [60.0, 5.0],
    ])))
    .expect("the later growth succeeds");

    assert_eq!(doc.width(), 61);
    assert_eq!(doc.annotations.len(), 1);
    assert_eq!(
        flatten_document(&doc)
            .expect("flattening the grown document succeeds")
            .get_pixel(55, 30)
            .0,
        [0, 0, 0, 0],
        "the part cut by Crop must not come back on the new strip"
    );
}

#[test]
fn test_crop_bakes_a_missing_text_glyph_as_the_replacement() {
    let base = RgbaImage::from_pixel(160, 80, Rgba([255, 255, 255, 255]));
    let position = [30.0, 20.0];
    let label = |content: &str| Annotation::Text {
        position,
        content: content.to_string(),
        color: [0, 0, 0, 255],
        font_size: 40.0,
        rotation_radians: 0.0,
    };

    let mut probe = ImageDocument::new(base.clone());
    probe
        .apply(EditCommand::AddAnnotation(label("?")))
        .expect("adding the replacement probe succeeds");
    let probe_flat = flatten_document(&probe).expect("flattening the probe succeeds");
    let (mut min_x, mut max_x) = (u32::MAX, 0);
    for (x, _y, pixel) in probe_flat.enumerate_pixels() {
        if pixel[0] < 96 && pixel[1] < 96 && pixel[2] < 96 {
            min_x = min_x.min(x);
            max_x = max_x.max(x);
        }
    }
    assert!(min_x < max_x, "the replacement glyph must have ink");
    let crop = CropRect {
        x: (min_x + max_x) / 2,
        y: 10,
        width: 100,
        height: 60,
    };
    assert!(
        crop.x + crop.width <= base.width(),
        "the crop must stay inside the image"
    );

    let mut doc = ImageDocument::new(base.clone());
    doc.apply(EditCommand::AddAnnotation(label("\u{4E2D}crop")))
        .expect("adding the crossing label succeeds");
    let mut replacement = ImageDocument::new(base);
    replacement
        .apply(EditCommand::AddAnnotation(label("?crop")))
        .expect("adding the replacement label succeeds");
    let expected = imageops::crop_imm(
        &flatten_document(&replacement).expect("flattening the replacement succeeds"),
        crop.x,
        crop.y,
        crop.width,
        crop.height,
    )
    .to_image();

    doc.apply(EditCommand::Crop(crop))
        .expect("cropping succeeds");

    assert!(
        doc.annotations.is_empty(),
        "a label crossing the crop edge must be baked, not kept"
    );
    let max_diff = max_channel_difference(
        &flatten_document(&doc).expect("flattening the cropped document succeeds"),
        &expected,
    );
    assert!(
        max_diff <= 24,
        "the baked missing glyph must match the replacement, max channel difference {max_diff}"
    );

    let kept_width = max_x - crop.x + 1;
    let flattened = flatten_document(&doc).expect("flattening the cropped document succeeds");
    let mut kept_ink = 0;
    for y in 0..crop.height {
        for x in 0..kept_width {
            let pixel = flattened.get_pixel(x, y);
            if pixel[0] < 96 && pixel[1] < 96 && pixel[2] < 96 {
                kept_ink += 1;
            }
        }
    }
    assert!(
        kept_ink > 0,
        "the retained part of the replacement, right of the crop edge, must survive"
    );
}

#[test]
fn test_crop_keeps_inside_annotations_and_drops_outside_ones() {
    let mut doc = ImageDocument::new(RgbaImage::new(100, 80));
    let inside = arrow([20.0, 20.0], [35.0, 30.0]);
    let outside = arrow([70.0, 60.0], [90.0, 70.0]);

    doc.apply(EditCommand::AddAnnotation(inside.clone()))
        .expect("adding the inside arrow succeeds");
    doc.apply(EditCommand::AddAnnotation(outside))
        .expect("adding the outside arrow succeeds");
    doc.apply(EditCommand::Crop(CropRect {
        x: 0,
        y: 0,
        width: 50,
        height: 50,
    }))
    .expect("cropping succeeds");

    assert_eq!(
        doc.annotations,
        vec![inside],
        "inside annotations stay vectors and outside ones disappear"
    );
}

#[test]
fn test_crop_undo_restores_vectors_and_original_pixels() {
    let original = gradient_image(100, 80);
    let mut doc = ImageDocument::new(original.clone());
    let crossing = arrow([10.0, 40.0], [90.0, 40.0]);

    doc.apply(EditCommand::AddAnnotation(crossing.clone()))
        .expect("adding the crossing arrow succeeds");
    doc.apply(EditCommand::Crop(CropRect {
        x: 0,
        y: 0,
        width: 50,
        height: 80,
    }))
    .expect("cropping succeeds");
    let cropped_pixels = composed(&doc);

    assert_eq!(doc.undo(), HistoryStep::Stationary);
    assert_eq!(composed(&doc), original);
    assert_eq!(doc.annotations, vec![crossing]);

    assert_eq!(doc.redo(), HistoryStep::Stationary);
    assert_eq!(composed(&doc), cropped_pixels);
    assert!(doc.annotations.is_empty());
}

#[test]
fn test_growth_then_crop_undo_twice_restores_both_states() {
    let original = gradient_image(20, 16);
    let mut doc = ImageDocument::new(original.clone());

    doc.apply(EditCommand::AddAnnotation(Annotation::Highlight {
        points: vec![[-2.25, -1.5], [22.25, 17.5]],
        color: [255, 255, 0, 128],
        stroke_width: 4.0,
    }))
    .expect("the growth succeeds");
    let grown_pixels = composed(&doc);
    let grown_annotations = doc.annotations.clone();

    doc.apply(EditCommand::Crop(CropRect {
        x: 5,
        y: 4,
        width: 20,
        height: 16,
    }))
    .expect("the crop succeeds");
    assert!(
        doc.annotations.is_empty(),
        "the crossing highlight is baked"
    );

    assert_eq!(doc.undo(), HistoryStep::Stationary);
    assert_eq!((doc.width(), doc.height()), (30, 24));
    assert_eq!(composed(&doc), grown_pixels);
    assert_eq!(doc.annotations, grown_annotations);

    assert_eq!(doc.undo(), HistoryStep::Shifted { offset: [-5, -4] });
    assert_eq!((doc.width(), doc.height()), (20, 16));
    assert_eq!(composed(&doc), original);
    assert!(doc.annotations.is_empty());

    assert_eq!(doc.redo(), HistoryStep::Shifted { offset: [5, 4] });
    assert_eq!(composed(&doc), grown_pixels);
    assert_eq!(doc.annotations, grown_annotations);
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
fn test_crop_crossing_rotated_text_matches_flatten_then_crop() {
    let mut doc = ImageDocument::new(RgbaImage::from_pixel(400, 300, Rgba([255, 255, 255, 255])));
    doc.apply(EditCommand::AddAnnotation(Annotation::Text {
        position: [20.0, 100.0],
        content: "HHHHHHHH".to_string(),
        color: [0, 0, 0, 255],
        font_size: 40.0,
        rotation_radians: std::f32::consts::FRAC_PI_2,
    }))
    .expect("adding the rotated label succeeds");
    let flattened = flatten_document(&doc).expect("flattening succeeds");
    let crop = CropRect {
        x: 0,
        y: 35,
        width: 360,
        height: 50,
    };
    let expected =
        imageops::crop_imm(&flattened, crop.x, crop.y, crop.width, crop.height).to_image();
    let ink = expected
        .pixels()
        .filter(|pixel| pixel[0] < 96 && pixel[1] < 96 && pixel[2] < 96)
        .count();
    assert!(
        ink > 0,
        "the reference crop must contain the rotated ink that crosses the edge"
    );

    doc.apply(EditCommand::Crop(crop))
        .expect("cropping succeeds");

    assert!(
        doc.annotations.is_empty(),
        "a rotated label crossing the crop edge must be baked, not kept"
    );
    assert_eq!(
        flatten_document(&doc).expect("flattening the cropped document succeeds"),
        expected,
        "the crop must keep exactly the pixels the flattened image had there"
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
fn test_crop_bakes_annotations_in_z_order() {
    let mut doc = ImageDocument::new(RgbaImage::new(100, 80));
    doc.apply(EditCommand::AddAnnotation(arrow(
        [20.0, 30.0],
        [50.0, 30.0],
    )))
    .expect("adding the arrow succeeds");
    doc.apply(EditCommand::AddAnnotation(Annotation::Highlight {
        points: vec![[30.0, 30.0], [70.0, 30.0]],
        color: [253, 216, 53, 255],
        stroke_width: 12.0,
    }))
    .expect("adding the crossing highlight succeeds");

    doc.apply(EditCommand::Crop(CropRect {
        x: 10,
        y: 10,
        width: 50,
        height: 40,
    }))
    .expect("cropping succeeds");

    assert!(
        doc.annotations.is_empty(),
        "everything up to the crossing highlight is baked"
    );
    let pixel = flatten_document(&doc)
        .expect("flattening the cropped document succeeds")
        .get_pixel(30, 20)
        .0;
    assert!(
        pixel[0] > 200 && pixel[1] > 60 && pixel[2] < 40,
        "the later highlight must stay above the earlier arrow, got {pixel:?}"
    );
}

#[test]
fn test_crop_and_resize_preserve_text_rotation() {
    let mut doc = ImageDocument::new(test_image(100, 100));
    doc.apply(EditCommand::AddAnnotation(Annotation::Text {
        position: [20.0, 20.0],
        content: "turn".to_string(),
        color: [10, 20, 30, 255],
        font_size: 20.0,
        rotation_radians: 0.7,
    }))
    .expect("adding rotated text succeeds");

    doc.apply(EditCommand::Crop(CropRect {
        x: 10,
        y: 10,
        width: 80,
        height: 80,
    }))
    .expect("cropping succeeds");
    match &doc.annotations[0] {
        Annotation::Text {
            position,
            rotation_radians,
            ..
        } => {
            assert_eq!(*position, [10.0, 10.0]);
            assert_eq!(*rotation_radians, 0.7, "crop keeps the rotation");
        }
        other => panic!("expected text, got {other:?}"),
    }

    doc.apply(EditCommand::Resize(ResizeSpec {
        width: 160,
        height: 160,
    }))
    .expect("resizing succeeds");
    match &doc.annotations[0] {
        Annotation::Text {
            position,
            font_size,
            rotation_radians,
            ..
        } => {
            assert_eq!(*position, [20.0, 20.0]);
            assert_eq!(*font_size, 40.0);
            assert_eq!(*rotation_radians, 0.7, "resize keeps the rotation");
        }
        other => panic!("expected text, got {other:?}"),
    }
}

#[test]
fn test_text_update_and_remove_round_trip_through_undo_redo() {
    let mut doc = ImageDocument::new(test_image(20, 20));
    let original = Annotation::Text {
        position: [3.0, 4.0],
        content: "before".to_string(),
        color: [10, 20, 30, 255],
        font_size: 18.0,
        rotation_radians: 0.35,
    };
    doc.apply(EditCommand::AddAnnotation(original.clone()))
        .expect("adding text succeeds");

    let updated = Annotation::Text {
        position: [3.0, 4.0],
        content: "after".to_string(),
        color: [200, 100, 50, 255],
        font_size: 26.0,
        rotation_radians: 1.2,
    };
    doc.apply(EditCommand::UpdateAnnotation {
        index: 0,
        annotation: updated.clone(),
    })
    .expect("the text update succeeds");
    assert_eq!(doc.annotations, vec![updated.clone()]);

    assert_ne!(doc.undo(), HistoryStep::Empty);
    assert_eq!(doc.annotations, vec![original.clone()]);
    assert_ne!(doc.redo(), HistoryStep::Empty);
    assert_eq!(doc.annotations, vec![updated.clone()]);

    doc.apply(EditCommand::RemoveAnnotation { index: 0 })
        .expect("the text removal succeeds");
    assert!(doc.annotations.is_empty());
    assert_ne!(doc.undo(), HistoryStep::Empty);
    assert_eq!(doc.annotations, vec![updated.clone()]);
    assert_ne!(doc.redo(), HistoryStep::Empty);
    assert!(doc.annotations.is_empty());
    assert_ne!(doc.undo(), HistoryStep::Empty);
    assert_eq!(
        doc.annotations,
        vec![updated],
        "undo restores the updated content, style and angle"
    );
}

fn rect(min: [f32; 2], max: [f32; 2]) -> AnnotationRect {
    AnnotationRect::from_corners(min, max).expect("the test corners are finite")
}

#[test]
fn test_crop_of_export_matches_export_after_crop_with_a_crossing_blur() {
    let mut doc = ImageDocument::new(gradient_image(120, 100));
    doc.apply(EditCommand::AddAnnotation(Annotation::Blur {
        rect: rect([10.0, 10.0], [80.0, 60.0]),
        strength: 6.0,
    }))
    .expect("adding the crossing blur succeeds");
    let before = flatten_document(&doc).expect("flattening before the crop succeeds");
    let crop = CropRect {
        x: 40,
        y: 20,
        width: 50,
        height: 50,
    };
    let expected = imageops::crop_imm(&before, crop.x, crop.y, crop.width, crop.height).to_image();

    doc.apply(EditCommand::Crop(crop))
        .expect("cropping succeeds");
    let after = flatten_document(&doc).expect("flattening after the crop succeeds");
    let difference = max_channel_difference(&after, &expected);
    assert!(
        difference <= 2,
        "a blur that crosses the crop must keep its kernel, difference {difference}"
    );
}

#[test]
fn test_crop_of_scaled_and_offset_layers_matches_the_flattened_region() {
    let mut doc = ImageDocument::new(gradient_image(120, 100));
    let translucent = RgbaImage::from_fn(30, 20, |x, y| {
        Rgba([
            (x * 9 % 256) as u8,
            (y * 13 % 256) as u8,
            ((x + y) * 5 % 256) as u8,
            128,
        ])
    });
    doc.apply(EditCommand::AddLayer {
        pixels: Arc::new(translucent),
        rect: rect([15.0, 20.0], [105.0, 90.0]),
        name: "Image 2".to_string(),
    })
    .expect("adding the scaled layer succeeds");
    doc.apply(EditCommand::AddLayer {
        pixels: Arc::new(gradient_image(40, 30)),
        rect: rect([5.0, 55.0], [45.0, 85.0]),
        name: "Image 3".to_string(),
    })
    .expect("adding the offset layer succeeds");
    doc.apply(EditCommand::AddLayer {
        pixels: Arc::new(gradient_image(20, 20)),
        rect: rect([95.0, 5.0], [115.0, 25.0]),
        name: "Image 4".to_string(),
    })
    .expect("adding the layer outside the crop succeeds");
    doc.apply(EditCommand::AddAnnotation(Annotation::Blur {
        rect: rect([45.0, 42.0], [65.0, 58.0]),
        strength: 2.0,
    }))
    .expect("adding the blur inside the crop succeeds");

    let before = flatten_document(&doc).expect("flattening before the crop succeeds");
    let crop = CropRect {
        x: 35,
        y: 35,
        width: 40,
        height: 30,
    };
    let expected = imageops::crop_imm(&before, crop.x, crop.y, crop.width, crop.height).to_image();

    doc.apply(EditCommand::Crop(crop))
        .expect("cropping succeeds");
    let after = flatten_document(&doc).expect("flattening after the crop succeeds");

    let difference = max_channel_difference(&after, &expected);
    assert_eq!(
        difference, 0,
        "a crop must keep exactly the flattened pixels of its region, difference {difference}"
    );
}

#[test]
fn test_crop_keeps_frozen_ink_sharp_above_a_later_blur() {
    let mut doc = ImageDocument::new(RgbaImage::from_pixel(100, 80, Rgba([255, 255, 255, 255])));
    let arrow = arrow([10.0, 40.0], [70.0, 40.0]);
    doc.apply(EditCommand::AddAnnotation(arrow))
        .expect("adding the arrow succeeds");
    doc.apply(EditCommand::Crop(CropRect {
        x: 20,
        y: 20,
        width: 40,
        height: 40,
    }))
    .expect("cropping succeeds");
    assert!(doc.frozen_ink.is_some(), "the crossing arrow is frozen");

    doc.apply(EditCommand::AddAnnotation(Annotation::Blur {
        rect: rect([0.0, 0.0], [40.0, 40.0]),
        strength: 12.0,
    }))
    .expect("adding the blur above the frozen ink succeeds");

    let flattened = flatten_document(&doc).expect("flattening succeeds");
    let mut sharp = 0;
    for pixel in flattened.pixels() {
        if pixel[0] == 255 && pixel[1] == 255 && pixel[2] == 255 && pixel[3] == 255 {
            sharp += 1;
        }
    }
    assert!(
        sharp > 0,
        "the frozen arrow must stay transparently sharp, not blended into white"
    );
    let ink = flattened
        .pixels()
        .filter(|pixel| pixel[0] > 200 && pixel[1] < 80 && pixel[2] < 80)
        .count();
    assert!(ink > 0, "the frozen arrow keeps its red ink");
}

#[test]
fn test_crop_outside_every_spotlight_bakes_the_dim_into_the_base() {
    let mut doc = ImageDocument::new(RgbaImage::from_pixel(100, 80, Rgba([255, 255, 255, 255])));
    doc.apply(EditCommand::AddAnnotation(Annotation::Spotlight {
        rect: rect([0.0, 0.0], [10.0, 10.0]),
    }))
    .expect("adding the spotlight succeeds");
    doc.apply(EditCommand::Crop(CropRect {
        x: 50,
        y: 40,
        width: 30,
        height: 20,
    }))
    .expect("cropping succeeds");

    assert!(
        doc.annotations.is_empty(),
        "a crop outside every spotlight keeps no unreachable effect"
    );
    let flattened = flatten_document(&doc).expect("flattening succeeds");
    assert_eq!(
        flattened.get_pixel(15, 10).0,
        [127, 127, 127, 255],
        "the dim belongs to the cropped pixels"
    );

    doc.undo();
    assert_eq!(
        flatten_document(&doc)
            .expect("flattening after undo succeeds")
            .get_pixel(5, 5)
            .0,
        [255, 255, 255, 255],
        "undo restores the bright pixels and the spotlight"
    );
}

#[test]
fn test_crop_bakes_a_spotlight_sliver_that_covers_no_pixel_centre() {
    let mut doc = ImageDocument::new(RgbaImage::from_pixel(20, 10, Rgba([255, 255, 255, 255])));
    doc.apply(EditCommand::AddAnnotation(Annotation::Spotlight {
        rect: rect([0.0, 0.0], [6.1, 10.0]),
    }))
    .expect("adding the spotlight succeeds");
    doc.apply(EditCommand::Crop(CropRect {
        x: 6,
        y: 0,
        width: 14,
        height: 10,
    }))
    .expect("cropping succeeds");

    assert!(
        doc.annotations.is_empty(),
        "a spotlight that covers no cropped pixel centre is not kept"
    );
    assert_eq!(
        flatten_document(&doc)
            .expect("flattening succeeds")
            .get_pixel(0, 5)
            .0,
        [127, 127, 127, 255],
        "the dim is baked into the cropped base"
    );
}

#[test]
fn test_crop_clips_a_crossing_spotlight() {
    let mut doc = ImageDocument::new(RgbaImage::from_pixel(100, 80, Rgba([255, 255, 255, 255])));
    doc.apply(EditCommand::AddAnnotation(Annotation::Spotlight {
        rect: rect([0.0, 0.0], [60.0, 60.0]),
    }))
    .expect("adding the spotlight succeeds");
    doc.apply(EditCommand::Crop(CropRect {
        x: 40,
        y: 30,
        width: 50,
        height: 40,
    }))
    .expect("cropping succeeds");

    let flattened = flatten_document(&doc).expect("flattening succeeds");
    assert_eq!(flattened.get_pixel(10, 10).0, [255, 255, 255, 255]);
    assert_eq!(flattened.get_pixel(45, 10).0, [127, 127, 127, 255]);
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

fn max_channel_difference_between_regions(
    before: &RgbaImage,
    after: &RgbaImage,
    offset_x: u32,
    offset_y: u32,
) -> u8 {
    let mut largest = 0;
    for y in 0..before.height() {
        for x in 0..before.width() {
            let left = before.get_pixel(x, y).0;
            let right = after.get_pixel(x + offset_x, y + offset_y).0;
            for channel in 0..4 {
                largest = largest.max(left[channel].abs_diff(right[channel]));
            }
        }
    }
    largest
}

#[test]
fn test_crop_keeps_a_callout_whose_head_is_inside_its_text() {
    let mut doc = ImageDocument::new(RgbaImage::from_pixel(200, 120, Rgba([255, 255, 255, 255])));
    doc.apply(EditCommand::AddAnnotation(Annotation::Callout {
        anchor: [60.0, 60.0],
        head: [65.0, 60.0],
        content: "wide label".to_string(),
        color: [0, 0, 0, 255],
        font_size: 24.0,
    }))
    .expect("the callout is added");
    doc.apply(EditCommand::Crop(CropRect {
        x: 10,
        y: 10,
        width: 100,
        height: 100,
    }))
    .expect("the crop succeeds");

    assert_eq!(
        doc.annotations.len(),
        1,
        "a callout inside the crop stays editable without an arrow"
    );
    let flattened = flatten_document(&doc).expect("flattening succeeds");
    assert!(
        flattened
            .pixels()
            .any(|pixel| pixel[0] < 96 && pixel[1] < 96 && pixel[2] < 96),
        "the retained callout text still draws"
    );
}

#[test]
fn test_new_document_creates_one_visible_layer_named_image_1() {
    let doc = ImageDocument::new(test_image(20, 12));

    assert_eq!(doc.layers.len(), 1);
    assert_eq!(doc.layers[0].name, "Image 1");
    assert!(doc.layers[0].visible);
    assert_eq!(doc.layers[0].rect.min, [0.0, 0.0]);
    assert_eq!(doc.layers[0].rect.max, [20.0, 12.0]);
    assert_eq!(doc.canvas_size, [20, 12]);
    assert_eq!(doc.visible_layer_count(), 1);
}

#[test]
fn test_add_and_transform_layer_refit_canvas_and_return_signed_offset() {
    let mut doc = ImageDocument::new(test_image(20, 12));
    let first = doc.layers[0].id;

    let edit = doc
        .apply(EditCommand::AddLayer {
            pixels: Arc::new(test_image(10, 10)),
            rect: rect([-5.0, 3.0], [5.0, 13.0]),
            name: doc.next_layer_name(),
        })
        .expect("the layer is added");
    assert_eq!(edit.offset, [5, 0], "the canvas grows on the left");
    assert_eq!(doc.canvas_size, [25, 13]);
    assert_eq!(
        doc.layers[0].rect.min,
        [5.0, 0.0],
        "the old layer shifts right"
    );

    let second = doc.layers[1].id;
    assert_ne!(first, second);

    let edit = doc
        .apply(EditCommand::TransformLayer {
            id: second,
            rect: rect([30.0, 20.0], [40.0, 30.0]),
        })
        .expect("the layer moves");
    assert_eq!(
        edit.offset,
        [-5, 0],
        "a negative offset shrinks the left edge"
    );
    assert_eq!(doc.canvas_size, [35, 30]);
    assert_eq!(doc.layers[0].rect.min, [0.0, 0.0]);

    let edit = doc
        .apply(EditCommand::TransformLayer {
            id: second,
            rect: rect([0.0, 0.0], [10.0, 10.0]),
        })
        .expect("the layer moves back inside");
    assert_eq!(edit.offset, [0, 0]);
    assert_eq!(doc.canvas_size, [20, 12]);
    for layer in doc.layers() {
        assert_eq!(
            layer.rect.min,
            [0.0, 0.0],
            "content starts at the canvas origin"
        );
    }
}

#[test]
fn test_set_layer_visibility_refits_canvas_and_guards_last_visible() {
    let mut doc = ImageDocument::new(test_image(20, 12));
    doc.apply(EditCommand::AddLayer {
        pixels: Arc::new(test_image(10, 12)),
        rect: rect([20.0, 0.0], [30.0, 12.0]),
        name: doc.next_layer_name(),
    })
    .expect("the layer is added");
    let id = doc.layers[1].id;
    assert_eq!(doc.canvas_size, [30, 12]);

    doc.apply(EditCommand::SetLayerVisibility { id, visible: false })
        .expect("hiding one of two layers succeeds");
    assert_eq!(
        doc.canvas_size,
        [20, 12],
        "the canvas refits to the visible layer"
    );

    doc.apply(EditCommand::SetLayerVisibility { id, visible: true })
        .expect("showing the layer succeeds");
    assert_eq!(doc.canvas_size, [30, 12], "the layout comes back");
    assert_eq!(doc.layers[1].rect.min, [20.0, 0.0]);

    let first = doc.layers[0].id;
    doc.apply(EditCommand::SetLayerVisibility {
        id: first,
        visible: false,
    })
    .expect("hiding the first of two visible layers succeeds");
    assert_eq!(
        doc.canvas_size,
        [10, 12],
        "the canvas shrinks to the second layer"
    );
    assert_eq!(doc.layers[1].rect.min, [0.0, 0.0]);

    let result = doc.apply(EditCommand::SetLayerVisibility { id, visible: false });
    assert!(matches!(
        result,
        Err(DocumentError::CannotHideLastVisibleLayer)
    ));
    assert_eq!(
        doc.canvas_size,
        [10, 12],
        "the failed edit leaves the canvas"
    );
}

#[test]
fn test_remove_and_reorder_layer_guard_and_round_trip() {
    let mut doc = ImageDocument::new(test_image(20, 12));
    doc.apply(EditCommand::AddLayer {
        pixels: Arc::new(test_image(10, 12)),
        rect: rect([20.0, 0.0], [30.0, 12.0]),
        name: doc.next_layer_name(),
    })
    .expect("the layer is added");
    let first = doc.layers[0].id;
    let second = doc.layers[1].id;

    doc.apply(EditCommand::ReorderLayer {
        id: second,
        to_index: 0,
    })
    .expect("the layer moves to the bottom");
    assert_eq!(doc.layers[0].id, second);
    assert_eq!(doc.layer_index(first), Some(1));
    let pointers: Vec<_> = doc
        .layers
        .iter()
        .map(|layer| Arc::as_ptr(&layer.pixels))
        .collect();

    doc.apply(EditCommand::RemoveLayer { id: second })
        .expect("removing one of two visible layers succeeds");
    assert_eq!(doc.canvas_size, [20, 12]);

    assert_eq!(doc.undo(), HistoryStep::Shifted { offset: [0, 0] });
    assert_eq!(doc.layers.len(), 2);
    assert_eq!(doc.layers[0].id, second, "undo restores the stack order");
    let restored: Vec<_> = doc
        .layers
        .iter()
        .map(|layer| Arc::as_ptr(&layer.pixels))
        .collect();
    assert_eq!(restored, pointers, "undo shares the pixel buffers");

    assert_eq!(doc.redo(), HistoryStep::Shifted { offset: [0, 0] });
    assert_eq!(doc.layers.len(), 1);
    assert_eq!(doc.layers[0].id, first);

    let result = doc.apply(EditCommand::RemoveLayer { id: first });
    assert!(matches!(
        result,
        Err(DocumentError::CannotRemoveLastVisibleLayer)
    ));
    assert_eq!(doc.layers.len(), 1);
}

#[test]
fn test_layer_bounds_exceeding_max_dim_return_canvas_too_large() {
    let mut doc = ImageDocument::new(test_image(10, 10));

    let add = doc.apply(EditCommand::AddLayer {
        pixels: Arc::new(test_image(1, 1)),
        rect: rect([0.0, 0.0], [(MAX_IMAGE_DIM + 1) as f32, 10.0]),
        name: "Image 2".to_string(),
    });
    assert!(matches!(add, Err(DocumentError::CanvasTooLarge { .. })));
    assert_eq!(doc.layers.len(), 1, "a rejected add changes nothing");

    let id = doc.layers[0].id;
    let transform = doc.apply(EditCommand::TransformLayer {
        id,
        rect: rect([0.0, 0.0], [10.0, (MAX_IMAGE_DIM + 1) as f32]),
    });
    assert!(matches!(
        transform,
        Err(DocumentError::CanvasTooLarge { .. })
    ));
    assert_eq!(doc.canvas_size, [10, 10]);
    assert!(!doc.can_undo());
}

#[test]
fn test_crop_flattens_visible_layers_drops_hidden_and_undoes() {
    let mut doc = ImageDocument::new(gradient_image(40, 30));
    doc.apply(EditCommand::AddLayer {
        pixels: Arc::new(RgbaImage::from_pixel(20, 20, Rgba([10, 200, 10, 255]))),
        rect: rect([20.0, 10.0], [40.0, 30.0]),
        name: "Image 2".to_string(),
    })
    .expect("the second layer is added");
    doc.apply(EditCommand::AddLayer {
        pixels: Arc::new(RgbaImage::from_pixel(10, 10, Rgba([0, 0, 200, 255]))),
        rect: rect([50.0, 0.0], [60.0, 10.0]),
        name: "Image 3".to_string(),
    })
    .expect("the third layer is added");
    doc.apply(EditCommand::AddLayer {
        pixels: Arc::new(RgbaImage::from_pixel(10, 10, Rgba([200, 0, 0, 255]))),
        rect: rect([70.0, 0.0], [80.0, 10.0]),
        name: "Image 4".to_string(),
    })
    .expect("the fourth layer is added");
    let hidden = doc.layers[3].id;
    doc.apply(EditCommand::SetLayerVisibility {
        id: hidden,
        visible: false,
    })
    .expect("the fourth layer is hidden");
    assert_eq!(doc.layers.len(), 4);
    assert_eq!(doc.canvas_size, [60, 30]);
    let flattened = composed(&doc);
    let layer_ids: Vec<_> = doc.layers.iter().map(|layer| layer.id).collect();

    doc.apply(EditCommand::Crop(CropRect {
        x: 0,
        y: 0,
        width: 60,
        height: 30,
    }))
    .expect("the crop succeeds");

    assert_eq!(doc.layers.len(), 1, "hidden layers are dropped");
    assert_eq!(doc.layers[0].name, "Image 1");
    assert_eq!(doc.layers[0].rect.max, [60.0, 30.0]);
    assert_eq!(
        composed(&doc),
        flattened,
        "the crop flattens the visible layers"
    );

    assert_eq!(doc.undo(), HistoryStep::Stationary);
    assert_eq!(doc.layers.len(), 4, "undo restores every layer");
    assert_eq!(
        doc.layers.iter().map(|layer| layer.id).collect::<Vec<_>>(),
        layer_ids
    );
    assert!(!doc.layers[3].visible, "the hidden layer stays hidden");
}

#[test]
fn test_resize_scales_visible_and_hidden_layers_proportionally() {
    let mut doc = ImageDocument::new(test_image(40, 30));
    doc.apply(EditCommand::AddLayer {
        pixels: Arc::new(test_image(20, 10)),
        rect: rect([10.0, 10.0], [30.0, 20.0]),
        name: "Image 2".to_string(),
    })
    .expect("the second layer is added");
    doc.apply(EditCommand::AddLayer {
        pixels: Arc::new(test_image(10, 10)),
        rect: rect([50.0, 0.0], [60.0, 10.0]),
        name: "Image 3".to_string(),
    })
    .expect("the third layer is added");
    let hidden = doc.layers[2].id;
    doc.apply(EditCommand::SetLayerVisibility {
        id: hidden,
        visible: false,
    })
    .expect("the third layer is hidden");
    let pointers: Vec<_> = doc
        .layers
        .iter()
        .map(|layer| Arc::as_ptr(&layer.pixels))
        .collect();
    let sizes: Vec<_> = doc
        .layers
        .iter()
        .map(|layer| layer.pixels.dimensions())
        .collect();

    doc.apply(EditCommand::Resize(ResizeSpec {
        width: 80,
        height: 60,
    }))
    .expect("the resize succeeds");

    assert_eq!(doc.canvas_size, [80, 60]);
    assert_eq!(doc.layers[0].rect.max, [80.0, 60.0]);
    assert_eq!(doc.layers[1].rect.min, [20.0, 20.0]);
    assert_eq!(doc.layers[1].rect.max, [60.0, 40.0]);
    assert_eq!(
        doc.layers[2].rect.min,
        [100.0, 0.0],
        "hidden layers scale too"
    );
    assert_eq!(doc.layers[2].rect.max, [120.0, 20.0]);
    for (index, layer) in doc.layers.iter().enumerate() {
        assert_eq!(
            Arc::as_ptr(&layer.pixels),
            pointers[index],
            "resize keeps the source pixel buffer"
        );
        assert_eq!(
            layer.pixels.dimensions(),
            sizes[index],
            "resize does not resample the source"
        );
    }
}

#[test]
fn test_crop_of_a_single_native_layer_uses_the_layer_buffer() {
    let mut doc = ImageDocument::new(gradient_image(20, 20));
    assert!(
        doc.native_single_layer().is_some(),
        "a fresh document is one native layer"
    );
    let source = doc.layers[0].pixels.clone();

    doc.apply(EditCommand::Crop(CropRect {
        x: 5,
        y: 5,
        width: 10,
        height: 10,
    }))
    .expect("the crop succeeds");

    let expected = imageops::crop_imm(source.as_ref(), 5, 5, 10, 10).to_image();
    assert_eq!(composed(&doc), expected);
}

#[test]
fn test_frozen_ink_arc_is_shared_across_layer_history() {
    let mut doc = ImageDocument::new(RgbaImage::from_pixel(100, 80, Rgba([255, 255, 255, 255])));
    doc.apply(EditCommand::AddAnnotation(arrow(
        [10.0, 40.0],
        [70.0, 40.0],
    )))
    .expect("the arrow is added");
    doc.apply(EditCommand::Crop(CropRect {
        x: 20,
        y: 20,
        width: 40,
        height: 40,
    }))
    .expect("the crop freezes the arrow");
    let frozen = doc.frozen_ink.clone().expect("the arrow is frozen");
    let pointer = Arc::as_ptr(&frozen);

    doc.apply(EditCommand::AddLayer {
        pixels: Arc::new(RgbaImage::from_pixel(10, 10, Rgba([1, 2, 3, 255]))),
        rect: rect([5.0, 5.0], [15.0, 15.0]),
        name: "Image 2".to_string(),
    })
    .expect("the layer is added");
    let second = doc.layers[1].id;
    doc.apply(EditCommand::ReorderLayer {
        id: second,
        to_index: 0,
    })
    .expect("the layer moves");
    assert_eq!(
        Arc::as_ptr(doc.frozen_ink.as_ref().expect("the ink stays")),
        pointer,
        "a layer edit shares the frozen ink buffer"
    );

    assert_eq!(doc.undo(), HistoryStep::Stationary);
    assert_eq!(
        Arc::as_ptr(doc.frozen_ink.as_ref().expect("undo keeps the ink")),
        pointer,
        "the undo snapshot shares the frozen ink buffer"
    );
    assert_eq!(doc.redo(), HistoryStep::Stationary);
    assert_eq!(
        Arc::as_ptr(doc.frozen_ink.as_ref().expect("redo keeps the ink")),
        pointer
    );
}
