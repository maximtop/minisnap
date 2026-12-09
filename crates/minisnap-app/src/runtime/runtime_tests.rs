use image::{Rgba, RgbaImage};
use minisnap_core::document::ImageDocument;

use super::test_doubles::{MockCapture, RecordingSender, Reply};
use super::*;

#[test]
fn test_execute_document_texture_reports_the_converted_pixels() {
    let image = RgbaImage::from_fn(3, 2, |x, y| Rgba([x as u8 * 10, y as u8 * 20, 7, 255]));
    let sender = RecordingSender::default();
    let window_id = WindowId::dummy();
    let job_id = TextureJobId::next();

    let document = ImageDocument::new(image);
    let source = TextureSource {
        layers: document.layers().to_vec(),
        canvas_size: [document.width(), document.height()],
        frozen_ink: None,
        effects: Vec::new(),
    };
    let key = TextureKey {
        revision: 4,
        omitted_effect: None,
    };

    execute_document_texture(window_id, job_id, key, source, [3, 2], 4096, &sender);

    let events = sender.take();
    match events.as_slice() {
        [
            AppEvent::DocumentTextureFinished {
                window_id: event_window,
                job_id: event_job,
                key: event_key,
                color_image,
            },
        ] => {
            assert_eq!(*event_window, window_id);
            assert_eq!(*event_job, job_id);
            assert_eq!(*event_key, key);
            assert_eq!(color_image.size, [3, 2]);
            assert_eq!(
                color_image.pixels[0],
                egui::Color32::from_rgba_unmultiplied(0, 0, 7, 255)
            );
            assert_eq!(
                color_image.pixels[5],
                egui::Color32::from_rgba_unmultiplied(20, 20, 7, 255)
            );
        }
        other => panic!("expected a texture event, got {other:?}"),
    }
}

#[test]
fn test_execute_document_texture_downscales_above_the_texture_limit() {
    let image = RgbaImage::from_pixel(2049, 1, Rgba([255, 0, 0, 255]));
    let sender = RecordingSender::default();

    let document = ImageDocument::new(image);
    let source = TextureSource {
        layers: document.layers().to_vec(),
        canvas_size: [document.width(), document.height()],
        frozen_ink: None,
        effects: Vec::new(),
    };
    execute_document_texture(
        WindowId::dummy(),
        TextureJobId::next(),
        TextureKey {
            revision: 6,
            omitted_effect: None,
        },
        source,
        [2048, 1],
        2048,
        &sender,
    );

    let events = sender.take();
    match events.as_slice() {
        [AppEvent::DocumentTextureFinished { color_image, .. }] => {
            assert_eq!(
                color_image.size,
                [2048, 1],
                "the converted texture keeps the preview size"
            );
        }
        other => panic!("expected a texture event, got {other:?}"),
    }
}

#[test]
fn test_permission_alert_accept_requests_before_opening_settings() {
    let capture = MockCapture::denying_requests(Reply::PermissionDenied, Reply::PermissionDenied);
    let mut opened = false;

    handle_permission_choice(true, &capture, || {
        assert_eq!(
            capture.request_count(),
            1,
            "the request must be sent before the settings open"
        );
        opened = true;
        Ok(())
    });

    assert_eq!(capture.request_count(), 1, "accepting requests access once");
    assert!(
        opened,
        "accepting opens the settings even when the request fails"
    );
}

#[test]
fn test_permission_alert_cancel_skips_request_and_settings() {
    let capture = MockCapture::new(Reply::PermissionDenied, Reply::PermissionDenied);
    let mut opened = false;

    handle_permission_choice(false, &capture, || {
        opened = true;
        Ok(())
    });

    assert_eq!(
        capture.request_count(),
        0,
        "cancelling must not request access"
    );
    assert!(!opened, "cancelling must not open the settings");
}

#[test]
fn test_permission_alert_requests_access_even_when_settings_cannot_open() {
    let capture = MockCapture::new(Reply::PermissionDenied, Reply::PermissionDenied);

    handle_permission_choice(true, &capture, || {
        Err(std::io::Error::other("no settings pane"))
    });

    assert_eq!(
        capture.request_count(),
        1,
        "the request is still sent when the settings open fails"
    );
}
