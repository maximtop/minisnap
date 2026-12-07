use super::*;

#[test]
fn test_thumbnail_times_stay_before_end() {
    let duration = Duration::from_secs(10);
    let times = thumbnail_times(duration, 5);

    assert_eq!(times.len(), 5);
    assert!(
        times.iter().all(|time| *time < duration),
        "no thumbnail may sit at the end: {times:?}"
    );
    assert!(
        times.windows(2).all(|pair| pair[0] < pair[1]),
        "thumbnails must be ordered: {times:?}"
    );
    assert_eq!(times[0], Duration::from_secs(1));
    assert_eq!(times[4], Duration::from_secs(9));
}

#[test]
fn test_thumbnail_times_handle_one_thumbnail_and_an_empty_request() {
    assert_eq!(
        thumbnail_times(Duration::from_secs(4), 1),
        vec![Duration::from_secs(2)]
    );
    assert!(thumbnail_times(Duration::from_secs(4), 0).is_empty());
    assert!(thumbnail_times(Duration::ZERO, 3).is_empty());
}
