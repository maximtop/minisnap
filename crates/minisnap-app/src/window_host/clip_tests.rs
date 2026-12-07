use super::*;

#[test]
fn test_paused_player_has_no_video_deadline() {
    let now = std::time::Instant::now();
    let interval = std::time::Duration::from_millis(20);

    assert_eq!(video_deadline(false, interval, now), None);
    assert_eq!(video_deadline(true, interval, now), Some(now + interval));
    assert_eq!(
        video_deadline(true, std::time::Duration::ZERO, now),
        Some(now + MIN_VIDEO_FRAME_INTERVAL)
    );
}

#[test]
fn test_next_video_deadline_follows_whether_playback_runs() {
    let now = std::time::Instant::now();
    let interval = std::time::Duration::from_millis(20);

    assert_eq!(
        next_video_deadline(false, Some(interval), now),
        None,
        "a paused window has no deadline even with an interval"
    );
    assert_eq!(
        next_video_deadline(true, Some(interval), now),
        Some(now + interval)
    );
    assert_eq!(
        next_video_deadline(true, None, now),
        None,
        "a window without media has no deadline"
    );
}
