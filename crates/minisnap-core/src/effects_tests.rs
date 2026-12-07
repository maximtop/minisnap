use image::{Rgba, RgbaImage};

use super::{apply_effects, blur_sigma, box_radius, composite_over};
use crate::document::{Annotation, AnnotationRect};

fn rect(min: [f32; 2], max: [f32; 2]) -> AnnotationRect {
    AnnotationRect::from_corners(min, max).expect("the test corners are finite")
}

fn gradient(width: u32, height: u32) -> RgbaImage {
    RgbaImage::from_fn(width, height, |x, y| {
        Rgba([
            (x * 17 % 256) as u8,
            (y * 29 % 256) as u8,
            ((x + y) * 11 % 256) as u8,
            255,
        ])
    })
}

fn pixel(image: &RgbaImage, x: u32, y: u32) -> [u8; 4] {
    image.get_pixel(x, y).0
}

#[test]
fn test_blur_keeps_pixels_outside_a_fractional_rect_unchanged() {
    let original = gradient(20, 20);
    let blur = Annotation::Blur {
        rect: rect([3.3, 4.2], [12.7, 14.6]),
        strength: 3.0,
    };
    let blurred = apply_effects(&original, &[blur]);

    for y in 0..20 {
        for x in 0..20 {
            let centre = [x as f32 + 0.5, y as f32 + 0.5];
            let inside =
                centre[0] >= 3.3 && centre[0] < 12.7 && centre[1] >= 4.2 && centre[1] < 14.6;
            if !inside {
                assert_eq!(
                    pixel(&blurred, x, y),
                    pixel(&original, x, y),
                    "pixel ({x}, {y}) outside the blur rect changed"
                );
            }
        }
    }

    assert_ne!(
        pixel(&blurred, 8, 9),
        pixel(&original, 8, 9),
        "the middle of the blur rect must change"
    );
}

#[test]
fn test_blur_stronger_strength_softens_an_edge_more() {
    let mut original = RgbaImage::from_pixel(32, 16, Rgba([0, 0, 0, 255]));
    for y in 0..16 {
        for x in 16..32 {
            original.put_pixel(x, y, Rgba([255, 255, 255, 255]));
        }
    }
    let area = rect([4.0, 1.0], [28.0, 15.0]);
    let weak = apply_effects(
        &original,
        &[Annotation::Blur {
            rect: area,
            strength: 2.0,
        }],
    );
    let strong = apply_effects(
        &original,
        &[Annotation::Blur {
            rect: area,
            strength: 8.0,
        }],
    );

    let edge_step = |image: &RgbaImage| {
        (1..31)
            .map(|x| {
                let left = i32::from(pixel(image, x - 1, 8)[0]);
                let right = i32::from(pixel(image, x, 8)[0]);
                (left - right).abs()
            })
            .max()
            .unwrap_or(0)
    };
    assert!(
        edge_step(&strong) < edge_step(&weak),
        "a stronger blur must flatten the edge more: {} vs {}",
        edge_step(&strong),
        edge_step(&weak)
    );
}

#[test]
fn test_blur_keeps_a_uniform_translucent_region_unchanged() {
    let original = RgbaImage::from_pixel(8, 8, Rgba([128, 0, 0, 1]));
    let blurred = apply_effects(
        &original,
        &[Annotation::Blur {
            rect: rect([0.0, 0.0], [8.0, 8.0]),
            strength: 2.0,
        }],
    );

    assert_eq!(
        pixel(&blurred, 4, 4),
        [128, 0, 0, 1],
        "a uniform low-alpha region must survive the premultiplied round trip"
    );
}

#[test]
fn test_blur_crosses_band_boundaries_on_a_narrow_region() {
    let original = RgbaImage::from_pixel(1, 200, Rgba([10, 20, 30, 255]));
    let blurred = apply_effects(
        &original,
        &[Annotation::Blur {
            rect: rect([0.0, 0.0], [1.0, 200.0]),
            strength: 1.0,
        }],
    );

    assert_eq!(
        pixel(&blurred, 0, 100),
        pixel(&original, 0, 100),
        "edge replication keeps a one-column uniform blur stable across bands"
    );
}

#[test]
fn test_blur_does_not_colour_transparent_pixels() {
    let mut original = RgbaImage::from_pixel(24, 8, Rgba([255, 0, 0, 255]));
    for y in 0..8 {
        for x in 12..24 {
            original.put_pixel(x, y, Rgba([0, 0, 0, 0]));
        }
    }
    let blurred = apply_effects(
        &original,
        &[Annotation::Blur {
            rect: rect([2.0, 0.0], [22.0, 8.0]),
            strength: 4.0,
        }],
    );

    for pixel in blurred.pixels() {
        if pixel[3] == 0 {
            assert_eq!(
                [pixel[0], pixel[1], pixel[2]],
                [0, 0, 0],
                "a fully transparent pixel kept premultiplied colour"
            );
        }
    }
}

#[test]
fn test_spotlight_dims_the_complement_of_the_union_once() {
    let original = RgbaImage::from_pixel(12, 12, Rgba([200, 100, 50, 255]));
    let spots = [
        Annotation::Spotlight {
            rect: rect([1.0, 1.0], [4.0, 4.0]),
        },
        Annotation::Spotlight {
            rect: rect([3.0, 3.0], [6.0, 6.0]),
        },
    ];
    let dimmed = apply_effects(&original, &spots);

    assert_eq!(
        pixel(&dimmed, 2, 2),
        [200, 100, 50, 255],
        "inside the union"
    );
    assert_eq!(
        pixel(&dimmed, 4, 4),
        [200, 100, 50, 255],
        "the overlap is inside"
    );
    assert_eq!(
        pixel(&dimmed, 9, 9),
        [100, 50, 25, 255],
        "outside dimmed once"
    );
}

#[test]
fn test_spotlight_outside_the_image_dims_every_row() {
    let original = RgbaImage::from_pixel(6, 4, Rgba([255, 255, 255, 255]));
    let dimmed = apply_effects(
        &original,
        &[Annotation::Spotlight {
            rect: rect([20.0, 20.0], [24.0, 24.0]),
        }],
    );

    for pixel in dimmed.pixels() {
        assert_eq!(pixel.0, [127, 127, 127, 255]);
    }
}

#[test]
fn test_spotlight_dims_the_blurred_pixels_after_the_blur() {
    // The blur crosses the spotlight edge, so reversing the two effects changes
    // the blur near that edge. The sample outside the spotlight is non-black.
    let original = gradient(16, 16);
    let blur = Annotation::Blur {
        rect: rect([1.0, 1.0], [14.0, 14.0]),
        strength: 3.0,
    };
    let blur_only = apply_effects(&original, std::slice::from_ref(&blur));
    let blurred_and_dimmed = apply_effects(
        &original,
        &[
            blur,
            Annotation::Spotlight {
                rect: rect([0.0, 0.0], [7.0, 7.0]),
            },
        ],
    );

    assert_eq!(
        pixel(&blurred_and_dimmed, 3, 3),
        pixel(&blur_only, 3, 3),
        "inside the spotlight the blurred value stays"
    );
    let outside = pixel(&blur_only, 8, 8);
    assert_ne!(outside, [0, 0, 0, 255], "the outside sample is not black");
    let dimmed = pixel(&blurred_and_dimmed, 8, 8);
    for (channel, value) in outside.iter().enumerate().take(3) {
        let expected = (u32::from(*value) * 127 + 127) / 255;
        assert_eq!(
            u32::from(dimmed[channel]),
            expected,
            "outside the spotlight the blurred pixel is dimmed after the blur"
        );
    }
}

#[test]
fn test_composite_over_keeps_transparent_layer_pixels_invisible() {
    let mut base = RgbaImage::from_pixel(2, 1, Rgba([10, 20, 30, 255]));
    let layer = RgbaImage::from_fn(2, 1, |x, _| {
        if x == 0 {
            Rgba([200, 100, 0, 128])
        } else {
            Rgba([0, 0, 0, 0])
        }
    });
    composite_over(&mut base, &layer);

    assert_eq!(pixel(&base, 1, 0), [10, 20, 30, 255]);
    assert_eq!(pixel(&base, 0, 0), [105, 60, 15, 255]);
}

#[test]
fn test_box_radius_grows_with_the_gaussian_sigma() {
    assert!(box_radius(blur_sigma(2.0)) < box_radius(blur_sigma(8.0)));
    assert_eq!(box_radius(blur_sigma(0.0)), 0);
}

#[test]
fn test_blur_strength_changes_the_region_and_leaves_outside_pixels() {
    let original = gradient(40, 40);
    let weak = apply_effects(
        &original,
        &[Annotation::Blur {
            rect: rect([4.0, 4.0], [36.0, 36.0]),
            strength: 1.0,
        }],
    );
    let strong = apply_effects(
        &original,
        &[Annotation::Blur {
            rect: rect([4.0, 4.0], [36.0, 36.0]),
            strength: 32.0,
        }],
    );
    assert_ne!(pixel(&weak, 20, 20), pixel(&strong, 20, 20));
    assert_eq!(pixel(&weak, 0, 0), pixel(&strong, 0, 0));
}
