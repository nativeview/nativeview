//! Pure deterministic layout geometry solver and constraints for [`super::NavigationSplitView`].

use nativeview_interop::traits::SafeAreaEdges;

use crate::view_ui::insets::side;

/// Default viewport width threshold below which [`super::NavigationSplitView`] collapses to a
/// compact single-column phone navigation stack.
pub const DEFAULT_SPLIT_COMPACT_BREAKPOINT_PX: f32 = 700.0;
/// Default viewport width threshold at or above which [`super::NavigationSplitView`] displays up
/// to 3 side-by-side columns (`sidebar` + `content` + `detail`).
pub const DEFAULT_SPLIT_EXPANDED_BREAKPOINT_PX: f32 = 1080.0;

/// Column visibility policy for [`super::NavigationSplitView`] (SwiftUI
/// `NavigationSplitViewVisibility`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum SplitColumnVisibility {
    /// Show all configured columns (3-column: sidebar + content + detail; 2-column: sidebar + detail).
    #[default]
    All,
    /// Show at most two primary columns (3-column: content + detail; 2-column: sidebar + detail).
    DoubleColumn,
    /// Collapse leading columns so detail fills the full primary area.
    DetailOnly,
}

/// Width allocation emphasis for [`super::NavigationSplitView`] (SwiftUI `NavigationSplitViewStyle`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum SplitLayoutStyle {
    /// Balances available horizontal width across sidebar, content, and detail columns.
    #[default]
    Balanced,
    /// Prioritizes the detail column width, tightening leading columns when viewport space is scarce.
    ProminentDetail,
}

/// Responsive size class derived from the measured viewport width.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SplitSizeClass {
    /// Phone / narrow split-view: single-column drill-down stack + modal inspector overlay.
    Compact,
    /// Tablet / medium window: 2-column layout with slide-over leading sidebar overlay.
    Regular,
    /// Desktop / wide tablet: full 3-column layout with optional docked trailing inspector.
    Expanded,
}

/// Logical column identifier inside [`super::NavigationSplitView`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SplitColumn {
    /// Leading navigation sidebar.
    Sidebar,
    /// Middle content/list column (present in 3-column split views).
    Content,
    /// Primary detail workspace column.
    Detail,
    /// Optional trailing inspector panel.
    Inspector,
}

/// Responsive viewport width breakpoints for [`super::NavigationSplitView`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SplitBreakpoints {
    /// Below this width (dp), layout uses [`SplitSizeClass::Compact`].
    pub compact_max: f32,
    /// At or above this width (dp), layout uses [`SplitSizeClass::Expanded`].
    pub expanded_min: f32,
}

impl Default for SplitBreakpoints {
    #[inline]
    fn default() -> Self {
        Self {
            compact_max: DEFAULT_SPLIT_COMPACT_BREAKPOINT_PX,
            expanded_min: DEFAULT_SPLIT_EXPANDED_BREAKPOINT_PX,
        }
    }
}

impl SplitBreakpoints {
    /// Creates sanitized breakpoints ensuring `compact_max <= expanded_min`.
    #[inline]
    pub fn new(compact_max: f32, expanded_min: f32) -> Self {
        let c = sanitize_pos(compact_max, DEFAULT_SPLIT_COMPACT_BREAKPOINT_PX);
        let e = sanitize_pos(expanded_min, DEFAULT_SPLIT_EXPANDED_BREAKPOINT_PX).max(c);
        Self {
            compact_max: c,
            expanded_min: e,
        }
    }

    /// Classifies `viewport_width` into [`SplitSizeClass`].
    #[inline]
    pub fn classify(self, viewport_width: f32) -> SplitSizeClass {
        if !viewport_width.is_finite() || viewport_width < self.compact_max {
            SplitSizeClass::Compact
        } else if viewport_width < self.expanded_min {
            SplitSizeClass::Regular
        } else {
            SplitSizeClass::Expanded
        }
    }
}

/// Min / ideal / max width constraints for each column of [`super::NavigationSplitView`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SplitColumnWidths {
    /// Minimum sidebar width (dp).
    pub sidebar_min: f32,
    /// Ideal/initial sidebar width (dp).
    pub sidebar_ideal: f32,
    /// Maximum sidebar width (dp).
    pub sidebar_max: f32,
    /// Minimum middle content column width (dp).
    pub content_min: f32,
    /// Ideal/initial middle content column width (dp).
    pub content_ideal: f32,
    /// Maximum middle content column width (dp).
    pub content_max: f32,
    /// Minimum trailing inspector width (dp).
    pub inspector_min: f32,
    /// Ideal/initial trailing inspector width (dp).
    pub inspector_ideal: f32,
    /// Maximum trailing inspector width (dp).
    pub inspector_max: f32,
    /// Minimum protected width for the detail column (dp).
    pub detail_min: f32,
}

impl Default for SplitColumnWidths {
    #[inline]
    fn default() -> Self {
        Self {
            sidebar_min: 200.0,
            sidebar_ideal: 260.0,
            sidebar_max: 360.0,
            content_min: 240.0,
            content_ideal: 320.0,
            content_max: 480.0,
            inspector_min: 220.0,
            inspector_ideal: 280.0,
            inspector_max: 420.0,
            detail_min: 320.0,
        }
    }
}

impl SplitColumnWidths {
    /// Clamps a candidate sidebar width to `[sidebar_min, sidebar_max]`.
    #[inline]
    pub fn clamp_sidebar(self, w: f32) -> f32 {
        clamp_range(w, self.sidebar_min, self.sidebar_max, self.sidebar_ideal)
    }

    /// Clamps a candidate content width to `[content_min, content_max]`.
    #[inline]
    pub fn clamp_content(self, w: f32) -> f32 {
        clamp_range(w, self.content_min, self.content_max, self.content_ideal)
    }

    /// Clamps a candidate inspector width to `[inspector_min, inspector_max]`.
    #[inline]
    pub fn clamp_inspector(self, w: f32) -> f32 {
        clamp_range(w, self.inspector_min, self.inspector_max, self.inspector_ideal)
    }
}

/// Deterministic computed layout geometry for one frame of [`super::NavigationSplitView`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SplitLayoutGeometry {
    /// Classified responsive size class.
    pub size_class: SplitSizeClass,
    /// Docked sidebar width (`0.0` when hidden or shown as slide-over overlay).
    pub sidebar_width: f32,
    /// Whether the sidebar is shown as a slide-over drawer overlay (tablet `Regular` mode).
    pub sidebar_is_overlay: bool,
    /// Overlay width used when `sidebar_is_overlay` is `true`.
    pub sidebar_overlay_width: f32,
    /// Docked content column width (`0.0` when absent or hidden).
    pub content_width: f32,
    /// Detail column width (`>= 0.0`).
    pub detail_width: f32,
    /// Docked trailing inspector width (`0.0` when closed or overlaid).
    pub inspector_width: f32,
    /// Whether the trailing inspector is rendered as a trailing slide-over overlay.
    pub inspector_is_overlay: bool,
    /// Overlay width used when `inspector_is_overlay` is `true`.
    pub inspector_overlay_width: f32,
    /// Active single column when `size_class == SplitSizeClass::Compact`.
    pub compact_column: SplitColumn,
    /// Whether RTL column ordering applies.
    pub rtl: bool,
}

impl SplitLayoutGeometry {
    /// The edges of the window that a column does not reach, because others stand there.
    pub(super) fn taken(&self, column: SplitColumn) -> SafeAreaEdges {
        let all = self.sidebar_width + self.content_width + self.detail_width + self.inspector_width;
        let (before, after) = match column {
            SplitColumn::Sidebar => (false, self.sidebar_width.max(self.sidebar_overlay_width) < all),
            SplitColumn::Content => (self.sidebar_width > 0.0, self.detail_width > 0.0),
            SplitColumn::Detail => (self.sidebar_width + self.content_width > 0.0, self.inspector_width > 0.0),
            SplitColumn::Inspector => (self.inspector_width.max(self.inspector_overlay_width) < all, false),
        };
        let edge = |is_taken: bool, is_left: bool| if is_taken { side(is_left) } else { SafeAreaEdges::NONE };
        edge(before, !self.rtl) | edge(after, self.rtl)
    }
}

/// Pure, deterministic layout solver computing clamped column widths and overlay flags for any
/// viewport width, column count, visibility, layout style, inspector state, and RTL polarity.
#[allow(clippy::too_many_arguments)]
pub fn compute_split_geometry(
    viewport_width: f32,
    has_content: bool,
    has_inspector: bool,
    visibility: SplitColumnVisibility,
    style: SplitLayoutStyle,
    widths: SplitColumnWidths,
    breakpoints: SplitBreakpoints,
    sidebar_desired: f32,
    content_desired: f32,
    inspector_open: bool,
    inspector_desired: f32,
    sidebar_overlay_open: bool,
    compact_column: SplitColumn,
    rtl: bool,
) -> SplitLayoutGeometry {
    let vw = if viewport_width.is_finite() && viewport_width > 0.0 {
        viewport_width
    } else {
        1280.0
    };
    let size_class = breakpoints.classify(vw);
    let sb_clamped = widths.clamp_sidebar(sidebar_desired);
    let ct_clamped = widths.clamp_content(content_desired);
    let in_clamped = widths.clamp_inspector(inspector_desired);
    let detail_min = sanitize_pos(widths.detail_min, 240.0).min(vw);
    let show_inspector = has_inspector && inspector_open;

    match size_class {
        SplitSizeClass::Compact => {
            let active = match compact_column {
                SplitColumn::Content if !has_content => SplitColumn::Detail,
                SplitColumn::Inspector => SplitColumn::Detail,
                other => other,
            };
            SplitLayoutGeometry {
                size_class,
                sidebar_width: if active == SplitColumn::Sidebar { vw } else { 0.0 },
                sidebar_is_overlay: false,
                sidebar_overlay_width: 0.0,
                content_width: if active == SplitColumn::Content { vw } else { 0.0 },
                detail_width: if active == SplitColumn::Detail { vw } else { 0.0 },
                inspector_width: 0.0,
                inspector_is_overlay: show_inspector,
                inspector_overlay_width: if show_inspector { in_clamped.min(vw) } else { 0.0 },
                compact_column: active,
                rtl,
            }
        }
        SplitSizeClass::Regular => {
            let mut sb_w = 0.0;
            let mut ct_w = 0.0;
            let mut sb_overlay = false;
            let mut sb_overlay_w = 0.0;

            match visibility {
                SplitColumnVisibility::DetailOnly => {
                    if sidebar_overlay_open {
                        sb_overlay = true;
                        sb_overlay_w = sb_clamped.min(vw * 0.85);
                    }
                }
                SplitColumnVisibility::DoubleColumn | SplitColumnVisibility::All => {
                    let scale = if style == SplitLayoutStyle::ProminentDetail { 0.85 } else { 1.0 };
                    let max_lead = (vw - detail_min).max(0.0);
                    if has_content {
                        ct_w = (ct_clamped * scale).min(max_lead);
                        if sidebar_overlay_open {
                            sb_overlay = true;
                            sb_overlay_w = sb_clamped.min(vw * 0.85);
                        }
                    } else {
                        sb_w = (sb_clamped * scale).min(max_lead);
                    }
                }
            }

            let detail_w = (vw - sb_w - ct_w).max(0.0);
            SplitLayoutGeometry {
                size_class,
                sidebar_width: sb_w,
                sidebar_is_overlay: sb_overlay,
                sidebar_overlay_width: sb_overlay_w,
                content_width: ct_w,
                detail_width: detail_w,
                inspector_width: 0.0,
                inspector_is_overlay: show_inspector,
                inspector_overlay_width: if show_inspector { in_clamped.min(vw * 0.85) } else { 0.0 },
                compact_column: SplitColumn::Detail,
                rtl,
            }
        }
        SplitSizeClass::Expanded => {
            let lead_scale = if style == SplitLayoutStyle::ProminentDetail { 0.85 } else { 1.0 };
            let want_sb = matches!(visibility, SplitColumnVisibility::All)
                || (!has_content && visibility == SplitColumnVisibility::DoubleColumn);
            let want_ct = has_content
                && matches!(
                    visibility,
                    SplitColumnVisibility::All | SplitColumnVisibility::DoubleColumn
                );

            let mut sb_w = if want_sb { sb_clamped * lead_scale } else { 0.0 };
            let mut ct_w = if want_ct { ct_clamped * lead_scale } else { 0.0 };
            let mut in_w = if show_inspector { in_clamped } else { 0.0 };
            let mut in_overlay = false;
            let mut in_overlay_w = 0.0;

            let budget = (vw - detail_min).max(0.0);
            if sb_w + ct_w + in_w > budget {
                if show_inspector && sb_w + ct_w <= budget {
                    let rem = (budget - sb_w - ct_w).max(0.0);
                    if rem >= widths.inspector_min {
                        in_w = rem;
                    } else {
                        in_w = 0.0;
                        in_overlay = true;
                        in_overlay_w = in_clamped.min(vw * 0.5);
                    }
                } else {
                    let total = sb_w + ct_w + in_w;
                    if total > 0.0 {
                        let ratio = budget / total;
                        sb_w *= ratio;
                        ct_w *= ratio;
                        in_w *= ratio;
                    }
                }
            }
            let detail_w = (vw - sb_w - ct_w - in_w).max(0.0);

            SplitLayoutGeometry {
                size_class,
                sidebar_width: sb_w,
                sidebar_is_overlay: false,
                sidebar_overlay_width: 0.0,
                content_width: ct_w,
                detail_width: detail_w,
                inspector_width: in_w,
                inspector_is_overlay: in_overlay,
                inspector_overlay_width: in_overlay_w,
                compact_column: SplitColumn::Detail,
                rtl,
            }
        }
    }
}

#[inline]
pub(super) fn sanitize_pos(v: f32, fallback: f32) -> f32 {
    if v.is_finite() && v > 0.0 { v } else { fallback }
}

#[inline]
fn clamp_range(v: f32, min: f32, max: f32, fallback: f32) -> f32 {
    let lo = sanitize_pos(min, 120.0);
    let hi = sanitize_pos(max, lo).max(lo);
    let fb = sanitize_pos(fallback, lo);
    let val = if v.is_finite() { v } else { fb };
    val.clamp(lo, hi)
}
