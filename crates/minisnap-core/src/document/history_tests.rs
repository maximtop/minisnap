use crate::document::*;

use crate::document::test_helpers::*;

use std::sync::Arc;

use image::{Rgba, RgbaImage};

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
