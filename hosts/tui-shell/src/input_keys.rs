//! Key-code, Kitty keyboard, CSI parameter, and OSC RGB decoding tables for [`crate::input`].

use nativeview_abi::CLOSE_KEY_ESCAPE;
use vtparse::CsiParam;

use crate::input::{KeyMods, KeyPhase, TerminalInput};

pub(crate) fn decode_kitty_key_u(body: &[CsiParam]) -> Option<TerminalInput> {
    let groups = split_csi_groups(body);
    let first_group = groups.first()?;
    let &codepoint = first_group.first()?;
    let shifted = first_group.get(1).copied().filter(|&v| v > 0);
    let (mods, phase) = decode_mods_and_phase(groups.get(1));

    let (key, code) = match codepoint {
        27 => (CLOSE_KEY_ESCAPE.to_owned(), "Escape".to_owned()),
        13 => ("Enter".to_owned(), "Enter".to_owned()),
        9 => ("Tab".to_owned(), "Tab".to_owned()),
        127 | 8 => ("Backspace".to_owned(), "Backspace".to_owned()),
        57358 => ("CapsLock".to_owned(), "CapsLock".to_owned()),
        57359 => ("ScrollLock".to_owned(), "ScrollLock".to_owned()),
        57360 => ("NumLock".to_owned(), "NumLock".to_owned()),
        57361 => ("PrintScreen".to_owned(), "PrintScreen".to_owned()),
        57362 => ("Pause".to_owned(), "Pause".to_owned()),
        57363 => ("ContextMenu".to_owned(), "ContextMenu".to_owned()),
        57399..=57408 => {
            let d = char::from(b'0' + (codepoint - 57399) as u8);
            (d.to_string(), format!("Numpad{d}"))
        }
        57414 => ("Enter".to_owned(), "NumpadEnter".to_owned()),
        _ => {
            let effective = if mods.contains(KeyMods::SHIFT) {
                shifted.unwrap_or(codepoint)
            } else {
                codepoint
            };
            let cp_u32 = u32::try_from(effective).ok()?;
            let ch = char::from_u32(cp_u32)?;
            let base_ch = u32::try_from(codepoint)
                .ok()
                .and_then(char::from_u32)
                .unwrap_or(ch);
            (ch.to_string(), char_to_code(base_ch))
        }
    };

    Some(TerminalInput::Key {
        key,
        code,
        mods,
        phase,
    })
}

pub(crate) fn map_tilde_key(key_num: i64) -> Option<(&'static str, &'static str)> {
    Some(match key_num {
        1 | 7 => ("Home", "Home"),
        2 => ("Insert", "Insert"),
        3 => ("Delete", "Delete"),
        4 | 8 => ("End", "End"),
        5 => ("PageUp", "PageUp"),
        6 => ("PageDown", "PageDown"),
        11 => ("F1", "F1"),
        12 => ("F2", "F2"),
        13 => ("F3", "F3"),
        14 => ("F4", "F4"),
        15 => ("F5", "F5"),
        17 => ("F6", "F6"),
        18 => ("F7", "F7"),
        19 => ("F8", "F8"),
        20 => ("F9", "F9"),
        21 => ("F10", "F10"),
        23 => ("F11", "F11"),
        24 => ("F12", "F12"),
        _ => return None,
    })
}

pub(crate) fn map_csi_letter_key(final_byte: u8) -> Option<(&'static str, &'static str)> {
    Some(match final_byte {
        b'A' => ("ArrowUp", "ArrowUp"),
        b'B' => ("ArrowDown", "ArrowDown"),
        b'C' => ("ArrowRight", "ArrowRight"),
        b'D' => ("ArrowLeft", "ArrowLeft"),
        b'H' => ("Home", "Home"),
        b'F' => ("End", "End"),
        b'P' => ("F1", "F1"),
        b'Q' => ("F2", "F2"),
        b'R' => ("F3", "F3"),
        b'S' => ("F4", "F4"),
        _ => return None,
    })
}

pub(crate) fn extract_integers(params: &[CsiParam]) -> Vec<i64> {
    params
        .iter()
        .filter_map(|p| match p {
            CsiParam::Integer(v) => Some(*v),
            CsiParam::P(_) => None,
        })
        .collect()
}

/// Splits semicolon-separated CSI parameters into subparameter groups (colon-separated `:` inside
/// Kitty keyboard sequences).
pub(crate) fn split_csi_groups(params: &[CsiParam]) -> Vec<Vec<i64>> {
    let mut groups: Vec<Vec<i64>> = Vec::new();
    let mut cur: Vec<i64> = Vec::new();
    for p in params {
        match p {
            CsiParam::Integer(v) => cur.push(*v),
            CsiParam::P(b';') => {
                groups.push(core::mem::take(&mut cur));
            }
            CsiParam::P(b':') | CsiParam::P(_) => {}
        }
    }
    if !cur.is_empty() || !groups.is_empty() {
        groups.push(cur);
    }
    groups
}

pub(crate) fn decode_mods_and_phase(group: Option<&Vec<i64>>) -> (KeyMods, KeyPhase) {
    let Some(g) = group else {
        return (KeyMods::NONE, KeyPhase::Press);
    };
    let mods = g.first().copied().map_or(KeyMods::NONE, KeyMods::from_vt_param);
    let phase = match g.get(1).copied().unwrap_or(1) {
        2 => KeyPhase::Repeat,
        3 => KeyPhase::Release,
        _ => KeyPhase::Press,
    };
    (mods, phase)
}

pub(crate) fn char_to_code(c: char) -> String {
    match c {
        'a'..='z' => format!("Key{}", c.to_ascii_uppercase()),
        'A'..='Z' => format!("Key{c}"),
        '0'..='9' => format!("Digit{c}"),
        ' ' => "Space".to_owned(),
        '-' | '_' => "Minus".to_owned(),
        '=' | '+' => "Equal".to_owned(),
        '[' | '{' => "BracketLeft".to_owned(),
        ']' | '}' => "BracketRight".to_owned(),
        '\\' | '|' => "Backslash".to_owned(),
        ';' | ':' => "Semicolon".to_owned(),
        '\'' | '"' => "Quote".to_owned(),
        ',' | '<' => "Comma".to_owned(),
        '.' | '>' => "Period".to_owned(),
        '/' | '?' => "Slash".to_owned(),
        '`' | '~' => "Backquote".to_owned(),
        _ => String::new(),
    }
}

/// Parses an OSC 10/11 color payload (`rgb:RRRR/GGGG/BBBB` or `#RRGGBB`).
pub(crate) fn parse_osc_rgb(spec: &str) -> Option<(u8, u8, u8)> {
    if let Some(rest) = spec.strip_prefix("rgb:") {
        let mut parts = rest.split('/');
        let r = parse_hex_component(parts.next()?)?;
        let g = parse_hex_component(parts.next()?)?;
        let b = parse_hex_component(parts.next()?)?;
        return Some((r, g, b));
    }
    if let Some(hex) = spec.strip_prefix('#')
        && hex.len() == 6
    {
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        return Some((r, g, b));
    }
    None
}

fn parse_hex_component(s: &str) -> Option<u8> {
    let val = u16::from_str_radix(s, 16).ok()?;
    match s.len() {
        1 => Some((val as u8) * 17),
        2 => Some(val as u8),
        3 => Some((val >> 4) as u8),
        4 => Some((val >> 8) as u8),
        _ => None,
    }
}
