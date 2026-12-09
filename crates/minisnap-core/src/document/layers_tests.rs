use crate::document::*;

use crate::document::test_helpers::*;

use std::sync::Arc;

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
