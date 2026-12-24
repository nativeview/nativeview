//! Per-node visual + transform channel set ([`NodeChannels`]): the single retarget/step state
//! machine behind both `DeclarativeMotionTickHook` and the Skia `MotionDriver`.

use nativeview_abi::ColorRgba;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{Transform, Typography, Visual};
use nativeview_tables::transform::Transform2D;

use crate::spring::MotionPreference;
use crate::table::{TransitionProperty, TransitionSpec};

use super::channel::{ChannelAnim, ChannelValue, ColorAnim, ScalarAnim, TransformAnim};
use super::corners::{CornerAnim, CornerValue};
use super::filters::FilterAnim;
use nativeview_tables::filter::{FilterList, FilterListRes};

/// Presented values of every node channel [`NodeChannels`] animates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChannelValues {
    /// Background color.
    pub background: ColorRgba,
    /// Border color.
    pub border_color: ColorRgba,
    /// Corner radius (`>= 0`).
    pub border_radius: f32,
    /// Opacity (`0.0..=1.0`).
    pub opacity: f32,
    /// Foreground text color.
    pub text_color: ColorRgba,
    /// 2D transform.
    pub transform: Transform2D,
    /// Corner geometry (`border_shape`, else `border_radius` + corner curve).
    pub corners: CornerValue,
    /// `filter` list (empty = `none`).
    pub filter: FilterList,
    /// `backdrop-filter` list (empty = `none`).
    pub backdrop_filter: FilterList,
}

impl Default for ChannelValues {
    fn default() -> Self {
        Self {
            background: ColorRgba::TRANSPARENT,
            border_color: ColorRgba::TRANSPARENT,
            border_radius: 0.0,
            opacity: 1.0,
            text_color: ColorRgba::BLACK,
            transform: Transform2D::IDENTITY,
            corners: CornerValue::default(),
            filter: FilterList::NONE,
            backdrop_filter: FilterList::NONE,
        }
    }
}

impl ChannelValues {
    /// `id`'s authored values in `store` (`Visual`, `Typography::color`, `Transform`), defaults
    /// for missing rows.
    pub fn authored(store: &NodeStore, id: NodeId) -> Self {
        let mut out = Self::default();
        if let Some(v) = store.try_row::<Visual>(id) {
            out.background = ColorRgba::from(v.background());
            out.border_color = ColorRgba::from(v.border_color());
            out.border_radius = v.border_radius();
            out.opacity = v.opacity();
            out.corners = CornerValue::of_visual(store, v);
            out.filter = filter_list_of(store, v.filter());
            out.backdrop_filter = filter_list_of(store, v.backdrop_filter());
        }
        if let Some(t) = store.try_row::<Typography>(id) {
            out.text_color = ColorRgba::from(t.color());
        }
        if store.tokens().has_any_palette()
            && let Some(bindings) = store.semantic_color_bindings(id)
        {
            if let Some(c) = store.resolve_semantic_color(id, bindings.background) {
                out.background = c;
            }
            if let Some(c) = store.resolve_semantic_color(id, bindings.border_color) {
                out.border_color = c;
            }
            if let Some(c) = store.resolve_semantic_color(id, bindings.text_color) {
                out.text_color = c;
            }
        }
        if let Some(t) = store.try_row::<Transform>(id) {
            out.transform = Transform2D::from_ref(t);
        }
        out
    }
}

/// The filter list resource `id` holds (`none` for [`nativeview_store::ResourceId::NONE`]).
#[inline]
pub fn filter_list_of(store: &NodeStore, id: nativeview_store::ResourceId) -> FilterList {
    if id.is_none() {
        return FilterList::NONE;
    }
    store.resource::<FilterListRes>(id).map(|v| v.functions()).unwrap_or_default()
}

/// One animatable node channel.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    /// `background`.
    Background = 0,
    /// `border_color`.
    BorderColor = 1,
    /// `border_radius`.
    BorderRadius = 2,
    /// `opacity`.
    Opacity = 3,
    /// Text `color`.
    TextColor = 4,
    /// `transform`.
    Transform = 5,
    /// Corner geometry: per-corner radius and corner shape of a rect-like `border_shape`, or a
    /// corner-curve change of a scalar radius.
    Corners = 6,
    /// The `filter` list.
    Filter = 7,
    /// The `backdrop-filter` list.
    BackdropFilter = 8,
}

impl Channel {
    /// Every channel, in mask-bit order.
    pub const ALL: [Self; 9] = [
        Self::Background,
        Self::BorderColor,
        Self::BorderRadius,
        Self::Opacity,
        Self::TextColor,
        Self::Transform,
        Self::Corners,
        Self::Filter,
        Self::BackdropFilter,
    ];

    /// The [`TransitionProperty`] whose spec governs this channel.
    #[inline]
    pub const fn property(self) -> TransitionProperty {
        match self {
            Self::Background => TransitionProperty::BackgroundColor,
            Self::BorderColor => TransitionProperty::BorderColor,
            Self::BorderRadius => TransitionProperty::BorderRadius,
            Self::Opacity => TransitionProperty::Opacity,
            Self::TextColor => TransitionProperty::Color,
            Self::Transform => TransitionProperty::Transform,
            Self::Corners => TransitionProperty::CornerShape,
            Self::Filter => TransitionProperty::Filter,
            Self::BackdropFilter => TransitionProperty::BackdropFilter,
        }
    }

    /// The settle group this channel reports into.
    #[inline]
    const fn group(self) -> SettledGroups {
        match self {
            Self::TextColor => SettledGroups { visual: false, text: true, transform: false },
            Self::Transform => SettledGroups { visual: false, text: false, transform: true },
            _ => SettledGroups { visual: true, text: false, transform: false },
        }
    }

    /// Composite-only channels (`opacity`, `transform`) re-composite without repainting.
    #[inline]
    const fn is_composite(self) -> bool {
        matches!(self, Self::Opacity | Self::Transform)
    }
}

/// Bit set of [`Channel`]s.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ChannelMask(pub u16);

impl ChannelMask {
    /// No channel.
    pub const NONE: Self = Self(0);
    /// Every channel.
    pub const ALL: Self = Self((1 << Channel::ALL.len()) - 1);
    /// The composite-only channels (`opacity`, `transform`).
    pub const COMPOSITE: Self = Self((1 << Channel::Opacity as u8) | (1 << Channel::Transform as u8));

    /// Mask holding exactly `ch`.
    #[inline]
    pub const fn of(ch: Channel) -> Self {
        Self(1 << ch as u8)
    }

    /// Adds `ch` to the mask.
    #[inline]
    #[must_use]
    pub const fn with(self, ch: Channel) -> Self {
        Self(self.0 | Self::of(ch).0)
    }

    /// Whether `ch` is in the mask.
    #[inline]
    pub const fn contains(self, ch: Channel) -> bool {
        self.0 & Self::of(ch).0 != 0
    }

    /// Whether the mask is empty.
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Union of the settle groups of every channel in the mask.
    pub fn groups(self) -> SettledGroups {
        let mut g = SettledGroups::default();
        for ch in Channel::ALL {
            if self.contains(ch) {
                g.merge(ch.group());
            }
        }
        g
    }

    /// Channels in `self` that are not in `other`.
    #[inline]
    #[must_use]
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// Channels in both masks.
    #[inline]
    #[must_use]
    pub const fn and(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    /// Channels in either mask.
    #[inline]
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Channels whose values differ between `a` and `b` (colors exactly, scalars and transform
    /// axes beyond `1e-4`).
    pub fn differing(a: &ChannelValues, b: &ChannelValues) -> Self {
        let mut m = Self::NONE;
        for ch in Channel::ALL {
            let differs = match ch {
                Channel::Background => a.background != b.background,
                Channel::BorderColor => a.border_color != b.border_color,
                // A radius change of a shaped node or with a curve change is a corners change.
                Channel::BorderRadius => {
                    f32::differs(a.border_radius, b.border_radius) && a.corners.radius_only(b.corners)
                }
                Channel::Corners => a.corners.animates_to(b.corners),
                Channel::Filter => a.filter != b.filter,
                Channel::BackdropFilter => a.backdrop_filter != b.backdrop_filter,
                Channel::Opacity => f32::differs(a.opacity, b.opacity),
                Channel::TextColor => a.text_color != b.text_color,
                Channel::Transform => Transform2D::differs(a.transform, b.transform),
            };
            if differs {
                m = m.with(ch);
            }
        }
        m
    }
}

/// Which settle groups (`visual` = background/border/radius/opacity, `text`, `transform`) changed
/// state — a host clears its overrides for them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SettledGroups {
    /// Background, border color, corner radius, or opacity.
    pub visual: bool,
    /// Text color.
    pub text: bool,
    /// Transform.
    pub transform: bool,
}

impl SettledGroups {
    /// Adds every group set in `other`.
    #[inline]
    pub fn merge(&mut self, other: Self) {
        self.visual |= other.visual;
        self.text |= other.text;
        self.transform |= other.transform;
    }
}

/// Result of [`NodeChannels::retarget`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RetargetOutcome {
    /// A requested channel is now animating.
    pub started: bool,
    /// Groups where a previously running channel was cancelled (snapped).
    pub cancelled: SettledGroups,
}

/// Result of [`NodeChannels::step`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ChannelStep {
    /// A paint channel (`background`, `border_color`, `border_radius`, text color) moved.
    pub paint_moved: bool,
    /// A composite channel (`opacity`, `transform`) moved.
    pub composite_moved: bool,
    /// Groups where a channel finished this step.
    pub settled: SettledGroups,
}

impl ChannelStep {
    /// Any presented value changed.
    #[inline]
    pub const fn moved(&self) -> bool {
        self.paint_moved || self.composite_moved
    }
}

/// Active animations for every [`Channel`] of one node.
#[derive(Debug, Clone, Copy, Default)]
pub struct NodeChannels {
    /// `background` animation.
    pub background: Option<ColorAnim>,
    /// `border_color` animation.
    pub border_color: Option<ColorAnim>,
    /// `border_radius` animation.
    pub border_radius: Option<ScalarAnim>,
    /// `opacity` animation.
    pub opacity: Option<ScalarAnim>,
    /// Text color animation.
    pub text_color: Option<ColorAnim>,
    /// Transform animation.
    pub transform: Option<TransformAnim>,
    /// Corner-shape animation.
    pub corners: Option<CornerAnim>,
    /// `filter` list animation.
    pub filter: Option<FilterAnim>,
    /// `backdrop-filter` list animation.
    pub backdrop_filter: Option<FilterAnim>,
}

/// Retargets one channel slot; returns `(animating, cancelled)`.
#[inline]
fn retarget_slot<V: ChannelValue>(
    slot: &mut Option<ChannelAnim<V>>,
    preserve: bool,
    from: V,
    to: V,
    spec: impl FnOnce() -> Option<TransitionSpec>,
    pref: MotionPreference,
) -> (bool, bool) {
    let had = slot.is_some();
    let existing = if preserve { *slot } else { None };
    *slot = if existing.is_some() || V::differs(from, to) {
        spec().and_then(|s| ChannelAnim::start_or_retarget(existing, from, to, &s, pref))
    } else {
        None
    };
    (slot.is_some(), had && slot.is_none())
}

/// Retargets the corners slot from the presented corners toward `to`; returns
/// `(animating, cancelled)`. A running transition restarts from its presented shape.
#[inline]
fn retarget_corners(
    slot: &mut Option<CornerAnim>,
    preserve: bool,
    from: CornerValue,
    to: CornerValue,
    spec: impl FnOnce() -> Option<TransitionSpec>,
    pref: MotionPreference,
) -> (bool, bool) {
    let had = slot.is_some();
    let current = slot.filter(|_| preserve).map(|a| a.current()).or(from.shape);
    *slot = match (current, to.shape) {
        (Some(a), Some(b)) => spec().and_then(|s| CornerAnim::start(a, b, &s, pref)),
        _ => None,
    };
    (slot.is_some(), had && slot.is_none())
}

/// Retargets a filter-list slot from the presented list toward `to`; returns
/// `(animating, cancelled)`. A running transition restarts from its presented list.
#[inline]
fn retarget_filter(
    slot: &mut Option<FilterAnim>,
    preserve: bool,
    from: FilterList,
    to: FilterList,
    spec: impl FnOnce() -> Option<TransitionSpec>,
    pref: MotionPreference,
) -> (bool, bool) {
    let had = slot.is_some();
    let current = slot.filter(|_| preserve).map_or(from, |a| a.current());
    *slot = spec().and_then(|s| FilterAnim::start(current, to, &s, pref));
    (slot.is_some(), had && slot.is_none())
}

/// Steps one channel slot; returns `(moved, finished)`.
#[inline]
fn step_slot<V: ChannelValue>(
    slot: &mut Option<ChannelAnim<V>>,
    dt_s: f32,
    pref: MotionPreference,
) -> (bool, bool) {
    let Some(anim) = slot else {
        return (false, false);
    };
    let (done, moved) = anim.step(dt_s, pref);
    if done {
        *slot = None;
    }
    (moved, done)
}

/// Steps a progress-driven slot (corners, filter lists); returns `(moved, finished)`.
#[inline]
fn step_progress<A>(
    slot: &mut Option<A>,
    dt_s: f32,
    pref: MotionPreference,
    step: impl FnOnce(&mut A, f32, MotionPreference) -> (bool, bool),
) -> (bool, bool) {
    let Some(anim) = slot else {
        return (false, false);
    };
    let (done, moved) = step(anim, dt_s, pref);
    if done {
        *slot = None;
    }
    (moved, done)
}

impl NodeChannels {
    /// Channels currently animating.
    pub fn active_mask(&self) -> ChannelMask {
        let mut m = ChannelMask::NONE;
        for (ch, on) in [
            (Channel::Background, self.background.is_some()),
            (Channel::BorderColor, self.border_color.is_some()),
            (Channel::BorderRadius, self.border_radius.is_some()),
            (Channel::Opacity, self.opacity.is_some()),
            (Channel::TextColor, self.text_color.is_some()),
            (Channel::Transform, self.transform.is_some()),
            (Channel::Corners, self.corners.is_some()),
            (Channel::Filter, self.filter.is_some()),
            (Channel::BackdropFilter, self.backdrop_filter.is_some()),
        ] {
            if on {
                m = m.with(ch);
            }
        }
        m
    }

    /// Whether any channel is animating.
    #[inline]
    pub fn has_active(&self) -> bool {
        !self.active_mask().is_empty()
    }

    /// Whether a `visual`-group channel (background, border color, radius, opacity) is animating.
    #[inline]
    pub fn has_visual(&self) -> bool {
        self.background.is_some()
            || self.border_color.is_some()
            || self.border_radius.is_some()
            || self.opacity.is_some()
            || self.corners.is_some()
            || self.filter.is_some()
            || self.backdrop_filter.is_some()
    }

    /// `base` with every animating channel replaced by its presented value (radius clamped to
    /// `>= 0`, opacity to `0..=1`).
    #[inline]
    pub fn overlay(&self, base: ChannelValues) -> ChannelValues {
        self.overlay_where(base, true)
    }

    /// [`Self::overlay`] without evaluating the transform channel (`base.transform` is kept).
    #[inline]
    pub fn overlay_visual(&self, base: ChannelValues) -> ChannelValues {
        self.overlay_where(base, false)
    }

    fn overlay_where(&self, mut base: ChannelValues, transform: bool) -> ChannelValues {
        if let Some(a) = &self.background {
            base.background = a.current();
        }
        if let Some(a) = &self.border_color {
            base.border_color = a.current();
        }
        if let Some(a) = &self.border_radius {
            base.border_radius = a.current().max(0.0);
            base.corners = base.corners.with_scalar_radius(base.border_radius);
        }
        if let Some(a) = &self.opacity {
            base.opacity = a.current().clamp(0.0, 1.0);
        }
        if let Some(a) = &self.text_color {
            base.text_color = a.current();
        }
        if transform && let Some(a) = &self.transform {
            base.transform = a.current();
        }
        if let Some(a) = &self.corners {
            base.corners.shape = Some(a.current());
        }
        if let Some(a) = &self.filter {
            base.filter = a.current();
        }
        if let Some(a) = &self.backdrop_filter {
            base.backdrop_filter = a.current();
        }
        base
    }

    /// Starts or retargets every channel in `mask` from `from` toward `to`, resolving each
    /// channel's spec through `resolve`. With `preserve`, in-flight springs keep their velocity;
    /// without it, running channels restart from `from`. Channels without a spec (or that snap
    /// under reduced motion) stop and report as cancelled when they were running.
    pub fn retarget(
        &mut self,
        mask: ChannelMask,
        preserve: bool,
        from: &ChannelValues,
        to: &ChannelValues,
        resolve: impl Fn(TransitionProperty) -> Option<TransitionSpec>,
        pref: MotionPreference,
    ) -> RetargetOutcome {
        let mut out = RetargetOutcome::default();
        for ch in Channel::ALL {
            if !mask.contains(ch) {
                continue;
            }
            let spec = || resolve(ch.property());
            let (on, cancelled) = match ch {
                Channel::Background => {
                    retarget_slot(&mut self.background, preserve, from.background, to.background, spec, pref)
                }
                Channel::BorderColor => retarget_slot(
                    &mut self.border_color,
                    preserve,
                    from.border_color,
                    to.border_color,
                    spec,
                    pref,
                ),
                Channel::BorderRadius => retarget_slot(
                    &mut self.border_radius,
                    preserve,
                    from.border_radius,
                    to.border_radius,
                    spec,
                    pref,
                ),
                Channel::Opacity => {
                    retarget_slot(&mut self.opacity, preserve, from.opacity, to.opacity, spec, pref)
                }
                Channel::TextColor => {
                    retarget_slot(&mut self.text_color, preserve, from.text_color, to.text_color, spec, pref)
                }
                Channel::Transform => {
                    retarget_slot(&mut self.transform, preserve, from.transform, to.transform, spec, pref)
                }
                Channel::Corners => {
                    // A radius-only transition spec also animates the radii of shaped corners.
                    let spec = || resolve(TransitionProperty::CornerShape).or_else(|| resolve(TransitionProperty::BorderRadius));
                    retarget_corners(&mut self.corners, preserve, from.corners, to.corners, spec, pref)
                }
                Channel::Filter => retarget_filter(&mut self.filter, preserve, from.filter, to.filter, spec, pref),
                Channel::BackdropFilter => retarget_filter(
                    &mut self.backdrop_filter,
                    preserve,
                    from.backdrop_filter,
                    to.backdrop_filter,
                    spec,
                    pref,
                ),
            };
            out.started |= on;
            if cancelled {
                out.cancelled.merge(ch.group());
            }
        }
        out
    }

    /// Advances every channel by `dt_s`, dropping finished ones.
    pub fn step(&mut self, dt_s: f32, pref: MotionPreference) -> ChannelStep {
        let mut out = ChannelStep::default();
        for ch in Channel::ALL {
            let (moved, done) = match ch {
                Channel::Background => step_slot(&mut self.background, dt_s, pref),
                Channel::BorderColor => step_slot(&mut self.border_color, dt_s, pref),
                Channel::BorderRadius => step_slot(&mut self.border_radius, dt_s, pref),
                Channel::Opacity => step_slot(&mut self.opacity, dt_s, pref),
                Channel::TextColor => step_slot(&mut self.text_color, dt_s, pref),
                Channel::Transform => step_slot(&mut self.transform, dt_s, pref),
                Channel::Corners => step_progress(&mut self.corners, dt_s, pref, CornerAnim::step),
                Channel::Filter => step_progress(&mut self.filter, dt_s, pref, FilterAnim::step),
                Channel::BackdropFilter => step_progress(&mut self.backdrop_filter, dt_s, pref, FilterAnim::step),
            };
            if moved {
                if ch.is_composite() {
                    out.composite_moved = true;
                } else {
                    out.paint_moved = true;
                }
            }
            if done {
                out.settled.merge(ch.group());
            }
        }
        out
    }

    /// Lets every channel advance on the next [`Self::step`] (see
    /// [`ChannelAnim::clear_just_started`]).
    pub fn clear_just_started(&mut self) {
        macro_rules! clear {
            ($($f:ident),*) => {$(
                if let Some(a) = self.$f.as_mut() {
                    a.clear_just_started();
                }
            )*};
        }
        clear!(background, border_color, border_radius, opacity, text_color, transform, corners, filter, backdrop_filter);
    }
}
