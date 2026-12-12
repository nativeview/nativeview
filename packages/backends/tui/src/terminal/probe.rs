//! One-RTT startup terminal capability probe pipelined in a single write and terminated by a
//! Primary Device Attributes (`DA1`, `CSI c`) sentinel.

use std::io;
use std::time::{Duration, Instant};

use nativeview_abi::{ColorRgba, ColorScheme};

use crate::{CellMetrics, ColorDepth};

use super::input::{ProbeReply, TerminalInput, VtInputDecoder};
use super::tty::{self, TtyDriver, TtyRead, KITTY_KB_PUSH, MODE_2027_ENABLE};

/// Number of pipelined queries written by [`STARTUP_PROBE_SEQUENCE`] / [`STARTUP_PROBE_SEQUENCE_TMUX`].
const STARTUP_PROBE_QUERY_COUNT: u32 = 9;

/// Returns the bounded count of startup probe replies still potentially in flight when the
/// startup probe times out before `DA1` arrives.
#[inline]
const fn remaining_startup_queries(replies_seen: u32) -> u32 {
    let rem = STARTUP_PROBE_QUERY_COUNT.saturating_sub(replies_seen);
    if rem == 0 { 1 } else { rem }
}

/// Single-write pipelined startup query batch terminated by `DA1` (`\x1b[c`).
pub const STARTUP_PROBE_SEQUENCE: &[u8] = concat!(
    "\x1b[?2026$p",                               // DECRQM 2026: synchronized output
    "\x1b[?2027$p",                               // DECRQM 2027: grapheme clustering
    "\x1b[?u",                                    // Kitty keyboard protocol query
    "\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\", // Kitty graphics 1x1 probe
    "\x1b[>0q",                                   // XTVERSION
    "\x1b[16t",                                   // CSI 16t: cell size in pixels
    "\x1b]11;?\x1b\\",                            // OSC 11: terminal background color
    "\x1b[?996n",                                 // DEC mode 2031: current dark/light color-scheme DSR query
    "\x1b[c",                                     // DA1 sentinel (virtually every VT terminal replies in FIFO order)
)
.as_bytes();

/// Startup probe sequence used inside `tmux`, wrapping the Kitty `a=q` graphics query in a tmux
/// DCS passthrough envelope so terminals only reply when `allow-passthrough` is actually enabled.
pub const STARTUP_PROBE_SEQUENCE_TMUX: &[u8] = concat!(
    "\x1b[?2026$p",
    "\x1b[?2027$p",
    "\x1b[?u",
    "\x1bPtmux;\x1b\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\x1b\\\x1b\\",
    "\x1b[>0q",
    "\x1b[16t",
    "\x1b]11;?\x1b\\",
    "\x1b[?996n",
    "\x1b[c",
)
.as_bytes();

/// Negotiated terminal capabilities from the one-RTT startup probe.
#[derive(Debug, Clone)]
pub struct TerminalCaps {
    /// Detected color depth (`NO_COLOR` / ANSI-16 / ANSI-256 / TrueColor).
    pub color_depth: ColorDepth,
    /// Whether DEC private mode 2026 synchronized output is supported (defaults to `false` until
    /// confirmed by `DECRQM 2026`).
    pub sync_output: bool,
    /// Whether DEC private mode 2027 grapheme clustering is supported.
    pub mode_2027: bool,
    /// Whether Kitty keyboard protocol progressive enhancement is supported.
    pub kitty_keyboard: bool,
    /// Whether the terminal replied `OK` to the Kitty graphics `a=q` query.
    pub kitty_graphics: bool,
    /// Raw physical cell pixel dimensions `(width, height)` reported by `CSI 16 t` (preserved
    /// unscaled for inline pixel presenters).
    pub cell_pixels: Option<(u16, u16)>,
    /// Terminal background color reported by OSC 11, if available.
    pub bg_color: Option<ColorRgba>,
    /// Explicit dark/light preference reported by DEC mode 2031 (`CSI ? 997 ; 1|2 n`), if
    /// available.
    pub color_scheme: Option<ColorScheme>,
    /// Terminal version banner reported by `XTVERSION`, if available.
    pub xtversion: Option<String>,
    /// Primary Device Attributes parameters reported by `DA1`.
    pub da1_params: Vec<u16>,
    /// Whether the terminal supports Background Color Erase (`bce`) for colored `EL` (`\x1b[K`).
    pub bce_supported: bool,
}

impl Default for TerminalCaps {
    fn default() -> Self {
        Self {
            color_depth: ColorDepth::detect_from_env(),
            sync_output: false,
            mode_2027: false,
            kitty_keyboard: false,
            kitty_graphics: false,
            cell_pixels: None,
            bg_color: None,
            color_scheme: None,
            xtversion: None,
            da1_params: Vec::new(),
            bce_supported: crate::flush::detect_bce_from_env(),
        }
    }
}

/// Derives [`ColorScheme::Dark`] or [`ColorScheme::Light`] from an sRGB background color using
/// WCAG linearized relative luminance (`L < 0.1791`, the exact equal-contrast midpoint between
/// pure black and pure white).
#[inline]
pub fn color_scheme_from_bg(bg: ColorRgba) -> ColorScheme {
    if crate::relative_luminance(bg) < 0.1791 {
        ColorScheme::Dark
    } else {
        ColorScheme::Light
    }
}

impl TerminalCaps {
    /// Resolves the initial [`ColorScheme`] from the startup probe: prefers an explicit DEC mode
    /// 2031 DSR report (`CSI ? 997 ; 1|2 n`), otherwise derives polarity from the probed OSC 11
    /// background luminance, or returns `None` when the terminal supports neither.
    pub fn detected_color_scheme(&self) -> Option<ColorScheme> {
        self.color_scheme
            .or_else(|| self.bg_color.map(color_scheme_from_bg))
    }

    /// Returns `true` when `DA1` advertised Sixel graphics support (parameter `4`).
    #[inline]
    pub fn supports_sixel(&self) -> bool {
        self.da1_params.contains(&4)
    }
    /// Derives logical-point [`CellMetrics`] for U1 layout from probed `CSI 16 t` cell pixels or
    /// `TIOCGWINSZ`, normalizing logical cell width to [`DEFAULT_CELL_WIDTH`] (`8.0`) so Retina /
    /// HiDPI physical pixel reports (`18×36`, `20×40`) adjust only the cell aspect ratio while
    /// preserving U1 logical-point spacing (clamping logical cell height to `12.0..=20.0`).
    pub fn cell_metrics(&self, cols: u16, rows: u16, px_w: u16, px_h: u16) -> CellMetrics {
        if let Some((w, h)) = self.cell_pixels
            && let Some(metrics) = super::metrics::derive_explicit_cell_metrics(w, h)
        {
            return metrics;
        }
        if let Some((_, _, metrics)) =
            super::metrics::derive_window_cell_geometry(cols, rows, px_w, px_h)
        {
            return metrics;
        }
        CellMetrics::default()
    }
}

/// Runs the one-RTT startup capability probe over `tty`, preserving any non-probe user input
/// events that arrived before `DA1` in `buffered_events`.
pub fn run_startup_probe(
    tty: &mut TtyDriver,
    decoder: &mut VtInputDecoder,
    buffered_events: &mut Vec<TerminalInput>,
    timeout: Duration,
) -> io::Result<TerminalCaps> {
    let mut caps = TerminalCaps::default();
    let probe_seq = if std::env::var_os("TMUX").is_some() {
        STARTUP_PROBE_SEQUENCE_TMUX
    } else {
        STARTUP_PROBE_SEQUENCE
    };
    tty.write_all(probe_seq)?;

    let deadline = Instant::now() + timeout;
    let mut read_buf = [0u8; 512];
    let mut decoded = Vec::new();
    let mut got_da1 = false;
    let mut got_eof = false;
    let mut replies_seen = 0u32;

    while !got_da1 {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        let rem_ms = (deadline - now).as_millis().clamp(1, 50) as i32;
        let n = match tty.read_input(&mut read_buf, rem_ms)? {
            TtyRead::Bytes(n) => n,
            TtyRead::Timeout => continue,
            TtyRead::Eof => {
                got_eof = true;
                break;
            }
        };
        decoder.feed(&read_buf[..n]);
        decoded.clear();
        decoder.drain_into(&mut decoded);
        for ev in decoded.drain(..) {
            match ev {
                TerminalInput::Probe(reply) => {
                    replies_seen = replies_seen.saturating_add(1);
                    apply_probe_reply(&mut caps, reply, &mut got_da1);
                }
                TerminalInput::ColorScheme(scheme) => {
                    replies_seen = replies_seen.saturating_add(1);
                    caps.color_scheme = Some(scheme);
                }
                other => buffered_events.push(other),
            }
        }
    }

    if !got_da1 && !got_eof {
        tty.note_queries(remaining_startup_queries(replies_seen));
    }

    // Enable negotiated progressive enhancements.
    let mut enable_seq = Vec::with_capacity(32);
    if caps.mode_2027 {
        enable_seq.extend_from_slice(MODE_2027_ENABLE);
    }
    if caps.kitty_keyboard {
        enable_seq.extend_from_slice(KITTY_KB_PUSH);
        tty::mark_kitty_keyboard_pushed(true);
    }
    if !enable_seq.is_empty() {
        tty.write_all(&enable_seq)?;
    }

    Ok(caps)
}

fn apply_probe_reply(caps: &mut TerminalCaps, reply: ProbeReply, got_da1: &mut bool) {
    match reply {
        ProbeReply::Da1(params) => {
            caps.da1_params = params;
            *got_da1 = true;
        }
        ProbeReply::Da2 { .. } => {}
        ProbeReply::XtVersion(v) => {
            caps.xtversion = Some(v);
        }
        ProbeReply::Decrqm { mode: 2026, status } => {
            // DECRPM status: 1=set, 2=reset (supported), 3=perm set; 0/4=unsupported.
            caps.sync_output = matches!(status, 1..=3);
        }
        ProbeReply::Decrqm { mode: 2027, status } => {
            caps.mode_2027 = matches!(status, 1..=3);
        }
        ProbeReply::Decrqm { .. } => {}
        ProbeReply::CellPixels { height, width } => {
            if width > 0 && height > 0 {
                caps.cell_pixels = Some((width, height));
            }
        }
        ProbeReply::WindowPixels { .. } => {}
        ProbeReply::KittyKeyboardFlags(_) => {
            caps.kitty_keyboard = true;
        }
        ProbeReply::KittyGraphicsOk => {
            caps.kitty_graphics = true;
        }
        ProbeReply::OscColor {
            index: 11,
            r,
            g,
            b,
        } => {
            caps.bg_color = Some(ColorRgba::rgb(r, g, b));
        }
        ProbeReply::OscColor { .. } => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_probe_reply_folding_parses_all_fields() {
        let mut dec = VtInputDecoder::new();
        dec.feed(b"\x1b[?2026;2$y\x1b[?2027;2$y\x1b[?0u\x1bP>|WezTerm 2026\x1b\\\x1b[6;20;10t\x1b]11;rgb:1010/1414/1c1c\x1b\\\x1b[?65;4c");
        let mut caps = TerminalCaps::default();
        assert!(!caps.sync_output, "sync_output must default to false until DECRQM 2026 confirms");
        let mut got_da1 = false;
        for ev in dec.drain() {
            if let TerminalInput::Probe(r) = ev {
                apply_probe_reply(&mut caps, r, &mut got_da1);
            }
        }
        assert!(got_da1);
        assert!(caps.sync_output);
        assert!(caps.mode_2027);
        assert!(caps.kitty_keyboard);
        assert_eq!(caps.cell_pixels, Some((10, 20)));
        assert_eq!(caps.bg_color, Some(ColorRgba::rgb(0x10, 0x14, 0x1c)));
        assert_eq!(caps.xtversion.as_deref(), Some("WezTerm 2026"));
        assert_eq!(caps.da1_params, vec![65, 4]);
    }

    #[test]
    fn retina_csi_16t_scales_to_logical_width_8_while_preserving_raw_pixels() {
        let mut caps = TerminalCaps {
            cell_pixels: Some((18, 36)),
            ..TerminalCaps::default()
        };
        let m = caps.cell_metrics(80, 24, 0, 0);
        assert_eq!(m.cell_width, 8.0);
        assert!((m.cell_height - 16.0).abs() < 1e-4, "expected 16.0, got {}", m.cell_height);
        assert_eq!(caps.cell_pixels, Some((18, 36)));

        caps.cell_pixels = Some((20, 40));
        let m2 = caps.cell_metrics(80, 24, 0, 0);
        assert_eq!(m2, CellMetrics::new(8.0, 16.0));

        // Tall 9x20 font preserves aspect ratio (~17.78pt) within 12..=20pt clamp.
        caps.cell_pixels = Some((9, 20));
        let m3 = caps.cell_metrics(80, 24, 0, 0);
        assert_eq!(m3.cell_width, 8.0);
        assert!((m3.cell_height - (20.0 * 8.0 / 9.0)).abs() < 1e-3);
    }

    #[test]
    fn osc11_luminance_and_mode_2031_derive_initial_color_scheme() {
        // Dark terminal backgrounds -> Dark
        for bg in [
            ColorRgba::rgb(0x00, 0x00, 0x00),
            ColorRgba::rgb(0x0f, 0x17, 0x2a),
            ColorRgba::rgb(0x00, 0x2b, 0x36), // Solarized Dark
            ColorRgba::rgb(0x28, 0x2c, 0x34), // One Dark
        ] {
            assert_eq!(color_scheme_from_bg(bg), ColorScheme::Dark, "{bg:?}");
        }
        // Light terminal backgrounds -> Light
        for bg in [
            ColorRgba::rgb(0xff, 0xff, 0xff),
            ColorRgba::rgb(0xf1, 0xf5, 0xf9),
            ColorRgba::rgb(0xfd, 0xf6, 0xe3), // Solarized Light
            ColorRgba::rgb(0xcc, 0xcc, 0xcc),
        ] {
            assert_eq!(color_scheme_from_bg(bg), ColorScheme::Light, "{bg:?}");
        }

        // Unsupported terminal (neither OSC 11 nor mode 2031) -> None.
        let mut caps = TerminalCaps::default();
        assert_eq!(caps.detected_color_scheme(), None);

        // OSC 11 alone derives Light/Dark.
        caps.bg_color = Some(ColorRgba::rgb(0xf8, 0xfa, 0xfc));
        assert_eq!(caps.detected_color_scheme(), Some(ColorScheme::Light));

        // Explicit mode 2031 DSR report takes precedence over OSC 11.
        caps.color_scheme = Some(ColorScheme::Dark);
        assert_eq!(caps.detected_color_scheme(), Some(ColorScheme::Dark));
    }

    #[test]
    fn startup_probe_timeout_tracks_remaining_unanswered_queries() {
        assert_eq!(remaining_startup_queries(0), STARTUP_PROBE_QUERY_COUNT);
        assert_eq!(remaining_startup_queries(3), STARTUP_PROBE_QUERY_COUNT - 3);
        assert_eq!(remaining_startup_queries(STARTUP_PROBE_QUERY_COUNT), 1);
        assert_eq!(remaining_startup_queries(STARTUP_PROBE_QUERY_COUNT + 5), 1);
    }
}
