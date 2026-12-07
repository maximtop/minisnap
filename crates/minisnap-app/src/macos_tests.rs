use super::*;

#[test]
fn test_menu_ids_maps_each_item_to_expected_action() {
    let ids = MenuIds::standard();

    assert_eq!(
        ids.action_for(&ids.capture_area),
        Some(MenuAction::CaptureArea)
    );
    assert_eq!(
        ids.action_for(&ids.capture_fullscreen),
        Some(MenuAction::CaptureFullscreen)
    );
    assert_eq!(
        ids.action_for(&ids.record_area),
        Some(MenuAction::RecordArea)
    );
    assert_eq!(
        ids.action_for(&ids.record_fullscreen),
        Some(MenuAction::RecordFullscreen)
    );
    assert_eq!(
        ids.action_for(&ids.stop_recording),
        Some(MenuAction::StopRecording)
    );
    assert_eq!(
        ids.action_for(&ids.open_clipboard),
        Some(MenuAction::OpenClipboard)
    );
    assert_eq!(
        ids.action_for(&ids.open_last_image),
        Some(MenuAction::OpenLastImage)
    );
    assert_eq!(
        ids.action_for(&ids.check_for_updates),
        Some(MenuAction::CheckForUpdates)
    );
    assert_eq!(
        ids.action_for(&ids.preferences),
        Some(MenuAction::Preferences)
    );
    assert_ne!(ids.preferences, ids.app_preferences);
    assert_eq!(
        ids.action_for(&ids.app_preferences),
        Some(MenuAction::Preferences)
    );
    assert_eq!(ids.action_for(&ids.quit), Some(MenuAction::Quit));
    assert_eq!(ids.action_for(&MenuId::new("unknown-item")), None);
}

#[test]
fn test_hotkey_to_accelerator_maps_modifiers_and_keys() {
    let area = hotkey_to_accelerator("⌥⌘5").expect("the default area hotkey converts");
    assert_eq!(area.key(), Code::Digit5);
    assert_eq!(area.modifiers(), Modifiers::ALT | Modifiers::SUPER);

    let fullscreen = hotkey_to_accelerator("Cmd+Shift+F12").expect("a named hotkey converts");
    assert_eq!(fullscreen.key(), Code::F12);
    assert_eq!(fullscreen.modifiers(), Modifiers::SUPER | Modifiers::SHIFT);

    assert_eq!(hotkey_to_accelerator("Hyper+5"), None);
    assert_eq!(hotkey_to_accelerator(""), None);
}

#[test]
fn test_missing_reveal_target_reports_the_absent_file() {
    let path = std::env::temp_dir().join(format!("minisnap-reveal-missing-{}", std::process::id()));

    let message = missing_reveal_target(&path).expect("a missing file is an error");

    assert!(
        message.contains(&path.display().to_string()),
        "the error names the file the user clicked"
    );
}

#[test]
fn test_existing_reveal_target_is_accepted() {
    let dir = std::env::temp_dir().join(format!("minisnap-reveal-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("the temporary directory is created");
    let path = dir.join("clip.mp4");
    std::fs::write(&path, b"clip").expect("the temporary file is written");

    let missing = missing_reveal_target(&path);

    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(missing, None, "a file that still exists can be revealed");
}

#[test]
fn test_record_ids_route_to_shortcuts() {
    let bindings = HotkeyBindings {
        capture_area_id: 4_294_967_295,
        capture_fullscreen_id: 65_536,
        record_area_id: 1_024,
        record_fullscreen_id: 2_048,
        warnings: Vec::new(),
    };

    assert_eq!(
        bindings.kind_for(bindings.capture_area_id),
        Some(ShortcutKind::CaptureArea)
    );
    assert_eq!(
        bindings.kind_for(bindings.capture_fullscreen_id),
        Some(ShortcutKind::CaptureFullscreen)
    );
    assert_eq!(
        bindings.kind_for(bindings.record_area_id),
        Some(ShortcutKind::RecordArea)
    );
    assert_eq!(
        bindings.kind_for(bindings.record_fullscreen_id),
        Some(ShortcutKind::RecordFullscreen)
    );
    assert_eq!(bindings.kind_for(3), None);
}

#[test]
fn test_cursor_display_converts_appkit_points_to_capture_points() {
    let screens = [[0.0, 0.0, 1440.0, 900.0], [-1280.0, -200.0, 1280.0, 1024.0]];

    let main = cursor_display_from([100.0, 800.0], 900.0, &screens)
        .expect("the pointer is on the main display");
    assert_eq!(
        main.capture_frame,
        ScreenRect {
            x: 0,
            y: 0,
            width: 1440,
            height: 900,
        }
    );
    assert_eq!(
        main.appkit_frame, screens[0],
        "the AppKit frame must travel with the capture rectangle"
    );
    assert_eq!(
        main.pointer,
        Some([100.0, 100.0]),
        "the pointer is local to the display"
    );

    let left = cursor_display_from([-100.0, 300.0], 900.0, &screens)
        .expect("the pointer is on the left display");
    assert_eq!(
        left.capture_frame,
        ScreenRect {
            x: -1280,
            y: 76,
            width: 1280,
            height: 1024,
        }
    );
    assert_eq!(
        left.pointer,
        Some([1180.0, 524.0]),
        "the local pointer keeps the display's own top edge"
    );

    assert_eq!(cursor_display_from([3000.0, 300.0], 900.0, &screens), None);
}

#[test]
fn test_cursor_display_uses_the_primary_height_with_a_taller_second_display() {
    let screens = [[0.0, 0.0, 1440.0, 900.0], [-1280.0, -400.0, 1280.0, 1200.0]];

    let selected = cursor_display_from([-100.0, 500.0], 900.0, &screens)
        .expect("the pointer is on the taller second display");

    assert_eq!(
        selected.capture_frame,
        ScreenRect {
            x: -1280,
            y: 100,
            width: 1280,
            height: 1200,
        },
        "the capture origin still starts at the primary display's top edge"
    );
}

#[test]
fn test_policy_change_skips_the_policy_the_app_already_uses() {
    assert_eq!(
        policy_change(false, NSApplicationActivationPolicy::Accessory),
        None
    );
    assert_eq!(
        policy_change(true, NSApplicationActivationPolicy::Regular),
        None
    );
}

#[test]
fn test_policy_change_returns_the_policy_for_the_wanted_visibility() {
    assert_eq!(
        policy_change(true, NSApplicationActivationPolicy::Accessory),
        Some(NSApplicationActivationPolicy::Regular)
    );
    assert_eq!(
        policy_change(false, NSApplicationActivationPolicy::Regular),
        Some(NSApplicationActivationPolicy::Accessory)
    );
    assert_eq!(
        policy_change(false, NSApplicationActivationPolicy::Prohibited),
        Some(NSApplicationActivationPolicy::Accessory)
    );
}
