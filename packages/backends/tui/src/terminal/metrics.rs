//! Live terminal pixel-geometry metrics (`CSI 16t`, `CSI 14t`, and `TIOCGWINSZ`) for
//! [`crate::TuiBackend`], preserving explicit `CSI 16t` cell-pixel precedence over whole-window
//! pixel division.

use nativeview_layout::StoreLayoutEngine;

use crate::terminal::tty::TerminalSize;
use crate::{CellMetrics, TuiBackend, DEFAULT_CELL_WIDTH};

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
        if !(4..=64).contains(&cell_width) || !(8..=128).contains(&cell_height) {
            return false;
        }
        self.has_explicit_cell_pixels = true;
        let logical_h =
            (f32::from(cell_height) * (DEFAULT_CELL_WIDTH / f32::from(cell_width))).clamp(12.0, 20.0);
        let next_metrics = CellMetrics::new(DEFAULT_CELL_WIDTH, logical_h);
        self.commit_cell_pixel_update(cell_width, cell_height, next_metrics)
    }

    /// Applies a fallback whole-window pixel size reported by `CSI 14t` (`CSI 4 ; height ; width t`)
    /// or `TIOCGWINSZ`, deriving per-cell pixels from the active grid dimensions.
    ///
    /// Returns `false` immediately when authoritative `CSI 16t` cell pixels have already been
    /// received, when the derived cell geometry is implausible, or when neither [`CellMetrics`]
    /// nor [`PixelPresenter::cell_pixels`](crate::PixelPresenter::cell_pixels) changed.
    pub fn apply_window_pixels(&mut self, pixel_width: u16, pixel_height: u16) -> bool {
        if self.has_explicit_cell_pixels
            || pixel_width == 0
            || pixel_height == 0
            || self.cols == 0
            || self.rows == 0
        {
            return false;
        }
        let cw_f = f32::from(pixel_width) / f32::from(self.cols);
        let ch_f = f32::from(pixel_height) / f32::from(self.rows);
        if !(4.0..=64.0).contains(&cw_f) || !(8.0..=128.0).contains(&ch_f) || ch_f < cw_f {
            return false;
        }
        let cw = cw_f.round() as u16;
        let ch = ch_f.round() as u16;
        let logical_h = (ch_f * (DEFAULT_CELL_WIDTH / cw_f)).clamp(12.0, 20.0);
        let next_metrics = CellMetrics::new(DEFAULT_CELL_WIDTH, logical_h);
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
}
