//! Zero-allocation ANSI escape sequence flusher over a double-buffered [`CellBuffer`].
//!
//! Emits shortest-byte cursor moves (with wide-character advance and `xenl` pending-wrap safety),
//! erase-to-end-of-line (`EL`, `\x1b[K`) compression for trailing blank runs, SGR attribute/color
//! deltas downgraded to [`ColorDepth`], OSC 8 URI state transitions, DEC mode 2026 synchronized
//! output framing, and hardware cursor positioning (`DECSCUSR` blink + `OSC 12` / `OSC 112` color).

pub mod chrome;
pub mod cursor;
pub mod osc_wire;
#[cfg(test)]
mod chrome_tests;
#[cfg(test)]
mod cursor_tests;
#[cfg(test)]
mod tests;

use nativeview_abi::ColorRgba;
use nativeview_layout::StoreLayoutEngine;

use crate::cell::{CellAttrs, CellBuffer, CellFlags, GlyphRef};
use crate::color::{ColorDepth, TermColor};
use crate::raster::PixelPresenter;
use crate::TuiBackend;

pub use chrome::{
    Osc94Indicator, ProgramResume, ProgramStatus, ProgramStatusKind, ProgramStatusState,
    TerminalChrome, OSC7577_TOKEN_ENV,
};
pub use cursor::{CursorShape, HardwareCursor};

use cursor::{write_decscusr, write_move_cursor, write_osc12};
use osc_wire::{write_osc8, write_sgr_transition};

/// Minimum number of dirty cells in the uniform blank tail `x..width` required before emitting
/// `EL` (`\x1b[K`).
const EL_MIN_DIRTY_CELLS: usize = 4;

/// Detects Background Color Erase (`bce`) support from standard terminal environment variables.
///
/// Returns `false` for `TERM=screen*`, `dumb`, `unknown`, legacy `vt100`/`vt102`/`vt220`/`ansi`,
/// or an unconfirmed empty/missing terminal environment so non-default background `EL` is disabled.
pub fn detect_bce_from_env() -> bool {
    detect_bce_with(|k| std::env::var(k).ok())
}

/// Pure `bce` detection helper parameterized by an environment lookup function (for unit tests).
pub fn detect_bce_with<F>(mut get: F) -> bool
where
    F: FnMut(&str) -> Option<String>,
{
    if let Some(term) = get("TERM").filter(|t| !t.is_empty()) {
        if term.eq_ignore_ascii_case("dumb")
            || term.eq_ignore_ascii_case("unknown")
            || term.eq_ignore_ascii_case("vt100")
            || term.eq_ignore_ascii_case("vt102")
            || term.eq_ignore_ascii_case("vt220")
            || term.eq_ignore_ascii_case("ansi")
            || starts_with_ascii_ci(&term, "screen")
        {
            return false;
        }
        return true;
    }
    get("WT_SESSION").is_some_and(|v| !v.is_empty())
        || get("COLORTERM").is_some_and(|v| !v.is_empty())
}

#[inline]
fn starts_with_ascii_ci(haystack: &str, prefix: &str) -> bool {
    let h = haystack.as_bytes();
    let p = prefix.as_bytes();
    h.len() >= p.len() && h[..p.len()].eq_ignore_ascii_case(p)
}

#[inline]
const fn effective_cursor_color(
    color: Option<ColorRgba>,
    depth: ColorDepth,
) -> Option<(u8, u8, u8)> {
    if matches!(depth, ColorDepth::NoColor) {
        return None;
    }
    match color {
        Some(c) if c.a > 0 => Some((c.r, c.g, c.b)),
        _ => None,
    }
}

/// Stateful ANSI flusher writing cell-grid diffs into a caller-owned `Vec<u8>`.
#[derive(Debug, Clone)]
pub struct AnsiFlusher {
    color_depth: ColorDepth,
    sync_output: bool,
    osc8_enabled: bool,
    bce_supported: bool,
    last_cursor_decscusr: Option<u8>,
    last_cursor_pos: Option<(u16, u16)>,
    last_cursor_visible: bool,
    /// `Some(None)` = known terminal default, `Some(Some(rgb))` = active `OSC 12`, `None` = unknown.
    last_cursor_color: Option<Option<(u8, u8, u8)>>,
    chrome: TerminalChrome,
}

impl Default for AnsiFlusher {
    fn default() -> Self {
        Self::new(ColorDepth::TrueColor)
    }
}

impl AnsiFlusher {
    /// Creates an ANSI flusher targeting `color_depth` with mode 2026 synchronized output,
    /// OSC 8 URIs, and BCE `EL` enabled.
    pub const fn new(color_depth: ColorDepth) -> Self {
        Self {
            color_depth,
            sync_output: true,
            osc8_enabled: true,
            bce_supported: true,
            last_cursor_decscusr: None,
            last_cursor_pos: None,
            last_cursor_visible: false,
            last_cursor_color: Some(None),
            chrome: TerminalChrome::new(),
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

    /// Configures Background Color Erase (`bce`) support for non-default background `EL`
    /// (`\x1b[K`) compression.
    #[inline]
    pub fn set_bce_supported(&mut self, supported: bool) -> &mut Self {
        self.bce_supported = supported;
        self
    }

    /// Returns whether Background Color Erase (`bce`) is enabled for `EL` (`\x1b[K`).
    #[inline]
    pub const fn bce_supported(&self) -> bool {
        self.bce_supported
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

    /// Resets cached hardware cursor shape, position, visibility, and color (e.g. on backend
    /// reset or screen-buffer transition).
    #[inline]
    pub fn reset_cursor_state(&mut self) {
        self.last_cursor_decscusr = None;
        self.last_cursor_pos = None;
        self.last_cursor_visible = false;
        self.last_cursor_color = None;
    }

    /// Returns the retained declarative [`TerminalChrome`] state.
    #[inline]
    pub const fn chrome(&self) -> &TerminalChrome {
        &self.chrome
    }

    /// Returns mutable access to the retained declarative [`TerminalChrome`] state.
    #[inline]
    pub fn chrome_mut(&mut self) -> &mut TerminalChrome {
        &mut self.chrome
    }

    /// Returns `true` when any declarative terminal chrome update is waiting to flush.
    #[inline]
    pub const fn has_pending_chrome(&self) -> bool {
        self.chrome.is_dirty()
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
        let width = buf.width();
        let height = buf.height();
        let cursor = cursor.map(|mut hw| {
            hw.col = hw.col.min(width.saturating_sub(1));
            hw.row = hw.row.min(height.saturating_sub(1));
            hw
        });

        let mut diff = buf.diff_iter().peekable();
        let has_cells = diff.peek().is_some();
        let force_full = buf.force_full();
        let has_rasters = presenter
            .as_ref()
            .is_some_and(|p| p.has_pending_escapes(force_full));
        let desired_color = cursor
            .filter(|hw| hw.visible)
            .and_then(|hw| effective_cursor_color(hw.color, self.color_depth));
        let color_changed = self.last_cursor_color != Some(desired_color);
        let want_visible = cursor.is_some_and(|hw| hw.visible);
        let need_hide = !want_visible && self.last_cursor_visible;
        let need_show_or_move = cursor.is_some_and(|hw| {
            hw.visible
                && (!self.last_cursor_visible
                    || self.last_cursor_pos != Some((hw.col, hw.row))
                    || self.last_cursor_decscusr != Some(hw.shape.decscusr_code(hw.blink))
                    || color_changed)
        });
        let has_chrome = self.chrome.is_dirty();
        if !has_cells
            && !has_rasters
            && !need_hide
            && !need_show_or_move
            && !color_changed
            && !has_chrome
        {
            if let Some(p) = presenter {
                p.finish_frame();
            }
            return 0;
        }

        let frame_start = out.len();
        if self.sync_output {
            out.extend_from_slice(b"\x1b[?2026h");
        }
        let body_start = out.len();

        if has_chrome {
            self.chrome.flush_dirty(out);
        }

        if let Some(p) = presenter.as_deref_mut() {
            p.emit_pre_cell_escapes(out);
        }

        let curr_cells = buf.curr().cells();
        let mut dirty_count = 0usize;
        let (mut cur_x, mut cur_y) = if !has_cells && !has_rasters && self.last_cursor_visible {
            match self.last_cursor_pos {
                Some((col, row)) if col < width && row < height => (Some(col), Some(row)),
                _ => (None, None),
            }
        } else {
            (None, None)
        };

        if has_cells {
            // Hide cursor while mutating cells so it never flickers across dirty runs.
            out.extend_from_slice(b"\x1b[?25l");
            if force_full {
                out.extend_from_slice(b"\x1b[0m");
            }

            let mut cur_fg = TermColor::Reset;
            let mut cur_bg = TermColor::Reset;
            let mut cur_attrs = CellAttrs::NONE;
            let mut cur_uri: Option<&str> = None;
            let mut cached_el_row: Option<u16> = None;
            let mut cached_el_suffix: Option<(u16, TermColor)> = None;

            while let Some(update) = diff.next() {
                dirty_count += 1;

                if cached_el_row != Some(update.y) {
                    cached_el_row = Some(update.y);
                    cached_el_suffix = row_el_suffix(
                        curr_cells,
                        width,
                        update.y,
                        self.color_depth,
                        self.bce_supported,
                    );
                }

                // Try `EL` (`\x1b[K`) when `update` begins a uniform blank tail to the right edge
                // containing at least `EL_MIN_DIRTY_CELLS` dirty cells.
                if let Some((el_start_x, target_bg)) = cached_el_suffix
                    && update.x >= el_start_x
                {
                    if usize::from(width.saturating_sub(update.x)) >= EL_MIN_DIRTY_CELLS
                        && has_enough_dirty_on_row(&diff, update.y, EL_MIN_DIRTY_CELLS - 1)
                    {
                        write_move_cursor(out, cur_x, cur_y, update.x, update.y, width, true);
                        if self.osc8_enabled && cur_uri.is_some() {
                            write_osc8(out, None);
                            cur_uri = None;
                        }
                        if !cur_attrs.is_empty() {
                            write_sgr_transition(
                                out,
                                cur_fg,
                                cur_bg,
                                cur_attrs,
                                TermColor::Reset,
                                target_bg,
                                CellAttrs::NONE,
                            );
                            cur_fg = TermColor::Reset;
                            cur_bg = target_bg;
                            cur_attrs = CellAttrs::NONE;
                        } else if cur_bg != target_bg {
                            write_sgr_transition(
                                out,
                                cur_fg,
                                cur_bg,
                                CellAttrs::NONE,
                                cur_fg,
                                target_bg,
                                CellAttrs::NONE,
                            );
                            cur_bg = target_bg;
                        }
                        out.extend_from_slice(b"\x1b[K");
                        cur_x = Some(update.x);
                        cur_y = Some(update.y);
                        while let Some(next_u) = diff.peek() {
                            if next_u.y != update.y {
                                break;
                            }
                            diff.next();
                            dirty_count += 1;
                        }
                        continue;
                    }
                    // Remaining dirty cells on row `update.y` only decrease as `x` advances.
                    cached_el_suffix = None;
                }

                write_move_cursor(out, cur_x, cur_y, update.x, update.y, width, true);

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
            if has_rasters {
                cur_x = None;
                cur_y = None;
            }
        }

        if let Some(hw) = cursor {
            if hw.visible {
                let need_move = has_cells
                    || has_rasters
                    || !self.last_cursor_visible
                    || self.last_cursor_pos != Some((hw.col, hw.row));
                if need_move {
                    write_move_cursor(out, cur_x, cur_y, hw.col, hw.row, width, true);
                }
                let code = hw.shape.decscusr_code(hw.blink);
                if self.last_cursor_decscusr != Some(code) {
                    write_decscusr(out, code);
                    self.last_cursor_decscusr = Some(code);
                }
                if self.last_cursor_color != Some(desired_color) {
                    write_osc12(out, desired_color);
                    self.last_cursor_color = Some(desired_color);
                }
                if has_cells || has_rasters || !self.last_cursor_visible {
                    out.extend_from_slice(b"\x1b[?25h");
                }
                self.last_cursor_pos = Some((hw.col, hw.row));
                self.last_cursor_visible = true;
            } else {
                if self.last_cursor_color != Some(None) {
                    write_osc12(out, None);
                    self.last_cursor_color = Some(None);
                }
                if !has_cells && !has_rasters && self.last_cursor_visible {
                    out.extend_from_slice(b"\x1b[?25l");
                }
                self.last_cursor_pos = None;
                self.last_cursor_visible = false;
            }
        } else {
            if self.last_cursor_color != Some(None) {
                write_osc12(out, None);
                self.last_cursor_color = Some(None);
            }
            if need_hide {
                if !has_cells && !has_rasters {
                    out.extend_from_slice(b"\x1b[?25l");
                }
                self.last_cursor_pos = None;
                self.last_cursor_visible = false;
            } else if has_cells || has_rasters {
                self.last_cursor_pos = None;
                self.last_cursor_visible = false;
            }
        }

        if self.sync_output {
            if out.len() == body_start {
                out.truncate(frame_start);
            } else {
                out.extend_from_slice(b"\x1b[?2026l");
            }
        }

        dirty_count
    }
}

#[inline]
fn is_el_blank_cell(cell: &crate::cell::Cell) -> bool {
    cell.glyph == GlyphRef::BLANK
        && !cell.is_continuation()
        && !cell.flags.contains(CellFlags::SKIP)
        && cell.raster_id == 0
        && cell.attrs.is_empty()
        && cell.uri_id == 0
}

/// Computes the start column and shared downgraded background color of the uniform blank suffix
/// (`el_start_x..width`) on row `y` eligible for `EL` (`\x1b[K`).
///
/// Scans backwards from `width - 1` down to `0` so bordered, scrollbar, or right-aligned rows
/// reject in O(1) on the rightmost cell.
pub(super) fn row_el_suffix(
    curr_cells: &[crate::cell::Cell],
    width: u16,
    y: u16,
    depth: ColorDepth,
    bce_supported: bool,
) -> Option<(u16, TermColor)> {
    let w = usize::from(width);
    if w < EL_MIN_DIRTY_CELLS {
        return None;
    }
    let row_start = usize::from(y).checked_mul(w)?;
    let row = curr_cells.get(row_start..row_start + w)?;
    let last = &row[w - 1];
    if !is_el_blank_cell(last) {
        return None;
    }
    let target_bg = last.bg.downgrade(depth);
    if target_bg != TermColor::Reset && !bce_supported {
        return None;
    }
    let mut start = w - 1;
    while start > 0 {
        let cell = &row[start - 1];
        if !is_el_blank_cell(cell) || cell.bg.downgrade(depth) != target_bg {
            break;
        }
        start -= 1;
    }
    if w - start < EL_MIN_DIRTY_CELLS {
        return None;
    }
    Some((start as u16, target_bg))
}

/// Counts (without allocating or mutating `diff`) whether at least `needed` additional dirty cells
/// remain on row `y`.
#[inline]
fn has_enough_dirty_on_row(
    diff: &core::iter::Peekable<crate::cell::CellDiffIter<'_>>,
    y: u16,
    needed: usize,
) -> bool {
    let mut probe = diff.clone();
    let mut count = 0usize;
    for next_u in probe.by_ref() {
        if next_u.y != y {
            break;
        }
        count += 1;
        if count >= needed {
            return true;
        }
    }
    false
}

impl<L: StoreLayoutEngine> TuiBackend<L> {
    /// Returns the last painted caret color (`OSC 12`), if any.
    #[inline]
    pub const fn last_caret_color(&self) -> Option<ColorRgba> {
        self.last_caret_color
    }

    /// Configures Background Color Erase (`bce`) support on this backend's [`AnsiFlusher`].
    #[inline]
    pub fn set_bce_supported(&mut self, supported: bool) {
        self.flusher.set_bce_supported(supported);
    }
}
