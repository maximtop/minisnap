use crate::document::*;

use crate::document::test_helpers::*;

use std::sync::Arc;

use crate::render::flatten_document;
use image::imageops;
use image::{Rgba, RgbaImage};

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
