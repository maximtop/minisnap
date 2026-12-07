use super::*;

fn release(major: u32, minor: u32, patch: u32) -> ReleaseVersion {
    ReleaseVersion {
        major,
        minor,
        patch,
    }
}

fn date(year: u16, month: u8, day: u8) -> NightlyDate {
    NightlyDate { year, month, day }
}

fn parse(value: &str) -> AppVersion {
    AppVersion::parse(value).expect("the version should parse")
}

#[test]
fn test_parse_stable_accepts_tag_and_plain_forms() {
    let plain = parse("0.1.0");
    assert_eq!(plain, AppVersion::Stable(release(0, 1, 0)));
    assert_eq!(parse("v0.1.0"), plain);
}

#[test]
fn test_parse_nightly_accepts_tag_and_short_version() {
    let short = parse("0.1.0-nightly.20261204.1");
    assert_eq!(
        short,
        AppVersion::Nightly {
            release: release(0, 1, 0),
            date: date(2026, 12, 4),
            number: 1,
        }
    );
    assert_eq!(parse("v0.1.0-nightly.20261204.1"), short);
}

#[test]
fn test_parse_rejects_empty_malformed_and_impossible_dates() {
    assert!(matches!(AppVersion::parse(""), Err(VersionError::Empty)));
    assert!(AppVersion::parse("0.1").is_err());
    assert!(AppVersion::parse("v0.1.0-nightly.20261204").is_err());
    assert!(AppVersion::parse("v0.1.0-nightly.2026124.1").is_err());
    assert!(AppVersion::parse("v0.1.0-nightly.20260230.1").is_err());
    assert!(AppVersion::parse("v0.1.0-nightly.20261304.1").is_err());
    assert!(AppVersion::parse("v0.1.0-nightly.20261204.100").is_err());
}

#[test]
fn test_parse_rejects_nightly_number_zero() {
    let error = AppVersion::parse("v0.1.0-nightly.20261204.0")
        .expect_err("a zero nightly number must be rejected");

    assert!(matches!(error, VersionError::NumberZero));
}

#[test]
fn test_parse_keeps_the_number_in_the_too_large_error() {
    for value in ["100", "300"] {
        let input = format!("v0.1.0-nightly.20261204.{value}");
        let error =
            AppVersion::parse(&input).expect_err("a number above the limit must be rejected");

        assert!(
            matches!(&error, VersionError::NumberTooLarge(number) if number == value),
            "the error should keep the parsed number"
        );
        assert!(
            error.to_string().contains("99"),
            "the message should name the limit"
        );
    }
}

#[test]
fn test_tag_and_short_version_round_trip() {
    for value in ["v0.1.0", "v0.1.0-nightly.20261204.1"] {
        let version = parse(value);
        assert_eq!(version.tag(), value);
        assert_eq!(parse(&version.short_version()), version);
    }
}

#[test]
fn test_stable_sorts_above_its_nightlies_and_below_next_release() {
    let nightly = parse("v1.0.0-nightly.20261204.9");
    let stable = parse("v1.0.0");
    let next_release = parse("v1.0.1-nightly.20260101.1");

    assert!(nightly < stable);
    assert!(stable < next_release);
}

#[test]
fn test_nightlies_sort_by_date_then_number() {
    let earlier_date = parse("v1.0.0-nightly.20261203.9");
    let later_date = parse("v1.0.0-nightly.20261204.1");
    let later_number = parse("v1.0.0-nightly.20261204.2");

    assert!(earlier_date < later_date);
    assert!(later_date < later_number);
}

#[test]
fn test_bundle_version_encodes_date_and_number() {
    assert_eq!(
        parse("v0.1.0-nightly.20261204.1").bundle_version(),
        Some(2026120401)
    );
    assert_eq!(
        parse("v0.1.0-nightly.20261204.42").bundle_version(),
        Some(2026120442)
    );
}

#[test]
fn test_bundle_version_is_absent_for_stable() {
    assert_eq!(parse("v0.1.0").bundle_version(), None);
    assert!(!parse("v0.1.0").is_nightly());
}

#[test]
fn test_next_nightly_starts_at_one_without_tags() {
    let next = AppVersion::next_nightly(release(0, 1, 0), date(2026, 12, 4), &[])
        .expect("the first nightly should allocate");

    assert_eq!(
        next,
        AppVersion::Nightly {
            release: release(0, 1, 0),
            date: date(2026, 12, 4),
            number: 1,
        }
    );
}

#[test]
fn test_next_nightly_increments_past_the_highest_number_for_the_date() {
    let tags = [
        "v0.1.0-nightly.20261204.2".to_string(),
        "v0.1.0-nightly.20261204.7".to_string(),
        "v0.1.0-nightly.20261204.3".to_string(),
    ];

    let next = AppVersion::next_nightly(release(0, 1, 0), date(2026, 12, 4), &tags)
        .expect("the next nightly should allocate");

    assert_eq!(
        next,
        AppVersion::Nightly {
            release: release(0, 1, 0),
            date: date(2026, 12, 4),
            number: 8,
        }
    );
}

#[test]
fn test_next_nightly_counts_every_base_and_ignores_other_dates_and_stable_tags() {
    let tags = [
        "v0.1.0-nightly.20261203.9".to_string(),
        "v0.2.0-nightly.20261204.4".to_string(),
        "v0.1.0-nightly.20261204.2".to_string(),
        "v0.2.0".to_string(),
    ];

    let next = AppVersion::next_nightly(release(0, 1, 0), date(2026, 12, 4), &tags)
        .expect("a base bump must not restart the nightly number");

    assert_eq!(
        next,
        AppVersion::Nightly {
            release: release(0, 1, 0),
            date: date(2026, 12, 4),
            number: 5,
        }
    );
}

#[test]
fn test_next_nightly_rejects_malformed_tag() {
    let tag = "v0.1.0-nightly.2026124.1";
    let tags = [tag.to_string()];

    let error = AppVersion::next_nightly(release(0, 1, 0), date(2026, 12, 4), &tags)
        .expect_err("a malformed nightly tag must not be skipped silently");

    assert!(
        error.to_string().contains(tag),
        "the error should name the offending tag"
    );
}

#[test]
fn test_next_nightly_reports_the_attempted_number() {
    let tags = ["v0.1.0-nightly.20261204.99".to_string()];

    let error = AppVersion::next_nightly(release(0, 1, 0), date(2026, 12, 4), &tags)
        .expect_err("the nightly number must stay within the limit");

    assert!(
        error.to_string().contains("100"),
        "the error should name the attempted number"
    );
}
