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
    page_span_active: Px16Sum,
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
            page_span_active: Px16Sum::ZERO,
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
            page_span_active: Px16Sum::ZERO,
        }
    }

    /// Updates total logical extent and viewport size.
    pub fn update_metrics(&mut self, total_extent_px16: Px16Sum, viewport_main_px16: Px16) {
        let was_compressed = self.is_compressed();
        self.total_extent_px16 = total_extent_px16;
        self.viewport_main_px16 = viewport_main_px16;
        if !self.is_compressed() {
            self.page_logical_origin = Px16Sum::ZERO;
            self.page_visual_origin = Px16Sum::ZERO;
            self.page_span_active = Px16Sum::ZERO;
            return;
        }
        let max_vis = self.max_visual_scroll();
        let max_log = self.max_logical_scroll();
        let target_span = self.effective_page_span(max_vis).min(max_log);
        if !was_compressed
            || self.page_logical_origin > max_log
            || self.page_visual_origin > max_vis
        {
            self.page_logical_origin = Px16Sum::ZERO;
            self.page_visual_origin = Px16Sum::ZERO;
            self.page_span_active = target_span;
        } else {
            let max_rem = max_log
                .saturating_sub(self.page_logical_origin)
                .min(max_vis.saturating_sub(self.page_visual_origin));
            self.page_span_active = if self.page_span_active.raw() == 0 {
                target_span.min(max_rem)
            } else {
                self.page_span_active.min(target_span).min(max_rem)
            };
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
    /// Inside the active local page (`[page_visual_origin, page_visual_origin + page_span_active]`),
    /// the mapping is strictly 1:1 lossless. Outside the active page, piecewise-linear scaling
    /// maps `[0, page_visual_origin]` <-> `[0, page_logical_origin]` and
    /// `[page_vis_end, max_visual]` <-> `[page_log_end, max_logical]` continuously and
    /// monotonically before recentering the local 1:1 page around `(logical, clamped_vis)`.
    pub fn visual_to_logical(&mut self, visual_scroll: Px16Sum) -> Px16Sum {
        if !self.is_compressed() {
            return visual_scroll.min(self.max_logical_scroll());
        }
        let max_vis = self.max_visual_scroll();
        let max_log = self.max_logical_scroll();
        let clamped_vis = visual_scroll.min(max_vis);

        if clamped_vis == Px16Sum::ZERO {
            self.recenter_page(Px16Sum::ZERO, Px16Sum::ZERO);
            return Px16Sum::ZERO;
        }
        if clamped_vis == max_vis {
            self.recenter_page(max_log, max_vis);
            return max_log;
        }

        let v0 = self.page_visual_origin;
        let l0 = self.page_logical_origin;
        let span = self.page_span_active;
        let v1 = v0.saturating_add(span);
        let l1 = l0.saturating_add(span);

        if clamped_vis >= v0 && clamped_vis <= v1 {
            let local = clamped_vis.saturating_sub(v0);
            return l0.saturating_add(local).min(max_log);
        }

        let logical = if clamped_vis < v0 {
            Px16Sum(scale_u64(clamped_vis.raw(), v0.raw(), l0.raw()))
        } else {
            let dv = clamped_vis.saturating_sub(v1).raw();
            let vis_rem = max_vis.saturating_sub(v1).raw();
            let log_rem = max_log.saturating_sub(l1).raw();
            l1.saturating_add(Px16Sum(scale_u64(dv, vis_rem, log_rem)))
        }
        .min(max_log);

        self.recenter_page(logical, clamped_vis);
        logical
    }

    /// Maps a logical scroll offset to a host visual scroll offset, keeping the mapping strictly
    /// monotonic and continuous across page boundaries and recentering the active 1:1 page when
    /// crossing outside it.
    pub fn logical_to_visual(&mut self, logical_scroll: Px16Sum) -> Px16Sum {
        if !self.is_compressed() {
            return logical_scroll.min(self.max_logical_scroll());
        }
        let max_vis = self.max_visual_scroll();
        let max_log = self.max_logical_scroll();
        let clamped_log = logical_scroll.min(max_log);

        if clamped_log == Px16Sum::ZERO {
            self.recenter_page(Px16Sum::ZERO, Px16Sum::ZERO);
            return Px16Sum::ZERO;
        }
        if clamped_log == max_log {
            self.recenter_page(max_log, max_vis);
            return max_vis;
        }

        let v0 = self.page_visual_origin;
        let l0 = self.page_logical_origin;
        let span = self.page_span_active;
        let l1 = l0.saturating_add(span);

        if clamped_log >= l0 && clamped_log <= l1 {
            let local = clamped_log.saturating_sub(l0);
            return v0.saturating_add(local).min(max_vis);
        }

        let visual = if max_vis.raw() <= 1 {
            Px16Sum::ZERO
        } else {
            let prop = scale_u64(clamped_log.raw(), max_log.raw(), max_vis.raw());
            Px16Sum(prop.clamp(1, max_vis.raw() - 1))
        };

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

    /// Read-only mapping of a visual position in `[0..=visual_extent]` into logical space
    /// without recentering the active 1:1 page (used by speculative `ScrollEvent::Prepare`).
    pub fn visual_pos_to_logical_readonly(&self, visual_pos: Px16Sum) -> Px16Sum {
        if !self.is_compressed() {
            return visual_pos.min(self.total_extent_px16);
        }
        let vis_extent = self.visual_extent();
        if visual_pos >= vis_extent {
            return self.total_extent_px16;
        }
        let max_vis = self.max_visual_scroll();
        let max_log = self.max_logical_scroll();
        if visual_pos > max_vis {
            return max_log
                .saturating_add(visual_pos.saturating_sub(max_vis))
                .min(self.total_extent_px16);
        }
        if visual_pos == Px16Sum::ZERO {
            return Px16Sum::ZERO;
        }
        if visual_pos == max_vis {
            return max_log;
        }
        let v0 = self.page_visual_origin;
        let l0 = self.page_logical_origin;
        let span = self.page_span_active;
        let v1 = v0.saturating_add(span);
        let l1 = l0.saturating_add(span);
        if visual_pos >= v0 && visual_pos <= v1 {
            return l0
                .saturating_add(visual_pos.saturating_sub(v0))
                .min(max_log);
        }
        if visual_pos < v0 {
            Px16Sum(scale_u64(visual_pos.raw(), v0.raw(), l0.raw())).min(max_log)
        } else {
            let dv = visual_pos.saturating_sub(v1).raw();
            let vis_rem = max_vis.saturating_sub(v1).raw();
            let log_rem = max_log.saturating_sub(l1).raw();
            l1.saturating_add(Px16Sum(scale_u64(dv, vis_rem, log_rem)))
                .min(max_log)
        }
    }

    fn effective_page_span(&self, max_vis: Px16Sum) -> Px16Sum {
        if max_vis.raw() == 0 {
            return Px16Sum::ZERO;
        }
        let quarter = Px16Sum(max_vis.raw() / 4).max(Px16Sum::from_px16(self.viewport_main_px16));
        self.page_span_px16
            .min(quarter)
            .min(max_vis)
            .max(Px16Sum::from_px_u64(1).min(max_vis))
    }

    fn recenter_page(&mut self, logical: Px16Sum, visual: Px16Sum) {
        let max_vis = self.max_visual_scroll();
        let max_log = self.max_logical_scroll();
        let span = self.effective_page_span(max_vis).min(max_log);
        let half = Px16Sum(span.raw() / 2);
        // Keep interior pages strictly away from visual `0` and `max_vis` unless anchored at the
        // exact logical endpoint so `visual_to_logical(logical_to_visual(l)) == l` everywhere.
        let vis_back_cap = if logical == Px16Sum::ZERO {
            visual
        } else {
            visual.saturating_sub(Px16Sum(1))
        };
        let vis_fwd_cap = if logical == max_log {
            max_vis.saturating_sub(visual)
        } else {
            max_vis.saturating_sub(visual).saturating_sub(Px16Sum(1))
        };
        let max_back = logical.min(vis_back_cap);
        let max_fwd = max_log.saturating_sub(logical).min(vis_fwd_cap);
        let mut back = half.min(max_back);
        let fwd = span.saturating_sub(back).min(max_fwd);
        let leftover = span.saturating_sub(back.saturating_add(fwd));
        back = back.saturating_add(leftover).min(max_back);
        self.page_logical_origin = logical.saturating_sub(back);
        self.page_visual_origin = visual.saturating_sub(back);
        self.page_span_active = back.saturating_add(fwd);
    }
}

#[inline]
fn scale_u64(offset: u64, src_span: u64, dst_span: u64) -> u64 {
    if src_span == 0 || dst_span == 0 {
        0
    } else {
        ((u128::from(offset) * u128::from(dst_span)) / u128::from(src_span)) as u64
    }
}
