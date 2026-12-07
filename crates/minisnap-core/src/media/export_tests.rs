use super::*;
use crate::config::{RecordingExport, VideoFormat, VideoQuality};

fn settings(format: VideoFormat, quality: VideoQuality) -> RecordingExport {
    RecordingExport { format, quality }
}

#[test]
fn test_all_qualities_select_expected_preset() {
    for (quality, preset) in [
        (VideoQuality::Original, "PresetPassthrough"),
        (VideoQuality::Full, "PresetHighestQuality"),
        (VideoQuality::P1080, "Preset1920x1080"),
        (VideoQuality::P720, "Preset1280x720"),
    ] {
        assert_eq!(export_preset(quality), preset);
    }
}

#[test]
fn test_trim_args_keep_fractional_duration() {
    let key = ExportKey {
        start: Duration::from_millis(1500),
        end: Duration::from_millis(3750),
        settings: settings(VideoFormat::Mp4, VideoQuality::P1080),
    };

    let args = export_args(
        Path::new("/tmp/source.mov"),
        Path::new("/tmp/out.mp4"),
        &key,
    );

    assert_eq!(args[0], OsString::from("--source"));
    assert_eq!(args[1], OsString::from("/tmp/source.mov"));
    assert_eq!(args[2], OsString::from("--output"));
    assert_eq!(args[3], OsString::from("/tmp/out.mp4"));
    assert_eq!(args[4], OsString::from("--preset"));
    assert_eq!(args[5], OsString::from("Preset1920x1080"));
    assert_eq!(args[6], OsString::from("--start"));
    assert_eq!(args[7], OsString::from("1.5"));
    assert_eq!(args[8], OsString::from("--duration"));
    assert_eq!(args[9], OsString::from("2.25"));
    assert_eq!(args[10], OsString::from("--replace"));
    assert_eq!(args[11], OsString::from("--progress"));
}

#[test]
fn test_split_cr_progress_reports_percent() {
    let mut buffer = Vec::new();
    let mut reports = Vec::new();

    for chunk in [
        b"noise\rprogress: 12.5% complete\r".as_slice(),
        b"progress: 42.5".as_slice(),
        b"0% complete\rprogress: 100.0% complete\n".as_slice(),
    ] {
        for record in feed_records(&mut buffer, chunk) {
            if let Some(percent) = parse_progress(&record) {
                reports.push(percent);
            }
        }
    }

    assert_eq!(reports, vec![12.5, 42.5, 100.0]);
    assert!(parse_progress(b"no progress here").is_none());
    assert!(parse_progress(b"progress: nope% complete").is_none());
}

#[test]
fn test_seconds_arg_drops_trailing_zeroes_and_keeps_fractions() {
    assert_eq!(seconds_arg(Duration::from_secs(2)), "2");
    assert_eq!(seconds_arg(Duration::from_millis(1500)), "1.5");
    assert_eq!(seconds_arg(Duration::from_millis(250)), "0.25");
    assert_eq!(seconds_arg(Duration::ZERO), "0");
}

#[test]
fn test_partial_output_removes_unfinished_file_on_drop() {
    let dir = std::env::temp_dir().join(format!(
        "minisnap-export-partial-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default()
    ));
    std::fs::create_dir_all(&dir).expect("the test directory is created");
    let path = dir.join("partial.mp4");
    std::fs::write(&path, b"partial").expect("the partial file is written");

    {
        let _guard = PartialOutput::new(path.clone());
    }

    assert!(
        !path.exists(),
        "dropping an unfinished output removes its file"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
