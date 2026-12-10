//! Transparent page-based coordinate compression for 10M+ row lists on browser hosts.

use crate::px::{Px16, Px16Sum};

/// Default browser-safe scroll height limit (`8,000,000` logical px).
pub const DEFAULT_WEB_MAX_SAFE_SCROLL_PX: u64 = 8_000_000;

/// Default local 1:1 lossless page span (`1,000,000` logical px).
pub const DEFAULT_PAGE_SPAN_PX: u64 = 1_000_000;

/// Page-based coordinate mapper compressing 10M+ row logical extents into browser-safe scroll
/// heights while preserving exact 1:1 lossless roundtrips inside the active page.
///
/// On native hosts (`CoordMapper::native()`), compression is disabled (exact 1:1 passthrough).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CoordMapper {
    enabled: bool,
    max_safe_extent_px16: Px16Sum,
    page_span_px16: Px16Sum,
    total_extent_px16: Px16Sum,
    viewport_main_px16: Px16,
    page_logical_origin: Px16Sum,
    page_visual_origin: Px16Sum,
}

impl CoordMapper {
    /// Disabled (1:1 passthrough) mapper for native hosts without scroll-height caps.
    pub const fn native() -> Self {
        Self {
            enabled: false,
            max_safe_extent_px16: Px16Sum::MAX,
            page_span_px16: Px16Sum::from_px_u64(DEFAULT_PAGE_SPAN_PX),
            total_extent_px16: Px16Sum::ZERO,
            viewport_main_px16: Px16::ZERO,
            page_logical_origin: Px16Sum::ZERO,
            page_visual_origin: Px16Sum::ZERO,
        }
    }

    /// Enabled mapper for Web hosts capped at `8,000,000 px`.
    pub const fn web_default() -> Self {
        Self::with_limit(
            Px16Sum::from_px_u64(DEFAULT_WEB_MAX_SAFE_SCROLL_PX),
            Px16Sum::from_px_u64(DEFAULT_PAGE_SPAN_PX),
        )
    }

    /// Creates an enabled mapper with custom `max_safe_extent_px16` and local `page_span_px16`.
    pub const fn with_limit(max_safe_extent_px16: Px16Sum, page_span_px16: Px16Sum) -> Self {
        Self {
            enabled: true,
            max_safe_extent_px16,
            page_span_px16,
            total_extent_px16: Px16Sum::ZERO,
            viewport_main_px16: Px16::ZERO,
            page_logical_origin: Px16Sum::ZERO,
            page_visual_origin: Px16Sum::ZERO,
        }
    }

    /// Updates total logical extent and viewport size.
    pub fn update_metrics(&mut self, total_extent_px16: Px16Sum, viewport_main_px16: Px16) {
        self.total_extent_px16 = total_extent_px16;
        self.viewport_main_px16 = viewport_main_px16;
        if !self.is_compressed() {
            self.page_logical_origin = Px16Sum::ZERO;
            self.page_visual_origin = Px16Sum::ZERO;
        }
    }

    /// Returns `true` when page-based compression is currently active.
    #[inline(always)]
    pub const fn is_compressed(&self) -> bool {
        self.enabled && self.total_extent_px16.raw() > self.max_safe_extent_px16.raw()
    }

    /// Visual container extent reported to the host scroll container.
    #[inline(always)]
    pub const fn visual_extent(&self) -> Px16Sum {
        if self.is_compressed() {
            self.max_safe_extent_px16
        } else {
            self.total_extent_px16
        }
    }

    /// Maximum legal visual scroll offset.
    #[inline(always)]
    pub const fn max_visual_scroll(&self) -> Px16Sum {
        self.visual_extent()
            .saturating_sub_px16(self.viewport_main_px16)
    }

    /// Maximum legal logical scroll offset.
    #[inline(always)]
    pub const fn max_logical_scroll(&self) -> Px16Sum {
        self.total_extent_px16
            .saturating_sub_px16(self.viewport_main_px16)
    }

    /// Maps a host visual scroll offset to a logical scroll offset.
    ///
    /// Inside the active local page (`[page_visual_origin, page_visual_origin + page_span]`),
    /// the mapping is strictly 1:1 lossless. When jumping outside the active page (e.g. thumb
    /// scrub across 10M rows), proportionally maps `[0, max_visual]` to `[0, max_logical]` and
    /// re-centers the local 1:1 page around the new position.
    pub fn visual_to_logical(&mut self, visual_scroll: Px16Sum) -> Px16Sum {
        if !self.is_compressed() {
            return visual_scroll.min(self.max_logical_scroll());
        }
        let max_vis = self.max_visual_scroll();
        let max_log = self.max_logical_scroll();
        let clamped_vis = visual_scroll.min(max_vis);

        if clamped_vis == Px16Sum::ZERO {
            self.page_logical_origin = Px16Sum::ZERO;
            self.page_visual_origin = Px16Sum::ZERO;
            return Px16Sum::ZERO;
        }
        if clamped_vis == max_vis {
            self.recenter_page(max_log, max_vis);
            return max_log;
        }

        let effective_span = self.effective_page_span(max_vis);
        let page_vis_end = self.page_visual_origin.saturating_add(effective_span);
        if clamped_vis >= self.page_visual_origin && clamped_vis <= page_vis_end {
            let local = clamped_vis.saturating_sub(self.page_visual_origin);
            let logical = self.page_logical_origin.saturating_add(local);
            if logical <= max_log {
                return logical;
            }
        }

        // Proportionally map thumb jump across full logical range using u128 arithmetic.
        let logical_raw = if max_vis.raw() == 0 {
            0
        } else {
            ((u128::from(clamped_vis.raw()) * u128::from(max_log.raw()))
                / u128::from(max_vis.raw())) as u64
        };
        let logical = Px16Sum(logical_raw).min(max_log);
        self.recenter_page(logical, clamped_vis);
        logical
    }

    /// Maps a logical scroll offset to a host visual scroll offset, re-centering the active
    /// 1:1 page when needed so subsequent local scrolls remain lossless.
    pub fn logical_to_visual(&mut self, logical_scroll: Px16Sum) -> Px16Sum {
        if !self.is_compressed() {
            return logical_scroll.min(self.max_logical_scroll());
        }
        let max_vis = self.max_visual_scroll();
        let max_log = self.max_logical_scroll();
        let clamped_log = logical_scroll.min(max_log);

        if clamped_log == Px16Sum::ZERO {
            self.page_logical_origin = Px16Sum::ZERO;
            self.page_visual_origin = Px16Sum::ZERO;
            return Px16Sum::ZERO;
        }
        if clamped_log == max_log {
            self.recenter_page(max_log, max_vis);
            return max_vis;
        }

        let effective_span = self.effective_page_span(max_vis);
        let page_log_end = self.page_logical_origin.saturating_add(effective_span);
        if clamped_log >= self.page_logical_origin && clamped_log <= page_log_end {
            let local = clamped_log.saturating_sub(self.page_logical_origin);
            let visual = self.page_visual_origin.saturating_add(local);
            if visual <= max_vis {
                return visual;
            }
        }

        let visual_raw = if max_log.raw() == 0 {
            0
        } else {
            ((u128::from(clamped_log.raw()) * u128::from(max_vis.raw()))
                / u128::from(max_log.raw())) as u64
        };
        let visual = Px16Sum(visual_raw).min(max_vis);
        self.recenter_page(clamped_log, visual);
        visual
    }

    /// Maps an item's logical offset inside the active page to its host visual coordinate.
    #[inline]
    pub const fn item_logical_to_visual(&self, item_logical: Px16Sum) -> Px16Sum {
        if !self.is_compressed() {
            return item_logical;
        }
        let delta = item_logical.signed_diff(self.page_logical_origin);
        self.page_visual_origin.apply_signed_delta(delta)
    }

    fn effective_page_span(&self, max_vis: Px16Sum) -> Px16Sum {
        let quarter = Px16Sum(max_vis.raw() / 4).max(Px16Sum::from_px16(self.viewport_main_px16));
        self.page_span_px16.min(quarter).max(Px16Sum::from_px_u64(1))
    }

    fn recenter_page(&mut self, logical: Px16Sum, visual: Px16Sum) {
        let half = Px16Sum(self.effective_page_span(self.max_visual_scroll()).raw() / 2);
        let shift = half.min(logical).min(visual);
        self.page_logical_origin = logical.saturating_sub(shift);
        self.page_visual_origin = visual.saturating_sub(shift);
    }
}
