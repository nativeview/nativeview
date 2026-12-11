//! One-RTT startup terminal capability probe pipelined in a single write and terminated by a
//! Primary Device Attributes (`DA1`, `CSI c`) sentinel.

use std::io;
use std::time::{Duration, Instant};

use nativeview_abi::ColorRgba;

use crate::{CellMetrics, ColorDepth, DEFAULT_CELL_WIDTH};

use super::input::{ProbeReply, TerminalInput, VtInputDecoder};
use super::tty::{self, TtyDriver, TtyRead, KITTY_KB_PUSH, MODE_2027_ENABLE};

/// Single-write pipelined startup query batch terminated by `DA1` (`\x1b[c`).
pub const STARTUP_PROBE_SEQUENCE: &[u8] = concat!(
    "\x1b[?2026$p", // DECRQM 2026: synchronized output
    "\x1b[?2027$p", // DECRQM 2027: grapheme clustering
    "\x1b[?u",      // Kitty keyboard protocol query
    "\x1b[>0q",     // XTVERSION
    "\x1b[16t",     // CSI 16t: cell size in pixels
    "\x1b]11;?\x1b\\", // OSC 11: terminal background color
    "\x1b[c",       // DA1 sentinel (virtually every VT terminal replies in FIFO order)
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
    /// Raw physical cell pixel dimensions `(width, height)` reported by `CSI 16 t` (preserved
    /// unscaled for inline pixel presenters).
    pub cell_pixels: Option<(u16, u16)>,
    /// Terminal background color reported by OSC 11, if available.
    pub bg_color: Option<ColorRgba>,
    /// Terminal version banner reported by `XTVERSION`, if available.
    pub xtversion: Option<String>,
    /// Primary Device Attributes parameters reported by `DA1`.
    pub da1_params: Vec<u16>,
}

impl Default for TerminalCaps {
    fn default() -> Self {
        Self {
            color_depth: ColorDepth::detect_from_env(),
            sync_output: false,
            mode_2027: false,
            kitty_keyboard: false,
            cell_pixels: None,
            bg_color: None,
            xtversion: None,
            da1_params: Vec::new(),
        }
    }
}

impl TerminalCaps {
    /// Derives logical-point [`CellMetrics`] for U1 layout from probed `CSI 16 t` cell pixels or
    /// `TIOCGWINSZ`, normalizing logical cell width to [`DEFAULT_CELL_WIDTH`] (`8.0`) so Retina /
    /// HiDPI physical pixel reports (`18×36`, `20×40`) adjust only the cell aspect ratio while
    /// preserving U1 logical-point spacing (clamping logical cell height to `12.0..=20.0`).
    pub fn cell_metrics(&self, cols: u16, rows: u16, px_w: u16, px_h: u16) -> CellMetrics {
        if let Some((w, h)) = self.cell_pixels
            && (4..=64).contains(&w)
            && (8..=128).contains(&h)
        {
            let logical_h = (f32::from(h) * (DEFAULT_CELL_WIDTH / f32::from(w))).clamp(12.0, 20.0);
            return CellMetrics::new(DEFAULT_CELL_WIDTH, logical_h);
        }
        if px_w > 0 && px_h > 0 && cols > 0 && rows > 0 {
            let cw = f32::from(px_w) / f32::from(cols);
            let ch = f32::from(px_h) / f32::from(rows);
            if (4.0..=64.0).contains(&cw) && (8.0..=128.0).contains(&ch) && ch >= cw {
                let logical_h = (ch * (DEFAULT_CELL_WIDTH / cw)).clamp(12.0, 20.0);
                return CellMetrics::new(DEFAULT_CELL_WIDTH, logical_h);
            }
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
    tty.write_all(STARTUP_PROBE_SEQUENCE)?;

    let deadline = Instant::now() + timeout;
    let mut read_buf = [0u8; 512];
    let mut decoded = Vec::new();
    let mut got_da1 = false;

    while !got_da1 {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        let rem_ms = (deadline - now).as_millis().min(50) as i32;
        let n = match tty.read_input(&mut read_buf, rem_ms)? {
            TtyRead::Bytes(n) => n,
            TtyRead::Timeout => continue,
            TtyRead::Eof => break,
        };
        decoder.feed(&read_buf[..n]);
        decoded.clear();
        decoder.drain_into(&mut decoded);
        for ev in decoded.drain(..) {
            match ev {
                TerminalInput::Probe(reply) => {
                    apply_probe_reply(&mut caps, reply, &mut got_da1);
                }
                other => buffered_events.push(other),
            }
        }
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
        ProbeReply::KittyKeyboardFlags(_) => {
            caps.kitty_keyboard = true;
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
        let mut caps = TerminalCaps::default();
        caps.cell_pixels = Some((18, 36));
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
}
