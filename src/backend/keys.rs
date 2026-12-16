//! Key names in computer commands refer to the advertised US keyboard.
use anyhow::{Result, bail, ensure};
use enigo::{Button as EnigoButton, Key as EnigoKey};

pub const SUPER_MASK: u32 = 64;
pub const KEY_LEFTMETA: u32 = 125;

pub fn button(name: &str) -> Result<u32> {
    match name {
        "left" => Ok(272),
        "right" => Ok(273),
        "middle" => Ok(274),
        _ => bail!("Unknown pointer button: {name}"),
    }
}

pub fn enigo_button(name: &str) -> Result<EnigoButton> {
    match name {
        "left" => Ok(EnigoButton::Left),
        "right" => Ok(EnigoButton::Right),
        "middle" => Ok(EnigoButton::Middle),
        _ => bail!("Unknown pointer button: {name}"),
    }
}

pub fn enigo_modifier(name: &str) -> Result<EnigoKey> {
    Ok(match name {
        "shift" => EnigoKey::Shift,
        "right_shift" => EnigoKey::RShift,
        "ctrl" | "control" => EnigoKey::Control,
        "right_ctrl" | "right_control" => EnigoKey::RControl,
        "alt" | "option" | "right_alt" | "right_option" => EnigoKey::Alt,
        "cmd" | "command" | "super" | "meta" | "logo" | "win" | "windows" => EnigoKey::Meta,
        _ => bail!("Unknown modifier: {name}"),
    })
}

pub fn enigo_key(name: &str) -> Result<EnigoKey> {
    let lower = name.to_ascii_lowercase();
    let mapped = match lower.as_str() {
        "escape" | "esc" => Some(EnigoKey::Escape),
        "minus" => Some(EnigoKey::Unicode('-')),
        "equal" => Some(EnigoKey::Unicode('=')),
        "backspace" => Some(EnigoKey::Backspace),
        "tab" | "\t" => Some(EnigoKey::Tab),
        "left_bracket" => Some(EnigoKey::Unicode('[')),
        "right_bracket" => Some(EnigoKey::Unicode(']')),
        "enter" | "return" | "\r" | "\n" => Some(EnigoKey::Return),
        "semicolon" => Some(EnigoKey::Unicode(';')),
        "apostrophe" => Some(EnigoKey::Unicode('\'')),
        "grave" => Some(EnigoKey::Unicode('`')),
        "backslash" => Some(EnigoKey::Unicode('\\')),
        "comma" => Some(EnigoKey::Unicode(',')),
        "period" => Some(EnigoKey::Unicode('.')),
        "slash" => Some(EnigoKey::Unicode('/')),
        "space" | " " => Some(EnigoKey::Space),
        "home" => Some(EnigoKey::Home),
        "up" => Some(EnigoKey::UpArrow),
        "pageup" | "page_up" => Some(EnigoKey::PageUp),
        "left" => Some(EnigoKey::LeftArrow),
        "right" => Some(EnigoKey::RightArrow),
        "end" => Some(EnigoKey::End),
        "down" => Some(EnigoKey::DownArrow),
        "pagedown" | "page_down" => Some(EnigoKey::PageDown),
        "delete" => Some(EnigoKey::Delete),
        "insert" => Some(EnigoKey::Insert),
        "caps_lock" | "capslock" => Some(EnigoKey::CapsLock),
        "f1" => Some(EnigoKey::F1),
        "f2" => Some(EnigoKey::F2),
        "f3" => Some(EnigoKey::F3),
        "f4" => Some(EnigoKey::F4),
        "f5" => Some(EnigoKey::F5),
        "f6" => Some(EnigoKey::F6),
        "f7" => Some(EnigoKey::F7),
        "f8" => Some(EnigoKey::F8),
        "f9" => Some(EnigoKey::F9),
        "f10" => Some(EnigoKey::F10),
        "f11" => Some(EnigoKey::F11),
        "f12" => Some(EnigoKey::F12),
        _ => enigo_modifier(&lower).ok(),
    };
    if let Some(key) = mapped {
        return Ok(key);
    }
    let mut chars = name.chars();
    if let (Some(ch), None) = (chars.next(), chars.next()) {
        ensure!(ch != '\0', "Invalid key");
        return Ok(EnigoKey::Unicode(ch));
    }
    bail!("Unknown key: {name}")
}

pub fn modifier(name: &str) -> Result<(&'static str, u32, u32)> {
    Ok(match name {
        "shift" => ("shift", 42, 1),
        "right_shift" => ("shift", 54, 1),
        "ctrl" | "control" => ("ctrl", 29, 4),
        "right_ctrl" | "right_control" => ("ctrl", 97, 4),
        "alt" | "option" => ("alt", 56, 8),
        "right_alt" | "right_option" => ("alt", 100, 8),
        "cmd" | "command" | "super" | "meta" | "logo" | "win" | "windows" => {
            ("logo", KEY_LEFTMETA, SUPER_MASK)
        }
        _ => bail!("Unknown modifier: {name}"),
    })
}

pub fn mask(mods: &[String]) -> Result<u32> {
    mods.iter()
        .try_fold(0, |mask, name| Ok(mask | modifier(name)?.2))
}

pub fn codes(mods: &[String]) -> Result<Vec<u32>> {
    mods.iter().map(|m| Ok(modifier(m)?.1)).collect()
}

pub fn key(name: &str) -> Option<(u32, bool)> {
    if name.len() == 1 {
        let ch = name.as_bytes()[0];
        for (first, base, shift) in [
            (2, "1234567890-=", "!@#$%^&*()_+"),
            (16, "qwertyuiop[]", "QWERTYUIOP{}"),
            (30, "asdfghjkl;'", "ASDFGHJKL:\""),
            (41, "\x60", "~"),
            (43, "\\zxcvbnm,./", "|ZXCVBNM<>?"),
        ] {
            for (shifted, keys) in [(false, base), (true, shift)] {
                if let Some(index) = keys.as_bytes().iter().position(|&c| c == ch) {
                    return Some((first + index as u32, shifted));
                }
            }
        }
    }
    let lower = name.to_ascii_lowercase();
    let code = match lower.as_str() {
        "escape" | "esc" => 1,
        "minus" => 12,
        "equal" => 13,
        "backspace" => 14,
        "tab" | "\t" => 15,
        "left_bracket" | "bracketleft" => 26,
        "right_bracket" | "bracketright" => 27,
        "enter" | "return" | "\r" | "\n" => 28,
        "semicolon" => 39,
        "apostrophe" => 40,
        "grave" => 41,
        "backslash" => 43,
        "comma" => 51,
        "period" => 52,
        "slash" => 53,
        "space" | " " => 57,
        "f11" => 87,
        "f12" => 88,
        "home" => 102,
        "up" => 103,
        "pageup" | "page_up" => 104,
        "left" => 105,
        "right" => 106,
        "end" => 107,
        "down" => 108,
        "pagedown" | "page_down" => 109,
        "delete" => 111,
        name if name.starts_with('f') => {
            let n = name[1..].parse::<u32>().ok()?;
            if !(1..=10).contains(&n) {
                return None;
            }
            58 + n
        }
        _ => modifier(&lower).ok()?.1,
    };
    Some((code, false))
}

pub fn wtype_key(key: &str) -> String {
    let lower = key.to_ascii_lowercase();
    match lower.as_str() {
        "enter" | "return" | "\n" | "\r" => "Return".into(),
        "esc" => "Escape".into(),
        "backspace" => "BackSpace".into(),
        "pageup" | "page_up" => "Page_Up".into(),
        "pagedown" | "page_down" => "Page_Down".into(),
        "space" | " " => "space".into(),
        "\t" => "Tab".into(),
        _ if lower.len() > 1 && lower.is_ascii() => lower[..1].to_ascii_uppercase() + &lower[1..],
        _ => lower,
    }
}

pub fn scroll(cmd: &serde_json::Value) -> (i32, i32) {
    let axis = |fields: &[&str]| ticks(fields.iter().find_map(|k| cmd[*k].as_f64()).unwrap_or(0.0));
    (axis(&["dx", "delta_x"]), axis(&["dy", "delta_y", "y"]))
}

fn ticks(distance: f64) -> i32 {
    if distance == 0.0 {
        return 0;
    }
    distance.signum() as i32 * (distance.abs() / 40.0).round_ties_even().clamp(1.0, 10.0) as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn us_shifted_characters_and_super_shortcuts() -> Result<()> {
        assert_eq!(key("*"), Some((9, true)));
        assert_eq!(key("L"), Some((38, true)));
        assert_eq!(key("l"), Some((38, false)));
        assert_eq!(key("/"), Some((53, false)));
        assert_eq!(key(":"), Some((39, true)));
        assert_eq!(key("F10"), Some((68, false)));
        assert_eq!(key("é"), None);
        assert_eq!(mask(&["shift".into(), "ctrl".into()])?, 5);
        assert_eq!(mask(&["cmd".into()])?, 64);
        assert_eq!(codes(&["command".into(), "option".into()])?, [125, 56]);
        assert!(mask(&["delete".into()]).is_err());
        assert_eq!((ticks(-240.0), ticks(0.0), ticks(480.0)), (-6, 0, 10));
        Ok(())
    }

    #[test]
    fn enigo_key_and_modifier_mapping_matches_protocol_names() -> Result<()> {
        assert_eq!(enigo_button("left")?, EnigoButton::Left);
        assert_eq!(enigo_button("right")?, EnigoButton::Right);
        assert_eq!(enigo_button("middle")?, EnigoButton::Middle);
        assert!(enigo_button("extra").is_err());

        assert_eq!(enigo_modifier("ctrl")?, EnigoKey::Control);
        assert_eq!(enigo_modifier("cmd")?, EnigoKey::Meta);
        assert_eq!(enigo_modifier("option")?, EnigoKey::Alt);
        assert_eq!(enigo_modifier("super")?, EnigoKey::Meta);
        assert_eq!(enigo_modifier("right_shift")?, EnigoKey::RShift);
        assert!(enigo_modifier("delete").is_err());

        assert_eq!(enigo_key("enter")?, EnigoKey::Return);
        assert_eq!(enigo_key("esc")?, EnigoKey::Escape);
        assert_eq!(enigo_key("page_up")?, EnigoKey::PageUp);
        assert_eq!(enigo_key("F12")?, EnigoKey::F12);
        assert_eq!(enigo_key("é")?, EnigoKey::Unicode('é'));
        assert_eq!(enigo_key("slash")?, EnigoKey::Unicode('/'));
        assert!(enigo_key("\0").is_err());
        assert!(enigo_key("nonexistent_key").is_err());
        Ok(())
    }
}
