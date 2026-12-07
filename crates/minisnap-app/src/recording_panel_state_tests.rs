use super::*;

#[test]
fn test_format_elapsed_shows_whole_minutes_and_seconds() {
    assert_eq!(format_elapsed(Duration::ZERO), "0:00");
    assert_eq!(format_elapsed(Duration::from_millis(999)), "0:00");
    assert_eq!(format_elapsed(Duration::from_secs(5)), "0:05");
    assert_eq!(format_elapsed(Duration::from_secs(59)), "0:59");
    assert_eq!(format_elapsed(Duration::from_secs(60)), "1:00");
    assert_eq!(format_elapsed(Duration::from_secs(65)), "1:05");
    assert_eq!(format_elapsed(Duration::from_secs(605)), "10:05");
    assert_eq!(
        format_elapsed(Duration::from_secs(4_500)),
        "75:00",
        "hours stay in the minutes field"
    );
}

#[test]
fn test_until_next_second_lands_past_the_next_whole_second() {
    for elapsed in [
        Duration::ZERO,
        Duration::from_millis(250),
        Duration::from_millis(999),
        Duration::from_secs(2),
        Duration::from_nanos(1_999_999_999),
    ] {
        let delay = until_next_second(elapsed);
        let boundary = Duration::from_secs(elapsed.as_secs() + 1);

        assert!(
            elapsed + delay > boundary,
            "the next frame must land past {boundary:?}: {elapsed:?} + {delay:?}"
        );
    }
}

#[test]
fn test_panel_state_counts_from_its_start() {
    let start = Instant::now();
    let panel = PanelState::new(start);

    assert_eq!(panel.elapsed(start), Duration::ZERO);
    assert_eq!(
        panel.elapsed(start + Duration::from_secs(65)),
        Duration::from_secs(65)
    );
    let earlier = start
        .checked_sub(Duration::from_secs(1))
        .expect("one second before the start is representable");
    assert_eq!(
        panel.elapsed(earlier),
        Duration::ZERO,
        "a clock that appears to run backwards clamps at the start"
    );
}
