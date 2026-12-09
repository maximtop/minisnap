use crate::document::{Annotation, AnnotationRect, ImageDocument};
use image::{Rgba, RgbaImage};

pub(crate) fn test_image(width: u32, height: u32) -> RgbaImage {
    RgbaImage::from_pixel(width, height, Rgba([10, 20, 30, 255]))
}

pub(crate) fn arrow(start: [f32; 2], end: [f32; 2]) -> Annotation {
    Annotation::Arrow {
        start,
        end,
        color: [255, 0, 0, 255],
        stroke_width: 4.0,
    }
}

pub(crate) fn highlight(points: Vec<[f32; 2]>) -> Annotation {
    Annotation::Highlight {
        points,
        color: [255, 255, 0, 128],
        stroke_width: 12.0,
    }
}

pub(crate) fn text(position: [f32; 2]) -> Annotation {
    Annotation::Text {
        position,
        content: "note".to_string(),
        color: [0, 0, 0, 255],
        font_size: 20.0,
        rotation_radians: 0.0,
    }
}

pub(crate) fn gradient_image(width: u32, height: u32) -> RgbaImage {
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
pub(crate) fn max_channel_difference(left: &RgbaImage, right: &RgbaImage) -> u32 {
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
pub(crate) fn composed(doc: &ImageDocument) -> RgbaImage {
    crate::render::compose_layers(&doc.layers, doc.canvas_size)
}

pub(crate) fn thin_highlight(points: Vec<[f32; 2]>) -> Annotation {
    Annotation::Highlight {
        points,
        color: [255, 255, 0, 255],
        stroke_width: 1.0,
    }
}

pub(crate) fn rect(min: [f32; 2], max: [f32; 2]) -> AnnotationRect {
    AnnotationRect::from_corners(min, max).expect("the test corners are finite")
}

pub(crate) fn max_channel_difference_between_regions(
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
