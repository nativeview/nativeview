//! Two-layer synchronized clip-inversion portal built over [`BoxShape::inset`].
//!
//! [`ClipInversionPortal`] renders a `base` layer in normal layout flow and stacks an identically
//! sized `foreground` layer directly on top of it (`position: absolute; inset: 0`). The foreground
//! layer is clipped by a static or reactive [`BoxShape`] (typically [`ClipInsetRect`], lowered to
//! [`BoxShape::inset`]) so both layers stay pixel-aligned while a sliding or morphing portal
//! reveals inverted contrast, highlights, or alternate ink inside the clip region.

use nativeview_abi::ColorRgba;
use nativeview_style::{BoxShape, TypedStyle, px};
use nativeview_view::{
    AnyView, AriaProps, ChildTarget, FlatState, IntoAnyView, IntoProp, MountCx, Node, Prop, View,
};

#[inline]
fn sanitize_non_neg(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

/// Edge insets and uniform corner radius (in logical points) for [`ClipInversionPortal`].
///
/// Mirrors CSS `inset(top right bottom left round radius)` and lowers directly to
/// [`BoxShape::inset`] with zero string serialization.
#[derive(Clone, Copy, Debug, Default, PartialEq, FlatState)]
pub struct ClipInsetRect {
    /// Distance from the top edge of the portal container in logical points.
    pub top: f32,
    /// Distance from the right edge of the portal container in logical points.
    pub right: f32,
    /// Distance from the bottom edge of the portal container in logical points.
    pub bottom: f32,
    /// Distance from the left edge of the portal container in logical points.
    pub left: f32,
    /// Uniform rounded corner radius in logical points.
    pub radius: f32,
}

impl ClipInsetRect {
    /// Unclipped full-container inset (`0, 0, 0, 0`, radius `0`).
    pub const ZERO: Self = Self {
        top: 0.0,
        right: 0.0,
        bottom: 0.0,
        left: 0.0,
        radius: 0.0,
    };

    /// Creates a sanitized [`ClipInsetRect`], clamping negative and non-finite inputs to `0.0`.
    #[must_use]
    pub fn new(top: f32, right: f32, bottom: f32, left: f32, radius: f32) -> Self {
        Self {
            top: sanitize_non_neg(top),
            right: sanitize_non_neg(right),
            bottom: sanitize_non_neg(bottom),
            left: sanitize_non_neg(left),
            radius: sanitize_non_neg(radius),
        }
    }

    /// Computes a clamped [`ClipInsetRect`] that reveals the inner rectangle `(x, y, width, height)`
    /// inside a container of size `(container_width, container_height)`.
    ///
    /// Out-of-bounds rectangles are clipped to the container bounds and `radius` is clamped to half
    /// the shorter visible edge so pill radii never distort.
    #[must_use]
    pub fn from_rect(
        container_width: f32,
        container_height: f32,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        radius: f32,
    ) -> Self {
        let cw = sanitize_non_neg(container_width);
        let ch = sanitize_non_neg(container_height);
        let raw_x = if x.is_finite() { x } else { 0.0 };
        let raw_y = if y.is_finite() { y } else { 0.0 };
        let w = sanitize_non_neg(width);
        let h = sanitize_non_neg(height);

        let x0 = raw_x.clamp(0.0, cw);
        let y0 = raw_y.clamp(0.0, ch);
        let x1 = (raw_x + w).clamp(x0, cw);
        let y1 = (raw_y + h).clamp(y0, ch);

        let visible_w = (x1 - x0).max(0.0);
        let visible_h = (y1 - y0).max(0.0);
        let max_radius = visible_w.min(visible_h) * 0.5;

        Self {
            top: y0,
            right: (cw - x1).max(0.0),
            bottom: (ch - y1).max(0.0),
            left: x0,
            radius: sanitize_non_neg(radius).min(max_radius),
        }
    }

    /// Clamps this inset rect so `left + right <= container_width`, `top + bottom <= container_height`,
    /// and `radius` does not exceed half the shorter visible edge.
    ///
    /// When opposite edges overlap (`left + right > container_width`), they are scaled
    /// proportionally so the collapsed seam stays centered between them.
    #[must_use]
    pub fn clamped_to(self, container_width: f32, container_height: f32) -> Self {
        let cw = sanitize_non_neg(container_width);
        let ch = sanitize_non_neg(container_height);

        let (left, right) = clamp_edge_pair(self.left, self.right, cw);
        let (top, bottom) = clamp_edge_pair(self.top, self.bottom, ch);

        let visible_w = (cw - left - right).max(0.0);
        let visible_h = (ch - top - bottom).max(0.0);
        let max_radius = visible_w.min(visible_h) * 0.5;

        Self {
            top,
            right,
            bottom,
            left,
            radius: sanitize_non_neg(self.radius).min(max_radius),
        }
    }

    /// Linearly interpolates between `self` and `other` with `t` clamped to `0.0..=1.0`.
    #[must_use]
    pub fn lerp(self, other: Self, t: f32) -> Self {
        let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
        let inv = 1.0 - t;
        Self::new(
            self.top * inv + other.top * t,
            self.right * inv + other.right * t,
            self.bottom * inv + other.bottom * t,
            self.left * inv + other.left * t,
            self.radius * inv + other.radius * t,
        )
    }

    /// Returns `true` if the visible clipped region has zero width or zero height inside the given
    /// container dimensions.
    #[must_use]
    pub fn is_collapsed(self, container_width: f32, container_height: f32) -> bool {
        let cw = sanitize_non_neg(container_width);
        let ch = sanitize_non_neg(container_height);
        let clamped = self.clamped_to(cw, ch);
        let visible_w = cw - clamped.left - clamped.right;
        let visible_h = ch - clamped.top - clamped.bottom;
        visible_w <= f32::EPSILON || visible_h <= f32::EPSILON
    }

    /// Converts this inset rect directly into a typed [`BoxShape::Inset`].
    #[must_use]
    pub fn to_box_shape(self) -> BoxShape {
        BoxShape::inset(
            px(sanitize_non_neg(self.top)),
            px(sanitize_non_neg(self.right)),
            px(sanitize_non_neg(self.bottom)),
            px(sanitize_non_neg(self.left)),
            px(sanitize_non_neg(self.radius)),
        )
    }
}

impl From<ClipInsetRect> for BoxShape {
    #[inline]
    fn from(rect: ClipInsetRect) -> Self {
        rect.to_box_shape()
    }
}

fn clamp_edge_pair(start: f32, end: f32, extent: f32) -> (f32, f32) {
    let s = sanitize_non_neg(start);
    let e = sanitize_non_neg(end);
    if extent <= 0.0 {
        return (0.0, 0.0);
    }
    let sum = s + e;
    if sum <= extent {
        (s, e)
    } else {
        let scale = extent / sum;
        (s * scale, e * scale)
    }
}

enum ClipSource {
    Inset(Prop<ClipInsetRect>),
    Shape(Prop<BoxShape>),
}

impl ClipSource {
    #[inline]
    fn is_reactive(&self) -> bool {
        match self {
            Self::Inset(p) => p.is_reactive(),
            Self::Shape(p) => p.is_reactive(),
        }
    }

    #[inline]
    fn sample(&self) -> BoxShape {
        match self {
            Self::Inset(p) => p.get().to_box_shape(),
            Self::Shape(p) => p.get(),
        }
    }
}

/// Synchronized two-layer view whose overlaid `foreground` layer shares the exact coordinate space
/// of `base` and is clipped by a static or reactive [`BoxShape::inset`] (or arbitrary [`BoxShape`]).
///
/// By default, the foreground overlay sets `pointer-events: none` and `aria-hidden: true` so
/// pointer events and screen readers interact strictly with the base layer without duplicate
/// announcements.
pub struct ClipInversionPortal {
    base: AnyView,
    foreground: AnyView,
    clip: ClipSource,
    background: Option<Prop<ColorRgba>>,
    container_style: Option<TypedStyle>,
    foreground_style: Option<TypedStyle>,
    interactive_foreground: bool,
}

impl ClipInversionPortal {
    /// Creates a portal pairing `base` (in normal flow) with `foreground` (overlaid at `inset: 0`).
    ///
    /// Defaults to [`ClipInsetRect::ZERO`] until configured with [`Self::inset`] or
    /// [`Self::clip_shape`].
    #[must_use]
    pub fn new(base: impl IntoAnyView, foreground: impl IntoAnyView) -> Self {
        Self {
            base: base.into_any_view(),
            foreground: foreground.into_any_view(),
            clip: ClipSource::Inset(Prop::Static(ClipInsetRect::ZERO)),
            background: None,
            container_style: None,
            foreground_style: None,
            interactive_foreground: false,
        }
    }

    /// Sets the static or reactive [`ClipInsetRect`] applied as [`BoxShape::inset`] on the
    /// foreground layer.
    #[must_use]
    pub fn inset<M>(mut self, inset: impl IntoProp<ClipInsetRect, M>) -> Self {
        self.clip = ClipSource::Inset(inset.into_prop());
        self
    }

    /// Sets an arbitrary static or reactive [`BoxShape`] `clip-path` on the foreground layer.
    #[must_use]
    pub fn clip_shape<M>(mut self, shape: impl IntoProp<BoxShape, M>) -> Self {
        self.clip = ClipSource::Shape(shape.into_prop());
        self
    }

    /// Sets an optional static or reactive background fill on the clipped foreground layer
    /// (for example, an inverted high-contrast pill fill).
    #[must_use]
    pub fn background<M>(mut self, color: impl IntoProp<ColorRgba, M>) -> Self {
        self.background = Some(color.into_prop());
        self
    }

    /// Merges additional styling onto the outer `position: relative` portal container.
    #[must_use]
    pub fn container_style(mut self, style: TypedStyle) -> Self {
        self.container_style = Some(style);
        self
    }

    /// Merges additional styling onto the overlaid clipped foreground container.
    #[must_use]
    pub fn foreground_style(mut self, style: TypedStyle) -> Self {
        self.foreground_style = Some(style);
        self
    }

    /// Controls whether the clipped foreground layer accepts pointer events and exposes its
    /// subtree to assistive technology (defaults to `false`).
    #[must_use]
    pub fn interactive_foreground(mut self, interactive: bool) -> Self {
        self.interactive_foreground = interactive;
        self
    }
}

impl View for ClipInversionPortal {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let container_style = match self.container_style {
            Some(extra) => extra.position_relative(),
            None => TypedStyle::new().position_relative(),
        };

        let mut fg_base = match self.foreground_style {
            Some(extra) => extra,
            None => TypedStyle::new(),
        };
        fg_base = fg_base
            .position_absolute()
            .inset_top_px(0.0)
            .inset_right_px(0.0)
            .inset_bottom_px(0.0)
            .inset_left_px(0.0);

        if !self.interactive_foreground {
            fg_base = fg_base.pointer_events_none();
        }

        let is_reactive = self.clip.is_reactive()
            || self.background.as_ref().is_some_and(Prop::is_reactive);

        let mut fg_node = Node::new().slot("clip-inversion-foreground");
        if !self.interactive_foreground {
            fg_node = fg_node.aria(AriaProps::new().hidden(true));
        }

        fg_node = if is_reactive {
            let clip = self.clip;
            let background = self.background;
            fg_node.style(move || {
                let mut style = fg_base.clone().clip_path(clip.sample());
                if let Some(ref bg) = background {
                    style = style.bg(bg.get());
                }
                style
            })
        } else {
            let mut style = fg_base.clip_path(self.clip.sample());
            if let Some(ref bg) = self.background {
                style = style.bg(bg.get());
            }
            fg_node.style(style)
        };

        let root = Node::new()
            .slot("clip-inversion-portal")
            .style(container_style)
            .children((self.base, fg_node.children(self.foreground)));

        root.mount(cx, target);
    }
}

#[cfg(test)]
mod tests {
    use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
    use nativeview_reactive::Signal;
    use nativeview_style::{BoxShape, px};
    use nativeview_tables::shape::BoxShapeRes;
    use nativeview_tables::tables::{Visual, register_core_tables};
    use nativeview_view::{Node, ReactiveSurface, Text};

    use super::{ClipInsetRect, ClipInversionPortal};

    #[test]
    fn new_sanitizes_negative_and_non_finite_values() {
        let r = ClipInsetRect::new(-10.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -4.0);
        assert_eq!(r, ClipInsetRect::ZERO);
    }

    #[test]
    fn from_rect_computes_exact_insets_and_clamps_pill_radius() {
        let r = ClipInsetRect::from_rect(320.0, 48.0, 20.0, 6.0, 120.0, 36.0, 999.0);
        assert_eq!(r.top, 6.0);
        assert_eq!(r.left, 20.0);
        assert_eq!(r.right, 180.0);
        assert_eq!(r.bottom, 6.0);
        // Half of min(120, 36) = 18.0
        assert_eq!(r.radius, 18.0);
        assert!(!r.is_collapsed(320.0, 48.0));
    }

    #[test]
    fn from_rect_clamps_out_of_bounds_rectangles() {
        let r = ClipInsetRect::from_rect(100.0, 50.0, -25.0, 10.0, 60.0, 80.0, 12.0);
        // Clipped x range: [0, 35], y range: [10, 50]
        assert_eq!(r.left, 0.0);
        assert_eq!(r.right, 65.0);
        assert_eq!(r.top, 10.0);
        assert_eq!(r.bottom, 0.0);
        assert_eq!(r.radius, 12.0);

        let completely_outside = ClipInsetRect::from_rect(100.0, 50.0, 120.0, 10.0, 40.0, 20.0, 8.0);
        assert!(completely_outside.is_collapsed(100.0, 50.0));
        assert_eq!(completely_outside.radius, 0.0);
    }

    #[test]
    fn clamped_to_scales_overlapping_opposite_edges_proportionally() {
        let r = ClipInsetRect::new(30.0, 150.0, 90.0, 50.0, 20.0).clamped_to(100.0, 60.0);
        // left:right = 50:150 = 1:3 -> 25 and 75
        assert!((r.left - 25.0).abs() < 1e-4);
        assert!((r.right - 75.0).abs() < 1e-4);
        // top:bottom = 30:90 = 1:3 -> 15 and 45
        assert!((r.top - 15.0).abs() < 1e-4);
        assert!((r.bottom - 45.0).abs() < 1e-4);
        assert_eq!(r.radius, 0.0);
        assert!(r.is_collapsed(100.0, 60.0));

        let zero_container = ClipInsetRect::new(5.0, 5.0, 5.0, 5.0, 4.0).clamped_to(0.0, 0.0);
        assert_eq!(zero_container, ClipInsetRect::ZERO);
        assert!(zero_container.is_collapsed(0.0, 0.0));
    }

    #[test]
    fn lerp_interpolates_and_clamps_t() {
        let a = ClipInsetRect::new(0.0, 100.0, 0.0, 0.0, 8.0);
        let b = ClipInsetRect::new(10.0, 0.0, 20.0, 100.0, 24.0);

        let mid = a.lerp(b, 0.5);
        assert_eq!(mid, ClipInsetRect::new(5.0, 50.0, 10.0, 50.0, 16.0));
        assert_eq!(a.lerp(b, -1.0), a);
        assert_eq!(a.lerp(b, 2.0), b);
        assert_eq!(a.lerp(b, f32::NAN), a);
    }

    #[test]
    fn to_box_shape_matches_inset_constructor() {
        let rect = ClipInsetRect::new(4.0, 12.0, 8.0, 16.0, 10.0);
        assert_eq!(
            rect.to_box_shape(),
            BoxShape::inset(px(4.0), px(12.0), px(8.0), px(16.0), px(10.0))
        );
    }

    #[test]
    fn portal_mounts_and_updates_reactive_clip_path() {
        register_core_tables();
        let inset_slot = std::rc::Rc::new(std::cell::Cell::new(None::<Signal<ClipInsetRect>>));
        let slot = std::rc::Rc::clone(&inset_slot);

        let mut surface = ReactiveSurface::new(SurfaceId::from_raw_or_null(99), move || {
            let inset = Signal::new(ClipInsetRect::new(0.0, 100.0, 0.0, 0.0, 12.0));
            slot.set(Some(inset));
            ClipInversionPortal::new(
                Node::new().children(Text("SFO → NRT")),
                Node::new().children(Text("SFO → NRT")),
            )
            .inset(inset)
            .background(ColorRgba::rgb(0x18, 0x38, 0xD8))
        });

        surface.reconcile(FrameId(1));

        let read_clip = |s: &ReactiveSurface| -> Option<BoxShape> {
            s.store().live_nodes().find_map(|id| {
                let vis = s.store().try_row::<Visual>(id)?;
                let handle = vis.clip_path();
                if handle.is_none() {
                    return None;
                }
                s.store()
                    .resources()
                    .get::<BoxShapeRes>(handle)
                    .map(|res| res.to_owned())
            })
        };

        assert_eq!(
            read_clip(&surface),
            Some(BoxShape::inset(px(0.0), px(100.0), px(0.0), px(0.0), px(12.0)))
        );

        let updated = ClipInsetRect::new(4.0, 20.0, 4.0, 80.0, 16.0);
        {
            let _enter = surface.runtime().enter();
            inset_slot.get().expect("signal captured").set(updated);
        }
        surface.reconcile(FrameId(2));

        assert_eq!(read_clip(&surface), Some(updated.to_box_shape()));
    }
}
