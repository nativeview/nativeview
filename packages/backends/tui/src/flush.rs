//! Zero-allocation ANSI escape sequence flusher over a double-buffered [`CellBuffer`].
//!
//! Emits minimal cursor moves (with wide-character advance tracking), SGR attribute/color deltas
//! downgraded to [`ColorDepth`], OSC 8 URI state transitions, DEC mode 2026 synchronized output
//! framing, and hardware cursor positioning (`CUP` + `DECSCUSR`).

use crate::cell::{CellAttrs, CellBuffer};
use crate::color::{ColorDepth, TermColor};
use crate::raster::PixelPresenter;

/// Terminal hardware cursor shape (`DECSCUSR` / `CSI Ps SP q`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CursorShape {
    /// Terminal default cursor shape (`0`).
    #[default]
    Default = 0,
    /// Steady block (`2`).
    Block = 2,
    /// Steady underline (`4`).
    Underline = 4,
    /// Steady vertical bar (`6`).
    Bar = 6,
}

impl CursorShape {
    #[inline]
    const fn decscusr_code(self) -> u8 {
        self as u8
    }
}

/// Desired hardware cursor state at the end of a flushed frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HardwareCursor {
    /// 0-indexed column.
    pub col: u16,
    /// 0-indexed row.
    pub row: u16,
    /// Whether the hardware cursor should be visible.
    pub visible: bool,
    /// Cursor shape (`DECSCUSR`).
    pub shape: CursorShape,
}

/// Stateful ANSI flusher writing cell-grid diffs into a caller-owned `Vec<u8>`.
#[derive(Debug, Clone)]
pub struct AnsiFlusher {
    color_depth: ColorDepth,
    sync_output: bool,
    osc8_enabled: bool,
    last_cursor_shape: Option<CursorShape>,
    last_cursor_pos: Option<(u16, u16)>,
    last_cursor_visible: bool,
}

impl Default for AnsiFlusher {
    fn default() -> Self {
        Self::new(ColorDepth::TrueColor)
    }
}

impl AnsiFlusher {
    /// Creates an ANSI flusher targeting `color_depth` with mode 2026 synchronized output and
    /// OSC 8 URIs enabled.
    pub const fn new(color_depth: ColorDepth) -> Self {
        Self {
            color_depth,
            sync_output: true,
            osc8_enabled: true,
            last_cursor_shape: None,
            last_cursor_pos: None,
            last_cursor_visible: false,
        }
    }

    /// Configures DEC private mode 2026 (`CSI ? 2026 h` / `l`) synchronized update framing.
    #[inline]
    pub fn set_sync_output(&mut self, enabled: bool) -> &mut Self {
        self.sync_output = enabled;
        self
    }

    /// Configures OSC 8 URI sequence emission.
    #[inline]
    pub fn set_osc8_enabled(&mut self, enabled: bool) -> &mut Self {
        self.osc8_enabled = enabled;
        self
    }

    /// Updates the target color depth.
    #[inline]
    pub fn set_color_depth(&mut self, depth: ColorDepth) -> &mut Self {
        self.color_depth = depth;
        self
    }

    /// Returns the active color depth.
    #[inline]
    pub const fn color_depth(&self) -> ColorDepth {
        self.color_depth
    }

    /// Resets cached hardware cursor shape, position, and visibility (e.g. on backend reset).
    #[inline]
    pub fn reset_cursor_state(&mut self) {
        self.last_cursor_shape = None;
        self.last_cursor_pos = None;
        self.last_cursor_visible = false;
    }

    /// Flushes the diff of `buf` plus optional hardware `cursor` state into `out` (appending to
    /// `out`; callers typically call `out.clear()` first to reuse its allocation).
    ///
    /// Returns the number of dirty cells written. Zero heap allocations once `out` has capacity.
    pub fn flush(
        &mut self,
        buf: &CellBuffer,
        cursor: Option<HardwareCursor>,
        out: &mut Vec<u8>,
    ) -> usize {
        self.flush_inner(buf, cursor, None, out)
    }

    /// Flushes queued pre-cell raster uploads/deletes, the diff of `buf`, post-cell direct raster
    /// placements (iTerm2/Sixel), and optional hardware `cursor` inside a single synchronized
    /// output frame.
    pub fn flush_with_rasters(
        &mut self,
        buf: &mut CellBuffer,
        cursor: Option<HardwareCursor>,
        mut presenter: Option<&mut PixelPresenter>,
        out: &mut Vec<u8>,
    ) -> usize {
        if let Some(p) = presenter.as_deref_mut() {
            p.filter_occluded_direct(buf.curr_mut());
        }
        self.flush_inner(buf, cursor, presenter, out)
    }

    fn flush_inner(
        &mut self,
        buf: &CellBuffer,
        cursor: Option<HardwareCursor>,
        mut presenter: Option<&mut PixelPresenter>,
        out: &mut Vec<u8>,
    ) -> usize {
        let mut diff = buf.diff_iter().peekable();
        let has_cells = diff.peek().is_some();
        let force_full = buf.force_full();
        let has_rasters = presenter
            .as_ref()
            .is_some_and(|p| p.has_pending_escapes(force_full));
        let want_visible = cursor.is_some_and(|hw| hw.visible);
        let need_hide = !want_visible && self.last_cursor_visible;
        let need_show_or_move = cursor.is_some_and(|hw| {
            hw.visible
                && (!self.last_cursor_visible
                    || self.last_cursor_pos != Some((hw.col, hw.row))
                    || self.last_cursor_shape != Some(hw.shape))
        });
        if !has_cells && !has_rasters && !need_hide && !need_show_or_move {
            if let Some(p) = presenter {
                p.finish_frame();
            }
            return 0;
        }

        if self.sync_output {
            out.extend_from_slice(b"\x1b[?2026h");
        }

        if let Some(p) = presenter.as_deref_mut() {
            p.emit_pre_cell_escapes(out);
        }

        let mut dirty_count = 0usize;
        if has_cells {
            // Hide cursor while mutating cells so it never flickers across dirty runs.
            out.extend_from_slice(b"\x1b[?25l");
            if force_full {
                out.extend_from_slice(b"\x1b[0m");
            }

            let mut cur_x: Option<u16> = None;
            let mut cur_y: Option<u16> = None;
            let mut cur_fg = TermColor::Reset;
            let mut cur_bg = TermColor::Reset;
            let mut cur_attrs = CellAttrs::NONE;
            let mut cur_uri: Option<&str> = None;

            for update in diff {
                dirty_count += 1;

                if cur_x != Some(update.x) || cur_y != Some(update.y) {
                    write_cup(out, update.y, update.x);
                }

                if self.osc8_enabled && cur_uri != update.uri {
                    write_osc8(out, update.uri);
                    cur_uri = update.uri;
                }

                // Non-SKIP cells with `raster_id != 0` carry Kitty `U=1` 24-bit image IDs in `fg`;
                // never quantize/downgrade them or the terminal resolves the wrong image slot.
                let fg = if update.cell.raster_id != 0 {
                    update.cell.fg
                } else {
                    update.cell.fg.downgrade(self.color_depth)
                };
                let bg = update.cell.bg.downgrade(self.color_depth);
                let attrs = update.cell.attrs;

                if fg != cur_fg || bg != cur_bg || attrs != cur_attrs {
                    write_sgr_transition(out, cur_fg, cur_bg, cur_attrs, fg, bg, attrs);
                    cur_fg = fg;
                    cur_bg = bg;
                    cur_attrs = attrs;
                }

                out.extend_from_slice(update.glyph.as_bytes());
                let advance = u16::from(update.cell.glyph.width().max(1));
                cur_x = Some(update.x.saturating_add(advance));
                cur_y = Some(update.y);
            }

            if self.osc8_enabled && cur_uri.is_some() {
                write_osc8(out, None);
            }
            if cur_fg != TermColor::Reset || cur_bg != TermColor::Reset || !cur_attrs.is_empty() {
                out.extend_from_slice(b"\x1b[0m");
            }
        }

        if let Some(p) = presenter {
            if !has_cells && has_rasters {
                out.extend_from_slice(b"\x1b[?25l");
            }
            p.emit_post_cell_escapes(out, force_full);
            p.finish_frame();
        }

        if let Some(hw) = cursor {
            if hw.visible {
                write_cup(out, hw.row, hw.col);
                if self.last_cursor_shape != Some(hw.shape) {
                    write_decscusr(out, hw.shape);
                    self.last_cursor_shape = Some(hw.shape);
                }
                out.extend_from_slice(b"\x1b[?25h");
                self.last_cursor_pos = Some((hw.col, hw.row));
                self.last_cursor_visible = true;
            } else {
                if !has_cells && !has_rasters {
                    out.extend_from_slice(b"\x1b[?25l");
                }
                self.last_cursor_pos = None;
                self.last_cursor_visible = false;
            }
        } else if need_hide {
            if !has_cells && !has_rasters {
                out.extend_from_slice(b"\x1b[?25l");
            }
            self.last_cursor_pos = None;
            self.last_cursor_visible = false;
        } else if has_cells || has_rasters {
            self.last_cursor_pos = None;
            self.last_cursor_visible = false;
        }

        if self.sync_output {
            out.extend_from_slice(b"\x1b[?2026l");
        }

        dirty_count
    }
}

#[inline]
fn push_u16_ascii(out: &mut Vec<u8>, mut n: u16) {
    let mut tmp = [0u8; 5];
    let mut len = 0usize;
    loop {
        tmp[len] = b'0' + (n % 10) as u8;
        len += 1;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    while len > 0 {
        len -= 1;
        out.push(tmp[len]);
    }
}

#[inline]
fn push_u8_ascii(out: &mut Vec<u8>, n: u8) {
    push_u16_ascii(out, u16::from(n));
}

#[inline]
fn write_cup(out: &mut Vec<u8>, row: u16, col: u16) {
    out.extend_from_slice(b"\x1b[");
    push_u16_ascii(out, row.saturating_add(1));
    out.push(b';');
    push_u16_ascii(out, col.saturating_add(1));
    out.push(b'H');
}

#[inline]
fn write_decscusr(out: &mut Vec<u8>, shape: CursorShape) {
    out.extend_from_slice(b"\x1b[");
    push_u8_ascii(out, shape.decscusr_code());
    out.extend_from_slice(b" q");
}

#[inline]
fn write_osc8(out: &mut Vec<u8>, uri: Option<&str>) {
    out.extend_from_slice(b"\x1b]8;;");
    if let Some(u) = uri {
        if u.chars().any(char::is_control) {
            let mut tmp = [0u8; 4];
            for ch in u.chars() {
                if !ch.is_control() {
                    out.extend_from_slice(ch.encode_utf8(&mut tmp).as_bytes());
                }
            }
        } else {
            out.extend_from_slice(u.as_bytes());
        }
    }
    out.extend_from_slice(b"\x1b\\");
}

fn write_sgr_transition(
    out: &mut Vec<u8>,
    prev_fg: TermColor,
    prev_bg: TermColor,
    prev_attrs: CellAttrs,
    fg: TermColor,
    bg: TermColor,
    attrs: CellAttrs,
) {
    // If any attribute bit was cleared, emit a clean SGR reset and reapply active attributes +
    // colors so every terminal resets bold/dim/italic/underline consistently.
    let cleared_attr = (prev_attrs.0 & !attrs.0) != 0;
    out.extend_from_slice(b"\x1b[");
    let mut first = true;

    let mut sep = |out: &mut Vec<u8>| {
        if !first {
            out.push(b';');
        }
        first = false;
    };

    let (eff_prev_fg, eff_prev_bg, eff_prev_attrs) = if cleared_attr {
        sep(out);
        out.push(b'0');
        (TermColor::Reset, TermColor::Reset, CellAttrs::NONE)
    } else {
        (prev_fg, prev_bg, prev_attrs)
    };

    let added = attrs.0 & !eff_prev_attrs.0;
    if added != 0 {
        const ATTR_CODES: [(CellAttrs, u8); 8] = [
            (CellAttrs::BOLD, 1),
            (CellAttrs::DIM, 2),
            (CellAttrs::ITALIC, 3),
            (CellAttrs::UNDERLINE, 4),
            (CellAttrs::BLINK, 5),
            (CellAttrs::REVERSE, 7),
            (CellAttrs::HIDDEN, 8),
            (CellAttrs::STRIKE, 9),
        ];
        for &(bit, code) in &ATTR_CODES {
            if (added & bit.0) != 0 {
                sep(out);
                push_u8_ascii(out, code);
            }
        }
    }

    if fg != eff_prev_fg {
        sep(out);
        write_sgr_color(out, fg, false);
    }

    if bg != eff_prev_bg {
        sep(out);
        write_sgr_color(out, bg, true);
    }

    out.push(b'm');
}

fn write_sgr_color(out: &mut Vec<u8>, color: TermColor, is_bg: bool) {
    match color {
        TermColor::Reset => {
            out.extend_from_slice(if is_bg { b"49" } else { b"39" });
        }
        TermColor::Rgb(r, g, b) => {
            out.extend_from_slice(if is_bg { b"48;2;" } else { b"38;2;" });
            push_u8_ascii(out, r);
            out.push(b';');
            push_u8_ascii(out, g);
            out.push(b';');
            push_u8_ascii(out, b);
        }
        TermColor::Indexed(idx) => {
            out.extend_from_slice(if is_bg { b"48;5;" } else { b"38;5;" });
            push_u8_ascii(out, idx);
        }
        TermColor::Ansi(idx) => {
            let i = idx & 0x0F;
            let code = match (is_bg, i < 8) {
                (false, true) => 30 + i,
                (false, false) => 90 + (i - 8),
                (true, true) => 40 + i,
                (true, false) => 100 + (i - 8),
            };
            push_u8_ascii(out, code);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flusher_emits_mode_2026_osc8_sgr_and_wide_cursor_tracking() {
        let mut buf = CellBuffer::new(6, 1);
        let uri_id = buf.curr_mut().intern_uri("https://nativeview.org");
        buf.curr_mut().set_grapheme(
            0,
            0,
            "界",
            2,
            TermColor::Rgb(255, 128, 0),
            TermColor::Rgb(10, 20, 30),
            CellAttrs::BOLD,
            uri_id,
        );
        buf.curr_mut().set_grapheme(
            2,
            0,
            "A",
            1,
            TermColor::Rgb(255, 128, 0),
            TermColor::Rgb(10, 20, 30),
            CellAttrs::BOLD,
            0,
        );

        let mut flusher = AnsiFlusher::new(ColorDepth::TrueColor);
        let mut out = Vec::new();
        let n = flusher.flush(
            &mut buf,
            Some(HardwareCursor {
                col: 3,
                row: 0,
                visible: true,
                shape: CursorShape::Bar,
            }),
            &mut out,
        );
        assert!(n >= 2);
        let s = std::str::from_utf8(&out).expect("valid utf8");
        assert!(s.starts_with("\x1b[?2026h"), "must start with BSU: {s:?}");
        assert!(s.ends_with("\x1b[?2026l"), "must end with ESU: {s:?}");
        assert!(s.contains("\x1b]8;;https://nativeview.org\x1b\\"), "missing OSC 8 open: {s:?}");
        assert!(s.contains("\x1b]8;;\x1b\\"), "missing OSC 8 close: {s:?}");
        // Because wide char "界" advanced cur_x from 0 to 2, writing "A" at col 2 must NOT emit "\x1b[1;3H"!
        assert!(!s.contains("\x1b[1;3H"), "redundant CUP after wide glyph: {s:?}");
        assert!(s.contains("\x1b[1;4H\x1b[6 q\x1b[?25h"), "missing hardware cursor bar: {s:?}");
    }

    #[test]
    fn flusher_downgrades_to_256_16_and_no_color() {
        let mut buf = CellBuffer::new(1, 1);
        buf.curr_mut().set_char(
            0,
            0,
            'X',
            TermColor::Rgb(255, 0, 0),
            TermColor::Rgb(0, 0, 255),
            CellAttrs::NONE,
        );

        let mut out = Vec::new();
        AnsiFlusher::new(ColorDepth::Ansi256).flush(&mut buf, None, &mut out);
        let s256 = std::str::from_utf8(&out).expect("utf8");
        assert!(s256.contains("38;5;196"), "expected 256 fg red: {s256:?}");
        assert!(s256.contains("48;5;21"), "expected 256 bg blue: {s256:?}");

        out.clear();
        AnsiFlusher::new(ColorDepth::Ansi16).flush(&mut buf, None, &mut out);
        let s16 = std::str::from_utf8(&out).expect("utf8");
        assert!(s16.contains("\x1b[91;44m") || s16.contains("\x1b[31;44m"), "expected ansi16: {s16:?}");

        out.clear();
        AnsiFlusher::new(ColorDepth::NoColor).flush(&mut buf, None, &mut out);
        let s0 = std::str::from_utf8(&out).expect("utf8");
        assert!(!s0.contains("38;"), "NoColor must emit no fg: {s0:?}");
        assert!(!s0.contains("48;"), "NoColor must emit no bg: {s0:?}");
    }

    #[test]
    fn osc8_rejects_control_bytes_and_cursor_hides_on_blur_with_zero_dirty_cells() {
        let mut buf = CellBuffer::new(4, 1);
        assert_eq!(
            buf.curr_mut().intern_uri("https://evil.example/\x1b]52;c;abc\x07"),
            0,
            "control bytes in URI must be rejected"
        );
        let mut raw = Vec::new();
        write_osc8(&mut raw, Some("https://ok.example/\x1b\x07\x7f\u{009b}end"));
        assert_eq!(raw, b"\x1b]8;;https://ok.example/end\x1b\\");

        // Flush once with visible cursor, then flush with 0 dirty cells and `cursor == None`.
        let mut flusher = AnsiFlusher::new(ColorDepth::TrueColor);
        let mut out = Vec::new();
        let hw_vis = HardwareCursor {
            col: 0,
            row: 0,
            visible: true,
            shape: CursorShape::Bar,
        };
        flusher.flush(&mut buf, Some(hw_vis), &mut out);
        buf.commit_present();

        // Idle flush with identical visible cursor emits nothing.
        out.clear();
        assert_eq!(flusher.flush(&mut buf, Some(hw_vis), &mut out), 0);
        assert!(
            out.is_empty(),
            "unchanged visible cursor on idle frame must emit 0 bytes: {:?}",
            String::from_utf8_lossy(&out)
        );

        out.clear();
        let dirty = flusher.flush(&mut buf, None, &mut out);
        assert_eq!(dirty, 0);
        let s = std::str::from_utf8(&out).expect("utf8");
        assert!(
            s.contains("\x1b[?25l"),
            "blurring from visible cursor with 0 dirty cells must emit hide sequence: {s:?}"
        );

        // Subsequent idle flush with `None` or `visible: false` emits nothing.
        out.clear();
        flusher.flush(&mut buf, None, &mut out);
        assert!(out.is_empty());

        out.clear();
        flusher.flush(
            &mut buf,
            Some(HardwareCursor {
                col: 0,
                row: 0,
                visible: false,
                shape: CursorShape::Bar,
            }),
            &mut out,
        );
        assert!(
            out.is_empty(),
            "idle flush with HardwareCursor {{ visible: false }} when already hidden must emit 0 bytes"
        );
    }
}
