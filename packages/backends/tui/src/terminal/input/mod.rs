//! Sans-I/O VT terminal input decoder built on `vtparse 0.7`.
//!
//! Decodes:
//! - Kitty keyboard protocol (`CSI key[:shifted[:base]] ; mods[:event] u` + functional keys)
//! - Legacy VT/xterm keys (C0 controls, `0x7F` Backspace, Alt+key/BS/Enter/Tab/Space/punct,
//!   `ESC ESC`, SS3 F1-F4/arrows/Home/End, CSI arrows/Home/End/PageUp/PageDown/F1-F12,
//!   Shift+Tab `CSI Z`)
//! - SGR 1006 / 1016 mouse events (press, release, drag, motion, wheel, extra buttons 8/9, mods)
//! - Focus in / out (`CSI I` / `CSI O`)
//! - Bracketed paste (`CSI 200 ~` ... `CSI 201 ~`)
//! - Startup capability probe replies (DA1, DA2, XTVERSION, DECRQM/DECRPM, CSI 16t cell pixels,
//!   Kitty keyboard flags query, OSC 10/11 colors)
//! - OSC 52 selection data replies (`ESC ] 52 ; <target> ; <base64> ST`) with bounded OSC buffering
//! - Safely swallows APC payloads (e.g. Kitty graphics replies) without leaking keys.

mod keys;
#[cfg(test)]
mod tests;
mod types;

pub use self::types::{KeyMods, KeyPhase, MouseKind, ProbeReply, TerminalInput};

use nativeview_abi::{ColorScheme, CLOSE_KEY_ESCAPE};
use vtparse::{CsiParam, VTActor, VTParser};

use self::keys::{
    char_to_code, decode_kitty_key_u, decode_mods_and_phase, extract_integers_stack,
    map_csi_letter_key, map_ss3_key, map_tilde_key, parse_osc_rgb, split_csi_groups,
};

/// Maximum byte length buffered for a single OSC string before dropping it to prevent unbounded
/// memory growth on hostile or oversized terminal streams (~144 KiB raw payload base64-encoded).
pub const MAX_OSC_BYTES: usize = 192 * 1024;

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
    /// True while inside an active CSI sequence fed to `vtparse`.
    in_csi: bool,
    /// True while inside an active OSC string (terminated by BEL `\x07`, ST `\x1b\\`, or `0x9C`).
    in_osc: bool,
    /// Number of body bytes observed in the current OSC string.
    osc_bytes: usize,
    /// Set when the current OSC string exceeded [`MAX_OSC_BYTES`] so remaining bytes are discarded
    /// until the string terminator without leaking into ground input.
    osc_overflow: bool,
    /// True while inside an active DCS/APC/PM/SOS string (terminated by ST `\x1b\\` or `0x9C`).
    in_string: bool,
    /// True after `ESC O` (SS3 prefix); next printable byte maps via `map_ss3_key`.
    in_ss3: bool,
    /// Set when `0x1B` terminated an OSC/DCS/APC string so the trailing `\` of `ESC \` (ST) is
    /// consumed without triggering `pending_esc` or `Alt+\`.
    expect_st_backslash: bool,
    /// Ground-state `0x1B` buffered until the next byte resolves whether it is a CSI/OSC/SS3/Alt
    /// sequence or a bare Escape key press flushed on timeout.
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
        let mut i = 0usize;
        while i < bytes.len() {
            let b = bytes[i];
            i += 1;

            // Inside bracketed paste, forward bytes straight to `vtparse` so UTF-8 text accumulates
            // and `CSI 201 ~` ends the paste cleanly.
            if self.state.in_paste {
                self.parser.parse(&[b], &mut self.state);
                continue;
            }

            // Consume trailing `\` of an `ESC \` (ST) string terminator cleanly, even across splits
            // or after an overflowed OSC reset.
            if self.state.expect_st_backslash {
                self.state.expect_st_backslash = false;
                if b == b'\\' {
                    self.parser = VTParser::new();
                    continue;
                }
                // Unexpected byte after string-terminating ESC: reset vtparse to ground and
                // re-interpret this byte as following a bare ESC or ground input.
                self.parser = VTParser::new();
            }

            // Active OSC string (`ESC ] ...`): ends on BEL (0x07), 8-bit ST (0x9C), or ESC (0x1B).
            if self.state.in_osc {
                if b == 0x07 || b == 0x9C {
                    self.state.in_osc = false;
                    self.state.expect_st_backslash = false;
                    if self.state.osc_overflow {
                        self.state.osc_overflow = false;
                        self.state.osc_bytes = 0;
                        self.parser = VTParser::new();
                    } else {
                        self.state.osc_bytes = 0;
                        self.parser.parse(&[b], &mut self.state);
                    }
                } else if b == 0x1B {
                    self.state.in_osc = false;
                    if self.state.osc_overflow {
                        self.state.osc_overflow = false;
                        self.state.osc_bytes = 0;
                        self.parser = VTParser::new();
                    } else {
                        self.state.osc_bytes = 0;
                        self.parser.parse(&[b], &mut self.state);
                    }
                    self.state.expect_st_backslash = true;
                } else if !self.state.osc_overflow {
                    self.state.osc_bytes = self.state.osc_bytes.saturating_add(1);
                    if self.state.osc_bytes > MAX_OSC_BYTES {
                        self.state.osc_overflow = true;
                        self.parser = VTParser::new();
                    } else {
                        self.parser.parse(&[b], &mut self.state);
                    }
                }
                continue;
            }

            // Active DCS/APC/PM/SOS string: ends on 8-bit ST (0x9C) or ESC (0x1B).
            if self.state.in_string {
                if b == 0x9C {
                    self.state.in_string = false;
                    self.state.expect_st_backslash = false;
                    self.parser.parse(&[b], &mut self.state);
                } else if b == 0x1B {
                    self.state.in_string = false;
                    self.parser.parse(&[b], &mut self.state);
                    self.state.expect_st_backslash = true;
                } else {
                    self.parser.parse(&[b], &mut self.state);
                }
                continue;
            }

            // Active CSI sequence (`ESC [ ...`): terminates on final byte 0x40..=0x7E, CAN/SUB, or ESC.
            if self.state.in_csi {
                if b == 0x1B {
                    self.state.in_csi = false;
                    self.parser = VTParser::new();
                    self.state.pending_esc = true;
                } else {
                    if b == 0x18 || b == 0x1A {
                        self.state.in_csi = false;
                    }
                    self.parser.parse(&[b], &mut self.state);
                }
                continue;
            }

            // SS3 single-byte dispatch (`ESC O <byte>`): F1-F4, arrows, Home/End.
            if self.state.in_ss3 {
                self.state.in_ss3 = false;
                if b == 0x1B {
                    self.state.pending_esc = true;
                    continue;
                }
                if let Some((key, code)) = map_ss3_key(b) {
                    self.state.push_named(key, code, KeyMods::NONE, KeyPhase::Press);
                }
                continue;
            }

            // Pending ground-state ESC: resolve CSI/OSC/DCS/APC/SS3/ESC-ESC/Alt+key without
            // wedging `vtparse` in `Escape` or `EscapeIntermediate`.
            if self.state.pending_esc {
                self.state.pending_esc = false;
                match b {
                    b'[' => {
                        self.state.in_csi = true;
                        self.parser.parse(b"\x1b[", &mut self.state);
                    }
                    b']' => {
                        self.state.in_osc = true;
                        self.state.osc_bytes = 0;
                        self.state.osc_overflow = false;
                        self.parser.parse(b"\x1b]", &mut self.state);
                    }
                    b'P' | b'_' | b'^' | b'X' => {
                        self.state.in_string = true;
                        self.parser.parse(&[0x1B, b], &mut self.state);
                    }
                    b'O' => {
                        self.state.in_ss3 = true;
                    }
                    0x1B => {
                        self.state.push_named(
                            CLOSE_KEY_ESCAPE,
                            CLOSE_KEY_ESCAPE,
                            KeyMods::NONE,
                            KeyPhase::Press,
                        );
                    }
                    0x7F | 0x08 => {
                        self.state
                            .push_named("Backspace", "Backspace", KeyMods::ALT, KeyPhase::Press);
                    }
                    0x0D => {
                        self.state
                            .push_named("Enter", "Enter", KeyMods::ALT, KeyPhase::Press);
                    }
                    0x09 => {
                        self.state
                            .push_named("Tab", "Tab", KeyMods::ALT, KeyPhase::Press);
                    }
                    0x20..=0x7E => {
                        let ch = char::from(b);
                        let mut mods = KeyMods::ALT;
                        if ch.is_ascii_uppercase() {
                            mods = mods.union(KeyMods::SHIFT);
                        }
                        self.state.events.push(TerminalInput::Key {
                            key: ch.to_string(),
                            code: char_to_code(ch),
                            mods,
                            phase: KeyPhase::Press,
                        });
                    }
                    _ => {}
                }
                continue;
            }

            // Ground state: buffer `0x1B` until next byte or Escape timeout flush.
            if b == 0x1B {
                self.state.pending_esc = true;
                continue;
            }

            // Ground-state plain byte (including multi-byte UTF-8 and C0 controls): feed to vtparse.
            self.parser.parse(&[b], &mut self.state);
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
        self.state.in_ss3 = false;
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
        // `vtparse 0.7` dispatches DEL (`0x7F`) to `print` instead of `execute_c0_or_c1`.
        if c == '\x7f' {
            if !self.in_paste {
                self.push_named("Backspace", "Backspace", KeyMods::NONE, KeyPhase::Press);
            }
            return;
        }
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
        _intermediates: &[u8],
        _ignored_excess_intermediates: bool,
        _byte: u8,
    ) {
        // Ground-state ESC sequences (Alt chords, SS3, ST) are decoded directly in `feed()` so
        // `vtparse` never wedges on `ESC 0x7F`/`ESC Space`/`ESC ESC` or leaks ST backslashes.
        self.pending_esc = false;
    }

    fn csi_dispatch(&mut self, params: &[CsiParam], parameters_truncated: bool, byte: u8) {
        self.pending_esc = false;
        self.in_csi = false;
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
                let nums: Vec<u16> = body
                    .iter()
                    .filter_map(|p| match p {
                        CsiParam::Integer(v) => u16::try_from(*v).ok(),
                        CsiParam::P(_) => None,
                    })
                    .collect();
                self.events.push(TerminalInput::Probe(ProbeReply::Da1(nums)));
            }
            // DA2 reply: CSI > p1 ; p2 ; p3 c
            (Some(b'>'), None, b'c') => {
                let (nums, len) = extract_integers_stack::<3>(body);
                let p1 = if len >= 1 { nums[0].clamp(0, i64::from(u16::MAX)) as u16 } else { 0 };
                let p2 = if len >= 2 { nums[1].clamp(0, i64::from(u16::MAX)) as u16 } else { 0 };
                let p3 = if len >= 3 { nums[2].clamp(0, i64::from(u16::MAX)) as u16 } else { 0 };
                self.events
                    .push(TerminalInput::Probe(ProbeReply::Da2 { p1, p2, p3 }));
            }
            // DECRPM reply: CSI ? mode ; status $ y
            (Some(b'?'), Some(b'$'), b'y') => {
                let (nums, len) = extract_integers_stack::<2>(body);
                if len >= 2
                    && let (Ok(mode), Ok(status)) = (u16::try_from(nums[0]), u16::try_from(nums[1]))
                {
                    self.events
                        .push(TerminalInput::Probe(ProbeReply::Decrqm { mode, status }));
                }
            }
            // DEC mode 2031 color-scheme DSR notification: CSI ? 997 ; 1 n (dark) / 2 n (light)
            (Some(b'?'), None, b'n') => {
                let (nums, len) = extract_integers_stack::<2>(body);
                if len >= 2 && nums[0] == 997 {
                    match nums[1] {
                        1 => self
                            .events
                            .push(TerminalInput::ColorScheme(ColorScheme::Dark)),
                        2 => self
                            .events
                            .push(TerminalInput::ColorScheme(ColorScheme::Light)),
                        _ => {}
                    }
                }
            }
            // Kitty keyboard query reply: CSI ? flags u
            (Some(b'?'), None, b'u') => {
                let (nums, len) = extract_integers_stack::<1>(body);
                let flags = if len >= 1 {
                    nums[0].clamp(0, i64::from(u16::MAX)) as u16
                } else {
                    0
                };
                self.events
                    .push(TerminalInput::Probe(ProbeReply::KittyKeyboardFlags(flags)));
            }
            // Kitty keyboard protocol event: CSI codepoint[:shifted[:base]] ; mods[:event_type] u
            (None, None, b'u') => {
                self.decode_kitty_key_u(body);
            }
            // CSI 6 ; height ; width t -> cell pixel size reply to CSI 16 t
            (None, None, b't') => {
                let (nums, len) = extract_integers_stack::<3>(body);
                if len >= 3
                    && nums[0] == 6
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
        if params.len() < 2 {
            return;
        }
        let Ok(code_str) = core::str::from_utf8(params[0]) else {
            return;
        };
        match code_str {
            "10" | "11" => {
                let index: u8 = if code_str == "10" { 10 } else { 11 };
                let Ok(spec) = core::str::from_utf8(params[1]) else {
                    return;
                };
                if let Some((r, g, b)) = parse_osc_rgb(spec) {
                    self.events
                        .push(TerminalInput::Probe(ProbeReply::OscColor { index, r, g, b }));
                }
            }
            "52" => {
                if params.len() < 3 || params[1].len() > 16 {
                    return;
                }
                let Ok(target) = core::str::from_utf8(params[1]) else {
                    return;
                };
                let Ok(payload) = core::str::from_utf8(params[2]) else {
                    return;
                };
                if payload == "?" {
                    return;
                }
                self.events.push(TerminalInput::Osc52 {
                    target: target.to_owned(),
                    payload: payload.to_owned(),
                });
            }
            _ => {}
        }
    }

    fn apc_dispatch(&mut self, data: Vec<u8>) {
        // Parse Kitty graphics query replies (`Gi=...;OK`) and swallow all other APC payloads
        // cleanly so they never leak as key events.
        self.pending_esc = false;
        if data.first() == Some(&b'G')
            && let Some(sep) = data.iter().position(|&b| b == b';')
            && data.get(sep + 1..).is_some_and(|rest| rest == b"OK")
        {
            self.events
                .push(TerminalInput::Probe(ProbeReply::KittyGraphicsOk));
        }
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
        let (nums, len) = extract_integers_stack::<3>(body);
        if len < 3 {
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
        let is_extra = (cb & 128) != 0;
        let low_btn = (cb & 3) as u8;
        // SGR buttons 8..=11 set bit 7 (128); map them to indices 4..=7 instead of aliasing 0..=3.
        let btn_code = if is_extra { 4 + low_btn } else { low_btn };

        let (kind, button) = if is_wheel && !is_extra {
            const WHEEL_KINDS: [MouseKind; 4] = [
                MouseKind::ScrollUp,
                MouseKind::ScrollDown,
                MouseKind::ScrollLeft,
                MouseKind::ScrollRight,
            ];
            (WHEEL_KINDS[(low_btn & 3) as usize], low_btn)
        } else if is_motion {
            if !is_extra && low_btn == 3 {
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
        let key_num = groups.get(0).and_then(|g| g.sub(0)).unwrap_or(0);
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
