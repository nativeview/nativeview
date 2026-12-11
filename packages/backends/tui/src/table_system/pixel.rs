//! Pixel raster submission methods on [`TuiPainter`] with signed-origin scroll clipping.

use nativeview_layout::StoreLayoutEngine;

use crate::raster::{
    paint_blocks, PixelBuffer, PixelPresenter, RasterCaps, RasterFallback, RasterProtocol,
};
use crate::units::{CellRect, SignedCellRect};
use crate::TuiBackend;

use super::TuiPainter;

impl<L: StoreLayoutEngine> TuiBackend<L> {
    /// Returns the active [`PixelPresenter`].
    #[inline]
    pub fn presenter(&self) -> &PixelPresenter {
        &self.presenter
    }

    /// Returns mutable access to the active [`PixelPresenter`].
    #[inline]
    pub fn presenter_mut(&mut self) -> &mut PixelPresenter {
        &mut self.presenter
    }

    /// Switches the active [`RasterProtocol`] on the backend's [`PixelPresenter`] and forces a
    /// full redraw.
    pub fn set_raster_protocol(&mut self, protocol: RasterProtocol) {
        self.presenter.set_protocol(protocol);
        self.buffer.mark_full_redraw();
        self.curr_painted = false;
    }

    /// Configures the backend's [`PixelPresenter`] from probed [`RasterCaps`].
    pub fn configure_raster(&mut self, caps: &RasterCaps) {
        self.presenter.configure_from_caps(caps);
        self.buffer.mark_full_redraw();
        self.curr_painted = false;
    }
}

impl TuiPainter<'_> {
    /// Returns the active [`RasterProtocol`] (defaults to `Unicode(HalfBlock)` when no presenter
    /// is attached).
    #[inline]
    pub fn raster_protocol(&self) -> RasterProtocol {
        self.presenter
            .as_deref()
            .map_or(RasterProtocol::default(), PixelPresenter::protocol)
    }

    /// Recommended RGBA8 pixel dimensions `(px_w, px_h)` for a `cols × rows` cell rectangle under
    /// the active raster protocol.
    #[inline]
    pub fn recommended_raster_size(&self, cols: u16, rows: u16) -> (u32, u32) {
        match self.presenter.as_deref() {
            Some(p) => p.recommended_pixel_size(cols, rows),
            None => (u32::from(cols), u32::from(rows).saturating_mul(2)),
        }
    }

    /// Presents an RGBA8 [`PixelBuffer`] into node-local `local` using the active terminal raster
    /// protocol (Kitty `U=1`, iTerm2, Sixel, or pure-Unicode blocks).
    #[inline]
    pub fn paint_raster(&mut self, local: CellRect, pixels: &PixelBuffer<'_>) -> bool {
        self.paint_raster_keyed(local, 0, pixels)
    }

    /// Presents an RGBA8 [`PixelBuffer`] into node-local `local` with a caller-supplied
    /// `stable_key` (`!= 0`) enabling in-place Kitty slot reuse and backpressure frame dropping.
    pub fn paint_raster_keyed(
        &mut self,
        local: CellRect,
        stable_key: u64,
        pixels: &PixelBuffer<'_>,
    ) -> bool {
        if local.is_empty() || self.clip.is_empty() || self.opacity <= 0.0 {
            return false;
        }
        let world = SignedCellRect::new(
            self.origin_x.saturating_add(i32::from(local.x)),
            self.origin_y.saturating_add(i32::from(local.y)),
            local.width,
            local.height,
        );
        if world.intersect(self.clip).is_empty() {
            return false;
        }
        match self.presenter.as_deref_mut() {
            Some(p) => p.present(self.grid, world, self.clip, pixels, self.opacity, stable_key),
            None => paint_blocks(
                self.grid,
                world,
                self.clip,
                pixels,
                RasterFallback::HalfBlock,
                self.opacity,
            ),
        }
    }

    /// Presents an RGBA8 [`PixelBuffer`] into node-local `local` using an explicit pure-Unicode
    /// [`RasterFallback`] mode (e.g. [`RasterFallback::Braille`]).
    pub fn paint_raster_fallback(
        &mut self,
        local: CellRect,
        pixels: &PixelBuffer<'_>,
        mode: RasterFallback,
    ) -> bool {
        if local.is_empty() || self.clip.is_empty() || self.opacity <= 0.0 {
            return false;
        }
        let world = SignedCellRect::new(
            self.origin_x.saturating_add(i32::from(local.x)),
            self.origin_y.saturating_add(i32::from(local.y)),
            local.width,
            local.height,
        );
        if world.intersect(self.clip).is_empty() {
            return false;
        }
        paint_blocks(self.grid, world, self.clip, pixels, mode, self.opacity)
    }
}
