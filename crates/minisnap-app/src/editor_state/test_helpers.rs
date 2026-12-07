use image::{Rgba, RgbaImage};
use minisnap_core::document::{Annotation, AnnotationRect, ImageDocument};

use super::EditorState;

pub(super) fn test_image(width: u32, height: u32) -> RgbaImage {
    RgbaImage::from_fn(width, height, |x, y| {
        Rgba([(x % 256) as u8, (y % 256) as u8, 128, 255])
    })
}

pub(super) fn editor(width: u32, height: u32) -> EditorState {
    EditorState::new(
        ImageDocument::new(test_image(width, height)),
        Default::default(),
    )
}

pub(super) fn arrow(start: [f32; 2], end: [f32; 2]) -> Annotation {
    arrow_with_width(start, end, 4.0)
}

pub(super) fn arrow_with_width(start: [f32; 2], end: [f32; 2], stroke_width: f32) -> Annotation {
    Annotation::Arrow {
        start,
        end,
        color: [255, 0, 0, 255],
        stroke_width,
    }
}

pub(super) fn editor_with_annotations(annotations: Vec<Annotation>) -> EditorState {
    let mut document = ImageDocument::new(test_image(200, 150));
    document.annotations = annotations;
    EditorState::new(document, Default::default())
}

pub(super) fn text_annotation(
    position: [f32; 2],
    content: &str,
    rotation_radians: f32,
) -> Annotation {
    Annotation::Text {
        position,
        content: content.to_string(),
        color: [30, 60, 90, 255],
        font_size: 24.0,
        rotation_radians,
    }
}

pub(super) fn close_point(actual: [f32; 2], expected: [f32; 2], context: &str) {
    assert!(
        (actual[0] - expected[0]).abs() < 1e-3 && (actual[1] - expected[1]).abs() < 1e-3,
        "{context}: got {actual:?}, expected {expected:?}"
    );
}

pub(super) fn draft_rect(min: [f32; 2], max: [f32; 2]) -> AnnotationRect {
    AnnotationRect::from_corners(min, max).expect("the test corners are finite")
}
