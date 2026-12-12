//! Live terminal pixel-geometry metrics (`CSI 16t`, `CSI 14t`, and `TIOCGWINSZ`) for
//! [`crate::TuiBackend`], preserving explicit `CSI 16t` cell-pixel precedence over whole-window
//! pixel division.

use nativeview_layout::StoreLayoutEngine;

use crate::terminal::tty::TerminalSize;
use crate::{CellMetrics, TuiBackend, DEFAULT_CELL_WIDTH};

/// Validates an explicit per-cell pixel size (`4..=64` px wide, `8..=128` px tall) and derives
/// normalized logical [`CellMetrics`].
#[inline]
pub(crate) fn derive_explicit_cell_metrics(
    cell_width: u16,
    cell_height: u16,
) -> Option<CellMetrics> {
    if !(4..=64).contains(&cell_width) || !(8..=128).contains(&cell_height) {
        return None;
    }
    let logical_h =
        (f32::from(cell_height) * (DEFAULT_CELL_WIDTH / f32::from(cell_width))).clamp(12.0, 20.0);
    Some(CellMetrics::new(DEFAULT_CELL_WIDTH, logical_h))
}

/// Derives validated `(cell_px_w, cell_px_h, CellMetrics)` from whole-window pixel dimensions
/// (`CSI 14t` or `TIOCGWINSZ`) and grid dimensions `(cols, rows)`.
///
/// Returns `None` when any dimension is zero or the derived per-cell geometry falls outside
/// plausible terminal bounds (`4.0..=64.0` px wide, `8.0..=128.0` px tall, `ch >= cw`).
pub(crate) fn derive_window_cell_geometry(
    cols: u16,
    rows: u16,
    pixel_width: u16,
    pixel_height: u16,
) -> Option<(u16, u16, CellMetrics)> {
    if pixel_width == 0 || pixel_height == 0 || cols == 0 || rows == 0 {
        return None;
    }
    let cw_f = f32::from(pixel_width) / f32::from(cols);
    let ch_f = f32::from(pixel_height) / f32::from(rows);
    if !(4.0..=64.0).contains(&cw_f) || !(8.0..=128.0).contains(&ch_f) || ch_f < cw_f {
        return None;
    }
    let cw = cw_f.round() as u16;
    let ch = ch_f.round() as u16;
    let logical_h = (ch_f * (DEFAULT_CELL_WIDTH / cw_f)).clamp(12.0, 20.0);
    Some((cw, ch, CellMetrics::new(DEFAULT_CELL_WIDTH, logical_h)))
}

impl<L: StoreLayoutEngine> TuiBackend<L> {
    /// Applies an updated OS [`TerminalSize`] (e.g. on `SIGWINCH`), clamping dimensions to
    /// plausible bounds, resizing the cell grid, and updating cell pixel metrics / raster cell
    /// dimensions when pixel geometry is reported and no explicit `CSI 16t` cell size is active.
    pub fn apply_terminal_size(&mut self, size: TerminalSize) {
        let size = size.clamp_plausible();
        self.resize(size.cols, size.rows);
        if size.pixel_width > 0 && size.pixel_height > 0 {
            let _ = self.apply_window_pixels(size.pixel_width, size.pixel_height);
        }
    }

    /// Applies an explicit per-cell pixel size reported by `CSI 16t` (`CSI 6 ; height ; width t`).
    ///
    /// Marks explicit `CSI 16t` metrics as authoritative so subsequent `CSI 14t` / `TIOCGWINSZ`
    /// whole-window pixel reports cannot overwrite them. Returns `true` only when logical
    /// [`CellMetrics`] or [`PixelPresenter::cell_pixels`](crate::PixelPresenter::cell_pixels)
    /// actually changed.
    pub fn apply_cell_pixels(&mut self, cell_width: u16, cell_height: u16) -> bool {
        let Some(next_metrics) = derive_explicit_cell_metrics(cell_width, cell_height) else {
            return false;
        };
        self.has_explicit_cell_pixels = true;
        self.commit_cell_pixel_update(cell_width, cell_height, next_metrics)
    }

    /// Applies a fallback whole-window pixel size reported by `CSI 14t` (`CSI 4 ; height ; width t`)
    /// or `TIOCGWINSZ`, deriving per-cell pixels from the active grid dimensions.
    ///
    /// Returns `false` immediately when authoritative `CSI 16t` cell pixels have already been
    /// received, when the derived cell geometry is implausible, or when neither [`CellMetrics`]
    /// nor [`PixelPresenter::cell_pixels`](crate::PixelPresenter::cell_pixels) changed.
    pub fn apply_window_pixels(&mut self, pixel_width: u16, pixel_height: u16) -> bool {
        if self.has_explicit_cell_pixels {
            return false;
        }
        let Some((cw, ch, next_metrics)) =
            derive_window_cell_geometry(self.cols, self.term_rows, pixel_width, pixel_height)
        else {
            return false;
        };
        self.commit_cell_pixel_update(cw, ch, next_metrics)
    }

    fn commit_cell_pixel_update(
        &mut self,
        cell_width: u16,
        cell_height: u16,
        next_metrics: CellMetrics,
    ) -> bool {
        let px_changed = self.presenter.cell_pixels() != (cell_width, cell_height);
        if px_changed {
            self.presenter.set_cell_pixels(cell_width, cell_height);
        }
        let metrics_changed = next_metrics != self.metrics;
        if metrics_changed {
            self.set_cell_metrics(next_metrics);
        } else if px_changed {
            self.curr_painted = false;
            self.buffer.mark_full_redraw();
        }
        px_changed || metrics_changed
    }

    /// Invalidates retained terminal rendering state after a TTY suspend/resume (`SIGTSTP`/`SIGCONT`)
    /// or interactive subprocess handoff so the next frame performs a clean full redraw:
    /// - Sets [`CellBuffer`](crate::CellBuffer) `force_full = true` and clears `curr_painted`.
    /// - Calls [`AnsiFlusher::reset_cursor_state`](crate::AnsiFlusher::reset_cursor_state).
    /// - Calls [`TerminalChrome::mark_all_active_dirty`](crate::TerminalChrome::mark_all_active_dirty).
    /// - Resets uploaded Kitty and direct raster state on [`PixelPresenter`](crate::PixelPresenter)
    ///   so graphics re-upload cleanly on the next paint.
    pub fn invalidate_for_resume(&mut self) {
        self.curr_painted = false;
        self.buffer.mark_full_redraw();
        self.flusher.reset_cursor_state();
        self.flusher.reset_inline_state();
        self.flusher.chrome_mut().mark_all_active_dirty();
        self.presenter.reset();
    }
}

#[cfg(test)]
mod tests {
    use nativeview_abi::SurfaceId;
    use nativeview_engine::{StoreBackend, Viewport};

    use crate::terminal::probe::TerminalCaps;
    use crate::terminal::tty::{TerminalSize, MAX_TERMINAL_CELLS, MAX_TERMINAL_DIM};
    use crate::{CellMetrics, TuiBackend};

    #[test]
    fn cell_pixels_take_precedence_over_window_pixels() {
        let mut backend = TuiBackend::new(80, 24);

        // Before any CSI 16t reply, CSI 14t window pixels update both presenter and metrics.
        assert!(backend.apply_window_pixels(800, 480)); // 10x20 per cell
        assert_eq!(backend.presenter().cell_pixels(), (10, 20));
        assert_eq!(backend.metrics(), CellMetrics::new(8.0, 16.0));
        // Redundant identical CSI 14t returns false.
        assert!(!backend.apply_window_pixels(800, 480));

        // Explicit CSI 16t overrides window pixels and marks explicit precedence.
        assert!(backend.apply_cell_pixels(9, 20));
        assert_eq!(backend.presenter().cell_pixels(), (9, 20));
        assert!((backend.metrics().cell_height - (20.0 * 8.0 / 9.0)).abs() < 1e-3);
        // Redundant identical CSI 16t returns false.
        assert!(!backend.apply_cell_pixels(9, 20));

        // Subsequent CSI 14t and TIOCGWINSZ pixel geometry cannot overwrite CSI 16t.
        assert!(!backend.apply_window_pixels(800, 384));
        assert_eq!(backend.presenter().cell_pixels(), (9, 20));
        backend.apply_terminal_size(TerminalSize {
            cols: 100,
            rows: 30,
            pixel_width: 1000,
            pixel_height: 600,
        });
        assert_eq!(backend.cols(), 100);
        assert_eq!(backend.rows(), 30);
        assert_eq!(backend.presenter().cell_pixels(), (9, 20));

        // Subsequent CSI 16t (e.g. moving to Retina display: 18x40, same aspect ratio) still updates!
        assert!(backend.apply_cell_pixels(18, 40));
        assert_eq!(backend.presenter().cell_pixels(), (18, 40));
    }

    #[test]
    fn configure_from_caps_with_csi_16t_locks_precedence_and_rejects_implausible() {
        let mut backend = TuiBackend::new(80, 24);
        let caps = TerminalCaps {
            cell_pixels: Some((12, 24)),
            ..TerminalCaps::default()
        };
        backend.configure_from_caps(
            &caps,
            TerminalSize {
                cols: 80,
                rows: 24,
                pixel_width: 0,
                pixel_height: 0,
            },
        );
        assert_eq!(backend.presenter().cell_pixels(), (12, 24));
        // Window pixels ignored because startup CSI 16t already reported cell pixels.
        assert!(!backend.apply_window_pixels(800, 480));
        assert_eq!(backend.presenter().cell_pixels(), (12, 24));

        // Out-of-range cell pixels rejected.
        assert!(!backend.apply_cell_pixels(0, 16));
        assert!(!backend.apply_cell_pixels(3, 16));
        assert!(!backend.apply_cell_pixels(65, 16));
        assert!(!backend.apply_cell_pixels(8, 7));
        assert!(!backend.apply_cell_pixels(8, 129));
        assert_eq!(backend.presenter().cell_pixels(), (12, 24));
    }

    #[test]
    fn allocation_sites_clamp_implausible_dimensions() {
        // with_layout / new
        let mut backend = TuiBackend::new(4096, 4096);
        assert_eq!(backend.cols(), MAX_TERMINAL_DIM);
        assert_eq!(backend.rows(), (MAX_TERMINAL_CELLS / usize::from(MAX_TERMINAL_DIM)) as u16);
        assert!(usize::from(backend.cols()) * usize::from(backend.rows()) <= MAX_TERMINAL_CELLS);

        // Zero dims clamp to 1x1.
        let zero = TuiBackend::new(0, 0);
        assert_eq!((zero.cols(), zero.rows()), (1, 1));

        // resize
        backend.resize(65535, 65535);
        assert_eq!(backend.cols(), MAX_TERMINAL_DIM);
        assert_eq!(backend.rows(), 256);

        // StoreBackend::set_viewport (4096*8 x 4096*16 -> 4096x4096 cells -> clamped to 4096x256).
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 4096.0 * 8.0,
                height: 4096.0 * 16.0,
                scale_factor: 1.0,
            },
        );
        assert_eq!(backend.cols(), MAX_TERMINAL_DIM);
        assert_eq!(backend.rows(), 256);
    }

    #[test]
    fn configure_from_caps_window_pixel_fallback_matches_apply_window_pixels() {
        // Rounding: 760/80 = 9.5 -> 10, 468/24 = 19.5 -> 20.
        let mut from_caps = TuiBackend::new(80, 24);
        let caps = TerminalCaps::default();
        from_caps.configure_from_caps(
            &caps,
            TerminalSize {
                cols: 80,
                rows: 24,
                pixel_width: 760,
                pixel_height: 468,
            },
        );
        let mut from_apply = TuiBackend::new(80, 24);
        assert!(from_apply.apply_window_pixels(760, 468));
        assert_eq!(from_caps.presenter().cell_pixels(), (10, 20));
        assert_eq!(
            from_caps.presenter().cell_pixels(),
            from_apply.presenter().cell_pixels()
        );
        assert_eq!(from_caps.metrics(), from_apply.metrics());

        // Implausible window pixels (ch < cw, too small, too large) must be rejected identically.
        for (cols, rows, pw, ph) in [
            (80, 24, 1600, 192),   // 20x8 -> ch < cw
            (80, 24, 240, 240),    // 3x10 -> cw < 4
            (80, 24, 800, 168),    // 10x7 -> ch < 8
            (1, 1, 65535, 65535),  // > 64 / 128
        ] {
            let mut b_caps = TuiBackend::new(cols, rows);
            b_caps.configure_from_caps(
                &caps,
                TerminalSize {
                    cols,
                    rows,
                    pixel_width: pw,
                    pixel_height: ph,
                },
            );
            let mut b_apply = TuiBackend::new(cols, rows);
            assert!(!b_apply.apply_window_pixels(pw, ph));
            assert_eq!(
                b_caps.presenter().cell_pixels(),
                b_apply.presenter().cell_pixels(),
                "mismatch for {cols}x{rows} @ {pw}x{ph}"
            );
        }
    }

    #[test]
    fn invalidate_for_resume_marks_full_redraw_cursor_chrome_and_kitty_rasters() {
        use nativeview_abi::ColorRgba;

        use crate::flush::{CursorShape, HardwareCursor, Osc94Indicator, ProgramStatus};
        use crate::raster::{PixelBuffer, RasterProtocol};
        use crate::units::CellRect;

        let mut backend = TuiBackend::new(24, 6);
        backend.presenter_mut().set_protocol(RasterProtocol::KittyDirect);
        backend.set_window_title(Some("Resume Demo".into()));
        backend.set_indicator(Some(Osc94Indicator::Normal(42)));
        backend.set_program_status(Some(ProgramStatus::working()));

        // Paint a 2x2 Kitty raster into the current grid so it populates the upload cache.
        let rgba = [255u8, 0, 128, 255, 0, 255, 128, 255, 64, 64, 255, 255, 255, 255, 0, 255];
        let px = PixelBuffer::new(&rgba, 2, 2);
        let rect = CellRect::new(0, 0, 2, 1);
        let presented = backend.presenter.present(
            backend.buffer.curr_mut(),
            rect,
            CellRect::new(0, 0, 24, 6),
            &px,
            1.0,
            7,
        );
        assert!(presented);
        assert_eq!(backend.presenter().cache_len(), 1);
        assert_eq!(backend.presenter().stats().uploads, 1);

        let hw = HardwareCursor {
            col: 3,
            row: 1,
            visible: true,
            shape: CursorShape::Bar,
            blink: true,
            color: Some(ColorRgba::rgb(0x11, 0xaa, 0xff)),
        };
        let mut out = Vec::new();
        backend.flush_retaining_grid(Some(hw), &mut out);
        assert!(!backend.buffer().force_full());
        assert!(!backend.has_pending_chrome());
        assert_eq!(backend.presenter().cache_len(), 1);

        // Steady-state second flush with unchanged grid & cursor emits nothing.
        out.clear();
        backend.flush_retaining_grid(Some(hw), &mut out);
        assert!(out.is_empty(), "unchanged flush should emit zero bytes");

        // Invalidate for resume: must mark force_full, reset cursor cache, mark active chrome
        // dirty, and clear uploaded Kitty raster state.
        backend.invalidate_for_resume();
        assert!(backend.buffer().force_full());
        assert!(backend.has_pending_chrome());
        assert_eq!(backend.presenter().cache_len(), 0);

        // Re-presenting the same Kitty raster after resume must re-upload (cache miss -> uploads == 2).
        assert!(backend.presenter.present(
            backend.buffer.curr_mut(),
            rect,
            CellRect::new(0, 0, 24, 6),
            &px,
            1.0,
            7,
        ));
        assert_eq!(backend.presenter().stats().uploads, 2);
        assert_eq!(backend.presenter().cache_len(), 1);

        // Next flush re-emits chrome, Kitty upload, cursor shape/color/show, and full cell grid.
        out.clear();
        let dirty = backend.flush(Some(hw), &mut out);
        assert!(dirty > 0, "force_full resume flush must emit cells");
        let wire = String::from_utf8_lossy(&out);
        assert!(wire.contains("\x1b]0;Resume Demo\x1b\\"), "missing OSC 0 title on resume: {wire:?}");
        assert!(wire.contains("\x1b]9;4;1;42\x1b\\"), "missing OSC 9;4 indicator on resume: {wire:?}");
        assert!(wire.contains("\x1b]7501;state=working\x07"), "missing OSC 7501 status on resume: {wire:?}");
        assert!(wire.contains("\x1b[5 q"), "missing DECSCUSR cursor shape on resume: {wire:?}");
        assert!(wire.contains("\x1b]12;#11aaff\x1b\\"), "missing OSC 12 cursor color on resume: {wire:?}");
        assert!(wire.contains("\x1b_G"), "missing Kitty graphics re-upload on resume: {wire:?}");
    }
}
