//! Themed cross-platform media, linking, data & live-time display primitives: `Image`, `Link`,
//! `Gauge`, `Dial`, `Progress`, `DateText`, and `ChartView`.
//!
//! Each component writes its standalone capability table (`nv.image`, `nv.link`, `nv.gauge`,
//! `nv.progress`, `nv.date_text`, `nv.chart`) directly into `NodeStore` and composes caller
//! [`crate::ModifierList`]s via `.with(with)` with zero extra wrapper nodes.

#[cfg(feature = "animated-icons")]
pub mod animated_icon;
pub mod attributed_text;
pub mod avatar;
pub mod badge_anchor;
#[cfg(feature = "charts")]
pub mod chart;
#[cfg(feature = "dial")]
pub mod dial;

/// Thin-rail stroke width in high-contrast mode when a full-weight fill sits over a dial track.
#[cfg(any(feature = "dial", feature = "gauge", feature = "svg"))]
#[inline]
pub(crate) fn high_contrast_rail_width(thickness: f32) -> f32 {
    (thickness * 0.25).clamp(2.0, 3.5).min(thickness * 0.45)
}
#[cfg(feature = "gauge")]
pub mod gauge;
#[cfg(feature = "icons")]
pub mod icon;
#[cfg(feature = "icons")]
pub mod icon_tile;
pub mod indicators;
pub mod linkified_text;
#[cfg(feature = "progress")]
pub mod progress;

#[cfg(feature = "linking")]
use crate::parts::cursor_pointer_spec;
#[cfg(feature = "image")]
use nativeview_abi::ColorRgba;
#[cfg(feature = "linking")]
use nativeview_abi::InteractionEvent;
#[cfg(feature = "charts")]
pub use nativeview_charts::{
    AxisFormat, AxisScale, ChartColorSlot, ChartEvent, ChartHeatmapCell, ChartHit, ChartHoverEvent,
    ChartKind, ChartPalette, ChartPoint, ChartReferenceLine, ChartSelection, ChartSeries,
    ChartSeriesKind, ChartSpec, ChartTreemapGroup, ChartTreemapItem, ChartYAxis, LiveChartConfig,
    LiveChartRing, TreemapWeighting,
};
#[cfg(feature = "image")]
pub use nativeview_image::{Framing, ImageFit, ImageSampling, ImageSrc, ObjectPosition, ViewBox};
#[cfg(feature = "image")]
use nativeview_image::{ImageFlags, ImageValue};
#[cfg(feature = "linking")]
use nativeview_linking::DirectLinkingClient;
#[cfg(feature = "linking")]
use nativeview_linking::spec::LinkingBackend as GeneratedLinkingBackend;
#[cfg(feature = "linking")]
pub use nativeview_linking::{LinkRel, LinkTarget, LinkValue, LinkingBackend, LinkingService};
#[cfg(feature = "image")]
use nativeview_reactive::LocalSignal;
#[cfg(any(feature = "linking", feature = "image"))]
use nativeview_reactive::Callback;
#[cfg(feature = "linking")]
use nativeview_reactive::untrack;
#[cfg(feature = "image")]
use nativeview_reactive::{Memo, ReadSignal};
#[cfg(feature = "linking")]
use nativeview_reactive::{provide_context, try_use_context};
#[cfg(feature = "image")]
use nativeview_store::Rgba;
#[cfg(any(feature = "linking", feature = "image"))]
use nativeview_style::TypedStyle;
#[cfg(feature = "image")]
use nativeview_style::{CornerRadiusMode, CornerShapeKind, S_BORDER_RADIUS, S_CORNER_RADIUS_MODE};
#[cfg(any(feature = "linking", feature = "image"))]
use nativeview_tables::tables::AriaRole;
#[cfg(feature = "image")]
use nativeview_tables::tables::{BoxShadow, CornerCurve, PointerEvents};
#[cfg(feature = "image")]
use nativeview_view::{CustomEventModifier, IntoProp, LeafNode};
#[cfg(feature = "linking")]
use nativeview_view::{AnyModifier, TextProp, table_fn};
#[cfg(any(feature = "linking", feature = "image"))]
use nativeview_view::{AnyView, Node};
#[cfg(any(feature = "linking", feature = "image"))]
use nativeview_view::{
    AriaProps, ModifierList, OptProp, OptTextProp, Prop, View, component, table_value,
};
#[cfg(feature = "image")]
use std::borrow::Cow;
#[cfg(feature = "image")]
use std::rc::Rc;

pub use self::attributed_text::{
    AttributedText, DiffSpan, DiffSpanKind, SpanIndicator, TextSpan, TextSpanTone,
};
pub use self::avatar::{
    Avatar, AvatarGroup, AvatarItem, AvatarRing, initials, overlap_cutout_shape,
};
pub use self::badge_anchor::{
    BadgeAnchor, BadgeAnchorPlacement, IndicatorBadge, IndicatorTone, format_badge_count,
    resolve_cutout_radius, resolve_cutout_shape,
};
pub use self::linkified_text::LinkifiedText;
/// Semantic size scale shared by `Icon` and `AnimatedIcon` (automatically scaled with Dynamic
/// Type via `Theme::scaled_control_px`).
#[cfg(any(feature = "icons", feature = "animated-icons"))]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum IconSize {
    /// 12px base.
    Xs,
    /// 16px base (inline text / compact controls).
    Sm,
    /// 20px base (default UI icon size).
    #[default]
    Md,
    /// 24px base (toolbar / header / primary actions).
    Lg,
    /// 32px base (empty states / prominent callouts).
    Xl,
    /// Explicit base pixel dimension.
    Px(f32),
}

#[cfg(any(feature = "icons", feature = "animated-icons"))]
impl IconSize {
    /// Base logical pixel dimension before Dynamic Type scaling.
    #[inline]
    #[must_use]
    pub const fn base_px(self) -> f32 {
        match self {
            Self::Xs => 12.0,
            Self::Sm => 16.0,
            Self::Md => 20.0,
            Self::Lg => 24.0,
            Self::Xl => 32.0,
            Self::Px(px) => px,
        }
    }

    #[inline]
    pub(crate) fn resolved_px(self, theme: &crate::theme::Theme) -> f32 {
        let base = self.base_px();
        theme.scaled_control_px(if base.is_finite() && base > 0.0 {
            base
        } else {
            20.0
        })
    }
}

#[cfg(feature = "animated-icons")]
pub use self::animated_icon::{
    AnimatedIcon, AnimatedIconDef, AnimatedIconFlags, AnimatedIconPack, AnimatedIconRegistry,
    AnimatedIconSource, AnimatedIconTrigger, IconRenderingMode, IconStyleVariant,
    OwnedAnimatedIconPack, ResolvedAnimatedIcon, StaticAnimatedIconPack, compile_icon_slots,
    provide_animated_icon_registry,
};
#[cfg(feature = "charts")]
pub use self::chart::{ChartTooltipContext, ChartView};
#[cfg(feature = "dial")]
pub use self::dial::{Dial, DialMarker, DialPaint, DialScale, DialShape, GradientStop};
#[cfg(feature = "icons")]
pub use self::icon::{
    Icon, IconDef, IconFlags, IconPack, IconRegistry, IconSource, OwnedIconPack, ResolvedIcon,
    StaticIconPack, icon_modifier, provide_icon_registry, themed_icon,
};
#[cfg(feature = "icons")]
pub use self::icon_tile::{IconTile, IconTilePalette, IconTileTone};
#[cfg(feature = "date-text")]
pub use self::indicators::{DateText, DateTextMode, RelativeTimestampStyle};
#[cfg(feature = "gauge")]
pub use self::indicators::{Gauge, GaugeStyle};
#[cfg(feature = "progress")]
pub use self::indicators::{NativeProgress, Progress, ProgressValue};
#[cfg(feature = "linking")]
use crate::components::interactive::InteractionProps;

/// [`AnyModifier`] attaching `nv.link` (`nativeview_linking::Link`) onto any node with zero extra
/// wrapper nodes.
#[cfg(feature = "linking")]
#[inline]
pub fn link_modifier(href: impl Into<String>, target: LinkTarget, rel: LinkRel) -> AnyModifier {
    let row = LinkValue {
        href: href.into(),
        target,
        rel,
    };
    AnyModifier::new(table_fn(move |tx, node| {
        row.write(tx, node);
    }))
}

/// Convenience shorthand for [`link_modifier`] with default target and empty `rel`.
#[cfg(feature = "linking")]
#[inline]
pub fn link_href_modifier(href: impl Into<String>) -> AnyModifier {
    link_modifier(href, LinkTarget::Default, LinkRel::EMPTY)
}

/// Provides a [`LinkingService`] into the current reactive scope for [`Link`] and
/// [`open_external_url`].
#[cfg(feature = "linking")]
#[inline]
pub fn provide_linking_backend(service: LinkingService) {
    provide_context(service);
}

/// Opens a safe external hyperlink (`http://`, `https://`, `mailto:`, `tel:`) via the registered
/// `nativeview-linking` backend:
///
/// 1. Reactive context [`LinkingService`] (via [`provide_linking_backend`]),
/// 2. The window's host, or the app-wide host registry (`DirectHostHandle::client`).
///
/// Rejects unsafe or non-external URLs and no-ops gracefully (returning `false`) when no linking
/// backend is registered.
#[cfg(feature = "linking")]
pub fn open_external_url(url: &str) -> bool {
    let Ok(url) = nativeview_linking::validate_external_link_url(url) else {
        return false;
    };
    if let Some(service) = try_use_context::<LinkingService>() {
        return service.open_url(url).is_ok();
    }
    nativeview_app::use_direct_host()
        .client::<DirectLinkingClient>()
        .is_some_and(|client| GeneratedLinkingBackend::open_url(&*client, url).is_ok())
}

/// Returns a [`ModifierList`] attaching a native `InteractionEvent::Press` listener opening `href`
/// via [`open_external_url`] when `href` is a safe external URL on non-Web hosts (empty on browser
/// Web targets, where `<a href>` uses native browser navigation).
#[cfg(feature = "linking")]
pub fn external_link_modifier(href: &str) -> ModifierList {
    if !nativeview_style::PlatformKind::runtime().is_web()
        && nativeview_linking::is_safe_external_link_url(href)
    {
        let ext_url = href.to_owned();
        return ModifierList::new().with(nativeview_view::TypedEventModifier::<
            nativeview_tables::tables::Interaction,
        > {
            event: InteractionEvent::Press,
            listener: std::rc::Rc::new(move |_| {
                open_external_url(&ext_url);
            }),
        });
    }
    ModifierList::new()
}

/// Cross-platform hyperlink (`nv.link`) backed by `nativeview-linking`.
///
/// Attaches [`nativeview_linking::Link`], `Interaction { cursor: Pointer, focusable: true }`, and
/// `Accessibility { role: Some(AriaRole::Link) }` on a single node, composing caller modifiers via
/// `with`. When `on_press` is `None` on native targets and `href` is a safe external URL, attaches
/// a default press handler calling [`open_external_url`].
#[cfg(feature = "linking")]
#[component]
pub fn Link(
    href: TextProp,
    #[prop(default)] target: Prop<LinkTarget>,
    #[prop(default)] rel: Prop<LinkRel>,
    #[prop(optional, strip_option, into)] on_press: Option<Callback<()>>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] accessibility_hint: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let href_copy = href.into_copy();
    let target_copy = target.into_copy();
    let rel_copy = rel.into_copy();
    let nv_style = nv_style.into_copy();

    let link_prop =
        if !href_copy.is_reactive() && !target_copy.is_reactive() && !rel_copy.is_reactive() {
            Prop::Static(LinkValue {
                href: href_copy.get().into_owned(),
                target: target_copy.get(),
                rel: rel_copy.get(),
            })
        } else {
            Prop::Derived(Box::new(move || LinkValue {
                href: href_copy.get().into_owned(),
                target: target_copy.get(),
                rel: rel_copy.get(),
            }))
        };

    let mut node = Node::new()
        .test_id(test_id)
        .aria(
            AriaProps::new()
                .role(AriaRole::Link)
                .label(accessibility_label)
                .hint(accessibility_hint),
        )
        .with(InteractionProps::new().focusable(true))
        .with(table_value::<LinkValue, _>(link_prop))
        .class(cursor_pointer_spec())
        .style_opt(nv_style)
        .with(with);

    if let Some(cb) = on_press {
        node = node.on_press(move |_| {
            let _ = cb.try_call(());
        });
    } else if !nativeview_style::PlatformKind::runtime().is_web() {
        let is_external = Prop::Derived(Box::new(move || {
            href_copy.with(|s| nativeview_linking::is_safe_external_link_url(s.as_ref()))
        }));
        node = node.when(is_external, move || nativeview_view::TypedEventModifier::<
            nativeview_tables::tables::Interaction,
        > {
            event: InteractionEvent::Press,
            listener: std::rc::Rc::new(move |_| {
                let url = untrack(|| href_copy.get());
                open_external_url(url.as_ref());
            }),
        });
    }

    node.child(children)
}

#[cfg(feature = "image")]
#[doc(hidden)]
pub struct ImageSrcStrMarker;
#[cfg(feature = "image")]
#[doc(hidden)]
pub struct ImageSrcStringMarker;
#[cfg(feature = "image")]
#[doc(hidden)]
pub struct ImageSrcCowMarker;
#[cfg(feature = "image")]
#[doc(hidden)]
pub struct ImageSrcLocalStringMarker;
#[cfg(feature = "image")]
#[doc(hidden)]
pub struct ImageSrcReadStringMarker;
#[cfg(feature = "image")]
#[doc(hidden)]
pub struct ImageSrcMemoStringMarker;

#[cfg(feature = "image")]
impl IntoProp<ImageSrc, ImageSrcStrMarker> for &str {
    #[inline]
    fn into_prop(self) -> Prop<ImageSrc> {
        Prop::Static(ImageSrc::from(self))
    }
}

#[cfg(feature = "image")]
impl IntoProp<ImageSrc, ImageSrcStringMarker> for String {
    #[inline]
    fn into_prop(self) -> Prop<ImageSrc> {
        Prop::Static(ImageSrc::from(self))
    }
}

#[cfg(feature = "image")]
impl IntoProp<ImageSrc, ImageSrcCowMarker> for Cow<'static, str> {
    #[inline]
    fn into_prop(self) -> Prop<ImageSrc> {
        Prop::Static(ImageSrc::from(self.into_owned()))
    }
}

#[cfg(feature = "image")]
impl IntoProp<ImageSrc, ImageSrcLocalStringMarker> for LocalSignal<String> {
    #[inline]
    fn into_prop(self) -> Prop<ImageSrc> {
        Prop::Derived(Box::new(move || ImageSrc::from(self.get())))
    }
}

#[cfg(feature = "image")]
impl IntoProp<ImageSrc, ImageSrcReadStringMarker> for ReadSignal<String> {
    #[inline]
    fn into_prop(self) -> Prop<ImageSrc> {
        Prop::Derived(Box::new(move || ImageSrc::from(self.get())))
    }
}

#[cfg(feature = "image")]
impl IntoProp<ImageSrc, ImageSrcMemoStringMarker> for Memo<String> {
    #[inline]
    fn into_prop(self) -> Prop<ImageSrc> {
        Prop::Derived(Box::new(move || ImageSrc::from(self.get())))
    }
}

/// Cross-platform raster image (`nv.image`) backed by `nativeview-image`.
///
/// Set `inset_ring: true` to layer a subtle 1 px polarity-aware translucent inset hairline ring
/// above opaque imagery (matching [`Avatar`]'s `inset_ring`); static `false` (the default) emits
/// zero extra wrapper nodes.
#[cfg(feature = "image")]
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Image(
    src: Prop<ImageSrc>,
    #[prop(default)] alt: OptTextProp,
    #[prop(default = ImageFit::Cover)] fit: Prop<ImageFit>,
    #[prop(default = ObjectPosition::CENTER)] position: Prop<ObjectPosition>,
    #[prop(default = ViewBox::FULL)] view_box: Prop<ViewBox>,
    #[prop(default = ImageSampling::Auto)] sampling: Prop<ImageSampling>,
    #[prop(default)] tint: OptProp<ColorRgba>,
    #[prop(default)] intrinsic_width: OptProp<u16>,
    #[prop(default)] intrinsic_height: OptProp<u16>,
    /// Optional responsive `srcset` descriptor list (validated and sanitized per URL policy).
    #[prop(default)]
    srcset: OptTextProp,
    /// Optional CSS `sizes` slot list paired with width-descriptor `srcset`.
    #[prop(default)]
    sizes: OptTextProp,
    /// Optional low-res / data-URI blur-up placeholder shown while the primary image loads.
    #[prop(default)]
    placeholder_uri: OptTextProp,
    /// Enables smooth blur-up reveal from `placeholder_uri` (honoring reduced motion).
    #[prop(default = false)]
    blur_up: Prop<bool>,
    /// Opts into deferred viewport loading (`loading="lazy"` on Web).
    #[prop(default = false)]
    lazy: Prop<bool>,
    /// Renders a subtle 1 px polarity-aware semi-transparent inset perimeter hairline ring above
    /// opaque imagery so light edges remain distinct without hard outer borders.
    #[prop(default = false)]
    inset_ring: Prop<bool>,
    /// Optional callback invoked when the image source fails to load or decode.
    #[prop(optional, strip_option, into)]
    on_error: Option<Callback<()>>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let needs_ring_overlay = inset_ring.is_reactive() || inset_ring.get();
    let src_copy = src.into_copy();
    let alt_copy = alt.into_copy();
    let fit_copy = fit.into_copy();
    let position_copy = position.into_copy();
    let view_box_copy = view_box.into_copy();
    let sampling_copy = sampling.into_copy();
    let tint_copy = tint.into_copy();
    let iw_copy = intrinsic_width.into_copy();
    let ih_copy = intrinsic_height.into_copy();
    let srcset_copy = srcset.into_copy();
    let sizes_copy = sizes.into_copy();
    let placeholder_copy = placeholder_uri.into_copy();
    let blur_up_copy = blur_up.into_copy();
    let lazy_copy = lazy.into_copy();
    let inset_ring_copy = inset_ring.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let role_prop = OptProp::Derived(Box::new(move || {
        let decorative = alt_copy.get().as_deref() == Some("") && a11y_copy.get().is_none();
        Some(if decorative {
            AriaRole::Presentation
        } else {
            AriaRole::Image
        })
    }));
    let label_prop = OptTextProp::Derived(Box::new(move || {
        a11y_copy
            .get()
            .or_else(|| alt_copy.get().filter(|s| !s.is_empty()))
    }));

    let row_prop = Prop::Derived(Box::new(move || {
        let src_opt = match src_copy.get() {
            ImageSrc::Url(u) if u.is_empty() => None,
            other => Some(other),
        };
        let flags = ImageFlags::NONE
            .with(ImageFlags::BLUR_UP, blur_up_copy.get())
            .with(ImageFlags::LAZY_LOAD, lazy_copy.get());
        let mut val = ImageValue {
            src: src_opt,
            alt: alt_copy.get().map(Cow::into_owned).unwrap_or_default(),
            sampling: sampling_copy.get(),
            tint: tint_copy.get().map(Rgba::from),
            intrinsic_width: iw_copy.get(),
            intrinsic_height: ih_copy.get(),
            ..ImageValue::default()
        }
        .with_framing(
            Framing::new(fit_copy.get())
                .with_position(position_copy.get())
                .with_view_box(view_box_copy.get()),
        )
        .with_image_flags(flags);
        if let Some(ss) = srcset_copy.get() {
            val = val.with_validated_srcset(ss.as_ref());
        }
        if let Some(sz) = sizes_copy.get() {
            val = val.with_validated_sizes(sz.as_ref());
        }
        if let Some(ph) = placeholder_copy.get() {
            val = val.with_validated_placeholder_uri(ph.as_ref());
        }
        val
    }));

    let mut media_mods = ModifierList::new();
    if let Some(cb) = on_error {
        media_mods.push(CustomEventModifier {
            name: Cow::Borrowed("error"),
            listener: Rc::new(move |_| cb.call(())),
        });
    }

    if !needs_ring_overlay {
        return AnyView::new(
            LeafNode::new()
                .test_id(test_id)
                .aria(AriaProps::new().role(role_prop).label(label_prop))
                .with(table_value::<ImageValue, _>(row_prop))
                .style(move || nv_style_copy.get().unwrap_or_default())
                .with(media_mods)
                .with(with),
        );
    }

    let media = LeafNode::new()
        .data_slot("image-media")
        .aria(AriaProps::new().role(role_prop).label(label_prop))
        .with(table_value::<ImageValue, _>(row_prop))
        .style(TypedStyle::new().width_pct(100.0).height_pct(100.0))
        .with(media_mods);

    let ring_overlay = Node::new()
        .aria(AriaProps::new().hidden(true))
        .data_slot("image-inset-ring")
        .style(move || {
            let mut st = TypedStyle::new()
                .position_absolute()
                .inset_top_px(0.0)
                .inset_left_px(0.0)
                .width_pct(100.0)
                .height_pct(100.0)
                .pointer_events(PointerEvents::None);
            let mut copied_radius = false;
            if let Some(ref outer) = nv_style_copy.get() {
                let s = outer.style();
                let mask = outer.style_mask().bits();
                if s.corner_radius_mode == CornerRadiusMode::Concentric {
                    st = st.rounded_concentric_min(s.border_radius);
                    copied_radius = true;
                } else if (mask & (S_BORDER_RADIUS | S_CORNER_RADIUS_MODE)) != 0
                    || s.border_radius > 0.0
                {
                    st = st.radius(s.border_radius);
                    copied_radius = true;
                }
                if s.corner_shape != CornerShapeKind::Round {
                    st = st.corner_shape_kind(s.corner_shape);
                }
                if s.corner_curve != CornerCurve::Circular {
                    st = st.corner_curve(s.corner_curve);
                }
                if let Some(shape) = outer.extra().and_then(|e| e.border_shape.as_ref()) {
                    st = st.border_shape(shape.clone());
                    copied_radius = true;
                }
            }
            if !copied_radius {
                st = st.rounded_concentric();
            }
            if inset_ring_copy.get() {
                let rim = if crate::theme::use_theme().is_dark() {
                    Rgba::new(255, 255, 255, 34)
                } else {
                    Rgba::new(0, 0, 0, 24)
                };
                st = st.box_shadows([BoxShadow::new(0.0, 0.0, 0.0, rim).spread(1.0).inset()]);
            } else {
                st = st.box_shadows([]);
            }
            st
        });

    AnyView::new(
        Node::new()
            .test_id(test_id)
            .data_slot("image-frame")
            .style(move || {
                TypedStyle::new()
                    .position_relative()
                    .overflow_clip()
                    .merge_opt(nv_style_copy.get().as_ref())
            })
            .with(with)
            .children((media, ring_overlay)),
    )
}

#[cfg(all(test, feature = "image", feature = "charts", feature = "linking"))]
mod tests;
