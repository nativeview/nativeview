//! Inline (non-alt-screen) terminal rendering mode, `sixelSpareRow` scroll protection,
//! scrollback printing above the live inline region (`write_above_inline`), and intrinsic
//! height measurement via [`LaidOutScene::measure_root`](nativeview_layout::LaidOutScene::measure_root).

use nativeview_layout::{SizeConstraints, StoreLayoutEngine};
use nativeview_store::NodeStore;

use crate::terminal::tty::{mark_alt_screen_active, write_alt_screen_transition};
use crate::TuiBackend;

use super::cursor::{write_cud, write_cuu, write_move_cursor};
use super::AnsiFlusher;

/// Number of inline rows whose trimmed content widths are tracked inline (zero heap allocations)
/// for accurate reflow cursor adjustment when the terminal narrows.
const INLINE_ROW_LEN_CAP: usize = 128;

/// Terminal screen buffer presentation mode for [`AnsiFlusher`] and [`TuiBackend`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScreenMode {
    /// Full-screen alternate buffer (`\x1b[?1049h` / `\x1b[?1049l`) with absolute cursor moves.
    #[default]
    AltScreen,
    /// Inline rendering in the normal scrollback buffer using only relative vertical cursor
    /// movements (never `CUP`/`VPA`), optionally capped to `max_rows` rows.
    Inline {
        /// Optional upper bound on inline view height in rows (`None` uses full terminal height).
        max_rows: Option<u16>,
    },
}

impl ScreenMode {
    /// Returns `true` when presenting on the alternate screen buffer.
    #[inline]
    pub const fn is_alt_screen(self) -> bool {
        matches!(self, Self::AltScreen)
    }

    /// Returns `true` when presenting inline in the normal terminal scrollback buffer.
    #[inline]
    pub const fn is_inline(self) -> bool {
        matches!(self, Self::Inline { .. })
    }

    /// Returns the configured maximum inline row cap, if any.
    #[inline]
    pub const fn max_rows(self) -> Option<u16> {
        match self {
            Self::AltScreen => None,
            Self::Inline { max_rows } => max_rows,
        }
    }
}

#[inline]
const fn wrapped_rows(content_len: u16, new_cols: u16) -> u16 {
    if new_cols == 0 || content_len <= new_cols {
        1
    } else {
        content_len.div_ceil(new_cols)
    }
}

/// Zero-allocation cursor and region state tracked relative to inline row `0`.
#[derive(Debug, Clone)]
pub(super) struct InlineState {
    pub(super) rows_rendered: u16,
    pub(super) cursor_row: u16,
    pub(super) cursor_col: Option<u16>,
    pub(super) cols: u16,
    /// Known physical terminal viewport height in rows (`u16::MAX` when unspecified).
    pub(super) term_rows: u16,
    /// Row index holding a guaranteed-blank `sixelSpareRow`, if any.
    spare_row_at: Option<u16>,
    /// Last-flushed logical baseline preserved across consecutive resizes before a flush.
    flushed_rows: u16,
    flushed_cols: u16,
    flushed_cursor_row: u16,
    flushed_cursor_col: Option<u16>,
    row_lens: [u16; INLINE_ROW_LEN_CAP],
}

impl Default for InlineState {
    fn default() -> Self {
        Self::new()
    }
}

impl InlineState {
    pub(super) const fn new() -> Self {
        Self {
            rows_rendered: 0,
            cursor_row: 0,
            cursor_col: None,
            cols: 0,
            term_rows: u16::MAX,
            spare_row_at: None,
            flushed_rows: 0,
            flushed_cols: 0,
            flushed_cursor_row: 0,
            flushed_cursor_col: None,
            row_lens: [0; INLINE_ROW_LEN_CAP],
        }
    }

    #[inline]
    pub(super) const fn effective_term_rows(&self) -> u16 {
        if self.term_rows == 0 {
            u16::MAX
        } else {
            self.term_rows
        }
    }

    #[inline]
    pub(super) fn reset(&mut self) {
        self.rows_rendered = 0;
        self.cursor_row = 0;
        self.cursor_col = None;
        self.cols = 0;
        self.spare_row_at = None;
        self.flushed_rows = 0;
        self.flushed_cols = 0;
        self.flushed_cursor_row = 0;
        self.flushed_cursor_col = None;
        self.row_lens = [0; INLINE_ROW_LEN_CAP];
    }

    #[inline]
    pub(super) const fn needs_spare_row_clear(&self, target_rows: u16, keep_rows: u16) -> bool {
        keep_rows > target_rows
            && self.rows_rendered >= keep_rows
            && !matches!(self.spare_row_at, Some(sr) if sr == target_rows)
    }

    #[inline]
    pub(super) fn set_row_len(&mut self, y: u16, len: u16) {
        let idx = usize::from(y);
        if idx < INLINE_ROW_LEN_CAP {
            self.row_lens[idx] = len;
        }
        if len > 0 && self.spare_row_at == Some(y) {
            self.spare_row_at = None;
        }
    }

    #[inline]
    fn row_len(&self, y: u16, fallback: u16) -> u16 {
        let idx = usize::from(y);
        if idx < INLINE_ROW_LEN_CAP {
            self.row_lens[idx]
        } else {
            fallback
        }
    }

    /// Adjusts tracked inline cursor row and rendered row count after a terminal resize:
    /// recomputes reflow from the last-flushed logical row lengths so back-to-back narrowing
    /// `SIGWINCH` events before a flush stay accurate, and clamps to `new_term_rows`.
    pub(super) fn adjust_for_resize(&mut self, new_cols: u16, new_term_rows: u16) {
        if new_term_rows > 0 {
            self.term_rows = new_term_rows;
        }
        let old_cols = self.cols;
        if self.flushed_rows > 0
            && self.flushed_cols > 0
            && new_cols > 0
            && new_cols != old_cols
            && (new_cols < old_cols || old_cols < self.flushed_cols)
        {
            let mut wrapped_above = 0u16;
            let cur_row = self.flushed_cursor_row.min(self.flushed_rows.saturating_sub(1));
            for r in 0..cur_row {
                let len = self.row_len(r, self.flushed_cols);
                wrapped_above = wrapped_above.saturating_add(wrapped_rows(len, new_cols));
            }
            let wrapped_in_cur = self.flushed_cursor_col.map_or(0, |cc| {
                let eff = cc.min(self.flushed_cols.saturating_sub(1));
                eff / new_cols
            });
            let mut total_wrapped = wrapped_above;
            for r in cur_row..self.flushed_rows {
                let len = self.row_len(r, self.flushed_cols);
                total_wrapped = total_wrapped.saturating_add(wrapped_rows(len, new_cols));
            }
            self.cursor_row = wrapped_above.saturating_add(wrapped_in_cur);
            self.rows_rendered = total_wrapped;
        }
        if new_cols > 0 && new_cols != old_cols {
            self.cols = new_cols;
            self.cursor_col = None;
            self.spare_row_at = None;
        }
        let clamp_rows = self.effective_term_rows();
        if clamp_rows < u16::MAX && self.rows_rendered > clamp_rows {
            self.rows_rendered = clamp_rows;
            self.spare_row_at = None;
        }
        if self.rows_rendered > 0 {
            let max_row = self.rows_rendered.saturating_sub(1);
            if self.cursor_row > max_row {
                self.cursor_row = max_row;
            }
        } else {
            self.cursor_row = 0;
        }
    }

    /// Prepares the terminal's inline vertical extent before cell diff emission: grows via `\r\n`,
    /// shrinks via `\x1b[J`, and clears row `target_rows` whenever `keep_rows == target_rows + 1`
    /// requires a blank `sixelSpareRow` not yet tracked at `target_rows`.
    pub(super) fn prepare_frame_height(
        &mut self,
        width: u16,
        target_rows: u16,
        keep_rows: u16,
        cur_x: &mut Option<u16>,
        cur_y: &mut Option<u16>,
        out: &mut Vec<u8>,
    ) {
        if self.cols != 0 && self.cols != width {
            self.adjust_for_resize(width, self.term_rows);
            *cur_x = self.cursor_col;
            *cur_y = Some(self.cursor_row);
        } else if self.cols == 0 {
            self.cols = width;
        }

        if target_rows > self.rows_rendered {
            if self.rows_rendered == 0 {
                let newlines = target_rows.saturating_sub(1);
                if newlines > 0 {
                    out.extend_from_slice(b"\x1b[0m");
                    for _ in 0..newlines {
                        out.extend_from_slice(b"\r\n");
                    }
                    *cur_x = Some(0);
                    *cur_y = Some(newlines);
                }
            } else {
                let last_old = self.rows_rendered.saturating_sub(1);
                if *cur_y != Some(last_old) {
                    write_move_cursor(out, *cur_x, *cur_y, 0, last_old, width, false);
                    *cur_x = Some(0);
                    *cur_y = Some(last_old);
                }
                let extra = target_rows.saturating_sub(self.rows_rendered);
                out.extend_from_slice(b"\x1b[0m");
                for _ in 0..extra {
                    out.extend_from_slice(b"\r\n");
                }
                *cur_x = Some(0);
                *cur_y = Some(target_rows.saturating_sub(1));
            }
            self.rows_rendered = target_rows;
            self.spare_row_at = None;
        } else {
            let clear_spare = self.needs_spare_row_clear(target_rows, keep_rows);
            if keep_rows < self.rows_rendered || clear_spare {
                let clear_from = if clear_spare { target_rows } else { keep_rows };
                write_move_cursor(out, *cur_x, *cur_y, 0, clear_from, width, false);
                out.extend_from_slice(b"\x1b[0m\x1b[J");
                if let Some(stale) = self.row_lens.get_mut(usize::from(clear_from)..) {
                    stale.fill(0);
                }
                *cur_x = Some(0);
                *cur_y = Some(clear_from);
                self.rows_rendered = keep_rows;
                self.spare_row_at = if clear_spare {
                    Some(target_rows)
                } else if keep_rows == target_rows {
                    None
                } else {
                    self.spare_row_at
                };
            } else if self.spare_row_at.is_some_and(|sr| sr < target_rows) {
                self.spare_row_at = None;
            }
        }
    }

    /// Emits a 1-row blank spare buffer (`\r\n` + `CUU(1)`) below `view_rows - 1` before emitting
    /// inline Sixel bytes when `view_rows < term_rows`, preventing Sixel output from scrolling
    /// inline row `0` out of place.
    pub(super) fn emit_sixel_spare_row(
        &mut self,
        width: u16,
        view_rows: u16,
        cur_x: &mut Option<u16>,
        cur_y: &mut Option<u16>,
        out: &mut Vec<u8>,
    ) {
        if view_rows == 0
            || view_rows >= self.effective_term_rows()
            || self.rows_rendered > view_rows
        {
            return;
        }
        let last_view_row = view_rows.saturating_sub(1);
        if *cur_y != Some(last_view_row) {
            write_move_cursor(out, *cur_x, *cur_y, 0, last_view_row, width, false);
            *cur_x = Some(0);
            *cur_y = Some(last_view_row);
        }
        out.extend_from_slice(b"\r\n\x1b[A");
        self.rows_rendered = view_rows.saturating_add(1);
        self.set_row_len(view_rows, 0);
        self.spare_row_at = Some(view_rows);
        *cur_x = Some(0);
        *cur_y = Some(last_view_row);
    }

    /// Ensures the cursor ends within `0..height` (e.g. after a shrink frame with zero dirty
    /// cells) and persists `(cur_x, cur_y)` and the flushed baseline for future resizes.
    pub(super) fn finalize_frame_cursor(
        &mut self,
        height: u16,
        cur_x: Option<u16>,
        cur_y: Option<u16>,
        out: &mut Vec<u8>,
    ) {
        let mut x = cur_x;
        let mut y = cur_y.unwrap_or(self.cursor_row);
        if height > 0 && y >= height {
            let target = height.saturating_sub(1);
            if x.is_some_and(|cx| self.cols > 0 && cx >= self.cols) {
                out.push(b'\r');
                x = Some(0);
            }
            write_cuu(out, y - target);
            y = target;
        }
        self.cursor_row = y;
        self.cursor_col = x;
        self.flushed_rows = self.rows_rendered;
        self.flushed_cols = self.cols;
        self.flushed_cursor_row = y;
        self.flushed_cursor_col = x;
    }

    /// Moves down past any remaining rendered inline rows and emits `\r\n` so a subsequent shell
    /// prompt or parked subprocess never overwrites lower inline rows.
    pub(super) fn finish_inline(&mut self, out: &mut Vec<u8>) {
        if self.rows_rendered == 0 {
            return;
        }
        if self.cursor_col.is_some_and(|c| self.cols > 0 && c >= self.cols) {
            out.push(b'\r');
        }
        let down = self
            .rows_rendered
            .saturating_sub(1)
            .saturating_sub(self.cursor_row);
        if down > 0 {
            write_cud(out, down);
        }
        out.extend_from_slice(b"\r\n");
        self.reset();
        self.cursor_col = Some(0);
    }

    /// Moves to inline row 0, clears the inline block (`\x1b[J`), prints `lines` terminated by
    /// `\r\n` (normalizing bare `\n` for raw-mode TTYs), and resets `rows_rendered = 0`.
    pub(super) fn write_above_inline(&mut self, lines: &str, out: &mut Vec<u8>) {
        if self.rows_rendered > 0 {
            out.push(b'\r');
            if self.cursor_row > 0 {
                write_cuu(out, self.cursor_row);
            }
            out.extend_from_slice(b"\x1b[0m\x1b[J");
        } else {
            out.push(b'\r');
        }

        let trimmed = lines
            .strip_suffix("\r\n")
            .or_else(|| lines.strip_suffix('\n'))
            .unwrap_or(lines);
        let mut first = true;
        for line in trimmed.split('\n') {
            if !first {
                out.extend_from_slice(b"\r\n");
            }
            first = false;
            let clean = line.strip_suffix('\r').unwrap_or(line);
            out.extend_from_slice(clean.as_bytes());
        }
        out.extend_from_slice(b"\r\n");

        self.reset();
        self.cursor_col = Some(0);
    }
}

impl AnsiFlusher {
    /// Returns the active [`ScreenMode`] (`AltScreen` or `Inline`).
    #[inline]
    pub const fn screen_mode(&self) -> ScreenMode {
        self.screen_mode
    }

    /// Switches [`ScreenMode`], resetting cached cursor state (`DECSC`/`DECRC` invalidation on
    /// `1049h`/`l`) and inline row tracking.
    pub fn set_screen_mode(&mut self, mode: ScreenMode) -> &mut Self {
        if self.screen_mode != mode {
            self.screen_mode = mode;
            self.reset_cursor_state();
            self.inline.reset();
        }
        self
    }

    /// Records the physical terminal viewport height in rows (used in Inline Mode for
    /// `sixelSpareRow` and height-shrink clamping).
    #[inline]
    pub fn set_term_rows(&mut self, term_rows: u16) -> &mut Self {
        self.inline.term_rows = if term_rows == 0 { u16::MAX } else { term_rows };
        self
    }

    /// Notifies the flusher that the physical terminal resized to `(cols, term_rows)` so Inline
    /// Mode adjusts `inline_cursor_row` for narrowing reflow and clamps to `term_rows`.
    #[inline]
    pub fn on_terminal_resize(&mut self, cols: u16, term_rows: u16) {
        if self.screen_mode.is_inline() {
            self.inline.adjust_for_resize(cols, term_rows);
        } else if term_rows > 0 {
            self.inline.term_rows = term_rows;
        }
    }

    /// Resets inline region row/cursor tracking (e.g. after suspend/resume).
    #[inline]
    pub fn reset_inline_state(&mut self) {
        self.inline.reset();
    }

    /// Number of rows currently rendered in the active inline block (`0` in AltScreen or before
    /// the first inline flush).
    #[inline]
    pub const fn inline_rows_rendered(&self) -> u16 {
        self.inline.rows_rendered
    }

    /// Current cursor row relative to inline row `0`.
    #[inline]
    pub const fn inline_cursor_row(&self) -> u16 {
        self.inline.cursor_row
    }

    /// Moves the cursor below any remaining rendered inline rows and emits `\r\n` so clean exit
    /// or TTY `park()` never leaves the shell prompt overwriting lower inline rows.
    ///
    /// No-op in [`ScreenMode::AltScreen`] or when no inline rows are rendered.
    pub fn finish_inline(&mut self, out: &mut Vec<u8>) {
        if !self.screen_mode.is_inline() || self.inline.rows_rendered == 0 {
            return;
        }
        self.inline.finish_inline(out);
        self.reset_cursor_state();
    }

    /// Prints `lines` into normal terminal scrollback above the live inline region and resets
    /// `inline_rows_rendered = 0` so the next flush repaints cleanly underneath. No-op in `AltScreen`.
    pub fn write_above_inline(&mut self, lines: &str, out: &mut Vec<u8>) {
        if !self.screen_mode.is_inline() {
            return;
        }
        if self.sync_output {
            out.extend_from_slice(b"\x1b[?2026h");
        }
        self.inline.write_above_inline(lines, out);
        self.reset_cursor_state();
        if self.sync_output {
            out.extend_from_slice(b"\x1b[?2026l");
        }
    }
}

impl<L: StoreLayoutEngine> TuiBackend<L> {
    /// Returns the active [`ScreenMode`] (`AltScreen` or `Inline`).
    #[inline]
    pub const fn screen_mode(&self) -> ScreenMode {
        self.flusher.screen_mode()
    }

    /// Physical terminal height in rows (equals [`Self::rows`] in `AltScreen`; may exceed
    /// [`Self::rows`] in `Inline` mode).
    #[inline]
    pub const fn term_rows(&self) -> u16 {
        self.term_rows
    }

    /// Effective maximum row count permitted in the current [`ScreenMode`].
    #[inline]
    pub const fn inline_max_rows(&self) -> u16 {
        match self.flusher.screen_mode() {
            ScreenMode::AltScreen => self.term_rows,
            ScreenMode::Inline { max_rows } => {
                let cap = match max_rows {
                    Some(m) if m < self.term_rows => m,
                    _ => self.term_rows,
                };
                if cap == 0 {
                    1
                } else {
                    cap
                }
            }
        }
    }

    /// Updates [`ScreenMode`] on this backend, resetting cursor/inline state, invalidating direct
    /// rasters, and adjusting the cell grid height to match the new mode.
    pub fn set_screen_mode(&mut self, mode: ScreenMode) {
        if self.flusher.screen_mode() == mode {
            return;
        }
        self.flusher.set_screen_mode(mode);
        self.flusher.set_term_rows(self.term_rows);
        self.presenter.reset();
        let next_rows = match mode {
            ScreenMode::AltScreen => self.term_rows,
            ScreenMode::Inline { .. } => self.rows.min(self.inline_max_rows()).max(1),
        };
        self.resize_grid_only(self.cols, next_rows);
        self.buffer.mark_full_redraw();
        self.viewport_dirty = true;
        self.curr_painted = false;
    }

    /// Performs a runtime `AltScreen <-> Inline` screen-buffer transition: finishes any active
    /// inline block before `\x1b[?1049h`, writes per-screen Kitty pop + buffer/mouse switch +
    /// Kitty re-push, syncs `ALT_SCREEN_ACTIVE`, and updates [`ScreenMode`].
    pub fn transition_screen_mode(
        &mut self,
        mode: ScreenMode,
        kitty_keyboard: bool,
        out: &mut Vec<u8>,
    ) -> bool {
        let prev = self.screen_mode();
        if prev == mode {
            return false;
        }
        if prev.is_alt_screen() != mode.is_alt_screen() {
            if mode.is_alt_screen() {
                self.finish_inline(out);
            }
            write_alt_screen_transition(out, mode.is_alt_screen(), kitty_keyboard, kitty_keyboard);
            mark_alt_screen_active(mode.is_alt_screen());
        }
        self.set_screen_mode(mode);
        true
    }

    /// Updates physical terminal dimensions `(cols, term_rows)` (clamped to plausible bounds).
    ///
    /// In `AltScreen` resizes the cell grid to `(cols, term_rows)`; in `Inline` updates width and
    /// reflow cursor tracking while clamping inline grid height to `inline_max_rows()`.
    pub(crate) fn resize_terminal(&mut self, cols: u16, rows: u16) {
        let (cols, term_rows) = crate::terminal::tty::clamp_terminal_dims(cols, rows);
        let term_changed = self.cols != cols || self.term_rows != term_rows;
        self.term_rows = term_rows;
        self.flusher.on_terminal_resize(cols, term_rows);
        let next_rows = if self.flusher.screen_mode().is_inline() {
            self.rows.min(self.inline_max_rows()).max(1)
        } else {
            term_rows
        };
        if !term_changed && self.rows == next_rows {
            return;
        }
        self.resize_grid_only(cols, next_rows);
    }

    pub(crate) fn resize_grid_only(&mut self, cols: u16, rows: u16) {
        let (cols, rows) = crate::terminal::tty::clamp_terminal_dims(cols, rows);
        if self.cols == cols && self.rows == rows {
            return;
        }
        self.cols = cols;
        self.rows = rows;
        self.buffer.resize(cols, rows);
        let vp = self.metrics.viewport_for_cells(cols, rows);
        self.viewport = vp;
        self.layout_scene.set_viewport(vp);
        self.viewport_dirty = true;
        self.curr_painted = false;
    }

    /// Measures the root node's intrinsic height at the current terminal column width via
    /// [`LaidOutScene::measure_root`](nativeview_layout::LaidOutScene::measure_root) and converts
    /// it to clamped inline rows (`1..=min(max_rows.unwrap_or(term_rows), term_rows)`).
    pub fn measure_inline_rows(&mut self, store: &NodeStore) -> u16 {
        let cap = self.inline_max_rows().max(1);
        let cols_pt = f32::from(self.cols) * self.metrics.cell_width;
        let constraints = SizeConstraints {
            min_w: cols_pt,
            max_w: cols_pt,
            min_h: 0.0,
            max_h: f32::INFINITY,
        };
        let measured = self.layout_scene.measure_root(store, constraints, false);
        let raw_rows = if measured.height.is_finite() && measured.height > 0.0 {
            (measured.height / self.metrics.cell_height).ceil()
        } else {
            1.0
        };
        (raw_rows.clamp(1.0, f32::from(cap)) as u16).clamp(1, cap)
    }

    /// Measures intrinsic inline height for `store` and resizes the inline grid to
    /// `(cols, inline_rows)` without modifying [`Self::term_rows`].
    pub fn measure_and_resize_inline(&mut self, store: &NodeStore) -> u16 {
        let inline_rows = self.measure_inline_rows(store);
        self.resize_grid_only(self.cols, inline_rows);
        inline_rows
    }

    /// Emits inline exit positioning (`CUD` past lower rows + `\r\n`) into `out` so clean exit or
    /// `TtyDriver::park` never overwrites lower inline rows. No-op in `AltScreen`.
    #[inline]
    pub fn finish_inline(&mut self, out: &mut Vec<u8>) {
        self.flusher.finish_inline(out);
    }

    /// Prints `lines` into terminal scrollback above the live inline UI and marks `CellBuffer` for
    /// a full redraw so the inline UI repaints cleanly underneath on the next flush. No-op in `AltScreen`.
    pub fn write_above_inline(&mut self, lines: &str, out: &mut Vec<u8>) {
        if !self.screen_mode().is_inline() {
            return;
        }
        self.flusher.write_above_inline(lines, out);
        self.buffer.mark_full_redraw();
        self.curr_painted = false;
    }
}
