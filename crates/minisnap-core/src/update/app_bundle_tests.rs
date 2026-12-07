use super::*;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

fn unique_temp_dir(label: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let dir = std::env::temp_dir().join(format!(
        "minisnap-bundle-{label}-{}-{nanos}-{sequence}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("the temp directory is created");
    dir
}

struct FakePlist {
    value: Result<String, String>,
}

impl PlistReader for FakePlist {
    fn read(&self, _plist: &Path, _key: &str) -> Result<String, UpdateError> {
        match &self.value {
            Ok(value) => Ok(value.clone()),
            Err(message) => Err(UpdateError::ToolFailed {
                tool: "plutil",
                detail: message.clone(),
            }),
        }
    }
}

fn version(value: &str) -> AppVersion {
    AppVersion::parse(value).expect("the test version parses")
}

#[test]
fn test_bundled_nightly_reads_stamped_version() {
    let dir = unique_temp_dir("nightly");
    let app = dir.join("minisnap.app");
    let executable = app.join("Contents/MacOS/minisnap-app");
    std::fs::create_dir_all(executable.parent().expect("the executable has a parent"))
        .expect("the bundle directories are created");
    std::fs::write(app.join("Contents/Info.plist"), "<plist/>")
        .expect("the bundle plist is written");

    let root = app_bundle_root(&executable).expect("the bundle root is found");
    assert_eq!(root, app);

    let reader = FakePlist {
        value: Ok("0.1.0-nightly.20261204.7".to_string()),
    };
    let parsed = running_version(Some(root.as_path()), "9.9.9", &reader)
        .expect("the stamped nightly version is read");

    assert_eq!(parsed, version("0.1.0-nightly.20261204.7"));
    assert!(parsed.is_nightly());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_unbundled_version_uses_package_version() {
    let dir = unique_temp_dir("unbundled");
    let executable = dir.join("target/debug/minisnap-app");
    std::fs::create_dir_all(executable.parent().expect("the executable has a parent"))
        .expect("the executable directory is created");

    assert_eq!(
        app_bundle_root(&executable),
        None,
        "an executable outside a `.app` has no bundle root"
    );

    let reader = FakePlist {
        value: Err("the reader must not be used".to_string()),
    };
    let parsed = running_version(None, "0.1.0", &reader)
        .expect("the package version is used when unbundled");

    assert_eq!(parsed, version("0.1.0"));
    assert!(!parsed.is_nightly());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_unset_channel_follows_running_build() {
    let nightly = version("0.1.0-nightly.20261204.1");
    let stable = version("0.1.0");

    assert_eq!(effective_channel(None, &nightly), UpdateChannel::Nightly);
    assert_eq!(effective_channel(None, &stable), UpdateChannel::Stable);
    assert_eq!(
        effective_channel(Some(UpdateChannel::Stable), &nightly),
        UpdateChannel::Stable,
        "an explicit channel must win over the running build"
    );
    assert_eq!(
        effective_channel(Some(UpdateChannel::Nightly), &stable),
        UpdateChannel::Nightly
    );
}

#[test]
fn test_broken_bundle_version_is_an_error() {
    let dir = unique_temp_dir("broken");
    let root = dir.join("minisnap.app");
    std::fs::create_dir_all(root.join("Contents")).expect("the bundle directories are created");
    std::fs::write(root.join("Contents/Info.plist"), "<plist/>")
        .expect("the bundle plist is written");

    let reader = FakePlist {
        value: Err("CFBundleShortVersionString is missing".to_string()),
    };
    let result = running_version(Some(root.as_path()), "0.1.0", &reader);

    assert!(
        matches!(result, Err(UpdateError::ToolFailed { .. })),
        "an unreadable bundle plist must not identify the build as stable"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_updates_enabled_requires_a_writable_bundle() {
    assert!(
        !updates_enabled(None),
        "an unbundled executable must never install updates"
    );

    let root = unique_temp_dir("enabled");
    let file = root.join("minisnap-app");
    std::fs::write(&file, b"binary").expect("the unbundled executable is written");
    assert!(
        !updates_enabled(Some(file.as_path())),
        "a plain executable is not a bundle"
    );

    let app = root.join("minisnap.app");
    std::fs::create_dir_all(&app).expect("the app bundle directory is created");
    assert!(
        updates_enabled(Some(app.as_path())),
        "a bundle in a writable directory may install updates"
    );

    let readonly = root.join("readonly");
    std::fs::create_dir_all(&readonly).expect("the read-only directory is created");
    let readonly_app = readonly.join("minisnap.app");
    std::fs::create_dir_all(&readonly_app).expect("the read-only bundle is created");
    let mut permissions = std::fs::metadata(&readonly)
        .expect("the directory has metadata")
        .permissions();
    permissions.set_mode(0o500);
    std::fs::set_permissions(&readonly, permissions).expect("the directory becomes read-only");
    assert!(
        !updates_enabled(Some(readonly_app.as_path())),
        "an unwritable parent directory disables updates"
    );
    let mut permissions = std::fs::metadata(&readonly)
        .expect("the directory has metadata")
        .permissions();
    permissions.set_mode(0o700);
    std::fs::set_permissions(&readonly, permissions).expect("the directory is writable again");

    let _ = std::fs::remove_dir_all(&root);
}
