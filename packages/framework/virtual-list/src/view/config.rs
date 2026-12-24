//! Configuration struct [`VirtualListControllerConfig`] for [`super::VirtualListController`].

use crate::anchor::{AnchorConfig, WebAnchorLockConfig};
use crate::layout::{Axis, InlineDirection, PositioningMode};
use crate::scroll_helpers::{
    DEFAULT_PAGE_SPAN_PX, DEFAULT_WEB_MAX_SAFE_SCROLL_PX, EdgeLatchConfig, OverscanConfig,
    PrefetchConfig, ViewabilityConfig,
};
use crate::sticky::StickyMode;
use crate::view::rendering::{RowContent, ScrollEdge};

/// Configuration passed to [`super::VirtualListController::new`] or
/// [`super::VirtualListController::with_layout`].
#[derive(Clone, Copy, Debug)]
pub struct VirtualListControllerConfig {
    /// Initial number of logical items.
    pub item_count: usize,
    /// Initial estimated main-axis extent per item in logical pixels (default `48.0`).
    pub item_size_estimate: f32,
    /// Optional fixed main-axis size for every item; skips per-item `.on_resize` feedback.
    pub fixed_item_size: Option<f32>,
    /// Primary scroll axis (`Vertical` or `Horizontal`).
    pub axis: Axis,
    /// Inline layout direction (`Ltr` or `Rtl`).
    pub direction: InlineDirection,
    /// Placement strategy (`FlowSpacers` default or `PositionedCanvas`).
    pub positioning: PositioningMode,
    /// Inter-item main-axis spacing in logical pixels.
    pub gap: f32,
    /// Leading content padding before item `0` in logical pixels.
    pub padding_start: f32,
    /// Trailing content padding after the last item in logical pixels.
    pub padding_end: f32,
    /// Scroll anchoring, MVCP, Web anchor lock, initial anchor, and stick-to-end configuration.
    pub anchor: AnchorConfig,
    /// Velocity-adaptive directional overscan configuration.
    pub overscan: OverscanConfig,
    /// Velocity-biased lazy-loading prefetch range configuration.
    pub prefetch: PrefetchConfig,
    /// Hysteresis-latched start/end infinite-scroll configuration.
    pub edge_latch: EdgeLatchConfig,
    /// Viewability percentage and dwell-time configuration.
    pub viewability: ViewabilityConfig,
    /// Sticky header mode (`Push` or `Stack { max_depth }`).
    pub sticky_mode: StickyMode,
    /// What a row shows until its content is mounted (see [`RowContent`] for the platform default).
    pub row_content: RowContent,
    /// What happens when the browser scrolls past the placed rows.
    pub scroll_edge: ScrollEdge,
    /// Enables page-based coordinate compression for lists exceeding `web_max_safe_scroll_px`.
    /// Defaults to `PlatformKind::runtime().is_web()`.
    pub enable_web_coord_compression: bool,
    /// Maximum visual scroll extent before coordinate compression engages (default `8_000_000 px`).
    pub web_max_safe_scroll_px: u64,
    /// Local 1:1 lossless page span when coordinate compression is active (default `1_000_000 px`).
    pub web_page_span_px: u64,
    /// Maximum items recomputed per frame during incremental masonry dirty flushes (`0` = unbounded,
    /// default `2048`).
    pub recompute_chunk_size: usize,
}

impl Default for VirtualListControllerConfig {
    fn default() -> Self {
        let is_web = nativeview_style::PlatformKind::runtime().is_web();
        let mut anchor = AnchorConfig::default();
        if is_web {
            anchor.web_lock = WebAnchorLockConfig::web_default();
        }
        Self {
            item_count: 0,
            item_size_estimate: 48.0,
            fixed_item_size: None,
            axis: Axis::Vertical,
            direction: InlineDirection::Ltr,
            positioning: PositioningMode::FlowSpacers,
            gap: 0.0,
            padding_start: 0.0,
            padding_end: 0.0,
            anchor,
            overscan: OverscanConfig::default(),
            prefetch: PrefetchConfig::default(),
            edge_latch: EdgeLatchConfig::default(),
            viewability: ViewabilityConfig::default(),
            sticky_mode: StickyMode::Push,
            row_content: RowContent::default(),
            scroll_edge: ScrollEdge::default(),
            enable_web_coord_compression: is_web,
            web_max_safe_scroll_px: DEFAULT_WEB_MAX_SAFE_SCROLL_PX,
            web_page_span_px: DEFAULT_PAGE_SPAN_PX,
            recompute_chunk_size: 2048,
        }
    }
}

#[cfg(test)]
mod runtime_platform_config_tests {
    use super::*;
    use nativeview_style::{scoped_runtime_platform_kind, PlatformKind};

    #[test]
    fn default_config_follows_runtime_platform_kind_is_web() {
        {
            let _guard = scoped_runtime_platform_kind(PlatformKind::Web);
            let web_cfg = VirtualListControllerConfig::default();
            assert!(web_cfg.enable_web_coord_compression);
            assert_eq!(web_cfg.anchor.web_lock, WebAnchorLockConfig::web_default());
        }
        {
            let _guard = scoped_runtime_platform_kind(PlatformKind::Ios);
            let ios_cfg = VirtualListControllerConfig::default();
            assert!(!ios_cfg.enable_web_coord_compression);
            assert_eq!(ios_cfg.anchor.web_lock, WebAnchorLockConfig::default());
        }
    }
}
