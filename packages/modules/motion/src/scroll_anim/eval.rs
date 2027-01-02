//! Shared zero-allocation scroll-driven animation channel evaluator and scroll-container geometry
//! helpers used by both `DeclarativeMotionTickHook` and the `compositor` `MotionDriver`.

use nativeview_abi::NvScrollContainer;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{Overflow, Scroll, Visual};
use nativeview_tables::transform::Transform2D;

use crate::spring::MotionPreference;

use super::{ScrollAnimationsView, ScrollDrivenProperty};

/// Live geometry of one scroll container used to evaluate scroll-driven timelines.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ScrollContainerGeometry {
    /// Current logical horizontal scroll offset (px).
    pub scroll_x: f32,
    /// Current logical vertical scroll offset (px).
    pub scroll_y: f32,
    /// Container layout rect X in surface coordinates (px).
    pub viewport_x: f32,
    /// Container layout rect Y in surface coordinates (px).
    pub viewport_y: f32,
    /// Visible scrollport width (px).
    pub viewport_width: f32,
    /// Visible scrollport height (px).
    pub viewport_height: f32,
    /// Total scrollable content width (px).
    pub content_width: f32,
    /// Total scrollable content height (px).
    pub content_height: f32,
    /// Optional virtualized top spacer offset (`Scroll::virtual_top_spacer`, `0.0` when absent).
    pub virtual_top_spacer: f32,
    /// Cascaded border width subtracted from border-box dimensions for `ViewTimeline` padding-box scrollport.
    pub border_width: f32,
    /// `true` when this scroll container uses RTL horizontal scroll coordinates (`[-max_x, 0.0]`).
    pub is_rtl: bool,
}

impl ScrollContainerGeometry {
    /// Builds [`ScrollContainerGeometry`] from a laid-out border-box `vp`, a cascaded
    /// [`NvScrollContainer`] descriptor, and live logical scroll offset `(scroll_x, scroll_y)`.
    #[inline]
    pub const fn from_abi(
        vp: ScrollSubjectGeometry,
        info: &NvScrollContainer,
        (scroll_x, scroll_y): (f32, f32),
    ) -> Self {
        Self {
            scroll_x,
            scroll_y,
            viewport_x: vp.x,
            viewport_y: vp.y,
            viewport_width: vp.width,
            viewport_height: vp.height,
            content_width: info.content_width,
            content_height: info.content_height,
            virtual_top_spacer: info.virtual_top_spacer,
            border_width: info.border_width,
            is_rtl: info.is_rtl(),
        }
    }
}

/// Laid-out subject box geometry in surface coordinates (unscrolled layout space).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ScrollSubjectGeometry {
    /// Subject box X in surface coordinates (px).
    pub x: f32,
    /// Subject box Y in surface coordinates (px).
    pub y: f32,
    /// Subject box width (px).
    pub width: f32,
    /// Subject box height (px).
    pub height: f32,
}

impl ScrollSubjectGeometry {
    /// Constructs a [`ScrollSubjectGeometry`] if all coordinates are finite, clamping dimensions
    /// to non-negative values.
    #[inline]
    #[must_use]
    pub fn from_finite_rect(x: f32, y: f32, width: f32, height: f32) -> Option<Self> {
        (x.is_finite() && y.is_finite() && width.is_finite() && height.is_finite()).then_some(
            Self {
                x,
                y,
                width: width.max(0.0),
                height: height.max(0.0),
            },
        )
    }
}

/// Evaluated compositor/visual channel overrides produced by [`evaluate_scroll_animation_channels`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ScrollDrivenValues {
    /// Active `Visual::opacity` override (`0.0..=1.0`).
    pub opacity: Option<f32>,
    /// Active `Visual::border_radius` override (`>= 0.0`).
    pub border_radius: Option<f32>,
    /// Active `Transform::translate_x` override (px).
    pub translate_x: Option<f32>,
    /// Active `Transform::translate_y` override (px).
    pub translate_y: Option<f32>,
    /// Active `Transform::scale_x` override.
    pub scale_x: Option<f32>,
    /// Active `Transform::scale_y` override.
    pub scale_y: Option<f32>,
    /// Active `Transform::rotate_deg` override (degrees).
    pub rotate_deg: Option<f32>,
}

impl ScrollDrivenValues {
    /// Overrides the channel of `property` with what `value` allows. A non-finite value changes nothing.
    #[inline]
    pub const fn set(&mut self, property: ScrollDrivenProperty, value: f32) {
        if !value.is_finite() {
            return;
        }
        match property {
            ScrollDrivenProperty::Opacity => self.opacity = Some(value.clamp(0.0, 1.0)),
            ScrollDrivenProperty::TranslateX => self.translate_x = Some(value),
            ScrollDrivenProperty::TranslateY => self.translate_y = Some(value),
            ScrollDrivenProperty::ScaleX => self.scale_x = Some(value),
            ScrollDrivenProperty::ScaleY => self.scale_y = Some(value),
            ScrollDrivenProperty::RotateDeg => self.rotate_deg = Some(value),
            ScrollDrivenProperty::BorderRadius => self.border_radius = Some(value.max(0.0)),
        }
    }

    /// Returns `true` when at least one visual or transform channel is overridden.
    #[inline]
    pub const fn has_any(&self) -> bool {
        self.has_visual() || self.has_transform()
    }

    /// Returns `true` when `opacity` or `border_radius` is overridden.
    #[inline]
    pub const fn has_visual(&self) -> bool {
        self.opacity.is_some() || self.border_radius.is_some()
    }

    /// Returns `true` when any 2D transform channel is overridden.
    #[inline]
    pub const fn has_transform(&self) -> bool {
        self.translate_x.is_some()
            || self.translate_y.is_some()
            || self.scale_x.is_some()
            || self.scale_y.is_some()
            || self.rotate_deg.is_some()
    }

    /// Returns `true` when compositor-only channels (`opacity` or any transform axis) differ from
    /// `other`.
    #[inline]
    pub fn compositor_differs(&self, other: &Self) -> bool {
        opt_f32_differs(self.opacity, other.opacity)
            || opt_f32_differs(self.translate_x, other.translate_x)
            || opt_f32_differs(self.translate_y, other.translate_y)
            || opt_f32_differs(self.scale_x, other.scale_x)
            || opt_f32_differs(self.scale_y, other.scale_y)
            || opt_f32_differs(self.rotate_deg, other.rotate_deg)
    }

    /// Returns `true` when paint-tier channels (`border_radius`) differ from `other`.
    #[inline]
    pub fn paint_differs(&self, other: &Self) -> bool {
        opt_f32_differs(self.border_radius, other.border_radius)
    }

    /// Composes all active scroll-driven transform channels onto `base`, preserving `base`'s
    /// origin and any un-animated axes.
    #[inline]
    pub fn apply_to_transform(&self, base: Transform2D) -> Transform2D {
        Transform2D {
            translate_x: self.translate_x.unwrap_or(base.translate_x),
            translate_y: self.translate_y.unwrap_or(base.translate_y),
            scale_x: self.scale_x.unwrap_or(base.scale_x),
            scale_y: self.scale_y.unwrap_or(base.scale_y),
            rotate_deg: self.rotate_deg.unwrap_or(base.rotate_deg),
            ..base
        }
    }
}

#[inline]
fn opt_f32_differs(a: Option<f32>, b: Option<f32>) -> bool {
    match (a, b) {
        (None, None) => false,
        (Some(x), Some(y)) => (x - y).abs() > 1e-4,
        _ => true,
    }
}

/// Evaluates all scroll-driven animation tracks in `specs` against optional per-axis scroll
/// containers (`vertical` for `horizontal == false`, `horizontal` for `horizontal == true`, `named`
/// for [`super::ScrollTimelineSource::Named`]) with zero heap allocations. Shared across `DeclarativeMotionTickHook` and the `compositor` `MotionDriver`.
pub fn evaluate_scroll_animation_channels_for_axes(
    specs: ScrollAnimationsView<'_>,
    vertical: Option<&ScrollContainerGeometry>,
    horizontal: Option<&ScrollContainerGeometry>,
    named: Option<&ScrollContainerGeometry>,
    subject: ScrollSubjectGeometry,
    pref: MotionPreference,
) -> ScrollDrivenValues {
    let mut out = ScrollDrivenValues::default();
    for spec in specs.iter() {
        if pref.is_reduced() && spec.reduced_motion_instant() {
            continue;
        }
        let timeline = spec.timeline();
        let zero = ScrollContainerGeometry::default();
        let Some(container) = (match timeline {
            super::ScrollTimelineSource::Named { .. } => Some(named.unwrap_or(&zero)),
            timeline if timeline.is_horizontal() => horizontal,
            _ => vertical,
        }) else {
            continue;
        };
        let progress = timeline.progress(container, subject);
        out.set(spec.property(), spec.evaluate_at(progress));
    }
    out
}

/// Evaluates all scroll-driven animation tracks in `specs` against a single `container` with zero
/// heap allocations.
#[inline]
pub fn evaluate_scroll_animation_channels(
    specs: ScrollAnimationsView<'_>,
    container: &ScrollContainerGeometry,
    subject: ScrollSubjectGeometry,
    pref: MotionPreference,
) -> ScrollDrivenValues {
    evaluate_scroll_animation_channels_for_axes(
        specs,
        Some(container),
        Some(container),
        Some(container),
        subject,
        pref,
    )
}

/// Returns `true` when `node` is a scroll container allowing scrolling along `horizontal`
/// (`true` = X axis, `false` = Y axis).
#[inline]
pub fn is_scroll_container_for_axis(store: &NodeStore, node: NodeId, horizontal: bool) -> bool {
    if let Some(scroll) = store.try_row::<Scroll>(node) {
        let (allow_x, allow_y) = scroll.axes().allow();
        return if horizontal { allow_x } else { allow_y };
    }
    if let Some(vis) = store.try_row::<Visual>(node) {
        let ov = if horizontal {
            vis.overflow_x()
        } else {
            vis.overflow_y()
        };
        return matches!(ov, Overflow::Auto | Overflow::Scroll);
    }
    false
}

/// Walks ancestors of `node` (nearest-first) to find the closest scroll container permitting
/// scrolling along `horizontal` (`false` = vertical, `true` = horizontal). Zero allocations.
pub fn find_nearest_scroll_container(
    store: &NodeStore,
    node: NodeId,
    horizontal: bool,
) -> Option<NodeId> {
    let mut cur = store.parent(node);
    for _ in 0..256 {
        let id = cur?;
        if is_scroll_container_for_axis(store, id, horizontal) {
            return Some(id);
        }
        cur = store.parent(id);
    }
    None
}

/// Computes `(content_width, content_height)` of `scroller` from laid-out box rects, flattening
/// `display: contents` and respecting `Scroll::virtual_total_{width,height}` with zero allocations.
pub fn compute_scroll_container_content_extent(
    store: &NodeStore,
    scroller: NodeId,
    scroller_rect: ScrollSubjectGeometry,
    rect_of: &impl Fn(NodeId) -> Option<ScrollSubjectGeometry>,
    is_display_none: &impl Fn(NodeId) -> bool,
    is_display_contents: &impl Fn(NodeId) -> bool,
) -> (f32, f32) {
    compute_scroll_container_content_extent_rtl(
        store,
        scroller,
        scroller_rect,
        rect_of,
        is_display_none,
        is_display_contents,
        false,
    )
}

/// [`compute_scroll_container_content_extent`] with RTL left-overflow support (`is_rtl = true`
/// measures children extending left of `scroller_rect.x`).
pub fn compute_scroll_container_content_extent_rtl(
    store: &NodeStore,
    scroller: NodeId,
    scroller_rect: ScrollSubjectGeometry,
    rect_of: &impl Fn(NodeId) -> Option<ScrollSubjectGeometry>,
    is_display_none: &impl Fn(NodeId) -> bool,
    is_display_contents: &impl Fn(NodeId) -> bool,
    is_rtl: bool,
) -> (f32, f32) {
    let mut min_x = 0.0f32;
    let mut max_w = scroller_rect.width.max(0.0);
    let mut max_h = scroller_rect.height.max(0.0);
    if let Some(scroll) = store.try_row::<Scroll>(scroller) {
        if let Some(vw) = scroll.virtual_total_width().filter(|v| v.is_finite()) {
            max_w = max_w.max(vw);
        }
        if let Some(vh) = scroll.virtual_total_height().filter(|v| v.is_finite()) {
            max_h = max_h.max(vh);
        }
    }
    visit_extent_children(
        store,
        scroller,
        scroller_rect.x,
        scroller_rect.y,
        rect_of,
        is_display_none,
        is_display_contents,
        is_rtl,
        &mut min_x,
        &mut max_w,
        &mut max_h,
        0,
    );
    if is_rtl {
        max_w = max_w.max(scroller_rect.width.max(0.0) - min_x);
    }
    let (allow_x, allow_y) = store.try_row::<Scroll>(scroller).map_or_else(
        || {
            store.try_row::<Visual>(scroller).map_or((false, false), |v| {
                (
                    matches!(v.overflow_x(), Overflow::Auto | Overflow::Scroll),
                    matches!(v.overflow_y(), Overflow::Auto | Overflow::Scroll),
                )
            })
        },
        |s| s.axes().allow(),
    );
    (
        if allow_x { max_w } else { scroller_rect.width.max(0.0) },
        if allow_y { max_h } else { scroller_rect.height.max(0.0) },
    )
}

#[allow(clippy::too_many_arguments)]
fn visit_extent_children(
    store: &NodeStore,
    parent: NodeId,
    origin_x: f32,
    origin_y: f32,
    rect_of: &impl Fn(NodeId) -> Option<ScrollSubjectGeometry>,
    is_display_none: &impl Fn(NodeId) -> bool,
    is_display_contents: &impl Fn(NodeId) -> bool,
    is_rtl: bool,
    min_x: &mut f32,
    max_w: &mut f32,
    max_h: &mut f32,
    depth: usize,
) {
    if depth > 64 {
        return;
    }
    for &cid in store.children(parent) {
        if !store.is_live(cid) || is_display_none(cid) {
            continue;
        }
        if is_display_contents(cid) {
            visit_extent_children(
                store,
                cid,
                origin_x,
                origin_y,
                rect_of,
                is_display_none,
                is_display_contents,
                is_rtl,
                min_x,
                max_w,
                max_h,
                depth + 1,
            );
        } else if let Some(cr) = rect_of(cid) {
            let rel_x = cr.x - origin_x;
            if is_rtl {
                *min_x = (*min_x).min(rel_x);
            }
            *max_w = (*max_w).max(rel_x + cr.width);
            *max_h = (*max_h).max((cr.y - origin_y) + cr.height);
        }
    }
}
