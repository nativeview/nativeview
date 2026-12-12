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
//! - Safely swallows APC payloads (e.g. Kitty graphics replies) with bounded string buffering.

mod dispatch;
mod keys;
#[cfg(test)]
mod tests;
mod types;

pub use self::types::{KeyMods, KeyPhase, MouseKind, ProbeReply, TerminalInput};

use nativeview_abi::CLOSE_KEY_ESCAPE;
use vtparse::VTParser;

use self::keys::{char_to_code, map_ss3_key};

/// Maximum byte length buffered for a single OSC or DCS/APC/PM/SOS string before dropping it to
/// prevent unbounded memory growth on hostile or oversized terminal streams (~144 KiB raw payload
/// base64-encoded).
pub const MAX_OSC_BYTES: usize = 192 * 1024;

/// Maximum UTF-8 byte length buffered for a single bracketed paste (`CSI 200 ~` ... `CSI 201 ~`)
/// to prevent unbounded memory growth on hostile or unterminated paste streams.
pub const MAX_PASTE_BYTES: usize = MAX_OSC_BYTES;

/// Stateful, sans-I/O VT input decoder wrapping `vtparse::VTParser`.
pub struct VtInputDecoder {
    parser: VTParser,
    state: DecoderState,
}

#[derive(Default)]
pub(super) struct DecoderState {
    pub(super) events: Vec<TerminalInput>,
    pub(super) in_paste: bool,
    pub(super) paste_buf: String,
    pub(super) dcs_xtversion: bool,
    pub(super) dcs_buf: Vec<u8>,
    /// True while inside an active CSI sequence fed to `vtparse`.
    pub(super) in_csi: bool,
    /// True while inside an active OSC string (terminated by BEL `\x07`, ST `\x1b\\`, or `0x9C`).
    pub(super) in_osc: bool,
    /// Number of body bytes observed in the current OSC string.
    pub(super) osc_bytes: usize,
    /// Set when the current OSC string exceeded [`MAX_OSC_BYTES`] so remaining bytes are discarded
    /// until the string terminator without leaking into ground input.
    pub(super) osc_overflow: bool,
    /// True while inside an active DCS/APC/PM/SOS string (terminated by ST `\x1b\\` or `0x9C`).
    pub(super) in_string: bool,
    /// Number of body bytes observed in the current DCS/APC/PM/SOS string.
    pub(super) string_bytes: usize,
    /// Set when the current DCS/APC/PM/SOS string exceeded [`MAX_OSC_BYTES`].
    pub(super) string_overflow: bool,
    /// True after `ESC O` (SS3 prefix); next printable byte maps via `map_ss3_key`.
    pub(super) in_ss3: bool,
    /// Set when `0x1B` terminated an OSC/DCS/APC string so the trailing `\` of `ESC \` (ST) is
    /// consumed without triggering `pending_esc` or `Alt+\`.
    pub(super) expect_st_backslash: bool,
    /// Ground-state `0x1B` buffered until the next byte resolves whether it is a CSI/OSC/SS3/Alt
    /// sequence or a bare Escape key press flushed on timeout.
    pub(super) pending_esc: bool,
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
            // or after an overflowed string reset.
            if self.state.expect_st_backslash {
                self.state.expect_st_backslash = false;
                if b == b'\\' {
                    self.parser = VTParser::new();
                    continue;
                }
                // Aborted string followed immediately by a new escape sequence (e.g.
                // `\x1b]52;c;abc\x1b[A`): reset vtparse to ground and re-interpret `b` as
                // following that ESC via the `pending_esc` branch below.
                self.parser = VTParser::new();
                self.state.pending_esc = true;
            }

            // Active OSC string (`ESC ] ...`): ends on BEL (0x07), 8-bit ST (0x9C), ESC (0x1B),
            // or CAN/SUB (0x18/0x1A).
            if self.state.in_osc {
                if b == 0x18 || b == 0x1A {
                    self.state.in_osc = false;
                    self.state.expect_st_backslash = false;
                    self.state.osc_overflow = false;
                    self.state.osc_bytes = 0;
                    self.parser = VTParser::new();
                } else if b == 0x07 || b == 0x9C {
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

            // Active DCS/APC/PM/SOS string: ends on 8-bit ST (0x9C), ESC (0x1B), or CAN/SUB.
            if self.state.in_string {
                if b == 0x18 || b == 0x1A {
                    self.state.in_string = false;
                    self.state.expect_st_backslash = false;
                    self.state.string_overflow = false;
                    self.state.string_bytes = 0;
                    self.state.dcs_xtversion = false;
                    self.state.dcs_buf.clear();
                    self.parser = VTParser::new();
                } else if b == 0x9C {
                    self.state.in_string = false;
                    self.state.expect_st_backslash = false;
                    if self.state.string_overflow {
                        self.state.string_overflow = false;
                        self.state.string_bytes = 0;
                        self.parser = VTParser::new();
                    } else {
                        self.state.string_bytes = 0;
                        self.parser.parse(&[b], &mut self.state);
                    }
                } else if b == 0x1B {
                    self.state.in_string = false;
                    if self.state.string_overflow {
                        self.state.string_overflow = false;
                        self.state.string_bytes = 0;
                        self.parser = VTParser::new();
                    } else {
                        self.state.string_bytes = 0;
                        self.parser.parse(&[b], &mut self.state);
                    }
                    self.state.expect_st_backslash = true;
                } else if !self.state.string_overflow {
                    self.state.string_bytes = self.state.string_bytes.saturating_add(1);
                    if self.state.string_bytes > MAX_OSC_BYTES {
                        self.state.string_overflow = true;
                        self.state.dcs_xtversion = false;
                        self.state.dcs_buf.clear();
                        self.parser = VTParser::new();
                    } else {
                        self.parser.parse(&[b], &mut self.state);
                    }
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
                    if b == 0x18 || b == 0x1A || (0x40..=0x7E).contains(&b) {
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
                        self.state.string_bytes = 0;
                        self.state.string_overflow = false;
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

    /// Returns `true` while an OSC string (such as a multi-chunk OSC 52 clipboard reply) is
    /// actively streaming bytes into the decoder.
    #[inline]
    pub fn is_in_osc(&self) -> bool {
        self.state.in_osc
    }

    /// Returns `true` while the decoder is partway through an incomplete VT escape sequence
    /// (`OSC`, `CSI`, `DCS`/`APC`/`PM`/`SOS`, `SS3`, or the trailing `\` of `ESC \`).
    #[inline]
    pub fn is_mid_sequence(&self) -> bool {
        self.state.in_osc
            || self.state.in_csi
            || self.state.in_string
            || self.state.in_ss3
            || self.state.expect_st_backslash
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

    /// Discards any pending standalone `0x1B` byte without emitting an `Escape` key press and
    /// resets the VT parser back to ground state (e.g. across terminal suspend/resume boundaries).
    pub fn discard_pending_esc(&mut self) {
        if !self.state.pending_esc {
            return;
        }
        self.state.pending_esc = false;
        self.state.in_ss3 = false;
        self.parser = VTParser::new();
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
