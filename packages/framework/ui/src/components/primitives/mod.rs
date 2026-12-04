//! Themed cross-platform media, linking, data & live-time display primitives: [`Image`], [`Link`],
//! [`Gauge`], [`Progress`], [`DateText`], and [`ChartView`].
//!
//! Each component writes its standalone capability table (`nv.image`, `nv.link`, `nv.gauge`,
//! `nv.progress`, `nv.date_text`, `nv.chart`) directly into `NodeStore` and composes caller
//! [`ModifierList`]s via `.with(with)` with zero extra wrapper nodes.

pub mod indicators;

use std::borrow::Cow;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, SurfaceToken};
#[cfg(not(target_arch = "wasm32"))]
use nativeview_abi::InteractionEvent;
use nativeview_charts::ChartRow;
pub use nativeview_charts::{
    AxisFormat, AxisScale, ChartColorSlot, ChartEvent, ChartHeatmapCell, ChartKind, ChartPalette,
    ChartPoint, ChartReferenceLine, ChartSelection, ChartSeries, ChartSpec, ChartTreemapGroup,
    ChartTreemapItem, TreemapWeighting,
};
use nativeview_image::ImageRow;
pub use nativeview_image::{ImageFit, ImageSampling, ImageSrc};
use nativeview_linking::spec::LinkingBackend as GeneratedLinkingBackend;
use nativeview_linking::DirectLinkingClient;
pub use nativeview_linking::{LinkRel, LinkRow, LinkTarget, LinkingBackend};
use nativeview_reactive::{provide_context, try_use_context, Callback};
#[cfg(not(target_arch = "wasm32"))]
use nativeview_reactive::{untrack, LocalSignal};
use nativeview_store::Rgba;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, CursorKind};
use nativeview_view::{
    component, table_effect, table_fn, AnyModifier, AnyView, AriaProps, LeafNode, ModifierList,
    Node, OptProp, OptTextProp, Prop, TextProp, View,
};

pub use self::indicators::{DateText, DateTextMode, Gauge, GaugeStyle, Progress};
use crate::components::interactive::InteractionProps;
use crate::theme::use_theme;

/// [`AnyModifier`] attaching `nv.link` (`nativeview_linking::Link`) onto any node with zero extra
/// wrapper nodes.
#[inline]
pub fn link_modifier(
    href: impl Into<String>,
    target: LinkTarget,
    rel: LinkRel,
) -> AnyModifier {
    let row = LinkRow {
        href: href.into(),
        target,
        rel,
    };
    AnyModifier::new(table_fn(move |tx, node| {
        LinkRow::write(tx, node, &row);
    }))
}

/// Convenience shorthand for [`link_modifier`] with default target and empty `rel`.
#[inline]
pub fn link_href_modifier(href: impl Into<String>) -> AnyModifier {
    link_modifier(href, LinkTarget::Default, LinkRel::EMPTY)
}

/// Provides a [`LinkingBackend`] into the current reactive scope for [`Link`] and
/// [`open_external_url`].
#[inline]
pub fn provide_linking_backend(backend: Arc<dyn LinkingBackend>) {
    provide_context(backend);
}

/// Opens a safe external hyperlink (`http://`, `https://`, `mailto:`, `tel:`) via the registered
/// `nativeview-linking` backend:
///
/// 1. Reactive context `Arc<dyn LinkingBackend>` (via [`provide_linking_backend`]),
/// 2. Bound `DirectHostHandle` (`DirectLinkingClient::from_env`),
/// 3. Process-global `DirectLinkingClient::from_global` (e.g. `skia-shell` / `web-shell`).
///
/// Rejects unsafe or non-external URLs and no-ops gracefully (returning `false`) when no linking
/// backend is registered.
pub fn open_external_url(url: &str) -> bool {
    let Ok(url) = nativeview_linking::validate_external_link_url(url) else {
        return false;
    };
    if let Some(backend) = try_use_context::<Arc<dyn LinkingBackend>>() {
        return backend.open_url(url).is_ok();
    }
    if let Some(handle) = nativeview_app::try_use_direct_host()
        && let Some(env) = handle.peek_env()
        // SAFETY: `DirectHostHandle` guarantees `env` remains valid while bound to the
        // surface, and `client` is dropped synchronously before returning.
        && let Some(client) = unsafe {
            DirectLinkingClient::from_env(env, Arc::clone(handle.local_async()))
        }
    {
        return GeneratedLinkingBackend::open_url(&client, url).is_ok();
    }
    if let Some(client) = DirectLinkingClient::from_global(SurfaceToken::NULL) {
        return GeneratedLinkingBackend::open_url(&client, url).is_ok();
    }
    false
}

/// Returns a [`ModifierList`] attaching a native `InteractionEvent::Press` listener opening `href`
/// via [`open_external_url`] when `href` is a safe external URL on non-WASM targets (empty on
/// `wasm32`, where `<a href>` uses native browser navigation).
pub fn external_link_modifier(href: &str) -> ModifierList {
    #[cfg(not(target_arch = "wasm32"))]
    if nativeview_linking::is_safe_external_link_url(href) {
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
    #[cfg(target_arch = "wasm32")]
    let _ = href;
    ModifierList::new()
}

/// Cross-platform hyperlink (`nv.link`) backed by `nativeview-linking`.
///
/// Attaches [`nativeview_linking::Link`], `Interaction { cursor: Pointer, focusable: true }`, and
/// `Accessibility { role: Some(AriaRole::Link) }` on a single node, composing caller modifiers via
/// `with`. When `on_press` is `None` on native targets and `href` is a safe external URL, attaches
/// a default press handler calling [`open_external_url`].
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
            Prop::Static(LinkRow {
                href: href_copy.get().into_owned(),
                target: target_copy.get(),
                rel: rel_copy.get(),
            })
        } else {
            Prop::Derived(Box::new(move || LinkRow {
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
        .with(table_effect(link_prop, |tx, n, row| {
            LinkRow::write(tx, n, row);
        }))
        .style(move || {
            TypedStyle::new()
                .cursor(CursorKind::Pointer)
                .merge_opt(nv_style.get().as_ref())
        })
        .with(with);

    if let Some(cb) = on_press {
        node = node.on_press(move |_| {
            let _ = cb.try_call(());
        });
    } else {
        #[cfg(not(target_arch = "wasm32"))]
        {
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
    }

    node.child(children)
}

/// Cross-platform raster image (`nv.image`) backed by `nativeview-image`.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Image(
    #[prop(into)] src: ImageSrc,
    #[prop(default)] alt: OptTextProp,
    #[prop(default = ImageFit::Cover)] fit: Prop<ImageFit>,
    #[prop(default = ImageSampling::Auto)] sampling: Prop<ImageSampling>,
    #[prop(default)] tint: OptProp<ColorRgba>,
    #[prop(default)] intrinsic_width: OptProp<u16>,
    #[prop(default)] intrinsic_height: OptProp<u16>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let alt_copy = alt.into_copy();
    let fit_copy = fit.into_copy();
    let sampling_copy = sampling.into_copy();
    let tint_copy = tint.into_copy();
    let iw_copy = intrinsic_width.into_copy();
    let ih_copy = intrinsic_height.into_copy();
    let a11y_copy = accessibility_label.into_copy();

    let src_opt = match src {
        ImageSrc::Url(u) if u.is_empty() => None,
        other => Some(other),
    };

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

    let row_prop = Prop::Derived(Box::new(move || ImageRow {
        src: src_opt.clone(),
        alt: alt_copy.get().map(Cow::into_owned).unwrap_or_default(),
        fit: fit_copy.get(),
        sampling: sampling_copy.get(),
        tint: tint_copy.get().map(Rgba::from),
        intrinsic_width: iw_copy.get(),
        intrinsic_height: ih_copy.get(),
    }));

    LeafNode::new()
        .test_id(test_id)
        .aria(AriaProps::new().role(role_prop).label(label_prop))
        .with(table_effect(row_prop, |tx, n, row| {
            ImageRow::write(tx, n, row);
        }))
        .style(move || nv_style.get().unwrap_or_default())
        .with(with)
}

/// Cross-platform data visualization (`nv.chart`) backed by `nativeview-charts` across Web & Skia.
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
        ChartRow {
            spec: spec_copy.get(),
            palette: palette_copy.get().unwrap_or(theme.charts),
            title: title_copy.get().map(Cow::into_owned).unwrap_or_default(),
            aria_label: aria_copy.get().map(Cow::into_owned).unwrap_or_default(),
            selected: selected_copy.get(),
        }
    }));

    let label_prop =
        OptTextProp::Derived(Box::new(move || aria_copy.get().or_else(|| title_copy.get())));

    let mut node = LeafNode::new()
        .test_id(test_id)
        .aria(AriaProps::new().role(AriaRole::Region).label(label_prop))
        .with(table_effect(row_prop, |tx, n, row| {
            ChartRow::write(tx, n, row);
        }))
        .style(compute_style)
        .with(with);

    if let Some(cb) = on_select {
        node = node.on_event::<nativeview_charts::Chart>(ChartEvent::Select, move |cx| {
            if let Some(sel) = nativeview_charts::decode_chart_selection(&cx.event().payload()) {
                let _ = cb.try_call(sel);
            }
        });
        #[cfg(not(target_arch = "wasm32"))]
        {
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_image::{
        read_image_src, Image as ImageTable, ImageFit, ImageSampling, ImageSrc, ImageSrcView,
    };
    use nativeview_reactive::LocalSignal;
    use nativeview_store::Rgba;
    use nativeview_tables::tables::{Accessibility, AriaRole};
    use nativeview_tables::TestIdExt;
    use nativeview_view::{view, ReactiveSurface};

    use super::*;
    use crate::theme::Theme;

    #[test]
    fn image_component_handles_decorative_a11y_labelled_a11y_and_image_src_variants() {
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
            let bytes = ImageSrc::EncodedBytes(Arc::from(&b"\x89PNG\r\n"[..]));
            view! {
                Node {
                    Image(
                        test_id: "img-decorative",
                        src: "https://example.com/bg.png",
                        alt: "",
                    )
                    Image(
                        test_id: "img-labelled",
                        src: String::from("https://example.com/photo.png"),
                        alt: "Photo",
                        fit: ImageFit::Contain,
                        sampling: ImageSampling::High,
                        tint: Theme::default().text.primary,
                        intrinsic_width: 640u16,
                        intrinsic_height: 480u16,
                    )
                    Image(
                        test_id: "img-explicit-a11y",
                        src: bytes,
                        alt: "",
                        accessibility_label: "Explicit Hero",
                    )
                    Image(
                        test_id: "img-empty-src",
                        src: "",
                    )
                }
            }
        });
        let mut backend = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut backend).expect("commit");
        let store = surface.store();

        let dec_id = store.find_by_test_id("img-decorative").expect("decorative");
        let dec_a11y = store.try_row::<Accessibility>(dec_id).expect("a11y");
        assert_eq!(dec_a11y.role(), Some(AriaRole::Presentation));
        assert_eq!(dec_a11y.label(), "");
        let dec_img = store.try_row::<ImageTable>(dec_id).expect("img");
        assert_eq!(
            read_image_src(store, dec_img.src()),
            Some(ImageSrcView::Url("https://example.com/bg.png"))
        );

        let lbl_id = store.find_by_test_id("img-labelled").expect("labelled");
        let lbl_a11y = store.try_row::<Accessibility>(lbl_id).expect("a11y");
        assert_eq!(lbl_a11y.role(), Some(AriaRole::Image));
        assert_eq!(lbl_a11y.label(), "Photo");
        let lbl_img = store.try_row::<ImageTable>(lbl_id).expect("img");
        assert_eq!(lbl_img.alt(), "Photo");
        assert_eq!(lbl_img.fit(), ImageFit::Contain);
        assert_eq!(lbl_img.sampling(), ImageSampling::High);
        let expected_tint = Theme::default().text.primary;
        assert_eq!(
            lbl_img.tint(),
            Some(Rgba::new(
                expected_tint.r,
                expected_tint.g,
                expected_tint.b,
                expected_tint.a
            ))
        );
        assert_eq!(lbl_img.intrinsic_width(), Some(640));
        assert_eq!(lbl_img.intrinsic_height(), Some(480));

        let exp_id = store.find_by_test_id("img-explicit-a11y").expect("explicit");
        let exp_a11y = store.try_row::<Accessibility>(exp_id).expect("a11y");
        assert_eq!(exp_a11y.role(), Some(AriaRole::Image));
        assert_eq!(exp_a11y.label(), "Explicit Hero");
        let exp_img = store.try_row::<ImageTable>(exp_id).expect("img");
        assert_eq!(
            read_image_src(store, exp_img.src()),
            Some(ImageSrcView::EncodedBytes(&b"\x89PNG\r\n"[..]))
        );

        let empty_id = store.find_by_test_id("img-empty-src").expect("empty");
        let empty_img = store.try_row::<ImageTable>(empty_id).expect("img");
        assert_eq!(read_image_src(store, empty_img.src()), None);
        let empty_a11y = store.try_row::<Accessibility>(empty_id).expect("a11y");
        assert_eq!(empty_a11y.role(), Some(AriaRole::Image));
    }

    #[test]
    fn chart_view_selects_via_table_event_and_native_pointer_hit_test() {
        use nativeview_abi::{
            EventBatchBuf, EventFlags, InteractionEvent, TimestampUs, NV_POINTER_TYPE_MOUSE,
        };
        use nativeview_charts::{chart_selection_of, ChartEventBufExt};

        fn sample_treemap() -> ChartSpec {
            ChartSpec::treemap().treemap_group(
                ChartTreemapGroup::new("Core", ChartColorSlot::Series0).items(vec![
                    ChartTreemapItem::new("abi", 80.0, ChartColorSlot::Series0).detail("L2"),
                    ChartTreemapItem::new("store", 40.0, ChartColorSlot::Series1).detail("L2"),
                ]),
            )
        }

        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
            let sel = LocalSignal::new(Some(ChartSelection::new(0, 0)));
            view! {
                Node {
                    ChartView(
                        test_id: "interactive-chart",
                        spec: sample_treemap(),
                        selected: sel.read_only(),
                        on_select: move |next: ChartSelection| sel.set(Some(next)),
                    )
                    ChartView(
                        test_id: "static-chart",
                        spec: sample_treemap(),
                    )
                }
            }
        });
        let mut backend = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut backend).expect("commit");

        let interactive = surface
            .store()
            .find_by_test_id("interactive-chart")
            .expect("interactive");
        let static_id = surface
            .store()
            .find_by_test_id("static-chart")
            .expect("static");

        let inter_row = surface
            .store()
            .try_row::<nativeview_charts::Chart>(interactive)
            .expect("row");
        assert!(inter_row.listeners().contains(ChartEvent::Select));
        assert_eq!(
            chart_selection_of(inter_row),
            Some(ChartSelection::new(0, 0))
        );

        let static_row = surface
            .store()
            .try_row::<nativeview_charts::Chart>(static_id)
            .expect("row");
        assert!(!static_row.listeners().contains(ChartEvent::Select));

        // 1. Direct ChartEvent::Select updates selected state.
        let mut batch = EventBatchBuf::new();
        batch.push_chart_select(
            SurfaceId::ROOT,
            interactive,
            TimestampUs(10),
            ChartSelection::new(0, 1),
        );
        assert!(surface.dispatch_events(batch.as_validated()));
        surface.commit_to(FrameId(2), &mut backend).expect("commit");
        let after_ev = surface
            .store()
            .try_row::<nativeview_charts::Chart>(interactive)
            .expect("row");
        assert_eq!(
            chart_selection_of(after_ev),
            Some(ChartSelection::new(0, 1))
        );

        // 2. Native PointerDown with target-local norm hits tile (0, 0) after Layout sets chart size.
        let spec = sample_treemap();
        let (w, h) = (400.0f32, 240.0f32);
        let frame = nativeview_charts::geometry::compute_chart_frame(&spec, w, h);
        let layout = nativeview_charts::geometry::compute_treemap_for_spec(&spec, frame.plot);
        let t0 = layout
            .tiles
            .iter()
            .find(|t| t.group_idx == 0 && t.item_idx == 0)
            .expect("tile 0");
        let (tx, ty, tw, th) =
            t0.rect
                .to_pixels(frame.plot.x, frame.plot.y, frame.plot.w, frame.plot.h);
        let (nx, ny) = ((tx + tw * 0.5) / w, (ty + th * 0.5) / h);

        let mut layout_batch = EventBatchBuf::new();
        layout_batch.push_layout(SurfaceId::ROOT, interactive, TimestampUs(20), 0.0, 0.0, w, h);
        assert!(surface.dispatch_events(layout_batch.as_validated()));
        surface.commit_to(FrameId(3), &mut backend).expect("commit");

        let mut ptr_batch = EventBatchBuf::new();
        ptr_batch.push_pointer_ex_norm(
            SurfaceId::ROOT,
            interactive,
            TimestampUs(30),
            InteractionEvent::PointerDown,
            tx + tw * 0.5,
            ty + th * 0.5,
            1,
            1,
            NV_POINTER_TYPE_MOUSE,
            EventFlags::EMPTY,
            Some((nx, ny)),
        );
        assert!(surface.dispatch_events(ptr_batch.as_validated()));
        surface.commit_to(FrameId(4), &mut backend).expect("commit");
        let after_ptr = surface
            .store()
            .try_row::<nativeview_charts::Chart>(interactive)
            .expect("row");
        assert_eq!(
            chart_selection_of(after_ptr),
            Some(ChartSelection::new(0, 0))
        );
    }
}
