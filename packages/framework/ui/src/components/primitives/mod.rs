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
#[cfg(feature = "dial")]
pub mod dial;
#[cfg(feature = "gauge")]
pub mod gauge;
#[cfg(feature = "icons")]
pub mod icon;
pub mod indicators;
#[cfg(feature = "progress")]
pub mod progress;

#[cfg(any(feature = "image", feature = "charts"))]
use std::borrow::Cow;
#[cfg(feature = "image")]
use nativeview_abi::ColorRgba;
#[cfg(any(feature = "linking", feature = "charts"))]
use nativeview_abi::InteractionEvent;
#[cfg(feature = "charts")]
use nativeview_charts::ChartValue;
#[cfg(feature = "charts")]
pub use nativeview_charts::{
    AxisFormat, AxisScale, ChartColorSlot, ChartEvent, ChartHeatmapCell, ChartKind, ChartPalette,
    ChartPoint, ChartReferenceLine, ChartSelection, ChartSeries, ChartSpec, ChartTreemapGroup,
    ChartTreemapItem, TreemapWeighting,
};
#[cfg(feature = "image")]
use nativeview_image::ImageValue;
#[cfg(feature = "image")]
pub use nativeview_image::{Framing, ImageFit, ImageSampling, ImageSrc, ObjectPosition, ViewBox};
#[cfg(feature = "linking")]
use nativeview_linking::spec::LinkingBackend as GeneratedLinkingBackend;
#[cfg(feature = "linking")]
use nativeview_linking::DirectLinkingClient;
#[cfg(feature = "linking")]
pub use nativeview_linking::{LinkRel, LinkValue, LinkTarget, LinkingBackend, LinkingService};
#[cfg(feature = "linking")]
use nativeview_reactive::{provide_context, try_use_context};
#[cfg(any(feature = "linking", feature = "charts"))]
use nativeview_reactive::{untrack, Callback};
#[cfg(any(feature = "charts", feature = "image"))]
use nativeview_reactive::LocalSignal;
#[cfg(feature = "image")]
use nativeview_reactive::{Memo, ReadSignal};
#[cfg(feature = "image")]
use nativeview_store::Rgba;
#[cfg(any(feature = "linking", feature = "image", feature = "charts"))]
use nativeview_style::TypedStyle;
#[cfg(any(feature = "linking", feature = "image", feature = "charts"))]
use nativeview_tables::tables::AriaRole;
#[cfg(feature = "linking")]
use crate::parts::cursor_pointer_spec;
#[cfg(feature = "linking")]
use nativeview_view::{table_fn, AnyModifier, AnyView, Node, TextProp};
#[cfg(feature = "image")]
use nativeview_view::IntoProp;
#[cfg(any(feature = "image", feature = "charts"))]
use nativeview_view::LeafNode;
#[cfg(any(feature = "linking", feature = "image", feature = "charts"))]
use nativeview_view::{component, table_value, AriaProps, ModifierList, OptProp, OptTextProp, Prop, View};

pub use self::attributed_text::{
    AttributedText, DiffSpan, DiffSpanKind, SpanIndicator, TextSpan, TextSpanTone,
};
#[cfg(feature = "animated-icons")]
pub use self::animated_icon::{
    compile_icon_slots, provide_animated_icon_registry, AnimatedIcon, AnimatedIconDef,
    AnimatedIconFlags, AnimatedIconPack, AnimatedIconRegistry, AnimatedIconSource,
    AnimatedIconTrigger, IconRenderingMode, IconStyleVariant, OwnedAnimatedIconPack,
    ResolvedAnimatedIcon, StaticAnimatedIconPack,
};
#[cfg(all(feature = "animated-icons", not(feature = "icons")))]
pub use self::animated_icon::IconSize;
#[cfg(feature = "icons")]
pub use self::icon::{
    icon_modifier, provide_icon_registry, themed_icon, Icon, IconDef, IconFlags, IconPack, IconRegistry,
    IconSize, IconSource, OwnedIconPack, ResolvedIcon, StaticIconPack,
};
#[cfg(feature = "date-text")]
pub use self::indicators::{DateText, DateTextMode};
#[cfg(feature = "dial")]
pub use self::dial::{GradientStop, Dial, DialMarker, DialPaint, DialScale, DialShape};
#[cfg(feature = "gauge")]
pub use self::indicators::{Gauge, GaugeStyle};
#[cfg(feature = "progress")]
pub use self::indicators::{NativeProgress, Progress, ProgressValue};
#[cfg(feature = "linking")]
use crate::components::interactive::InteractionProps;
#[cfg(feature = "charts")]
use crate::theme::use_theme;

/// [`AnyModifier`] attaching `nv.link` (`nativeview_linking::Link`) onto any node with zero extra
/// wrapper nodes.
#[cfg(feature = "linking")]
#[inline]
pub fn link_modifier(
    href: impl Into<String>,
    target: LinkTarget,
    rel: LinkRel,
) -> AnyModifier {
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
        node = node.when(is_external, move || {
            nativeview_view::TypedEventModifier::<nativeview_tables::tables::Interaction> {
                event: InteractionEvent::Press,
                listener: std::rc::Rc::new(move |_| {
                    let url = untrack(|| href_copy.get());
                    open_external_url(url.as_ref());
                }),
            }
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
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let src_copy = src.into_copy();
    let alt_copy = alt.into_copy();
    let fit_copy = fit.into_copy();
    let position_copy = position.into_copy();
    let view_box_copy = view_box.into_copy();
    let sampling_copy = sampling.into_copy();
    let tint_copy = tint.into_copy();
    let iw_copy = intrinsic_width.into_copy();
    let ih_copy = intrinsic_height.into_copy();
    let a11y_copy = accessibility_label.into_copy();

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
        ImageValue {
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
    }));

    LeafNode::new()
        .test_id(test_id)
        .aria(AriaProps::new().role(role_prop).label(label_prop))
        .with(table_value::<ImageValue, _>(row_prop))
        .style(move || nv_style.get().unwrap_or_default())
        .with(with)
}

/// Cross-platform data visualization (`nv.chart`) backed by `nativeview-charts` across Web & Skia.
#[cfg(feature = "charts")]
#[component]
#[allow(clippy::too_many_arguments)]
pub fn ChartView(
    spec: Prop<ChartSpec>,
    #[prop(default)] title: OptTextProp,
    #[prop(default)] aria_label: OptTextProp,
    #[prop(default)] palette: OptProp<ChartPalette>,
    #[prop(default)] selected: OptProp<ChartSelection>,
    #[prop(optional, strip_option, into)] on_select: Option<Callback<ChartSelection>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let spec_copy = spec.into_copy();
    let title_copy = title.into_copy();
    let aria_copy = aria_label.into_copy();
    let palette_copy = palette.into_copy();
    let selected_copy = selected.into_copy();
    let nv_style = nv_style.into_copy();

    let compute_style = move || {
        let theme = use_theme();
        let default_h = match spec_copy.with(|s| s.kind) {
            ChartKind::Sparkline => 28.0,
            ChartKind::Bar
            | ChartKind::StackedBar
            | ChartKind::Line
            | ChartKind::Area
            | ChartKind::Treemap
            | ChartKind::Heatmap => 200.0,
        };
        let scaled_default_h = theme.scaled_control_px(default_h);
        TypedStyle::new()
            .width_pct(100.0)
            .min_width_px(0.0)
            .min_height_px(scaled_default_h)
            .color(theme.text.primary)
            .merge_opt(nv_style.get().as_ref())
    };

    let row_prop = Prop::Derived(Box::new(move || {
        let theme = use_theme();
        ChartValue {
            spec: Some(spec_copy.get()),
            palette: Some(palette_copy.get().unwrap_or(theme.charts)),
            title: title_copy.get().map(Cow::into_owned).unwrap_or_default(),
            aria_label: aria_copy.get().map(Cow::into_owned).unwrap_or_default(),
            ..Default::default()
        }
        .with_selection(selected_copy.get())
    }));

    let label_prop =
        OptTextProp::Derived(Box::new(move || aria_copy.get().or_else(|| title_copy.get())));

    let mut node = LeafNode::new()
        .test_id(test_id)
        .aria(AriaProps::new().role(AriaRole::Region).label(label_prop))
        .with(table_value::<ChartValue, _>(row_prop))
        .style(compute_style)
        .with(with);

    if let Some(cb) = on_select {
        node = node.on_event::<nativeview_charts::Chart>(ChartEvent::Select, move |cx| {
            if let Some(sel) = nativeview_charts::decode_chart_selection(&cx.event().payload()) {
                let _ = cb.try_call(sel);
            }
        });
        if !nativeview_style::PlatformKind::runtime().is_web() {
            let initial_style = untrack(compute_style);
            let (style_w, style_h) = initial_style.explicit_points_size();
            let (def_w, def_h) = untrack(|| {
                let theme = use_theme();
                let kind = spec_copy.with(|s| s.kind);
                let w = match kind {
                    ChartKind::Sparkline => 120.0,
                    _ => 640.0,
                };
                let h = theme.scaled_control_px(match kind {
                    ChartKind::Sparkline => 28.0,
                    _ => 200.0,
                });
                (w, h)
            });
            let measured_size =
                LocalSignal::new((style_w.unwrap_or(def_w), style_h.unwrap_or(def_h)));
            node = node
                .on_layout(move |cx| {
                    let ev = cx.event();
                    let w = ev.width();
                    let h = ev.height();
                    if w.is_finite() && h.is_finite() && w > 1.0 && h > 1.0 {
                        let _ = measured_size.try_set((w, h));
                    }
                })
                .on_pointer(InteractionEvent::PointerDown, move |cx| {
                    let ev = cx.event();
                    if ev.pointer_button() != 0 {
                        return;
                    }
                    if let (Some(nx), Some(ny)) = (ev.target_norm_x(), ev.target_norm_y()) {
                        let (w, h) = measured_size.peek();
                        let hit = untrack(|| {
                            spec_copy.with(|s| {
                                nativeview_charts::hit_test_chart(s, w, h, nx * w, ny * h)
                            })
                        });
                        if let Some(sel) = hit {
                            let _ = cb.try_call(sel);
                        }
                    }
                });
        }
    }

    node
}

#[cfg(all(test, feature = "image", feature = "charts", feature = "linking"))]
mod tests;
