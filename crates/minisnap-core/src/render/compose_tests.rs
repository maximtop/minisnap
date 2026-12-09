use std::sync::Arc;

use image::{Rgba, RgbaImage, imageops};

use crate::document::{AnnotationRect, ImageLayer, LayerId};

use super::{compose_layers, compose_layers_region};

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
    let full = compose_layers(&layers, canvas);

    // A small region samples only the pixels it needs; a region over most of a
    // scaled layer resizes the whole layer and cuts the region out of it.
    for region in [(8, 5, 15, 12), (4, 2, 36, 28)] {
        let expected = imageops::crop_imm(&full, region.0, region.1, region.2, region.3).to_image();
        assert_eq!(
            compose_layers_region(&layers, canvas, region),
            expected,
            "a region compose {region:?} must match the full composition cut to the same region"
        );
    }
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
