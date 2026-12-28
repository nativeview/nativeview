//! Pure data types and zero-allocation geometry planner for [`super::use_scroll_into_view`].

use nativeview_abi::EdgeInsets;
pub use nativeview_abi::reveal::RevealAlign;
use nativeview_abi::reveal::{inset_scroll_padding, reveal_delta_aligned};
use nativeview_engine::LayoutRect;
use nativeview_store::NodeId;

/// Inline stack capacity for [`compute_scroll_into_view_plan`] batch callers.
pub const MAX_SCROLL_ANCESTORS: usize = 8;
/// Default smooth scroll-into-view ease duration in milliseconds (bypassed under `ReducedMotion`).
pub const DEFAULT_SCROLL_INTO_VIEW_DURATION_MS: f32 = 180.0;

const DELTA_EPS: f32 = 1e-3;

/// Animation behavior for [`ScrollIntoViewOptions`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ScrollIntoViewBehavior {
    /// Smoothly ease toward the target unless `ReducedMotion` or headless mode forces instant snap.
    #[default]
    Auto = 0,
    /// Jump immediately to the target scroll offset without easing.
    Instant = 1,
}

/// Configuration for [`compute_scroll_into_view_plan`] and [`super::use_scroll_into_view`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollIntoViewOptions {
    /// Vertical (block-axis) alignment within each enclosing scroll viewport.
    pub block: RevealAlign,
    /// Horizontal (inline-axis) alignment within each enclosing scroll viewport.
    pub inline: RevealAlign,
    /// Easing vs instant scroll-snap behavior.
    pub behavior: ScrollIntoViewBehavior,
    /// Extra inset margin around the target box inside the scroll viewport.
    pub padding: EdgeInsets,
    /// When `true`, reveals across every enclosing scroll ancestor; when `false`, stops at the innermost.
    pub nested: bool,
    /// Smooth-scroll ease duration in milliseconds when [`Self::behavior`] is [`ScrollIntoViewBehavior::Auto`].
    pub duration_ms: f32,
}

impl Default for ScrollIntoViewOptions {
    #[inline]
    fn default() -> Self {
        Self::nearest()
    }
}

impl ScrollIntoViewOptions {
    /// Creates default nearest-edge nested options with [`DEFAULT_SCROLL_INTO_VIEW_DURATION_MS`].
    #[inline]
    pub const fn nearest() -> Self {
        Self {
            block: RevealAlign::Nearest,
            inline: RevealAlign::Nearest,
            behavior: ScrollIntoViewBehavior::Auto,
            padding: EdgeInsets::all(0.0),
            nested: true,
            duration_ms: DEFAULT_SCROLL_INTO_VIEW_DURATION_MS,
        }
    }

    /// Sets vertical (block-axis) reveal alignment.
    #[inline]
    pub const fn block(mut self, align: RevealAlign) -> Self {
        self.block = align;
        self
    }

    /// Sets horizontal (inline-axis) reveal alignment.
    #[inline]
    pub const fn inline(mut self, align: RevealAlign) -> Self {
        self.inline = align;
        self
    }

    /// Sets animation behavior (`Auto` vs `Instant`).
    #[inline]
    pub const fn behavior(mut self, b: ScrollIntoViewBehavior) -> Self {
        self.behavior = b;
        self
    }

    /// Sets uniform scroll reveal margin in logical pixels on all four sides.
    #[inline]
    pub const fn padding(mut self, px: f32) -> Self {
        self.padding = EdgeInsets::all(px);
        self
    }

    /// Sets asymmetric scroll reveal margins via [`EdgeInsets`].
    #[inline]
    pub const fn padding_insets(mut self, insets: EdgeInsets) -> Self {
        self.padding = insets;
        self
    }

    /// Controls whether outer scroll ancestors are scrolled in addition to the innermost container.
    #[inline]
    pub const fn nested(mut self, nested: bool) -> Self {
        self.nested = nested;
        self
    }

    /// Sets the smooth ease duration in milliseconds (non-finite or non-positive disables easing).
    #[inline]
    pub const fn duration_ms(mut self, ms: f32) -> Self {
        self.duration_ms = if ms.is_finite() && ms > 0.0 { ms } else { 0.0 };
        self
    }
}

/// Pure geometric snapshot of one enclosing scroll ancestor (`Copy`, zero heap).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollAncestorMetric {
    /// Scroll container node identifier.
    pub node: NodeId,
    /// Layout rectangle of the scroll container's visible viewport.
    pub viewport: LayoutRect,
    /// Current `(x, y)` scroll offset in logical pixels.
    pub scroll_offset: (f32, f32),
    /// Maximum scrollable `(x, y)` offset in logical pixels.
    pub max_offset: (f32, f32),
    /// Enabled scroll axes `(horizontal, vertical)`.
    pub allow_axes: (bool, bool),
    /// Container `scroll-padding` insets applied inside [`Self::viewport`].
    pub scroll_padding: EdgeInsets,
    /// Whether the scroll container's inline direction is right-to-left.
    pub is_rtl: bool,
    /// Leading virtual-list spacer height in logical pixels (`0.0` for non-virtual containers).
    pub virtual_top_spacer: f32,
}

impl Default for ScrollAncestorMetric {
    fn default() -> Self {
        Self {
            node: NodeId::NULL,
            viewport: LayoutRect::default(),
            scroll_offset: (0.0, 0.0),
            max_offset: (0.0, 0.0),
            allow_axes: (false, false),
            scroll_padding: EdgeInsets::all(0.0),
            is_rtl: false,
            virtual_top_spacer: 0.0,
        }
    }
}

/// Planned scroll offset update for one enclosing scroll ancestor (`Copy`, zero heap).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ScrollIntoViewStep {
    /// Scroll container node identifier.
    pub node: NodeId,
    /// Starting horizontal scroll offset in logical pixels.
    pub from_x: f32,
    /// Starting vertical scroll offset in logical pixels.
    pub from_y: f32,
    /// Target clamped horizontal scroll offset in logical pixels.
    pub target_x: f32,
    /// Target clamped vertical scroll offset in logical pixels.
    pub target_y: f32,
    /// `true` when the target offset differs from the starting offset beyond epsilon.
    pub changed: bool,
}

#[inline]
pub(super) fn compute_single_step(
    cur: &mut (f32, f32, f32, f32),
    anc: &ScrollAncestorMetric,
    options: ScrollIntoViewOptions,
) -> Option<ScrollIntoViewStep> {
    let v = anc.viewport;
    if !(v.x.is_finite() && v.y.is_finite() && v.width > 0.0 && v.height > 0.0) {
        return None;
    }
    let spacer = if anc.virtual_top_spacer.is_finite() && anc.virtual_top_spacer > 0.0 {
        anc.virtual_top_spacer
    } else {
        0.0
    };
    let sx = if anc.scroll_offset.0.is_finite() {
        anc.scroll_offset.0
    } else {
        0.0
    };
    let sy = if anc.scroll_offset.1.is_finite() {
        anc.scroll_offset.1
    } else {
        0.0
    };
    let shift_y = if spacer > 0.0 {
        (sy - spacer).max(0.0)
    } else {
        sy
    };

    let (vx0, vx1) = inset_scroll_padding(
        v.x,
        v.x + v.width,
        anc.scroll_padding.left.max(0.0) + options.padding.left.max(0.0),
        anc.scroll_padding.right.max(0.0) + options.padding.right.max(0.0),
    );
    let (vy0, vy1) = inset_scroll_padding(
        v.y,
        v.y + v.height,
        anc.scroll_padding.top.max(0.0) + options.padding.top.max(0.0),
        anc.scroll_padding.bottom.max(0.0) + options.padding.bottom.max(0.0),
    );
    let dx = if anc.allow_axes.0 {
        reveal_delta_aligned(cur.0 - sx, cur.2 - sx, vx0, vx1, options.inline, anc.is_rtl)
    } else {
        0.0
    };
    let dy = if anc.allow_axes.1 {
        reveal_delta_aligned(
            cur.1 - shift_y,
            cur.3 - shift_y,
            vy0,
            vy1,
            options.block,
            false,
        )
    } else {
        0.0
    };

    let max_x = if anc.max_offset.0.is_finite() {
        anc.max_offset.0.max(0.0)
    } else {
        0.0
    };
    let max_y = if anc.max_offset.1.is_finite() {
        anc.max_offset.1.max(0.0)
    } else {
        0.0
    };
    let (lo_x, hi_x) = if anc.is_rtl {
        (-max_x, 0.0)
    } else {
        (0.0, max_x)
    };

    let target_x = if anc.allow_axes.0 && dx.abs() > DELTA_EPS {
        (sx + dx).clamp(lo_x, hi_x)
    } else {
        sx.clamp(lo_x, hi_x)
    };
    let target_y = if anc.allow_axes.1 && dy.abs() > DELTA_EPS {
        let raw = if dy > DELTA_EPS && spacer > 0.0 {
            spacer + shift_y + dy
        } else {
            sy + dy
        };
        raw.clamp(0.0, max_y)
    } else {
        sy.clamp(0.0, max_y)
    };

    let changed = (target_x - sx).abs() > DELTA_EPS || (target_y - sy).abs() > DELTA_EPS;
    let new_shift_y = if spacer > 0.0 {
        (target_y - spacer).max(0.0)
    } else {
        target_y
    };
    cur.0 -= target_x;
    cur.2 -= target_x;
    cur.1 -= new_shift_y;
    cur.3 -= new_shift_y;
    Some(ScrollIntoViewStep {
        node: anc.node,
        from_x: sx,
        from_y: sy,
        target_x,
        target_y,
        changed,
    })
}

/// Computes exact clamped scroll targets for `ancestors` (innermost first), writing changed steps
/// into `out` with zero heap allocations. Returns the number of steps written.
pub fn compute_scroll_into_view_plan(
    target_rect: LayoutRect,
    ancestors: &[ScrollAncestorMetric],
    options: ScrollIntoViewOptions,
    out: &mut [ScrollIntoViewStep],
) -> usize {
    if out.is_empty()
        || !target_rect.x.is_finite()
        || !target_rect.y.is_finite()
        || !target_rect.width.is_finite()
        || !target_rect.height.is_finite()
    {
        return 0;
    }
    let mut cur = (
        target_rect.x,
        target_rect.y,
        target_rect.x + target_rect.width.max(0.0),
        target_rect.y + target_rect.height.max(0.0),
    );
    let mut written = 0usize;
    for anc in ancestors {
        if written >= out.len() {
            break;
        }
        if let Some(step) = compute_single_step(&mut cur, anc, options)
            && step.changed
        {
            out[written] = step;
            written += 1;
        }
        if !options.nested {
            break;
        }
    }
    written
}
