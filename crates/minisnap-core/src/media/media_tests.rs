use super::*;

#[test]
fn test_video_frame_reports_packed_row_width() {
    let frame = VideoFrame {
        width: 7,
        height: 2,
        bgra: vec![0; 7 * 2 * 4],
    };

    assert_eq!(frame.bytes_per_row(), 28);
}
