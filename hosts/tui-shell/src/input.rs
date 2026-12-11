//! Sans-I/O VT terminal input decoder built on `vtparse 0.7`.
//!
//! Decodes:
//! - Kitty keyboard protocol (`CSI key[:shifted[:base]] ; mods[:event] u` + functional keys)
//! - Legacy VT/xterm keys (C0 controls, Alt+key, SS3, CSI arrows/Home/End/PageUp/PageDown/F1-F12,
//!   Shift+Tab `CSI Z`)
//! - SGR 1006 / 1016 mouse events (press, release, drag, motion, wheel, modifiers)
//! - Focus in / out (`CSI I` / `CSI O`)
//! - Bracketed paste (`CSI 200 ~` ... `CSI 201 ~`)
//! - Startup capability probe replies (DA1, DA2, XTVERSION, DECRQM/DECRPM, CSI 16t cell pixels,
//!   Kitty keyboard flags query, OSC 10/11 colors)
//! - Safely swallows APC payloads (e.g. Kitty graphics replies) without leaking keys.

use nativeview_abi::{EventFlags, CLOSE_KEY_ESCAPE};
use vtparse::{CsiParam, VTActor, VTParser};

/// Bitmask of keyboard/mouse modifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct KeyMods(pub u8);

impl KeyMods {
    pub const NONE: Self = Self(0);
    pub const SHIFT: Self = Self(1 << 0);
    pub const ALT: Self = Self(1 << 1);
    pub const CTRL: Self = Self(1 << 2);
    pub const SUPER: Self = Self(1 << 3);

    #[inline]
    pub const fn contains(self, flag: Self) -> bool {
        (self.0 & flag.0) == flag.0
    }

    #[inline]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Decodes a VT/Kitty `1 + bitmask` modifier parameter (`1=none, 2=Shift, 3=Alt, 5=Ctrl, 9=Super`).
    pub const fn from_vt_param(param: i64) -> Self {
        if param <= 1 {
            return Self::NONE;
        }
        let bits = (param - 1) as u8;
        Self(bits & 0x0F)
    }

    /// Converts terminal modifiers into Native View ABI [`EventFlags`].
    pub const fn to_event_flags(self, repeat: bool) -> EventFlags {
        EventFlags::from_modifiers(
            self.contains(Self::SUPER),
            self.contains(Self::CTRL),
            self.contains(Self::SHIFT),
            self.contains(Self::ALT),
            repeat,
        )
    }
}

/// Key event phase (Kitty keyboard progressive enhancement reports press/repeat/release; legacy
/// terminals emit `Press`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyPhase {
    Press,
    Repeat,
    Release,
}

/// Decoded SGR mouse event kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseKind {
    Down,
    Up,
    Move,
    Drag,
    ScrollUp,
    ScrollDown,
    ScrollLeft,
    ScrollRight,
}

/// Decoded terminal capability probe reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeReply {
    /// Primary Device Attributes (`CSI ? ... c`).
    Da1(Vec<u16>),
    /// Secondary Device Attributes (`CSI > p1 ; p2 ; p3 c`).
    Da2 { p1: u16, p2: u16, p3: u16 },
    /// `XTVERSION` (`DCS > | ... ST`).
    XtVersion(String),
    /// `DECRPM` reply to `DECRQM` (`CSI ? mode ; status $ y`).
    Decrqm { mode: u16, status: u16 },
    /// Cell pixel size (`CSI 6 ; height ; width t`).
    CellPixels { height: u16, width: u16 },
    /// Kitty keyboard flags query reply (`CSI ? flags u`).
    KittyKeyboardFlags(u16),
    /// OSC 10 (fg) or OSC 11 (bg) terminal color reply.
    OscColor { index: u8, r: u8, g: u8, b: u8 },
}

/// Normalized terminal input event produced by [`VtInputDecoder`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalInput {
    Key {
        key: String,
        code: String,
        mods: KeyMods,
        phase: KeyPhase,
    },
    Mouse {
        col: u16,
        row: u16,
        button: u8,
        kind: MouseKind,
        mods: KeyMods,
    },
    Focus(bool),
    Paste(String),
    Probe(ProbeReply),
}

/// Stateful, sans-I/O VT input decoder wrapping `vtparse::VTParser`.
pub struct VtInputDecoder {
    parser: VTParser,
    state: DecoderState,
}

#[derive(Default)]
struct DecoderState {
    events: Vec<TerminalInput>,
    in_paste: bool,
    paste_buf: String,
    dcs_xtversion: bool,
    dcs_buf: Vec<u8>,
    /// Set by `dcs_unhook`/`osc_dispatch`/`apc_dispatch` so the trailing `\` of `ESC \` (ST)
    /// firing `esc_dispatch(b'\\')` is consumed rather than emitted as `Alt+\`.
    expect_st_backslash: bool,
    /// Tracks whether the previous `feed()` ended on a lone trailing `0x1B` byte (ESC ambiguity).
    pending_esc: bool,
}

impl Default for VtInputDecoder {
    fn default() -> Self {
        Self::new()
    }
}

impl VtInputDecoder {
    /// Creates a fresh sans-I/O VT input decoder.
    pub fn new() -> Self {
        Self {
            parser: VTParser::new(),
            state: DecoderState::default(),
        }
    }

    /// Feeds raw bytes from the TTY/PTY into the parser, appending decoded events internally.
    pub fn feed(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        // Track whether this chunk ends on a lone ESC byte so callers can flush a bare Escape
        // press after a short timeout without breaking split CSI/OSC/SS3 sequences across reads.
        let prev_pending = self.state.pending_esc;
        self.state.pending_esc = false;

        self.parser.parse(bytes, &mut self.state);

        // Heuristic: if not inside bracketed paste and the chunk ended on a standalone 0x1B
        // (and wasn't preceded by another 0x1B that already resolved), mark ESC as pending.
        if !self.state.in_paste
            && bytes.last() == Some(&0x1B)
            && !(bytes.len() == 1 && prev_pending)
            && !bytes.ends_with(b"\x1b\x1b")
        {
            self.state.pending_esc = true;
        }
    }

    /// Returns `true` if a lone `0x1B` is awaiting either the rest of an escape sequence or an
    /// Escape timeout flush.
    #[inline]
    pub fn has_pending_esc(&self) -> bool {
        self.state.pending_esc
    }

    /// Flushes a pending standalone `0x1B` byte as an `Escape` key press (`CLOSE_KEY_ESCAPE`) and
    /// resets the VT parser back to ground state.
    pub fn flush_pending_esc(&mut self) {
        if !self.state.pending_esc {
            return;
        }
        self.state.pending_esc = false;
        self.parser = VTParser::new();
        self.state.events.push(TerminalInput::Key {
            key: CLOSE_KEY_ESCAPE.to_owned(),
            code: "Escape".to_owned(),
            mods: KeyMods::NONE,
            phase: KeyPhase::Press,
        });
    }

    /// Drains all decoded events into `out`.
    pub fn drain_into(&mut self, out: &mut Vec<TerminalInput>) {
        out.append(&mut self.state.events);
    }

    /// Drains all decoded events as a `Vec<TerminalInput>`.
    pub fn drain(&mut self) -> Vec<TerminalInput> {
        core::mem::take(&mut self.state.events)
    }
}

impl VTActor for DecoderState {
    fn print(&mut self, c: char) {
        self.pending_esc = false;
        self.expect_st_backslash = false;
        if self.in_paste {
            self.paste_buf.push(c);
            return;
        }
        let key = c.to_string();
        let code = char_to_code(c);
        let mods = if c.is_ascii_uppercase() {
            KeyMods::SHIFT
        } else {
            KeyMods::NONE
        };
        self.events.push(TerminalInput::Key {
            key,
            code,
            mods,
            phase: KeyPhase::Press,
        });
    }

    fn execute_c0_or_c1(&mut self, control: u8) {
        self.pending_esc = false;
        self.expect_st_backslash = false;
        if self.in_paste {
            match control {
                b'\r' => self.paste_buf.push('\n'),
                b'\n' | b'\t' => self.paste_buf.push(char::from(control)),
                _ => {}
            }
            return;
        }
        match control {
            0x09 => self.push_named("Tab", "Tab", KeyMods::NONE, KeyPhase::Press),
            0x0D | 0x0A => self.push_named("Enter", "Enter", KeyMods::NONE, KeyPhase::Press),
            0x08 | 0x7F => self.push_named("Backspace", "Backspace", KeyMods::NONE, KeyPhase::Press),
            0x00 => self.push_named(" ", "Space", KeyMods::CTRL, KeyPhase::Press),
            0x01..=0x1A => {
                let ch = char::from(b'a' + (control - 1));
                self.events.push(TerminalInput::Key {
                    key: ch.to_string(),
                    code: char_to_code(ch),
                    mods: KeyMods::CTRL,
                    phase: KeyPhase::Press,
                });
            }
            0x1B => self.push_named(CLOSE_KEY_ESCAPE, "Escape", KeyMods::NONE, KeyPhase::Press),
            _ => {}
        }
    }

    fn esc_dispatch(
        &mut self,
        _params: &[i64],
        intermediates: &[u8],
        _ignored_excess_intermediates: bool,
        byte: u8,
    ) {
        self.pending_esc = false;
        if self.in_paste {
            return;
        }
        if !intermediates.is_empty() {
            self.expect_st_backslash = false;
            return;
        }
        if byte == b'\\' && core::mem::take(&mut self.expect_st_backslash) {
            return;
        }
        self.expect_st_backslash = false;
        match byte {
            0x1B => self.push_named(CLOSE_KEY_ESCAPE, "Escape", KeyMods::NONE, KeyPhase::Press),
            0x7F | 0x08 => self.push_named("Backspace", "Backspace", KeyMods::ALT, KeyPhase::Press),
            0x0D => self.push_named("Enter", "Enter", KeyMods::ALT, KeyPhase::Press),
            0x09 => self.push_named("Tab", "Tab", KeyMods::ALT, KeyPhase::Press),
            0x20..=0x7E => {
                let ch = char::from(byte);
                let mut mods = KeyMods::ALT;
                if ch.is_ascii_uppercase() {
                    mods = mods.union(KeyMods::SHIFT);
                }
                self.events.push(TerminalInput::Key {
                    key: ch.to_string(),
                    code: char_to_code(ch),
                    mods,
                    phase: KeyPhase::Press,
                });
            }
            _ => {}
        }
    }

    fn csi_dispatch(&mut self, params: &[CsiParam], parameters_truncated: bool, byte: u8) {
        self.pending_esc = false;
        self.expect_st_backslash = false;
        if parameters_truncated {
            return;
        }

        // Prefix byte (`?`, `>`, `<`, `=`) if present as first `CsiParam::P(b)`.
        let prefix = match params.first() {
            Some(CsiParam::P(b)) => Some(*b),
            _ => None,
        };
        let rest = if prefix.is_some() {
            &params[1..]
        } else {
            params
        };

        // Trailing intermediate byte (`$` for DECRPM `CSI ? mode ; status $ y`).
        let trailing_inter = match rest.last() {
            Some(CsiParam::P(b)) => Some(*b),
            _ => None,
        };
        let body = if trailing_inter.is_some() {
            &rest[..rest.len() - 1]
        } else {
            rest
        };

        match (prefix, trailing_inter, byte) {
            // SGR 1006 / 1016 mouse: CSI < cb ; cx ; cy M|m
            (Some(b'<'), None, b'M' | b'm') => {
                self.decode_sgr_mouse(body, byte == b'm');
            }
            // DA1 reply: CSI ? p1 ; p2 ... c
            (Some(b'?'), None, b'c') => {
                let nums: Vec<u16> = extract_integers(body)
                    .into_iter()
                    .filter_map(|v| u16::try_from(v).ok())
                    .collect();
                self.events.push(TerminalInput::Probe(ProbeReply::Da1(nums)));
            }
            // DA2 reply: CSI > p1 ; p2 ; p3 c
            (Some(b'>'), None, b'c') => {
                let nums = extract_integers(body);
                let p1 = nums.first().copied().unwrap_or(0).clamp(0, i64::from(u16::MAX)) as u16;
                let p2 = nums.get(1).copied().unwrap_or(0).clamp(0, i64::from(u16::MAX)) as u16;
                let p3 = nums.get(2).copied().unwrap_or(0).clamp(0, i64::from(u16::MAX)) as u16;
                self.events
                    .push(TerminalInput::Probe(ProbeReply::Da2 { p1, p2, p3 }));
            }
            // DECRPM reply: CSI ? mode ; status $ y
            (Some(b'?'), Some(b'$'), b'y') => {
                let nums = extract_integers(body);
                if nums.len() >= 2
                    && let (Ok(mode), Ok(status)) = (u16::try_from(nums[0]), u16::try_from(nums[1]))
                {
                    self.events
                        .push(TerminalInput::Probe(ProbeReply::Decrqm { mode, status }));
                }
            }
            // Kitty keyboard query reply: CSI ? flags u
            (Some(b'?'), None, b'u') => {
                let flags = extract_integers(body)
                    .first()
                    .copied()
                    .unwrap_or(0)
                    .clamp(0, i64::from(u16::MAX)) as u16;
                self.events
                    .push(TerminalInput::Probe(ProbeReply::KittyKeyboardFlags(flags)));
            }
            // Kitty keyboard protocol event: CSI codepoint[:shifted[:base]] ; mods[:event_type] u
            (None, None, b'u') => {
                self.decode_kitty_key_u(body);
            }
            // CSI 6 ; height ; width t -> cell pixel size reply to CSI 16 t
            (None, None, b't') => {
                let nums = extract_integers(body);
                if nums.first() == Some(&6)
                    && nums.len() >= 3
                    && let (Ok(height), Ok(width)) =
                        (u16::try_from(nums[1]), u16::try_from(nums[2]))
                {
                    self.events
                        .push(TerminalInput::Probe(ProbeReply::CellPixels { height, width }));
                }
            }
            // Focus in / out
            (None, None, b'I') => self.events.push(TerminalInput::Focus(true)),
            (None, None, b'O') => self.events.push(TerminalInput::Focus(false)),
            // Shift+Tab (BackTab): CSI Z
            (None, None, b'Z') => {
                self.push_named("Tab", "Tab", KeyMods::SHIFT, KeyPhase::Press);
            }
            // Tilde functional keys & bracketed paste markers: CSI num ; mods[:event] ~
            (None, None, b'~') => {
                self.decode_tilde_key(body);
            }
            // Cursor / Home / End / F1-F4 keys: CSI [1 ; mods[:event]] A/B/C/D/H/F/P/Q/R/S
            (None, None, b'A' | b'B' | b'C' | b'D' | b'H' | b'F' | b'P' | b'Q' | b'R' | b'S') => {
                self.decode_csi_letter_key(body, byte);
            }
            // Unknown CSI sequences are safely ignored.
            _ => {}
        }
    }

    fn dcs_hook(
        &mut self,
        byte: u8,
        _params: &[i64],
        intermediates: &[u8],
        _ignored_excess_intermediates: bool,
    ) {
        self.pending_esc = false;
        self.dcs_buf.clear();
        // XTVERSION reply: DCS > | <version string> ST
        self.dcs_xtversion = byte == b'|' && intermediates == b">";
    }

    fn dcs_put(&mut self, byte: u8) {
        if self.dcs_xtversion && self.dcs_buf.len() < 256 {
            self.dcs_buf.push(byte);
        }
    }

    fn dcs_unhook(&mut self) {
        self.expect_st_backslash = true;
        if self.dcs_xtversion {
            self.dcs_xtversion = false;
            if let Ok(text) = core::str::from_utf8(&self.dcs_buf) {
                self.events
                    .push(TerminalInput::Probe(ProbeReply::XtVersion(text.to_owned())));
            }
            self.dcs_buf.clear();
        }
    }

    fn osc_dispatch(&mut self, params: &[&[u8]]) {
        self.pending_esc = false;
        self.expect_st_backslash = true;
        if params.len() < 2 {
            return;
        }
        let Ok(code_str) = core::str::from_utf8(params[0]) else {
            return;
        };
        let index: u8 = match code_str {
            "10" => 10,
            "11" => 11,
            _ => return,
        };
        let Ok(spec) = core::str::from_utf8(params[1]) else {
            return;
        };
        if let Some((r, g, b)) = parse_osc_rgb(spec) {
            self.events
                .push(TerminalInput::Probe(ProbeReply::OscColor { index, r, g, b }));
        }
    }

    fn apc_dispatch(&mut self, _data: Vec<u8>) {
        // Swallow Kitty graphics APC replies cleanly so they never leak as key events.
        self.pending_esc = false;
        self.expect_st_backslash = true;
    }
}

impl DecoderState {
    fn push_named(&mut self, key: &str, code: &str, mods: KeyMods, phase: KeyPhase) {
        self.events.push(TerminalInput::Key {
            key: key.to_owned(),
            code: code.to_owned(),
            mods,
            phase,
        });
    }

    fn decode_sgr_mouse(&mut self, body: &[CsiParam], is_release: bool) {
        let nums = extract_integers(body);
        if nums.len() < 3 {
            return;
        }
        let cb = nums[0].max(0) as u32;
        let col = nums[1].saturating_sub(1).clamp(0, i64::from(u16::MAX)) as u16;
        let row = nums[2].saturating_sub(1).clamp(0, i64::from(u16::MAX)) as u16;

        let mut mods = KeyMods::NONE;
        if (cb & 4) != 0 {
            mods = mods.union(KeyMods::SHIFT);
        }
        if (cb & 8) != 0 {
            mods = mods.union(KeyMods::ALT);
        }
        if (cb & 16) != 0 {
            mods = mods.union(KeyMods::CTRL);
        }

        let is_motion = (cb & 32) != 0;
        let is_wheel = (cb & 64) != 0;
        let btn_code = (cb & 3) as u8;

        let (kind, button) = if is_wheel {
            let k = match btn_code {
                0 => MouseKind::ScrollUp,
                1 => MouseKind::ScrollDown,
                2 => MouseKind::ScrollLeft,
                _ => MouseKind::ScrollRight,
            };
            (k, btn_code)
        } else if is_motion {
            if btn_code == 3 {
                (MouseKind::Move, 0)
            } else {
                (MouseKind::Drag, btn_code)
            }
        } else if is_release {
            (MouseKind::Up, btn_code)
        } else {
            (MouseKind::Down, btn_code)
        };

        self.events.push(TerminalInput::Mouse {
            col,
            row,
            button,
            kind,
            mods,
        });
    }

    fn decode_kitty_key_u(&mut self, body: &[CsiParam]) {
        let groups = split_csi_groups(body);
        let Some(first_group) = groups.first() else {
            return;
        };
        let Some(&codepoint) = first_group.first() else {
            return;
        };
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
                let Ok(cp_u32) = u32::try_from(effective) else {
                    return;
                };
                let Some(ch) = char::from_u32(cp_u32) else {
                    return;
                };
                let base_ch = u32::try_from(codepoint)
                    .ok()
                    .and_then(char::from_u32)
                    .unwrap_or(ch);
                (ch.to_string(), char_to_code(base_ch))
            }
        };

        self.events.push(TerminalInput::Key {
            key,
            code,
            mods,
            phase,
        });
    }

    fn decode_tilde_key(&mut self, body: &[CsiParam]) {
        let groups = split_csi_groups(body);
        let key_num = groups.first().and_then(|g| g.first()).copied().unwrap_or(0);
        if key_num == 200 {
            self.in_paste = true;
            self.paste_buf.clear();
            return;
        }
        if key_num == 201 {
            self.in_paste = false;
            let pasted = core::mem::take(&mut self.paste_buf);
            self.events.push(TerminalInput::Paste(pasted));
            return;
        }

        let (mods, phase) = decode_mods_and_phase(groups.get(1));
        let mapped = match key_num {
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
            _ => return,
        };
        self.push_named(mapped.0, mapped.1, mods, phase);
    }

    fn decode_csi_letter_key(&mut self, body: &[CsiParam], final_byte: u8) {
        let groups = split_csi_groups(body);
        let (mods, phase) = decode_mods_and_phase(groups.get(1));
        let mapped = match final_byte {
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
            _ => return,
        };
        self.push_named(mapped.0, mapped.1, mods, phase);
    }
}

fn extract_integers(params: &[CsiParam]) -> Vec<i64> {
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
fn split_csi_groups(params: &[CsiParam]) -> Vec<Vec<i64>> {
    let mut groups: Vec<Vec<i64>> = Vec::new();
    let mut cur: Vec<i64> = Vec::new();
    for p in params {
        match p {
            CsiParam::Integer(v) => cur.push(*v),
            CsiParam::P(b';') => {
                groups.push(core::mem::take(&mut cur));
            }
            CsiParam::P(b':') => {}
            CsiParam::P(_) => {}
        }
    }
    if !cur.is_empty() || !groups.is_empty() {
        groups.push(cur);
    }
    groups
}

fn decode_mods_and_phase(group: Option<&Vec<i64>>) -> (KeyMods, KeyPhase) {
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

fn char_to_code(c: char) -> String {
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
fn parse_osc_rgb(spec: &str) -> Option<(u8, u8, u8)> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_kitty_keyboard_protocol_press_repeat_release_and_shifted() {
        let mut dec = VtInputDecoder::new();
        // 'a' with Shift+Ctrl, shifted 'A', Release event: CSI 97:65;6:3u
        dec.feed(b"\x1b[97:65;6:3u");
        // Escape press via kitty protocol: CSI 27u
        dec.feed(b"\x1b[27u");
        let evs = dec.drain();
        assert_eq!(
            evs,
            vec![
                TerminalInput::Key {
                    key: "A".into(),
                    code: "KeyA".into(),
                    mods: KeyMods::SHIFT.union(KeyMods::CTRL),
                    phase: KeyPhase::Release,
                },
                TerminalInput::Key {
                    key: CLOSE_KEY_ESCAPE.into(),
                    code: "Escape".into(),
                    mods: KeyMods::NONE,
                    phase: KeyPhase::Press,
                },
            ]
        );
    }

    #[test]
    fn handles_split_sequences_and_split_utf8_across_reads() {
        let mut dec = VtInputDecoder::new();
        // Split arrow key + split 3-byte CJK UTF-8 ("界" = E7 95 8C) across 1-byte reads.
        for &b in b"\x1b[1;5A\xe7\x95\x8c" {
            dec.feed(&[b]);
        }
        let evs = dec.drain();
        assert_eq!(
            evs,
            vec![
                TerminalInput::Key {
                    key: "ArrowUp".into(),
                    code: "ArrowUp".into(),
                    mods: KeyMods::CTRL,
                    phase: KeyPhase::Press,
                },
                TerminalInput::Key {
                    key: "界".into(),
                    code: String::new(),
                    mods: KeyMods::NONE,
                    phase: KeyPhase::Press,
                },
            ]
        );
    }

    #[test]
    fn resolves_esc_ambiguity_via_timeout_flush_without_breaking_csi() {
        let mut dec = VtInputDecoder::new();
        dec.feed(b"\x1b");
        assert!(dec.has_pending_esc());
        assert!(dec.drain().is_empty());

        // Timeout fires: flushes bare Escape press.
        dec.flush_pending_esc();
        assert!(!dec.has_pending_esc());
        assert_eq!(
            dec.drain(),
            vec![TerminalInput::Key {
                key: CLOSE_KEY_ESCAPE.into(),
                code: "Escape".into(),
                mods: KeyMods::NONE,
                phase: KeyPhase::Press,
            }]
        );

        // Split CSI: ESC arrives first, then "[B" arrives before timeout.
        dec.feed(b"\x1b");
        assert!(dec.has_pending_esc());
        dec.feed(b"[B");
        assert!(!dec.has_pending_esc());
        assert_eq!(
            dec.drain(),
            vec![TerminalInput::Key {
                key: "ArrowDown".into(),
                code: "ArrowDown".into(),
                mods: KeyMods::NONE,
                phase: KeyPhase::Press,
            }]
        );
    }

    #[test]
    fn decodes_sgr_mouse_focus_paste_and_swallows_apc_and_unknown_csi() {
        let mut dec = VtInputDecoder::new();
        // Left click at (10, 5) -> 0-based (9, 4), motion, wheel down
        dec.feed(b"\x1b[<0;10;5M\x1b[<0;10;5m\x1b[<35;12;6M\x1b[<65;10;5M");
        // Focus in/out
        dec.feed(b"\x1b[I\x1b[O");
        // Bracketed paste with literal newline
        dec.feed(b"\x1b[200~hello\rworld\x1b[201~");
        // Kitty graphics APC reply MUST be swallowed (zero leaked key events)
        dec.feed(b"\x1b_Gi=31;OK\x1b\\");
        // Unknown CSI must be ignored safely
        dec.feed(b"\x1b[99;1;2z");

        let evs = dec.drain();
        assert_eq!(
            evs,
            vec![
                TerminalInput::Mouse {
                    col: 9,
                    row: 4,
                    button: 0,
                    kind: MouseKind::Down,
                    mods: KeyMods::NONE,
                },
                TerminalInput::Mouse {
                    col: 9,
                    row: 4,
                    button: 0,
                    kind: MouseKind::Up,
                    mods: KeyMods::NONE,
                },
                TerminalInput::Mouse {
                    col: 11,
                    row: 5,
                    button: 0,
                    kind: MouseKind::Move,
                    mods: KeyMods::NONE,
                },
                TerminalInput::Mouse {
                    col: 9,
                    row: 4,
                    button: 1,
                    kind: MouseKind::ScrollDown,
                    mods: KeyMods::NONE,
                },
                TerminalInput::Focus(true),
                TerminalInput::Focus(false),
                TerminalInput::Paste("hello\nworld".into()),
            ]
        );
    }

    #[test]
    fn decodes_all_probe_replies_including_da1_da2_xtversion_decrqm_16t_osc11() {
        let mut dec = VtInputDecoder::new();
        dec.feed(b"\x1b[?2026;2$y");
        dec.feed(b"\x1b[?2027;1$y");
        dec.feed(b"\x1b[?1u");
        dec.feed(b"\x1bP>|kitty(0.39.0)\x1b\\");
        dec.feed(b"\x1b[6;18;9t");
        dec.feed(b"\x1b]11;rgb:1e1e/2222/2a2a\x1b\\");
        dec.feed(b"\x1b[>1;4000;0c");
        dec.feed(b"\x1b[?62;4;22c");

        let evs = dec.drain();
        assert_eq!(
            evs,
            vec![
                TerminalInput::Probe(ProbeReply::Decrqm { mode: 2026, status: 2 }),
                TerminalInput::Probe(ProbeReply::Decrqm { mode: 2027, status: 1 }),
                TerminalInput::Probe(ProbeReply::KittyKeyboardFlags(1)),
                TerminalInput::Probe(ProbeReply::XtVersion("kitty(0.39.0)".into())),
                TerminalInput::Probe(ProbeReply::CellPixels { height: 18, width: 9 }),
                TerminalInput::Probe(ProbeReply::OscColor {
                    index: 11,
                    r: 0x1e,
                    g: 0x22,
                    b: 0x2a,
                }),
                TerminalInput::Probe(ProbeReply::Da2 {
                    p1: 1,
                    p2: 4000,
                    p3: 0,
                }),
                TerminalInput::Probe(ProbeReply::Da1(vec![62, 4, 22])),
            ]
        );
    }
}
