use global_hotkey::hotkey::{Code, HotKey, Modifiers};

/// Reasons a shortcut specification could not be parsed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HotkeyParseError {
    #[error("hotkey specification is empty")]
    Empty,
    #[error("hotkey specification has modifiers but no key")]
    MissingKey,
    #[error("unknown hotkey token: {0}")]
    UnknownToken(String),
    #[error("duplicate key in hotkey specification: {0}")]
    DuplicateKey(String),
}

/// Parse a shortcut such as `⌥⌘5` or `Cmd+Shift+F12` into a global hotkey.
pub fn parse_hotkey(spec: &str) -> Result<HotKey, HotkeyParseError> {
    let tokens = tokenize(spec);
    if tokens.is_empty() {
        return Err(HotkeyParseError::Empty);
    }

    let mut mods = Modifiers::empty();
    let mut key = None;

    for token in tokens {
        if let Some(modifier) = modifier_for(&token) {
            mods |= modifier;
        } else if let Some(code) = key_for(&token) {
            if key.replace(code).is_some() {
                return Err(HotkeyParseError::DuplicateKey(token));
            }
        } else {
            return Err(HotkeyParseError::UnknownToken(token));
        }
    }

    match key {
        Some(key) => Ok(HotKey::new((!mods.is_empty()).then_some(mods), key)),
        None => Err(HotkeyParseError::MissingKey),
    }
}

/// The keycaps that show one shortcut, in the order the recorder joins them.
///
/// Modifiers come first in Control, Option, Shift, Command order, then the key
/// with its `Key` and `Digit` prefixes removed and `Escape` shortened to `Esc`.
pub(crate) fn shortcut_keycaps(binding: HotKey) -> Vec<String> {
    let mut caps = Vec::with_capacity(5);
    for (modifier, glyph) in [
        (Modifiers::CONTROL, "⌃"),
        (Modifiers::ALT, "⌥"),
        (Modifiers::SHIFT, "⇧"),
        (Modifiers::SUPER, "⌘"),
    ] {
        if binding.mods.contains(modifier) {
            caps.push(glyph.to_string());
        }
    }
    caps.push(keycap_label(binding.key));
    caps
}

/// The label of one key in a shortcut.
fn keycap_label(code: Code) -> String {
    let name = code.to_string();
    if let Some(stripped) = name
        .strip_prefix("Key")
        .or_else(|| name.strip_prefix("Digit"))
    {
        return stripped.to_string();
    }
    if name == "Escape" {
        "Esc".to_string()
    } else {
        name
    }
}

fn tokenize(spec: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut buffer = String::new();

    for character in spec.chars() {
        if character == '+' || character.is_whitespace() {
            flush_token(&mut tokens, &mut buffer);
        } else if is_glyph_modifier(character) {
            flush_token(&mut tokens, &mut buffer);
            tokens.push(character.to_string());
        } else {
            buffer.push(character);
        }
    }
    flush_token(&mut tokens, &mut buffer);

    tokens
}

fn flush_token(tokens: &mut Vec<String>, buffer: &mut String) {
    if !buffer.is_empty() {
        tokens.push(std::mem::take(buffer));
    }
}

fn is_glyph_modifier(character: char) -> bool {
    matches!(character, '⌘' | '⌥' | '⌃' | '⇧')
}

fn modifier_for(token: &str) -> Option<Modifiers> {
    match token.to_lowercase().as_str() {
        "⌘" | "cmd" | "command" | "super" => Some(Modifiers::SUPER),
        "⌥" | "opt" | "option" | "alt" => Some(Modifiers::ALT),
        "⌃" | "ctrl" | "control" => Some(Modifiers::CONTROL),
        "⇧" | "shift" => Some(Modifiers::SHIFT),
        _ => None,
    }
}

fn key_for(token: &str) -> Option<Code> {
    let lower = token.to_lowercase();
    if let Some(digit) = lower
        .strip_prefix('f')
        .and_then(|index| index.parse::<u8>().ok())
        .filter(|index| (1..=12).contains(index))
    {
        return Some(match digit {
            1 => Code::F1,
            2 => Code::F2,
            3 => Code::F3,
            4 => Code::F4,
            5 => Code::F5,
            6 => Code::F6,
            7 => Code::F7,
            8 => Code::F8,
            9 => Code::F9,
            10 => Code::F10,
            11 => Code::F11,
            _ => Code::F12,
        });
    }

    let mut characters = lower.chars();
    if let (Some(character), None) = (characters.next(), characters.next()) {
        if character.is_ascii_digit() {
            return Some(match character {
                '0' => Code::Digit0,
                '1' => Code::Digit1,
                '2' => Code::Digit2,
                '3' => Code::Digit3,
                '4' => Code::Digit4,
                '5' => Code::Digit5,
                '6' => Code::Digit6,
                '7' => Code::Digit7,
                '8' => Code::Digit8,
                _ => Code::Digit9,
            });
        }

        if character.is_ascii_lowercase() {
            let offset = character as u8 - b'a';
            return Some(letter_code(offset));
        }
    }

    match lower.as_str() {
        "space" => Some(Code::Space),
        "enter" | "return" => Some(Code::Enter),
        "esc" | "escape" => Some(Code::Escape),
        _ => None,
    }
}

fn letter_code(offset: u8) -> Code {
    const LETTERS: [Code; 26] = [
        Code::KeyA,
        Code::KeyB,
        Code::KeyC,
        Code::KeyD,
        Code::KeyE,
        Code::KeyF,
        Code::KeyG,
        Code::KeyH,
        Code::KeyI,
        Code::KeyJ,
        Code::KeyK,
        Code::KeyL,
        Code::KeyM,
        Code::KeyN,
        Code::KeyO,
        Code::KeyP,
        Code::KeyQ,
        Code::KeyR,
        Code::KeyS,
        Code::KeyT,
        Code::KeyU,
        Code::KeyV,
        Code::KeyW,
        Code::KeyX,
        Code::KeyY,
        Code::KeyZ,
    ];

    LETTERS[offset.min(25) as usize]
}

#[cfg(test)]
#[path = "hotkeys_tests.rs"]
mod tests;
