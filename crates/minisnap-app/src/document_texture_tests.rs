use super::*;
use image::{Rgba, RgbaImage};
use minisnap_core::document::{Annotation, CropRect, EditCommand, ImageDocument};
use minisnap_core::render::{compose_document_pixels, flatten_document};

#[test]
fn test_document_color_image_downscales_to_the_preview_size() {
    let image = RgbaImage::from_pixel(2049, 1, Rgba([255, 0, 0, 255]));

    let color_image = document_color_image(&image, [2048, 1], 2048);

    assert_eq!(
        color_image.size,
        [2048, 1],
        "a preview smaller than the image is uploaded at the preview size"
    );
}

#[test]
fn test_document_color_image_premultiplies_a_preview_before_averaging() {
    /// Width of the partly transparent source document.
    const SOURCE_WIDTH: u32 = 2048;
    /// Pixels of opaque red, so one preview texel mixes red and transparency.
    const OPAQUE_WIDTH: u32 = 1023;
    /// Preview width chosen so one preview texel averages opaque and clear source
    /// pixels.
    const PREVIEW_LIMIT: u32 = 1024;
    /// Preview texel that averages the last opaque and the first clear pixel.
    const MIXED_TEXEL: usize = 511;

    let image = RgbaImage::from_fn(SOURCE_WIDTH, 1, |x, _| {
        if x < OPAQUE_WIDTH {
            Rgba([255, 0, 0, 255])
        } else {
            Rgba([0, 0, 0, 0])
        }
    });

    let preview = document_color_image(&image, [PREVIEW_LIMIT, 1], PREVIEW_LIMIT);
    assert_eq!(preview.size, [PREVIEW_LIMIT as usize, 1]);
    assert_eq!(
        preview.pixels[MIXED_TEXEL],
        egui::Color32::from_rgba_premultiplied(0x80, 0, 0, 0x80),
        "premultiplying before averaging pins the edge at #80_00_00_80"
    );

    let straight = image_to_egui_color_image(&image::imageops::thumbnail(&image, PREVIEW_LIMIT, 1));
    assert!(
        preview.pixels[MIXED_TEXEL].r() > straight.pixels[MIXED_TEXEL].r(),
        "premultiplying before averaging must be brighter than premultiplying the straight average"
    );
}

#[test]
fn test_image_to_egui_color_image_preserves_dimensions_and_rgba_pixels() {
    let mut image = RgbaImage::new(2, 2);
    image.put_pixel(0, 0, Rgba([255, 0, 0, 255]));
    image.put_pixel(1, 0, Rgba([0, 255, 0, 128]));
    image.put_pixel(0, 1, Rgba([0, 0, 255, 0]));
    image.put_pixel(1, 1, Rgba([12, 34, 56, 78]));

    let color_image = image_to_egui_color_image(&image);

    assert_eq!(color_image.size, [2, 2]);
    assert_eq!(
        color_image.pixels[0],
        egui::Color32::from_rgba_unmultiplied(255, 0, 0, 255)
    );
    assert_eq!(
        color_image.pixels[1],
        egui::Color32::from_rgba_unmultiplied(0, 255, 0, 128)
    );
    assert_eq!(
        color_image.pixels[3],
        egui::Color32::from_rgba_unmultiplied(12, 34, 56, 78)
    );
}

fn texture_source_rect(min: [f32; 2], max: [f32; 2]) -> minisnap_core::document::AnnotationRect {
    minisnap_core::document::AnnotationRect::from_corners(min, max)
        .expect("the test corners are finite")
}

#[test]
fn test_texture_source_pixels_match_the_effects_without_vector_ink() {
    let base = RgbaImage::from_fn(80, 60, |x, y| Rgba([x as u8, y as u8, 90, 255]));
    let blur = Annotation::Blur {
        rect: texture_source_rect([5.0, 5.0], [70.0, 50.0]),
        strength: 5.0,
    };
    let mut document = ImageDocument::new(base.clone());
    document
        .apply(EditCommand::AddAnnotation(blur.clone()))
        .expect("the blur is added");
    let source = TextureSource {
        layers: document.layers().to_vec(),
        canvas_size: [document.width(), document.height()],
        frozen_ink: None,
        effects: vec![blur.clone()],
    };
    let pixels = source.into_pixels();
    let expected = compose_document_pixels(&base, None, &[blur]);
    assert_eq!(pixels, expected, "the texture source applies only effects");
}

#[test]
fn test_texture_source_includes_the_frozen_ink_layer() {
    let mut document =
        ImageDocument::new(RgbaImage::from_pixel(100, 80, Rgba([255, 255, 255, 255])));
    document
        .apply(EditCommand::AddAnnotation(Annotation::Arrow {
            start: [10.0, 40.0],
            end: [70.0, 40.0],
            color: [255, 0, 0, 255],
            stroke_width: 10.0,
        }))
        .expect("the arrow is added");
    document
        .apply(EditCommand::Crop(CropRect {
            x: 20,
            y: 20,
            width: 40,
            height: 40,
        }))
        .expect("the crop freezes the crossing arrow");

    let source = TextureSource {
        layers: document.layers().to_vec(),
        canvas_size: [document.width(), document.height()],
        frozen_ink: document.frozen_ink.as_ref().map(|ink| (**ink).clone()),
        effects: Vec::new(),
    };
    assert_eq!(
        source.into_pixels(),
        flatten_document(&document).expect("flattening succeeds"),
        "the frozen ink belongs to the texture pixels"
    );
}

#[test]
fn test_texture_source_pixels_downscale_to_the_preview_size() {
    let document = ImageDocument::new(RgbaImage::from_pixel(2049, 1, Rgba([255, 0, 0, 255])));
    let source = TextureSource {
        layers: document.layers().to_vec(),
        canvas_size: [document.width(), document.height()],
        frozen_ink: None,
        effects: Vec::new(),
    };
    let pixels = source.into_pixels();
    let color_image = document_color_image(&pixels, [2048, 1], 2048);
    assert_eq!(color_image.size, [2048, 1]);
}
