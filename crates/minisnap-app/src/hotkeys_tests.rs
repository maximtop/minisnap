use super::*;
use global_hotkey::hotkey::{Code, Modifiers};

#[test]
fn test_parse_hotkey_supports_default_macos_glyph_shortcuts() {
    let area = parse_hotkey("⌥⌘5").expect("the area hotkey parses");
    assert_eq!(area.mods, Modifiers::ALT | Modifiers::SUPER);
    assert_eq!(area.key, Code::Digit5);

    let fullscreen = parse_hotkey("⌥⌘6").expect("the fullscreen hotkey parses");
    assert_eq!(fullscreen.mods, Modifiers::ALT | Modifiers::SUPER);
    assert_eq!(fullscreen.key, Code::Digit6);
}

#[test]
fn test_parse_hotkey_supports_named_modifiers_letters_and_function_keys() {
    let letter = parse_hotkey("Cmd+Opt+A").expect("named modifiers parse case-insensitively");
    assert_eq!(letter.mods, Modifiers::SUPER | Modifiers::ALT);
    assert_eq!(letter.key, Code::KeyA);

    let function = parse_hotkey("ctrl+shift+f12").expect("a function key parses");
    assert_eq!(function.mods, Modifiers::CONTROL | Modifiers::SHIFT);
    assert_eq!(function.key, Code::F12);

    let space = parse_hotkey("Super+Alt+Space").expect("space parses");
    assert_eq!(space.mods, Modifiers::SUPER | Modifiers::ALT);
    assert_eq!(space.key, Code::Space);

    let escape = parse_hotkey("Control+Esc").expect("escape parses");
    assert_eq!(escape.mods, Modifiers::CONTROL);
    assert_eq!(escape.key, Code::Escape);

    let enter = parse_hotkey("⇧Return").expect("return parses");
    assert_eq!(enter.mods, Modifiers::SHIFT);
    assert_eq!(enter.key, Code::Enter);
}

#[test]
fn test_shortcut_keycaps_formats_modifiers_and_keys_consistently() {
    let all = HotKey::new(
        Some(Modifiers::CONTROL | Modifiers::ALT | Modifiers::SHIFT | Modifiers::SUPER),
        Code::KeyA,
    );
    assert_eq!(shortcut_keycaps(all).join(""), "⌃⌥⇧⌘A");

    let enter = HotKey::new(Some(Modifiers::SHIFT), Code::Enter);
    assert_eq!(
        shortcut_keycaps(enter),
        vec!["⇧".to_string(), "Enter".to_string()]
    );

    let function = HotKey::new(Some(Modifiers::SUPER), Code::F12);
    assert_eq!(shortcut_keycaps(function).join(""), "⌘F12");

    let digit = HotKey::new(Some(Modifiers::ALT), Code::Digit5);
    assert_eq!(shortcut_keycaps(digit).join(""), "⌥5");

    let escape = HotKey::new(Some(Modifiers::CONTROL), Code::Escape);
    assert_eq!(shortcut_keycaps(escape).join(""), "⌃Esc");

    let bare = HotKey::new(None, Code::KeyA);
    assert_eq!(shortcut_keycaps(bare), vec!["A".to_string()]);
}

#[test]
fn test_parse_hotkey_rejects_empty_modifier_only_and_unknown_inputs() {
    assert_eq!(parse_hotkey(""), Err(HotkeyParseError::Empty));
    assert_eq!(parse_hotkey("   "), Err(HotkeyParseError::Empty));
    assert_eq!(
        parse_hotkey("⌘+⌥"),
        Err(HotkeyParseError::MissingKey),
        "a modifier-only specification has no key"
    );
    assert_eq!(
        parse_hotkey("Hyper+5"),
        Err(HotkeyParseError::UnknownToken("Hyper".to_string()))
    );
    assert_eq!(
        parse_hotkey("Cmd+A+B"),
        Err(HotkeyParseError::DuplicateKey("B".to_string())),
        "a second non-modifier key must be rejected as a duplicate"
    );
}
