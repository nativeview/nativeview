//! [`TuiBackend`] screen-mode, inline-height measurement, and flusher configuration methods.

use nativeview_abi::ColorRgba;
use nativeview_layout::{SizeConstraints, StoreLayoutEngine};
use nativeview_store::NodeStore;

use crate::terminal::tty::{mark_alt_screen_active, write_alt_screen_transition};
use crate::TuiBackend;

use super::ScreenMode;

impl<L: StoreLayoutEngine> TuiBackend<L> {
    /// Returns the last painted caret color (`OSC 12`), if any.
    #[inline]
    pub const fn last_caret_color(&self) -> Option<ColorRgba> {
        self.last_caret_color
    }

    /// Configures Background Color Erase (`bce`) support on this backend's [`super::AnsiFlusher`].
    #[inline]
    pub fn set_bce_supported(&mut self, supported: bool) {
        self.flusher.set_bce_supported(supported);
    }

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
                if cap == 0 { 1 } else { cap }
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
