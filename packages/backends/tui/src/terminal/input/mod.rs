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

mod keys;
#[cfg(test)]
mod tests;

use nativeview_abi::{EventFlags, CLOSE_KEY_ESCAPE};
use vtparse::{CsiParam, VTActor, VTParser};

use self::keys::{
    char_to_code, decode_kitty_key_u, decode_mods_and_phase, extract_integers, map_csi_letter_key,
    map_tilde_key, parse_osc_rgb, split_csi_groups,
};

/// Bitmask of keyboard/mouse modifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct KeyMods(pub u8);

impl KeyMods {
    /// No modifiers active.
    pub const NONE: Self = Self(0);
    /// Shift modifier.
    pub const SHIFT: Self = Self(1 << 0);
    /// Alt / Option modifier.
    pub const ALT: Self = Self(1 << 1);
    /// Control modifier.
    pub const CTRL: Self = Self(1 << 2);
    /// Super / Command / Meta modifier.
    pub const SUPER: Self = Self(1 << 3);

    /// Returns `true` when every bit in `flag` is set.
    #[inline]
    pub const fn contains(self, flag: Self) -> bool {
        (self.0 & flag.0) == flag.0
    }

    /// Combines two modifier bitmasks.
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
    /// Initial key press.
    Press,
    /// Auto-repeated key press while held.
    Repeat,
    /// Key release (Kitty keyboard protocol).
    Release,
}

/// Decoded SGR mouse event kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseKind {
    /// Mouse button pressed.
    Down,
    /// Mouse button released.
    Up,
    /// Pointer moved with no button held.
    Move,
    /// Pointer moved while holding a button.
    Drag,
    /// Mouse wheel scrolled up.
    ScrollUp,
    /// Mouse wheel scrolled down.
    ScrollDown,
    /// Mouse wheel scrolled left.
    ScrollLeft,
    /// Mouse wheel scrolled right.
    ScrollRight,
}

/// Decoded terminal capability probe reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeReply {
    /// Primary Device Attributes (`CSI ? ... c`).
    Da1(Vec<u16>),
    /// Secondary Device Attributes (`CSI > p1 ; p2 ; p3 c`).
    Da2 {
        /// Terminal type code.
        p1: u16,
        /// Firmware/version parameter.
        p2: u16,
        /// ROM cartridge / extra parameter.
        p3: u16,
    },
    /// `XTVERSION` (`DCS > | ... ST`).
    XtVersion(String),
    /// `DECRPM` reply to `DECRQM` (`CSI ? mode ; status $ y`).
    Decrqm {
        /// Queried DEC private mode number.
        mode: u16,
        /// DECRPM status code (`1..=3` = supported).
        status: u16,
    },
    /// Cell pixel size (`CSI 6 ; height ; width t`).
    CellPixels {
        /// Cell height in pixels.
        height: u16,
        /// Cell width in pixels.
        width: u16,
    },
    /// Kitty keyboard flags query reply (`CSI ? flags u`).
    KittyKeyboardFlags(u16),
    /// OSC 10 (fg) or OSC 11 (bg) terminal color reply.
    OscColor {
        /// OSC index (`10` foreground, `11` background).
        index: u8,
        /// Red channel (`0..=255`).
        r: u8,
        /// Green channel (`0..=255`).
        g: u8,
        /// Blue channel (`0..=255`).
        b: u8,
    },
}

/// Normalized terminal input event produced by [`VtInputDecoder`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalInput {
    /// Decoded keyboard event.
    Key {
        /// W3C `KeyboardEvent.key` string.
        key: String,
        /// W3C `KeyboardEvent.code` string.
        code: String,
        /// Active modifier bitmask.
        mods: KeyMods,
        /// Press, repeat, or release phase.
        phase: KeyPhase,
    },
    /// Decoded SGR mouse event.
    Mouse {
        /// 0-indexed column.
        col: u16,
        /// 0-indexed row.
        row: u16,
        /// SGR mouse button index.
        button: u8,
        /// Mouse action kind.
        kind: MouseKind,
        /// Active modifier bitmask.
        mods: KeyMods,
    },
    /// Terminal focus gained (`true`) or lost (`false`).
    Focus(bool),
    /// Bracketed paste payload.
    Paste(String),
    /// Terminal capability probe reply.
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
            code: CLOSE_KEY_ESCAPE.to_owned(),
            mods: KeyMods::NONE,
            phase: KeyPhase::Press,
        });
    }

    /// Drains all decoded events into `out`.
    pub fn drain_into(&mut self, out: &mut Vec<TerminalInput>) {
        out.append(&mut self.state.events);
    }

    /// Drains all decoded events as a `Vec<TerminalInput>`.
    #[cfg(test)]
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
            0x1B => self.push_named(
                CLOSE_KEY_ESCAPE,
                CLOSE_KEY_ESCAPE,
                KeyMods::NONE,
                KeyPhase::Press,
            ),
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
            0x1B => self.push_named(
                CLOSE_KEY_ESCAPE,
                CLOSE_KEY_ESCAPE,
                KeyMods::NONE,
                KeyPhase::Press,
            ),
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
            const WHEEL_KINDS: [MouseKind; 4] = [
                MouseKind::ScrollUp,
                MouseKind::ScrollDown,
                MouseKind::ScrollLeft,
                MouseKind::ScrollRight,
            ];
            (WHEEL_KINDS[(btn_code & 3) as usize], btn_code)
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
        if let Some(ev) = decode_kitty_key_u(body) {
            self.events.push(ev);
        }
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
        if let Some((key, code)) = map_tilde_key(key_num) {
            self.push_named(key, code, mods, phase);
        }
    }

    fn decode_csi_letter_key(&mut self, body: &[CsiParam], final_byte: u8) {
        let groups = split_csi_groups(body);
        let (mods, phase) = decode_mods_and_phase(groups.get(1));
        if let Some((key, code)) = map_csi_letter_key(final_byte) {
            self.push_named(key, code, mods, phase);
        }
    }
}
