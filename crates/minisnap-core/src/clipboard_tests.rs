use super::*;
use image::Rgba;

fn sample_image() -> RgbaImage {
    RgbaImage::from_fn(4, 3, |x, y| {
        Rgba([(x * 10) as u8, (y * 20) as u8, 128, 255])
    })
}

#[test]
fn test_mock_clipboard_read_returns_none_when_empty() {
    let clipboard = MockClipboard::new();

    assert!(
        clipboard
            .read_image()
            .expect("reading the clipboard succeeds")
            .is_none()
    );
    assert_eq!(clipboard.last_text(), None);
}

#[test]
fn test_mock_clipboard_write_and_read_image_round_trip() {
    let clipboard = MockClipboard::new();
    let image = sample_image();

    clipboard
        .write_image(&image)
        .expect("writing an image succeeds");
    let read = clipboard
        .read_image()
        .expect("reading the clipboard succeeds")
        .expect("the clipboard holds an image");

    assert_eq!(read.dimensions(), image.dimensions());
    assert_eq!(read, image);
}

#[test]
fn test_mock_clipboard_write_text_stores_url_without_modifying_image() {
    let clipboard = MockClipboard::new();
    let image = sample_image();
    clipboard.set_image(Some(image.clone()));

    clipboard
        .write_text("https://cdn.example.com/minisnap.png")
        .expect("writing text succeeds");

    assert_eq!(
        clipboard.last_text(),
        Some("https://cdn.example.com/minisnap.png".to_string())
    );
    assert_eq!(
        clipboard
            .read_image()
            .expect("reading the clipboard succeeds"),
        Some(image)
    );
}
