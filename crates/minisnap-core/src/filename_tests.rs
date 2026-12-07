use super::*;
use chrono::TimeZone;

fn fixed_time() -> DateTime<Local> {
    Local
        .with_ymd_and_hms(2026, 3, 9, 7, 5, 4)
        .single()
        .expect("the timestamp is unambiguous")
}

#[test]
fn test_screenshot_filename_expands_every_token() {
    assert_eq!(
        screenshot_filename(
            "%Y_%y_%m_%d_%H_%M_%S_%R",
            fixed_time(),
            0xABCDE,
            FileExtension::Png
        ),
        "2026_26_03_09_07_05_04_abcde.png"
    );
}

#[test]
fn test_screenshot_filename_default_template_formats_time_and_masks_random_to_five_symbols() {
    assert_eq!(
        screenshot_filename(
            DEFAULT_FILENAME_TEMPLATE,
            fixed_time(),
            0xab,
            FileExtension::Png
        ),
        "minisnap-20260309-070504-000ab.png"
    );
    assert_eq!(
        screenshot_filename(
            DEFAULT_FILENAME_TEMPLATE,
            fixed_time(),
            0xFFFF_FFFF,
            FileExtension::Png
        ),
        "minisnap-20260309-070504-fffff.png"
    );
}

#[test]
fn test_screenshot_filename_replaces_unsupported_characters_with_dashes() {
    let png = FileExtension::Png;
    assert_eq!(screenshot_filename("%W", fixed_time(), 0, png), "-W.png");
    assert_eq!(
        screenshot_filename("100%", fixed_time(), 0, png),
        "100-.png"
    );
    assert_eq!(screenshot_filename("a b", fixed_time(), 0, png), "a-b.png");
    assert_eq!(screenshot_filename("a/b", fixed_time(), 0, png), "a-b.png");
    assert_eq!(screenshot_filename("a\\b", fixed_time(), 0, png), "a-b.png");
    assert_eq!(
        screenshot_filename("снимок", fixed_time(), 0, png),
        "------.png"
    );
}

#[test]
fn test_screenshot_filename_falls_back_to_default_for_empty_results() {
    let expected = screenshot_filename(
        DEFAULT_FILENAME_TEMPLATE,
        fixed_time(),
        0xab,
        FileExtension::Png,
    );

    for template in ["", "   ", ".png"] {
        assert_eq!(
            screenshot_filename(template, fixed_time(), 0xab, FileExtension::Png),
            expected,
            "`{template:?}` must fall back to the default template"
        );
    }
}

#[test]
fn test_screenshot_filename_strips_one_existing_png_suffix() {
    let png = FileExtension::Png;
    assert_eq!(
        screenshot_filename("shot.png", fixed_time(), 0, png),
        "shot.png"
    );
    assert_eq!(
        screenshot_filename("shot.PNG", fixed_time(), 0, png),
        "shot.png"
    );
    assert_eq!(
        screenshot_filename("shot.png.PNG", fixed_time(), 0, png),
        "shot.png.png"
    );
}

#[test]
fn test_video_names_replace_legacy_png_suffix() {
    let mp4 = FileExtension::Mp4;
    let mov = FileExtension::Mov;

    assert_eq!(
        screenshot_filename("shot.png", fixed_time(), 0, mp4),
        "shot.mp4"
    );
    assert_eq!(
        screenshot_filename("shot.PNG", fixed_time(), 0, mov),
        "shot.mov"
    );
    assert_eq!(
        screenshot_filename("shot.mov", fixed_time(), 0, mp4),
        "shot.mp4"
    );
    assert_eq!(
        screenshot_filename("shot.MP4", fixed_time(), 0, mov),
        "shot.mov"
    );
    assert_eq!(
        screenshot_filename("shot.png.mov", fixed_time(), 0, mp4),
        "shot.png.mp4"
    );
    assert_eq!(
        screenshot_filename("minisnap-%R", fixed_time(), 0xabcde, mov),
        "minisnap-abcde.mov"
    );
}

#[test]
fn test_video_names_keep_a_non_video_suffix() {
    assert_eq!(
        screenshot_filename("shot.jpg", fixed_time(), 0, FileExtension::Mp4),
        "shot.jpg.mp4"
    );
    assert_eq!(
        screenshot_filename("shot.webm", fixed_time(), 0, FileExtension::Mov),
        "shot.webm.mov"
    );
}

#[test]
fn test_next_screenshot_filename_renders_the_requested_template() {
    let name = next_screenshot_filename("shot-%R", FileExtension::Png);

    assert!(name.starts_with("shot-"), "unexpected {name}");
    assert!(name.ends_with(".png"), "unexpected {name}");
    assert_eq!(name.len(), "shot-00000.png".len());
}

#[test]
fn test_next_screenshot_filename_uses_the_requested_extension() {
    let name = next_screenshot_filename("shot-%R", FileExtension::Mov);

    assert!(name.starts_with("shot-"), "unexpected {name}");
    assert!(name.ends_with(".mov"), "unexpected {name}");
    assert_eq!(name.len(), "shot-00000.mov".len());
}
