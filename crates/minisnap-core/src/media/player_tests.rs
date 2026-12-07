use super::*;

#[test]
fn test_padded_bgra_rows_preserve_channels() {
    // Two 2-pixel rows with two padding bytes at the end of each row.
    let source = [
        1, 2, 3, 4, 11, 12, 13, 14, 99, 99, // first row
        5, 6, 7, 8, 15, 16, 17, 18, 99, 99, // second row
    ];

    let packed = pack_rows(&source, 2, 2, 10).expect("the padded frame packs");

    assert_eq!(
        packed,
        vec![1, 2, 3, 4, 11, 12, 13, 14, 5, 6, 7, 8, 15, 16, 17, 18]
    );
}

#[test]
fn test_invalid_frame_extent_returns_error() {
    assert!(
        pack_rows(&[], 0, 1, 0).is_err(),
        "a zero width must be rejected"
    );
    assert!(
        pack_rows(&[], 1, 0, 4).is_err(),
        "a zero height must be rejected"
    );
    assert!(
        pack_rows(&[0; 8], 2, 1, 4).is_err(),
        "a stride below one row must be rejected"
    );
    assert!(
        pack_rows(&[0; 4], 2, 2, 8).is_err(),
        "a short buffer must be rejected"
    );
}

#[test]
fn test_preview_size_keeps_aspect_and_never_enlarges() {
    assert_eq!(preview_size([1920, 1080], [960, 540]), [960, 540]);
    assert_eq!(preview_size([1920, 1080], [640, 640]), [640, 360]);
    assert_eq!(preview_size([1280, 720], [1920, 1080]), [1280, 720]);
    assert_eq!(preview_size([1280, 720], [0, 0]), [1280, 720]);
}

#[test]
fn test_frame_interval_prefers_a_valid_track_duration() {
    // SAFETY: a positive value and timescale make a valid CMTime.
    let minimum = unsafe { CMTime::new(1, 25) };

    assert_eq!(frame_interval(60.0, minimum), Duration::from_millis(40));
    assert_eq!(
        frame_interval(60.0, zero_time()),
        Duration::from_secs_f64(1.0 / 60.0)
    );
    assert_eq!(frame_interval(0.0, zero_time()), DEFAULT_FRAME_INTERVAL);
    assert_eq!(
        frame_interval(f32::NAN, zero_time()),
        DEFAULT_FRAME_INTERVAL
    );
}

#[test]
fn test_effective_size_swaps_a_rotated_track() {
    let identity = CGAffineTransform {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        tx: 0.0,
        ty: 0.0,
    };
    let quarter_turn = CGAffineTransform {
        a: 0.0,
        b: 1.0,
        c: -1.0,
        d: 0.0,
        tx: 0.0,
        ty: 0.0,
    };

    assert_eq!(
        effective_size(CGSize::new(1920.0, 1080.0), identity),
        [1920, 1080]
    );
    assert_eq!(
        effective_size(CGSize::new(1920.0, 1080.0), quarter_turn),
        [1080, 1920]
    );
}
