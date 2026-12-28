//! [`BadgeAnchor`] and [`IndicatorBadge`]: logical-corner notification badges with optional
//! transparent [`MaskImage::cutout_one`] halos punched directly out of the anchor geometry.
//!
//! Unlike opaque border rings that break over gradients, translucent glass, or interactive hover
//! backgrounds, [`BadgeAnchor`] cuts a true transparent circle out of the anchor wrapper using
//! `MaskImage::cutout_one(BoxShape::circle(...))` (`clip_to_box: false`), cleanly intersecting
//! icon strokes, avatars, and outer story rings alike.

use std::borrow::Cow;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_interop::traits::{ReducedMotion, use_trait};
use nativeview_style::{BoxShape, CornerSpec, DimCoord, MaskImage, TypedStyle};
use nativeview_tables::layout_ext::LayoutDirection;
use nativeview_tables::tables::{AriaRole, Overflow, PointerEvents, WhiteSpace};
use nativeview_view::{
    AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Text, View, component,
};

use crate::parts::use_is_rtl;
use crate::theme::{Theme, use_theme};

/// Logical corner on an anchor where a badge is positioned (mirrors horizontally in RTL).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum BadgeAnchorPlacement {
    /// Top inline-end corner (top-right in LTR, top-left in RTL).
    #[default]
    TopEnd,
    /// Bottom inline-end corner (bottom-right in LTR, bottom-left in RTL).
    BottomEnd,
    /// Top inline-start corner (top-left in LTR, top-right in RTL).
    TopStart,
    /// Bottom inline-start corner (bottom-left in LTR, bottom-right in RTL).
    BottomStart,
}

impl BadgeAnchorPlacement {
    /// Returns `true` for top-edge placements (`TopEnd`, `TopStart`).
    #[inline]
    #[must_use]
    pub const fn is_top(self) -> bool {
        matches!(self, Self::TopEnd | Self::TopStart)
    }

    /// Returns `true` for inline-end placements (`TopEnd`, `BottomEnd`).
    #[inline]
    #[must_use]
    pub const fn is_end(self) -> bool {
        matches!(self, Self::TopEnd | Self::BottomEnd)
    }

    /// Computes the `(cx, cy)` cutout circle center in anchor-box responsive coordinates.
    ///
    /// `offset` is `(inline_dx, block_dy)` in logical pixels relative to the anchor's chosen
    /// corner in LTR (`inline_dx < 0` moves inward from `End`; `inline_dx > 0` moves inward from
    /// `Start`; `block_dy > 0` moves downward from `Top`; `block_dy < 0` moves upward from
    /// `Bottom`). When `rtl` is `true`, the horizontal coordinate mirrors via [`DimCoord::mirror`].
    #[inline]
    #[must_use]
    pub const fn cutout_center(self, offset: (f32, f32), rtl: bool) -> (DimCoord, DimCoord) {
        let dx = sanitize_finite(offset.0);
        let dy = sanitize_finite(offset.1);
        let ltr_x = if self.is_end() {
            DimCoord::new(1.0, dx)
        } else {
            DimCoord::new(0.0, dx)
        };
        let cx = if rtl { ltr_x.mirror() } else { ltr_x };
        let cy = if self.is_top() {
            DimCoord::new(0.0, dy)
        } else {
            DimCoord::new(1.0, dy)
        };
        (cx, cy)
    }

    /// Builds the absolute-positioning style placing a circular badge of nominal diameter
    /// `badge_size` so its center coincides with [`Self::cutout_center`].
    #[must_use]
    pub fn badge_inset_style(self, offset: (f32, f32), badge_size: f32, rtl: bool) -> TypedStyle {
        self.badge_inset_style_sized(offset, badge_size, badge_size, rtl)
    }

    /// Builds the absolute-positioning style placing a badge of explicit `(badge_width, badge_height)`
    /// (for example a wide `"99+"` count pill) so its geometric center coincides identically with
    /// [`Self::cutout_center`] in both LTR and RTL.
    #[must_use]
    pub fn badge_inset_style_sized(
        self,
        offset: (f32, f32),
        badge_width: f32,
        badge_height: f32,
        rtl: bool,
    ) -> TypedStyle {
        let dx = sanitize_finite(offset.0);
        let dy = sanitize_finite(offset.1);
        let h = sanitize_positive(badge_height, 10.0);
        let half_w = sanitize_positive(badge_width, h) * 0.5;
        let half_h = h * 0.5;
        let on_right = self.is_end() ^ rtl;
        let edge_inset = if self.is_end() {
            -dx - half_w
        } else {
            dx - half_w
        };

        let mut style = TypedStyle::row()
            .position_absolute()
            .align_items(FlexAlign::Center)
            .justify_content(FlexJustify::Center)
            .pointer_events(PointerEvents::None);
        style = if on_right {
            style.inset_right_px(edge_inset)
        } else {
            style.inset_left_px(edge_inset)
        };
        if self.is_top() {
            style.inset_top_px(dy - half_h)
        } else {
            style.inset_bottom_px(-dy - half_h)
        }
    }
}

/// Semantic color tone for [`IndicatorBadge`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum IndicatorTone {
    /// Theme accent fill (e.g. unread blue notification dot).
    #[default]
    Accent,
    /// Positive / online / live fill (emerald green).
    Success,
    /// Caution / away status fill (amber).
    Warning,
    /// Alert / unread error fill (red).
    Danger,
    /// Subtle neutral status fill.
    Neutral,
    /// Explicit fill color; foreground text contrast is computed automatically.
    Custom(ColorRgba),
}

impl IndicatorTone {
    /// Resolves `(fill_bg, on_fill_fg)` against the active [`Theme`].
    #[must_use]
    pub fn resolve(self, theme: &Theme) -> (ColorRgba, ColorRgba) {
        let fill = match self {
            Self::Accent => theme.status.accent.solid,
            Self::Success => theme.status.success.solid,
            Self::Warning => theme.status.warning.solid,
            Self::Danger => theme.status.danger.solid,
            Self::Neutral => theme.neutral_tone().solid,
            Self::Custom(c) => c,
        };
        let fg = match self {
            Self::Accent => theme.status.accent.on_solid,
            Self::Success => theme.status.success.on_solid,
            Self::Warning => theme.status.warning.on_solid,
            Self::Danger => theme.status.danger.on_solid,
            Self::Neutral => theme.neutral_tone().on_solid,
            Self::Custom(c) => {
                nativeview_style::best_foreground(c, ColorRgba::WHITE, ColorRgba::BLACK)
            }
        };
        (fill, fg)
    }
}

#[inline]
const fn sanitize_finite(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

#[inline]
const fn sanitize_positive(v: f32, fallback: f32) -> f32 {
    if v.is_finite() && v > 0.0 {
        v
    } else {
        fallback
    }
}

/// Resolves the effective cutout circle radius from explicit `cutout_radius`, or from
/// `badge_size * 0.5 + cutout_gap`, returning `None` when hidden or unset.
#[must_use]
pub fn resolve_cutout_radius(
    visible: bool,
    badge_size: f32,
    cutout_radius: Option<f32>,
    cutout_gap: Option<f32>,
) -> Option<f32> {
    if !visible {
        return None;
    }
    if let Some(r) = cutout_radius
        && r.is_finite()
        && r > 0.0
    {
        return Some(r);
    }
    if let Some(gap) = cutout_gap
        && gap.is_finite()
        && gap > 0.0
    {
        return Some(sanitize_positive(badge_size, 10.0) * 0.5 + gap);
    }
    None
}

/// Builds the circular or stadium cutout [`BoxShape`] centered at `placement.cutout_center(...)`.
///
/// For circular dot badges (`badge_width` unset or `<= badge_size`), emits a [`BoxShape::Circle`].
/// For wider count pills (`badge_width > badge_size`, e.g. `"99+"`), emits a centered responsive
/// stadium [`BoxShape::Inset`] preserving uniform halo clearance around the entire pill.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn resolve_cutout_shape(
    placement: BadgeAnchorPlacement,
    offset: (f32, f32),
    badge_size: f32,
    badge_width: Option<f32>,
    cutout_radius: Option<f32>,
    cutout_gap: Option<f32>,
    visible: bool,
    rtl: bool,
) -> Option<BoxShape> {
    let r = resolve_cutout_radius(visible, badge_size, cutout_radius, cutout_gap)?;
    let (cx, cy) = placement.cutout_center(offset, rtl);
    let h = sanitize_positive(badge_size, 10.0);
    if let Some(pill_w) = badge_width.filter(|v| v.is_finite() && *v > h) {
        let rx = r + (pill_w - h) * 0.5;
        let ry = r;
        Some(BoxShape::Inset {
            top: DimCoord::new(cy.pct, cy.px - ry),
            right: DimCoord::new(1.0 - cx.pct, -cx.px - rx),
            bottom: DimCoord::new(1.0 - cy.pct, -cy.px - ry),
            left: DimCoord::new(cx.pct, cx.px - rx),
            corners: [CornerSpec::round(ry); 4],
        })
    } else {
        Some(BoxShape::circle(cx, cy, r))
    }
}

/// Formats a numeric badge count with an upper overflow cap (e.g. `120` with `max = 99` -> `"99+"`).
#[must_use]
pub fn format_badge_count(count: u32, max_count: u32) -> String {
    let cap = max_count.max(1);
    if count > cap {
        format!("{cap}+")
    } else {
        count.to_string()
    }
}

#[cfg(feature = "motion")]
fn halo_pulse_animation() -> nativeview_motion::AnimationSpec {
    use nativeview_motion::{AnimationSpec, KeyframeStep, ReducedMotionBehavior};
    AnimationSpec::new(
        "nv-indicator-halo-pulse",
        1800,
        [
            KeyframeStep::at(0.0).scale(0.92).opacity(0.62),
            KeyframeStep::at(0.55).scale(1.18).opacity(0.24),
            KeyframeStep::at(1.0).scale(0.92).opacity(0.62),
        ],
    )
    .infinite()
    .reduced_motion(ReducedMotionBehavior::Pause)
}

/// Crisp circular status dot or compact numeric count pill, with an optional concentric halo ring
/// (`pulse`) that automatically pauses under [`ReducedMotion`].
#[component]
#[allow(clippy::too_many_arguments)]
pub fn IndicatorBadge(
    /// Semantic or custom color tone.
    #[prop(default)]
    tone: Prop<IndicatorTone>,
    /// Diameter of a dot (or height of a count pill) in logical pixels.
    #[prop(default = 10.0)]
    size: Prop<f32>,
    /// Optional numeric counter; when `None`, renders a solid dot.
    #[prop(default)]
    count: OptProp<u32>,
    /// Maximum count displayed before clamping to `"{max_count}+"`.
    #[prop(default = 99)]
    max_count: Prop<u32>,
    /// Renders a translucent concentric halo ring around the dot (animates when `motion` is
    /// enabled and `ReducedMotion` is off; remains a crisp static halo otherwise).
    #[prop(default = false)]
    pulse: Prop<bool>,
    /// Explicit screen-reader label; when `None` and `count` is `None`, the dot is decorative
    /// (`aria-hidden`).
    #[prop(default)]
    accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let has_halo_node = pulse.is_reactive() || pulse.get();
    let has_count_node = count.is_reactive() || count.get().is_some();

    let (tone, size, count) = (tone.into_copy(), size.into_copy(), count.into_copy());
    let (max_count, pulse) = (max_count.into_copy(), pulse.into_copy());
    let (a11y_label, nv_style) = (accessibility_label.into_copy(), nv_style.into_copy());

    let is_decorative = move || a11y_label.get().is_none() && count.get().is_none();
    let role = OptProp::Derived(Box::new(move || {
        (!is_decorative()).then_some(AriaRole::Status)
    }));
    let resolved_label = OptTextProp::Derived(Box::new(move || {
        a11y_label.get().or_else(|| {
            count
                .get()
                .map(|n| Cow::Owned(format_badge_count(n, max_count.get())))
        })
    }));

    let mut root = Node::new()
        .test_id(test_id)
        .data_slot("indicator-badge")
        .with(with)
        .aria(
            AriaProps::new()
                .role(role)
                .label(resolved_label)
                .hidden(is_decorative),
        )
        .style(move || {
            let d = sanitize_positive(size.get(), 10.0);
            let has_count = count.get().is_some();
            let (fill, fg) = tone.get().resolve(&use_theme());
            let mut st = TypedStyle::row()
                .position_relative()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .flex_shrink(0.0)
                .min_height_px(d)
                .radius(999.0)
                .bg(fill)
                .color(fg)
                .overflow(Overflow::Visible);
            st = if has_count {
                st.min_width_px(d).padding_x((d * 0.28).max(3.5))
            } else {
                st.width_px(d)
            };
            st.merge_opt(nv_style.get().as_ref())
        });

    if has_halo_node {
        let halo = Node::new()
            .aria(AriaProps::new().hidden(true))
            .data_slot("indicator-badge-halo")
            .style(move || {
                let active = pulse.get() && count.get().is_none();
                let d = sanitize_positive(size.get(), 10.0);
                let halo_d = d * 1.95;
                let inset = -(halo_d - d) * 0.5;
                let (fill, _) = tone.get().resolve(&use_theme());
                let alpha = if use_trait::<ReducedMotion>() { 72 } else { 88 };
                TypedStyle::new()
                    .position_absolute()
                    .inset_top_px(inset)
                    .inset_left_px(inset)
                    .width_px(halo_d)
                    .min_height_px(halo_d)
                    .radius(999.0)
                    .bg(fill.with_alpha(alpha))
                    .opacity(if active { 1.0 } else { 0.0 })
                    .pointer_events(PointerEvents::None)
            });
        #[cfg(feature = "motion")]
        let halo = halo.when(
            move || pulse.get() && count.get().is_none(),
            || nativeview_motion::animate_modifier(halo_pulse_animation()),
        );
        root = root.child(halo);
    }

    if has_count_node {
        root = root.child(
            Text(move || {
                count
                    .get()
                    .map(|n| format_badge_count(n, max_count.get()))
                    .unwrap_or_default()
            })
            .aria(AriaProps::new().hidden(true))
            .style(move || {
                let d = sanitize_positive(size.get(), 10.0);
                let (_, fg) = tone.get().resolve(&use_theme());
                TypedStyle::new()
                    .font_size((d * 0.62).max(9.0))
                    .line_height_ratio(1.0)
                    .font_weight(700)
                    .color(fg)
                    .white_space(WhiteSpace::NoWrap)
                    .tabular_nums()
            }),
        );
    }

    root
}

/// Anchors a `badge` onto a logical corner of `anchor`, optionally punching a true transparent
/// circular or stadium cutout out of `anchor` via [`MaskImage::cutout_one`].
///
/// Because `MaskImage::cutout_one` preserves geometry outside the cutout (`clip_to_box: false`),
/// the cutout cleanly intersects icon strokes, circular avatars, and outer story rings alike,
/// exposing whatever surface or shader sits behind the anchor with zero opaque border hacks.
///
/// For circular dot badges, only `badge_size` is needed. For wider numeric count pills (such as
/// `"99+"`), pass `badge_width` so both the overlay pill and its stadium cutout remain centered
/// on `cutout_center`.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn BadgeAnchor(
    /// The underlying icon, avatar, or control being annotated.
    anchor: AnyView,
    /// The floating badge view (for example an [`IndicatorBadge`]).
    badge: AnyView,
    /// Logical corner where `badge` sits (automatically mirrors in RTL).
    #[prop(default)]
    placement: Prop<BadgeAnchorPlacement>,
    /// `(inline_dx, block_dy)` offset in logical px from the chosen anchor corner.
    #[prop(default = (0.0, 0.0))]
    offset: Prop<(f32, f32)>,
    /// Nominal diameter/height of `badge` in logical px (aligns badge center with cutout center).
    #[prop(default = 10.0)]
    badge_size: Prop<f32>,
    /// Optional explicit badge width in logical px for wide count pills (`> badge_size`), keeping
    /// the pill centered on the cutout and emitting a matching stadium cutout.
    #[prop(default)]
    badge_width: OptProp<f32>,
    /// Explicit transparent cutout circle radius in logical px (takes precedence over `cutout_gap`).
    #[prop(default)]
    cutout_radius: OptProp<f32>,
    /// Transparent halo gap around `badge` in logical px (`radius = badge_size * 0.5 + cutout_gap`).
    #[prop(default)]
    cutout_gap: OptProp<f32>,
    /// Controls badge visibility; when `false`, both the badge and the anchor cutout are removed.
    #[prop(default = true)]
    visible: Prop<bool>,
    /// Optional explicit layout direction override; defaults to ambient locale direction.
    #[prop(default)]
    direction: OptProp<LayoutDirection>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let (placement, offset, badge_size, badge_width) = (
        placement.into_copy(),
        offset.into_copy(),
        badge_size.into_copy(),
        badge_width.into_copy(),
    );
    let (cutout_radius, cutout_gap, visible) = (
        cutout_radius.into_copy(),
        cutout_gap.into_copy(),
        visible.into_copy(),
    );
    let (direction, nv_style) = (direction.into_copy(), nv_style.into_copy());

    let anchor_layer = Node::new()
        .data_slot("badge-anchor-content")
        .style(move || {
            let rtl = use_is_rtl(direction.get());
            let mut st = TypedStyle::row()
                .position_relative()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .overflow(Overflow::Visible);
            if let Some(shape) = resolve_cutout_shape(
                placement.get(),
                offset.get(),
                badge_size.get(),
                badge_width.get(),
                cutout_radius.get(),
                cutout_gap.get(),
                visible.get(),
                rtl,
            ) {
                st = st.mask_image(MaskImage::cutout_one(shape));
            } else {
                st = st.mask_none();
            }
            st
        })
        .child(anchor);

    let badge_layer = Node::new()
        .data_slot("badge-anchor-overlay")
        .aria(AriaProps::new().hidden(move || !visible.get()))
        .style(move || {
            let rtl = use_is_rtl(direction.get());
            let h = badge_size.get();
            let w = badge_width.get().unwrap_or(h);
            let mut st = placement
                .get()
                .badge_inset_style_sized(offset.get(), w, h, rtl)
                .z_index(1);
            if !visible.get() {
                st = st.opacity(0.0);
            }
            st
        })
        .child(badge);

    Node::new()
        .test_id(test_id)
        .data_slot("badge-anchor")
        .with(with)
        .style(move || {
            let mut st = TypedStyle::row()
                .position_relative()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .flex_shrink(0.0)
                .overflow(Overflow::Visible);
            if let Some(dir) = direction.get() {
                st = st.direction(dir);
            }
            st.merge_opt(nv_style.get().as_ref())
        })
        .children((anchor_layer, badge_layer))
}

#[cfg(test)]
mod tests;
