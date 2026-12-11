//! Key-code, Kitty keyboard, SS3, CSI parameter, and OSC RGB decoding tables for [`super`].
//!
//! Uses fixed-size stack arrays (`CsiGroup`, `CsiGroups`, `extract_integers_stack`) so hot-path
//! CSI parsing allocates zero heap memory and preserves empty colon subparameter slots (`::`, `;:3`).

use nativeview_abi::CLOSE_KEY_ESCAPE;
use vtparse::CsiParam;

use super::{KeyMods, KeyPhase, TerminalInput};

/// Maximum semicolon-separated CSI parameter groups captured on the stack.
pub(super) const MAX_CSI_GROUPS: usize = 8;
/// Maximum colon-separated subparameters per CSI group captured on the stack.
pub(super) const MAX_CSI_SUBS: usize = 4;

/// One semicolon-delimited CSI parameter group preserving empty colon (`:`) subparameter slots.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct CsiGroup {
    subs: [Option<i64>; MAX_CSI_SUBS],
    len: usize,
}

impl CsiGroup {
    #[inline]
    pub(super) fn sub(&self, idx: usize) -> Option<i64> {
        if idx < self.len && idx < MAX_CSI_SUBS {
            self.subs[idx]
        } else {
            None
        }
    }
}

/// Fixed-capacity stack buffer of CSI parameter groups (zero heap allocations).
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct CsiGroups {
    groups: [CsiGroup; MAX_CSI_GROUPS],
    len: usize,
}

impl CsiGroups {
    #[inline]
    pub(super) fn get(&self, idx: usize) -> Option<&CsiGroup> {
        if idx < self.len && idx < MAX_CSI_GROUPS {
            Some(&self.groups[idx])
        } else {
            None
        }
    }
}

pub(super) fn decode_kitty_key_u(body: &[CsiParam]) -> Option<TerminalInput> {
    let groups = split_csi_groups(body);
    let first_group = groups.get(0)?;
    let codepoint = first_group.sub(0)?;
    let shifted = first_group.sub(1).filter(|&v| v > 0);
    let base = first_group.sub(2).filter(|&v| v > 0);
    let (mods, phase) = decode_mods_and_phase(groups.get(1));

    let (key, code) = match codepoint {
        27 => (CLOSE_KEY_ESCAPE.to_owned(), CLOSE_KEY_ESCAPE.to_owned()),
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
            let code_cp = base.unwrap_or(codepoint);
            let base_ch = u32::try_from(code_cp)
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

pub(super) fn map_tilde_key(key_num: i64) -> Option<(&'static str, &'static str)> {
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

pub(super) fn map_csi_letter_key(final_byte: u8) -> Option<(&'static str, &'static str)> {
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

/// Maps an SS3 (`ESC O <byte>`) final byte to `(key, code)`.
pub(super) fn map_ss3_key(byte: u8) -> Option<(&'static str, &'static str)> {
    Some(match byte {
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
        b'M' => ("Enter", "NumpadEnter"),
        b'I' => ("Tab", "Tab"),
        b' ' => (" ", "Space"),
        _ => return None,
    })
}

/// Extracts up to `N` integer CSI parameters into a fixed stack array (zero heap allocations).
pub(super) fn extract_integers_stack<const N: usize>(params: &[CsiParam]) -> ([i64; N], usize) {
    let mut out = [0i64; N];
    let mut len = 0usize;
    for p in params {
        if let CsiParam::Integer(v) = p {
            if len < N {
                out[len] = *v;
                len += 1;
            } else {
                break;
            }
        }
    }
    (out, len)
}

/// Splits semicolon-separated CSI parameters into subparameter groups on the stack, preserving
/// empty colon (`:`) subparameter positions (e.g. `1;:3` -> group 1 `[None, Some(3)]`;
/// `97::97;5` -> group 0 `[Some(97), None, Some(97)]`).
pub(super) fn split_csi_groups(params: &[CsiParam]) -> CsiGroups {
    let mut out = CsiGroups::default();
    if params.is_empty() {
        return out;
    }
    let mut g_idx = 0usize;
    let mut s_idx = 0usize;
    let mut touched = false;

    for p in params {
        match p {
            CsiParam::Integer(v) => {
                touched = true;
                if g_idx < MAX_CSI_GROUPS && s_idx < MAX_CSI_SUBS {
                    out.groups[g_idx].subs[s_idx] = Some(*v);
                    if out.groups[g_idx].len <= s_idx {
                        out.groups[g_idx].len = s_idx + 1;
                    }
                }
            }
            CsiParam::P(b':') => {
                touched = true;
                s_idx = s_idx.saturating_add(1);
                if g_idx < MAX_CSI_GROUPS && out.groups[g_idx].len <= s_idx {
                    out.groups[g_idx].len = (s_idx + 1).min(MAX_CSI_SUBS);
                }
            }
            CsiParam::P(b';') => {
                touched = true;
                g_idx = g_idx.saturating_add(1);
                s_idx = 0;
            }
            CsiParam::P(_) => {}
        }
    }

    if touched {
        out.len = (g_idx + 1).min(MAX_CSI_GROUPS);
    }
    out
}

pub(super) fn decode_mods_and_phase(group: Option<&CsiGroup>) -> (KeyMods, KeyPhase) {
    let Some(g) = group else {
        return (KeyMods::NONE, KeyPhase::Press);
    };
    let mods = g.sub(0).map_or(KeyMods::NONE, KeyMods::from_vt_param);
    let phase = match g.sub(1).unwrap_or(1) {
        2 => KeyPhase::Repeat,
        3 => KeyPhase::Release,
        _ => KeyPhase::Press,
    };
    (mods, phase)
}

pub(super) fn char_to_code(c: char) -> String {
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

/// Parses an OSC 10/11 color payload (`rgb:RRRR/GGGG/BBBB`, `rgba:RRRR/GGGG/BBBB/AAAA`,
/// `#RRGGBB`, or `#RRRRGGGGBBBB`).
pub(super) fn parse_osc_rgb(spec: &str) -> Option<(u8, u8, u8)> {
    if let Some(rest) = spec.strip_prefix("rgb:") {
        let mut parts = rest.split('/');
        let r = parse_hex_component(parts.next()?)?;
        let g = parse_hex_component(parts.next()?)?;
        let b = parse_hex_component(parts.next()?)?;
        if parts.next().is_some() {
            return None;
        }
        return Some((r, g, b));
    }
    if let Some(rest) = spec.strip_prefix("rgba:") {
        let mut parts = rest.split('/');
        let r = parse_hex_component(parts.next()?)?;
        let g = parse_hex_component(parts.next()?)?;
        let b = parse_hex_component(parts.next()?)?;
        let _a = parse_hex_component(parts.next()?)?;
        if parts.next().is_some() {
            return None;
        }
        return Some((r, g, b));
    }
    if let Some(hex) = spec.strip_prefix('#') {
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        if hex.len() == 6 {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            return Some((r, g, b));
        }
        if hex.len() == 12 {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let b = u8::from_str_radix(&hex[8..10], 16).ok()?;
            return Some((r, g, b));
        }
    }
    None
}

fn parse_hex_component(s: &str) -> Option<u8> {
    if !(1..=4).contains(&s.len()) || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let val = u16::from_str_radix(s, 16).ok()?;
    match s.len() {
        1 => Some((val as u8) * 17),
        2 => Some(val as u8),
        3 => Some((val >> 4) as u8),
        4 => Some((val >> 8) as u8),
        _ => None,
    }
}
