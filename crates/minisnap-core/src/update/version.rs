use std::cmp::Ordering;
use std::fmt;

use chrono::NaiveDate;

/// Largest nightly number allowed for one date.
pub const MAX_NIGHTLY_NUMBER: u8 = 99;

/// Separator between a release version and its nightly date.
const NIGHTLY_INFIX: &str = "-nightly.";

/// Prefix of a release tag.
const TAG_PREFIX: char = 'v';

/// Characters in a `YYYYMMDD` date.
const DATE_LENGTH: usize = 8;

/// Multiplier that packs a nightly number into `CFBundleVersion`.
const BUNDLE_VERSION_SCALE: u32 = 100;

/// Multiplier that packs a day into the date part of `CFBundleVersion`.
const DAY_SCALE: u64 = 100;

/// Multiplier that packs a year into the date part of `CFBundleVersion`.
const YEAR_SCALE: u64 = 10_000;

/// A stable `X.Y.Z` release version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ReleaseVersion {
    /// Incremented for incompatible releases.
    pub major: u32,
    /// Incremented for compatible features.
    pub minor: u32,
    /// Incremented for compatible fixes.
    pub patch: u32,
}

/// A UTC calendar date written `YYYYMMDD`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct NightlyDate {
    /// Four-digit calendar year.
    pub year: u16,
    /// Month from 1 to 12.
    pub month: u8,
    /// Day of the month from 1 to 31.
    pub day: u8,
}

/// An app version: one stable release or one nightly prerelease of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppVersion {
    /// A stable `X.Y.Z` release.
    Stable(ReleaseVersion),
    /// One nightly prerelease of a release.
    Nightly {
        /// The release the nightly belongs to.
        release: ReleaseVersion,
        /// The UTC date the nightly was built for.
        date: NightlyDate,
        /// The build number within that date.
        number: u8,
    },
}

/// Reasons a version string could not be used.
#[derive(Debug, thiserror::Error)]
pub enum VersionError {
    /// The input was empty.
    #[error("the version is empty")]
    Empty,
    /// The input did not have a stable or nightly version shape.
    #[error("the version `{0}` is not recognised")]
    Unrecognised(String),
    /// The date was not a valid `YYYYMMDD` calendar date.
    #[error("`{0}` is not a valid UTC date")]
    InvalidDate(String),
    /// The nightly number was zero.
    #[error("the nightly number must be at least 1")]
    NumberZero,
    /// The nightly number was above [`MAX_NIGHTLY_NUMBER`].
    #[error("the nightly number {0} is above {MAX_NIGHTLY_NUMBER}")]
    NumberTooLarge(String),
    /// A tag in the nightly allocation input could not be parsed.
    #[error("the tag `{tag}` is not a valid version: {message}")]
    InvalidTag {
        /// The offending tag.
        tag: String,
        /// The parse failure for that tag.
        message: String,
    },
}

impl ReleaseVersion {
    /// Parse a stable `X.Y.Z` version without a leading `v`.
    pub fn parse(value: &str) -> Result<Self, VersionError> {
        let mut parts = value.split('.');
        let mut next_part = || {
            parts
                .next()
                .ok_or_else(|| VersionError::Unrecognised(value.to_string()))
        };

        let major = parse_release_part(next_part()?, value)?;
        let minor = parse_release_part(next_part()?, value)?;
        let patch = parse_release_part(next_part()?, value)?;
        if parts.next().is_some() {
            return Err(VersionError::Unrecognised(value.to_string()));
        }

        Ok(Self {
            major,
            minor,
            patch,
        })
    }
}

impl NightlyDate {
    /// Parse a UTC date written `YYYYMMDD`.
    pub fn parse(value: &str) -> Result<Self, VersionError> {
        if value.len() != DATE_LENGTH || !value.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(VersionError::InvalidDate(value.to_string()));
        }

        let year = value[..4]
            .parse::<u16>()
            .map_err(|_| VersionError::InvalidDate(value.to_string()))?;
        let month = value[4..6]
            .parse::<u8>()
            .map_err(|_| VersionError::InvalidDate(value.to_string()))?;
        let day = value[6..]
            .parse::<u8>()
            .map_err(|_| VersionError::InvalidDate(value.to_string()))?;

        if NaiveDate::from_ymd_opt(i32::from(year), u32::from(month), u32::from(day)).is_none() {
            return Err(VersionError::InvalidDate(value.to_string()));
        }

        Ok(Self { year, month, day })
    }
}

impl AppVersion {
    /// Parse a short version or a tag, accepting an optional leading `v`.
    pub fn parse(value: &str) -> Result<Self, VersionError> {
        if value.is_empty() {
            return Err(VersionError::Empty);
        }

        let trimmed = value.strip_prefix(TAG_PREFIX).unwrap_or(value);
        let Some((release, rest)) = trimmed.split_once(NIGHTLY_INFIX) else {
            return Ok(Self::Stable(ReleaseVersion::parse(trimmed)?));
        };

        let (date, number) = rest
            .split_once('.')
            .ok_or_else(|| VersionError::Unrecognised(value.to_string()))?;

        Ok(Self::Nightly {
            release: ReleaseVersion::parse(release)?,
            date: NightlyDate::parse(date)?,
            number: parse_nightly_number(number, value)?,
        })
    }

    /// The release tag for this version, with the `v` prefix.
    pub fn tag(&self) -> String {
        format!("{TAG_PREFIX}{}", self.short_version())
    }

    /// The version string without the tag's `v` prefix.
    pub fn short_version(&self) -> String {
        match self {
            Self::Stable(release) => release.to_string(),
            Self::Nightly {
                release,
                date,
                number,
            } => format!("{release}{NIGHTLY_INFIX}{date}.{number}"),
        }
    }

    /// The `CFBundleVersion` of a nightly: `<YYYYMMDD>*100+N`.
    ///
    /// Returns `None` for stable versions and for a date too large for the
    /// 32-bit field.
    pub fn bundle_version(&self) -> Option<u32> {
        let Self::Nightly { date, number, .. } = self else {
            return None;
        };

        let date_value = u64::from(date.year) * YEAR_SCALE
            + u64::from(date.month) * DAY_SCALE
            + u64::from(date.day);
        let value = date_value * u64::from(BUNDLE_VERSION_SCALE) + u64::from(*number);

        u32::try_from(value).ok()
    }

    /// Whether this is a nightly prerelease rather than a stable release.
    pub fn is_nightly(&self) -> bool {
        matches!(self, Self::Nightly { .. })
    }

    /// Allocate the next nightly `number` for `date`.
    ///
    /// `tags` may contain stable tags, which are ignored. A tag that does not
    /// parse is an error. The highest number for the date counts from every
    /// base release, because `CFBundleVersion` ignores the base.
    pub fn next_nightly(
        base: ReleaseVersion,
        date: NightlyDate,
        tags: &[String],
    ) -> Result<Self, VersionError> {
        let mut highest = 0;
        for tag in tags {
            let parsed = Self::parse(tag).map_err(|error| VersionError::InvalidTag {
                tag: tag.clone(),
                message: error.to_string(),
            })?;
            let Self::Nightly {
                date: tag_date,
                number,
                ..
            } = parsed
            else {
                continue;
            };

            if tag_date == date {
                highest = highest.max(number);
            }
        }

        let attempted = highest + 1;
        if attempted > MAX_NIGHTLY_NUMBER {
            return Err(VersionError::NumberTooLarge(attempted.to_string()));
        }
        let number = attempted;

        Ok(Self::Nightly {
            release: base,
            date,
            number,
        })
    }
}

impl PartialOrd for AppVersion {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for AppVersion {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Stable(left), Self::Stable(right)) => left.cmp(right),
            (Self::Stable(left), Self::Nightly { release, .. }) => {
                left.cmp(release).then(Ordering::Greater)
            }
            (Self::Nightly { release, .. }, Self::Stable(right)) => {
                release.cmp(right).then(Ordering::Less)
            }
            (
                Self::Nightly {
                    release: left_release,
                    date: left_date,
                    number: left_number,
                },
                Self::Nightly {
                    release: right_release,
                    date: right_date,
                    number: right_number,
                },
            ) => left_release
                .cmp(right_release)
                .then(left_date.cmp(right_date))
                .then(left_number.cmp(right_number)),
        }
    }
}

impl fmt::Display for ReleaseVersion {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

impl fmt::Display for NightlyDate {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{:04}{:02}{:02}",
            self.year, self.month, self.day
        )
    }
}

fn parse_release_part(part: &str, whole: &str) -> Result<u32, VersionError> {
    if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(VersionError::Unrecognised(whole.to_string()));
    }

    part.parse::<u32>()
        .map_err(|_| VersionError::Unrecognised(whole.to_string()))
}

fn parse_nightly_number(value: &str, whole: &str) -> Result<u8, VersionError> {
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(VersionError::Unrecognised(whole.to_string()));
    }

    let Ok(number) = value.parse::<u8>() else {
        return Err(VersionError::NumberTooLarge(value.to_string()));
    };
    if number == 0 {
        return Err(VersionError::NumberZero);
    }
    if number > MAX_NIGHTLY_NUMBER {
        return Err(VersionError::NumberTooLarge(value.to_string()));
    }

    Ok(number)
}

#[cfg(test)]
#[path = "version_tests.rs"]
mod tests;
