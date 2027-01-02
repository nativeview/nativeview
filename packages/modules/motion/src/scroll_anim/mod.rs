//! Flat declarative scroll-driven animations: [`ScrollDrivenProperty`], [`ScrollTimelineSource`],
//! [`ScrollAnimationSpec`], the flat [`ScrollAnimations`] (`nv.res.scroll_animations`) resource,
//! and the shared zero-allocation evaluator [`evaluate_scroll_animation_channels`].

mod eval;
mod resource;

use std::sync::Arc;

use nativeview_abi::Key64;
use nativeview_physics::{KeyframeStop, ScrollTimeline, ViewTimeline, ViewTimelineRange};
use nativeview_store::{NodeId, TxCore, WordEnum};

use crate::table::{write_motion_field, MotionField};

pub use eval::{
    compute_scroll_container_content_extent, evaluate_scroll_animation_channels,
    evaluate_scroll_animation_channels_for_axes, find_nearest_scroll_container,
    is_scroll_container_for_axis, ScrollContainerGeometry, ScrollDrivenValues,
    ScrollSubjectGeometry,
};
pub use resource::{
    ScrollAnimationSpecView, ScrollAnimations, ScrollAnimationsIter, ScrollAnimationsView,
};

/// Strictly typed compositor/visual channel animated by a declarative scroll-driven animation
/// (`#[repr(u8)]`, zero arbitrary strings).
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, WordEnum)]
pub enum ScrollDrivenProperty {
    /// Layer opacity (`Visual::opacity`, clamped to `0.0..=1.0`).
    #[default]
    Opacity = 0,
    /// Horizontal 2D translation (`Transform::translate_x`, logical px).
    TranslateX = 1,
    /// Vertical 2D translation (`Transform::translate_y`, logical px).
    TranslateY = 2,
    /// Horizontal 2D scale (`Transform::scale_x`).
    ScaleX = 3,
    /// Vertical 2D scale (`Transform::scale_y`).
    ScaleY = 4,
    /// 2D clockwise rotation in degrees (`Transform::rotate_deg`).
    RotateDeg = 5,
    /// Corner border radius (`Visual::border_radius`, clamped to `>= 0.0`).
    BorderRadius = 6,
}

impl ScrollDrivenProperty {
    /// Returns `true` when this property only affects compositing (no layout or paint chunk rebuild).
    #[inline]
    pub const fn is_compositor_only(self) -> bool {
        !matches!(self, Self::BorderRadius)
    }

    /// Returns `true` when this property is a channel of `nv.transform`.
    #[inline]
    pub const fn is_transform(self) -> bool {
        !matches!(self, Self::Opacity | Self::BorderRadius)
    }
}

/// Declarative timeline source binding a [`ScrollAnimationSpec`] to either the nearest ancestor
/// scroll container (`scroll()`) or the subject's visibility traversal (`view()`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScrollTimelineSource {
    /// CSS `scroll(nearest block|inline)` timeline mapping scroll offset in
    /// `[start_inset, max - end_inset]` to `0.0..=1.0`.
    NearestScroll {
        /// `false` for the block/vertical axis, `true` for the inline/horizontal axis.
        horizontal: bool,
        /// Start inset in logical px from offset `0.0` where progress begins (`0.0`).
        start_inset: f32,
        /// End inset in logical px from max scroll where progress completes (`1.0`).
        end_inset: f32,
    },
    /// CSS `view(block|inline <start_inset>px <end_inset>px)` timeline tracking the subject's
    /// visibility across [`ViewTimelineRange`].
    View {
        /// `false` for the block/vertical axis, `true` for the inline/horizontal axis.
        horizontal: bool,
        /// Named visibility range (`Cover`, `Contain`, `Entry`, or `Exit`).
        range: ViewTimelineRange,
        /// Start scrollport inset in logical px.
        start_inset: f32,
        /// End scrollport inset in logical px.
        end_inset: f32,
    },
    /// The offset of the container that [`write_scroll_name`] gave `name`, wherever both stand on the surface. All tracks of
    /// a node that name a container name the same one. Without such a container, and while it is not shown, the offset is 0.
    Named {
        /// The name of the container.
        name: Key64,
        /// `false` for the vertical axis, `true` for the horizontal axis.
        horizontal: bool,
        /// Offset in logical px at which progress begins (`0.0`). It may lie outside of what the container can scroll.
        start: f32,
        /// Offset in logical px at which progress completes (`1.0`).
        end: f32,
    },
}

impl Default for ScrollTimelineSource {
    #[inline]
    fn default() -> Self {
        Self::nearest_scroll(false)
    }
}

impl ScrollTimelineSource {
    /// Full-range `NearestScroll` timeline along the vertical (`false`) or horizontal (`true`) axis.
    #[inline]
    pub const fn nearest_scroll(horizontal: bool) -> Self {
        Self::NearestScroll {
            horizontal,
            start_inset: 0.0,
            end_inset: 0.0,
        }
    }

    /// `NearestScroll` timeline with explicit logical-pixel start and end insets.
    #[inline]
    pub const fn nearest_scroll_with_insets(
        horizontal: bool,
        start_inset: f32,
        end_inset: f32,
    ) -> Self {
        Self::NearestScroll {
            horizontal,
            start_inset,
            end_inset,
        }
    }

    /// The vertical offset of the container `name`, from `range.start` to `range.end` logical px.
    /// Call [`Self::horizontal`] for the horizontal axis.
    #[inline]
    pub const fn named(name: Key64, range: core::ops::Range<f32>) -> Self {
        Self::Named { name, horizontal: false, start: range.start, end: range.end }
    }

    /// The same timeline along the horizontal axis.
    #[must_use]
    pub const fn horizontal(mut self) -> Self {
        match &mut self {
            Self::NearestScroll { horizontal, .. } | Self::View { horizontal, .. } | Self::Named { horizontal, .. } => {
                *horizontal = true;
            }
        }
        self
    }

    /// `View` visibility timeline over `range` with zero scrollport insets.
    #[inline]
    pub const fn view(horizontal: bool, range: ViewTimelineRange) -> Self {
        Self::View {
            horizontal,
            range,
            start_inset: 0.0,
            end_inset: 0.0,
        }
    }

    /// `View` visibility timeline over `range` with explicit start and end scrollport insets (px).
    #[inline]
    pub const fn view_with_insets(
        horizontal: bool,
        range: ViewTimelineRange,
        start_inset: f32,
        end_inset: f32,
    ) -> Self {
        Self::View {
            horizontal,
            range,
            start_inset,
            end_inset,
        }
    }

    /// Returns `true` when this timeline tracks the horizontal (`inline`) axis.
    #[inline]
    pub const fn is_horizontal(self) -> bool {
        match self {
            Self::NearestScroll { horizontal, .. } | Self::View { horizontal, .. } | Self::Named { horizontal, .. } => horizontal,
        }
    }

    /// Evaluates clamped timeline progress in `0.0..=1.0` directly via `nativeview_physics`.
    pub fn progress(
        self,
        container: &ScrollContainerGeometry,
        subject: ScrollSubjectGeometry,
    ) -> f32 {
        match self {
            Self::Named { horizontal, start, end, .. } => {
                // From right to left, offsets count down from 0.
                let offset = if horizontal { container.scroll_x.abs() } else { container.scroll_y };
                let range = end - start;
                if range.is_finite() && range != 0.0 {
                    ((offset - start) / range).clamp(0.0, 1.0)
                } else {
                    f32::from(u8::from(offset >= end))
                }
            }
            Self::NearestScroll {
                horizontal,
                start_inset,
                end_inset,
            } => {
                let (offset, content, viewport, is_rtl) = if horizontal {
                    (
                        container.scroll_x,
                        container.content_width,
                        container.viewport_width,
                        container.is_rtl,
                    )
                } else {
                    (
                        container.scroll_y,
                        container.content_height,
                        container.viewport_height,
                        false,
                    )
                };
                if start_inset == 0.0 && end_inset == 0.0 {
                    return ScrollTimeline::FULL
                        .progress_with_direction(offset, content, viewport, is_rtl);
                }
                let max_scroll = f64::from(content) - f64::from(viewport);
                if !max_scroll.is_finite() || max_scroll <= 1e-6 {
                    return 0.0;
                }
                let s_in = if start_inset.is_finite() { f64::from(start_inset) } else { 0.0 };
                let e_in = if end_inset.is_finite() { f64::from(end_inset) } else { 0.0 };
                if s_in + e_in > max_scroll + 1e-6 {
                    return 0.0;
                }
                let start_frac = (s_in / max_scroll).clamp(0.0, 1.0) as f32;
                let end_frac = (1.0 - e_in / max_scroll).clamp(0.0, 1.0) as f32;
                ScrollTimeline::new(start_frac, end_frac)
                    .progress_with_direction(offset, content, viewport, is_rtl)
            }
            Self::View {
                horizontal,
                range,
                start_inset,
                end_inset,
            } => {
                let bw = if container.border_width.is_finite() && container.border_width > 0.0 {
                    container.border_width
                } else {
                    0.0
                };
                let (subject_start, subject_size, offset, viewport) = if horizontal {
                    let vp_x = container.viewport_x + bw;
                    let vp_w = (container.viewport_width - 2.0 * bw).max(0.0);
                    if container.is_rtl {
                        (
                            (vp_x + vp_w) - (subject.x + subject.width),
                            subject.width,
                            -container.scroll_x,
                            vp_w,
                        )
                    } else {
                        (subject.x - vp_x, subject.width, container.scroll_x, vp_w)
                    }
                } else {
                    let vp_y = container.viewport_y + bw;
                    let vp_h = (container.viewport_height - 2.0 * bw).max(0.0);
                    (
                        (subject.y - vp_y) + container.virtual_top_spacer,
                        subject.height,
                        container.scroll_y,
                        vp_h,
                    )
                };
                ViewTimeline::new(range)
                    .with_insets(start_inset, end_inset)
                    .progress(subject_start, subject_size, offset, viewport)
            }
        }
    }
}

/// One declarative scroll-driven animation track binding a [`ScrollDrivenProperty`] to a
/// [`ScrollTimelineSource`] and piecewise [`KeyframeStop`]s.
#[derive(Debug, Clone, PartialEq)]
pub struct ScrollAnimationSpec {
    /// Animated compositor/visual property.
    pub property: ScrollDrivenProperty,
    /// Scroll or view progress timeline source.
    pub timeline: ScrollTimelineSource,
    /// Sorted keyframe stops (`0.0..=1.0` offsets, at least 1 stop).
    pub stops: Arc<[KeyframeStop]>,
    /// When `true` (default), `prefers-reduced-motion: reduce` disables this track cleanly.
    pub reduced_motion_instant: bool,
}

impl ScrollAnimationSpec {
    /// Creates a scroll-driven animation spec with explicit sorted [`KeyframeStop`]s and
    /// `reduced_motion_instant = true`.
    pub fn new(
        property: ScrollDrivenProperty,
        timeline: ScrollTimelineSource,
        stops: impl Into<Arc<[KeyframeStop]>>,
    ) -> Self {
        Self {
            property,
            timeline,
            stops: stops.into(),
            reduced_motion_instant: true,
        }
    }

    /// Shorthand creating a two-stop linear `0.0 -> from`, `1.0 -> to` scroll-driven animation.
    pub fn from_to(
        property: ScrollDrivenProperty,
        timeline: ScrollTimelineSource,
        from: f32,
        to: f32,
    ) -> Self {
        Self::new(
            property,
            timeline,
            [KeyframeStop::linear(0.0, from), KeyframeStop::linear(1.0, to)],
        )
    }

    /// Controls whether `prefers-reduced-motion` disables this track (`true` by default).
    #[inline]
    pub const fn reduced_motion_instant(mut self, instant: bool) -> Self {
        self.reduced_motion_instant = instant;
        self
    }
}

/// Attaches `specs` as `node`'s declarative [`crate::Motion::scroll_animations`] (empty = none),
/// keeping every other [`crate::Motion`] field and detaching the row once all fields are empty.
pub fn write_scroll_animations(tx: &mut TxCore<'_>, node: NodeId, specs: &[ScrollAnimationSpec]) {
    let res = (!specs.is_empty()).then(|| ScrollAnimations::new(specs));
    write_motion_field(tx, node, MotionField::ScrollAnimations, res.is_some(), |m| {
        m.scroll_animations(res.as_ref());
    });
}

/// Gives the scroll container `node` a name for [`ScrollTimelineSource::Named`], or takes it away. Of two containers with one
/// name, the one that got it last counts.
pub fn write_scroll_name(tx: &mut TxCore<'_>, node: NodeId, name: Option<Key64>) {
    write_motion_field(tx, node, MotionField::ScrollName, name.is_some(), |m| {
        m.scroll_name(name.map_or(0, |name| name.0));
    });
}
