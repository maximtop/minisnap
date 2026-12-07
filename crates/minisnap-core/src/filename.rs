use chrono::{DateTime, Datelike, Local, Timelike};

/// Filename template applied when the user has not set one.
pub const DEFAULT_FILENAME_TEMPLATE: &str = "minisnap-%Y%m%d-%H%M%S-%R";

/// Trailing suffix of a rendered screenshot filename.
const PNG_SUFFIX: &str = ".png";

/// Fixed random value used by the Preferences preview so it does not flicker.
const PREVIEW_RANDOM: u32 = 0xABCDE;

/// Extension of a filename built from the user's template.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileExtension {
    /// A PNG screenshot.
    Png,
    /// An MPEG-4 recording.
    Mp4,
    /// A QuickTime recording.
    Mov,
}

impl FileExtension {
    /// Extension without the leading dot.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Mp4 => "mp4",
            Self::Mov => "mov",
        }
    }

    /// Extension with the leading dot.
    fn suffix(self) -> String {
        format!(".{}", self.as_str())
    }
}

/// Build a capture or recording filename with `ext` from a template. Never
/// fails.
pub fn screenshot_filename(
    template: &str,
    now: DateTime<Local>,
    random: u32,
    ext: FileExtension,
) -> String {
    let expanded = expand_tokens(template.trim(), &now, random);
    let sanitized: String = expanded
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-') {
                character
            } else {
                '-'
            }
        })
        .collect();
    let stripped = strip_known_suffix(&sanitized, ext);

    if stripped.is_empty() {
        return screenshot_filename(DEFAULT_FILENAME_TEMPLATE, now, random, ext);
    }

    format!("{stripped}{}", ext.suffix())
}

/// [`screenshot_filename`] for the current local time and a fresh random value.
pub fn next_screenshot_filename(template: &str, ext: FileExtension) -> String {
    screenshot_filename(template, Local::now(), rand::random::<u32>(), ext)
}

/// [`screenshot_filename`] for the current local time and a fixed sample random
/// value, for the Preferences preview (so the preview does not flicker).
pub fn preview_filename(template: &str, ext: FileExtension) -> String {
    screenshot_filename(template, Local::now(), PREVIEW_RANDOM, ext)
}

/// Expand the supported `%` tokens. A `%` that starts no token is copied as is.
fn expand_tokens(template: &str, now: &DateTime<Local>, random: u32) -> String {
    let mut output = String::with_capacity(template.len());
    let mut characters = template.chars().peekable();

    while let Some(character) = characters.next() {
        if character != '%' {
            output.push(character);
            continue;
        }

        let value = match characters.peek() {
            Some('Y') => format!("{:04}", now.year()),
            Some('y') => format!("{:02}", now.year().rem_euclid(100)),
            Some('m') => format!("{:02}", now.month()),
            Some('d') => format!("{:02}", now.day()),
            Some('H') => format!("{:02}", now.hour()),
            Some('M') => format!("{:02}", now.minute()),
            Some('S') => format!("{:02}", now.second()),
            Some('R') => format!("{:05x}", random & 0xF_FFFF),
            Some(_) | None => {
                output.push('%');
                continue;
            }
        };
        characters.next();
        output.push_str(&value);
    }

    output
}

/// Remove one trailing extension that the template may already carry.
///
/// A screenshot only replaces a trailing `.png`, keeping the old behaviour
/// where `shot.jpg.png` keeps the `.jpg`. A video also replaces an old video
/// suffix, so `shot.mov` exported as MP4 becomes `shot.mp4`.
fn strip_known_suffix(value: &str, ext: FileExtension) -> &str {
    let suffixes: &[&str] = match ext {
        FileExtension::Png => &[PNG_SUFFIX],
        FileExtension::Mp4 | FileExtension::Mov => &[PNG_SUFFIX, ".mp4", ".mov"],
    };

    suffixes
        .iter()
        .find_map(|suffix| strip_suffix_ignore_ascii_case(value, suffix))
        .unwrap_or(value)
}

/// Remove one trailing `suffix` in any ASCII casing.
///
/// The check goes through `str::get`, so a suffix length that would split a
/// multi-byte character leaves the value untouched instead of panicking.
fn strip_suffix_ignore_ascii_case<'a>(value: &'a str, suffix: &str) -> Option<&'a str> {
    let prefix_len = value.len().checked_sub(suffix.len())?;
    let tail = value.get(prefix_len..)?;
    tail.eq_ignore_ascii_case(suffix)
        .then_some(&value[..prefix_len])
}

#[cfg(test)]
#[path = "filename_tests.rs"]
mod tests;
