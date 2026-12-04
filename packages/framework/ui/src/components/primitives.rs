//! Themed cross-platform media, linking, data & live-time display primitives: [`Image`], [`Link`],
//! [`Gauge`], [`Progress`], [`DateText`], and [`ChartView`].
//!
//! Each component writes its standalone capability table (`nv.image`, `nv.link`, `nv.gauge`,
//! `nv.progress`, `nv.date_text`, `nv.chart`) via value-keyed [`table_attr`] and composes
//! caller [`TableAttr`]s via [`TableAttr::chain_opt`] with zero extra wrapper nodes.

use std::sync::Arc;

use dioxus_core::{Attribute, EventHandler};
use dioxus_core_macro::Props;
use nativeview_abi::{ColorRgba, SurfaceToken};
pub use nativeview_charts::{
    AxisFormat, AxisScale, ChartColorSlot, ChartEvent, ChartHeatmapCell, ChartKind, ChartPalette,
    ChartPoint, ChartReferenceLine, ChartSelection, ChartSeries, ChartSpec, ChartTreemapGroup,
    ChartTreemapItem, TreemapWeighting,
};
use nativeview_charts::ChartRow;
use nativeview_date_text::DateTextRow;
pub use nativeview_date_text::DateTextMode;
use nativeview_dioxus::dioxus_elements::events as nv_events;
use nativeview_dioxus::prelude::*;
use nativeview_gauge::GaugeRow;
pub use nativeview_gauge::GaugeStyle;
use nativeview_image::ImageRow;
pub use nativeview_image::{ImageFit, ImageSampling, ImageSrc};
use nativeview_linking::spec::LinkingBackend as GeneratedLinkingBackend;
use nativeview_linking::DirectLinkingClient;
pub use nativeview_linking::{LinkRel, LinkRow, LinkTarget, LinkingBackend};
use nativeview_progress::ProgressRow;
use nativeview_store::Rgba;

use crate::surface::{SurfaceStyleExt, TypedTextStyle};
use crate::theme::use_theme;

/// Value-keyed [`TableAttr`] attaching `nv.link` (`nativeview_linking::Link`) onto any RSX node with
/// zero extra wrapper nodes.
#[inline]
pub fn link_table_attr(
    href: impl Into<String>,
    target: LinkTarget,
    rel: LinkRel,
) -> TableAttr {
    let row = LinkRow {
        href: href.into(),
        target,
        rel,
    };
    table_attr::<nativeview_linking::Link, _>(row, LinkRow::write)
}

/// Convenience shorthand for [`link_table_attr`] with default target and empty `rel`.
#[inline]
pub fn link_href_attr(href: impl Into<String>) -> TableAttr {
    link_table_attr(href, LinkTarget::Default, LinkRel::EMPTY)
}

/// Provides a [`LinkingBackend`] into the current Dioxus scope for [`Link`] and
/// [`open_external_url`].
#[inline]
pub fn provide_linking_backend(backend: Arc<dyn LinkingBackend>) {
    dioxus_core::provide_context(backend);
}

/// Opens a safe external hyperlink (`http://`, `https://`, `mailto:`, `tel:`) via the registered
/// `nativeview-linking` backend:
///
/// 1. Dioxus context `Arc<dyn LinkingBackend>` (via [`provide_linking_backend`]),
/// 2. Bound `DirectHostHandle` (`DirectLinkingClient::from_env`),
/// 3. Process-global `DirectLinkingClient::from_global` (e.g. `skia-shell` / `web-shell`).
///
/// Rejects unsafe or non-external URLs and no-ops gracefully (returning `false`) when no linking
/// backend is registered.
pub fn open_external_url(url: &str) -> bool {
    let Ok(url) = nativeview_linking::validate_external_link_url(url) else {
        return false;
    };
    if dioxus_core::Runtime::try_current().is_some() {
        if let Some(backend) = dioxus_core::try_consume_context::<Arc<dyn LinkingBackend>>() {
            return backend.open_url(url).is_ok();
        }
        if let Some(handle) = nativeview_dioxus::direct_host::try_use_direct_host()
            && let Some(env) = handle.peek_env()
            // SAFETY: `DirectHostHandle` guarantees `env` remains valid while bound to the
            // surface, and `client` is dropped synchronously before returning.
            && let Some(client) = unsafe {
                DirectLinkingClient::from_env(env, Arc::clone(handle.local_async()))
            }
        {
            return GeneratedLinkingBackend::open_url(&client, url).is_ok();
        }
    }
    if let Some(client) = DirectLinkingClient::from_global(SurfaceToken::NULL) {
        return GeneratedLinkingBackend::open_url(&client, url).is_ok();
    }
    false
}

/// Returns native `onpress` listener attributes opening `href` via [`open_external_url`] when
/// `href` is a safe external URL on non-WASM targets (empty on `wasm32`, where `<a href>` uses
/// native browser navigation).
pub fn external_link_listeners(href: &str) -> Vec<Attribute> {
    #[cfg(not(target_arch = "wasm32"))]
    if nativeview_linking::is_safe_external_link_url(href) {
        let ext_url = href.to_owned();
        return vec![nv_events::onpress(move |_| {
            open_external_url(&ext_url);
        })];
    }
    #[cfg(target_arch = "wasm32")]
    let _ = href;
    Vec::new()
}

/// Cross-platform hyperlink (`nv.link`) backed by `nativeview-linking`.
///
/// Attaches [`nativeview_linking::Link`] via value-keyed [`table_attr`], `Interaction { cursor: Pointer,
/// focusable: true }`, and `Accessibility { role: Some(AriaRole::Link) }` on a single `pressable`
/// node, composing any caller [`TableAttr`] via [`TableAttr::chain_opt`]. When `onpress` is `None`
/// on native targets and `href` is a safe external URL (`http://`, `https://`, `mailto:`, `tel:`),
/// attaches a default `onpress` handler calling [`open_external_url`] so native hosts subscribe
/// `InteractionEvent::Press` and open the URL on click or Enter.
#[component]
pub fn Link(
    #[props(into)] href: String,
    #[props(default)] target: LinkTarget,
    #[props(default)] rel: LinkRel,
    #[props(default)] onpress: Option<EventHandler<PressEvent>>,
    #[props(default)] accessibility_label: Option<String>,
    #[props(default)] accessibility_hint: Option<String>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] nv_style: Option<TypedStyle>,
    #[props(default)] nv_table: Option<TableAttr>,
    children: Element,
) -> Element {
    let listeners = if let Some(cb) = onpress {
        vec![nv_events::onpress(move |ev| cb.call(ev))]
    } else {
        external_link_listeners(&href)
    };
    let combined_table = TableAttr::chain_opt(Some(link_table_attr(href, target, rel)), nv_table);
    let style = nv_style.unwrap_or_default();

    rsx! {
        pressable {
            test_id: test_id,
            accessibility_role: "link",
            accessibility_label: accessibility_label,
            accessibility_hint: accessibility_hint,
            nv_table: combined_table,
            nv_style: style,
            ..listeners,
            {children}
        }
    }
}

/// Cross-platform raster image (`nv.image`) backed by `nativeview-image`.
#[component]
pub fn Image(
    #[props(into)] src: ImageSrc,
    #[props(default)] alt: Option<String>,
    #[props(default = ImageFit::Cover)] fit: ImageFit,
    #[props(default = ImageSampling::Auto)] sampling: ImageSampling,
    #[props(default)] tint: Option<ColorRgba>,
    #[props(default)] intrinsic_width: Option<u16>,
    #[props(default)] intrinsic_height: Option<u16>,
    #[props(default)] accessibility_label: Option<String>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] nv_style: Option<TypedStyle>,
    #[props(default)] nv_table: Option<TableAttr>,
) -> Element {
    let decorative = alt.as_deref() == Some("") && accessibility_label.is_none();
    let role = if decorative { "presentation" } else { "img" };
    let label = accessibility_label.or_else(|| alt.clone().filter(|s| !s.is_empty()));
    let src_opt = match src {
        ImageSrc::Url(u) if u.is_empty() => None,
        other => Some(other),
    };
    let row = ImageRow {
        src: src_opt,
        alt: alt.unwrap_or_default(),
        fit,
        sampling,
        tint: tint.map(Rgba::from),
        intrinsic_width,
        intrinsic_height,
    };
    let image_table = table_attr::<nativeview_image::Image, _>(row, ImageRow::write);
    let combined_table = TableAttr::chain_opt(Some(image_table), nv_table);

    rsx! {
        view {
            test_id: test_id,
            accessibility_role: role,
            accessibility_label: label,
            nv_table: combined_table,
            nv_style: nv_style.unwrap_or_default(),
        }
    }
}

/// Bounded gauge displaying `value` within `[min, max]` as a circular ring or linear bar
/// (`nv.gauge`).
#[component]
pub fn Gauge(
    value: f32,
    #[props(default)] min: f32,
    #[props(default = 1.0)] max: f32,
    #[props(default)] style: GaugeStyle,
    #[props(default)] label: Option<String>,
    #[props(default)] value_text: Option<String>,
    #[props(default)] tint: Option<ColorRgba>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] nv_style: Option<TypedStyle>,
    #[props(default)] nv_table: Option<TableAttr>,
) -> Element {
    let theme = use_theme();
    let base_style = if style.is_circular() {
        let dim = theme.scaled_control_px(44.0);
        TypedStyle::new()
            .min_width_px(dim)
            .min_height_px(dim)
            .flex_shrink(0.0)
            .color(theme.text.primary)
    } else {
        TypedStyle::new()
            .width_pct(100.0)
            .min_width_px(0.0)
            .min_height_px(theme.scaled_control_px(12.0))
            .color(theme.text.primary)
    }
    .merge_opt(nv_style.as_ref());

    let row = GaugeRow {
        value,
        min,
        max,
        style,
        label: label.clone().unwrap_or_default(),
        value_text: value_text.unwrap_or_default(),
        tint: tint.map(Rgba::from),
    };
    let gauge_table = table_attr::<nativeview_gauge::Gauge, _>(row, GaugeRow::write);
    let combined_table = TableAttr::chain_opt(Some(gauge_table), nv_table);

    rsx! {
        view {
            test_id: test_id,
            accessibility_role: "meter",
            accessibility_label: label,
            nv_table: combined_table,
            nv_style: base_style,
        }
    }
}

/// Determinate, indeterminate, or timer-interval progress indicator (`nv.progress`).
#[component]
pub fn Progress(
    #[props(default)] value: f32,
    #[props(default = 1.0)] total: f32,
    #[props(default)] indeterminate: bool,
    #[props(default)] counts_down: bool,
    #[props(default)] timer_start_s: i64,
    #[props(default)] timer_end_s: i64,
    #[props(default)] tint: Option<ColorRgba>,
    #[props(default)] accessibility_label: Option<String>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] nv_style: Option<TypedStyle>,
    #[props(default)] nv_table: Option<TableAttr>,
) -> Element {
    let theme = use_theme();
    let bar_style = TypedStyle::new()
        .width_pct(100.0)
        .min_width_px(0.0)
        .min_height_px(theme.scaled_control_px(8.0))
        .radius(theme.radius.full)
        .merge_opt(nv_style.as_ref());

    let row = ProgressRow {
        value,
        total,
        indeterminate,
        counts_down,
        timer_start_s,
        timer_end_s,
        tint: tint.map(Rgba::from),
    };
    let progress_table = table_attr::<nativeview_progress::Progress, _>(row, ProgressRow::write);
    let combined_table = TableAttr::chain_opt(Some(progress_table), nv_table);

    rsx! {
        view {
            test_id: test_id,
            accessibility_role: "progressbar",
            accessibility_label: accessibility_label,
            nv_table: combined_table,
            nv_style: bar_style,
        }
    }
}

/// Live OS-native timer, bounded countdown, relative duration, or wall-clock date/time text
/// (`nv.date_text`).
#[component]
pub fn DateText(
    #[props(default)] start_epoch_s: i64,
    #[props(default)] target_epoch_s: i64,
    #[props(default)] mode: DateTextMode,
    #[props(default)] fallback: Option<String>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] nv_style: Option<TypedStyle>,
    #[props(default)] nv_table: Option<TableAttr>,
) -> Element {
    let theme = use_theme();
    let txt_style = TypedStyle::new()
        .min_width_px(0.0)
        .line_height_ratio(theme.typography.body.line_height)
        .text_style(TypedTextStyle {
            color: theme.text.primary,
            font_size: theme.typography.body.size,
            font_weight: 400,
            text_align: TextAlign::Left,
            opacity: 1.0,
        })
        .merge_opt(nv_style.as_ref());

    let row = DateTextRow {
        start_epoch_s,
        target_epoch_s,
        mode,
        fallback: fallback.unwrap_or_default(),
    };
    let date_table = table_attr::<nativeview_date_text::DateText, _>(row, DateTextRow::write);
    let combined_table = TableAttr::chain_opt(Some(date_table), nv_table);

    rsx! {
        text {
            test_id: test_id,
            nv_table: combined_table,
            nv_style: txt_style,
        }
    }
}

/// Cross-platform data visualization (`nv.chart`) backed by `nativeview-charts` across Web & Skia.
#[component]
pub fn ChartView(
    spec: ChartSpec,
    #[props(default)] title: Option<String>,
    #[props(default)] aria_label: Option<String>,
    #[props(default)] palette: Option<ChartPalette>,
    #[props(default)] selected: Option<ChartSelection>,
    #[props(default)] on_select: Option<EventHandler<ChartSelection>>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] nv_style: Option<TypedStyle>,
    #[props(default)] nv_table: Option<TableAttr>,
) -> Element {
    let theme = use_theme();
    let resolved_palette = palette.unwrap_or(theme.charts);
    let default_h = match spec.kind {
        ChartKind::Sparkline => 28.0,
        ChartKind::Bar
        | ChartKind::StackedBar
        | ChartKind::Line
        | ChartKind::Area
        | ChartKind::Treemap
        | ChartKind::Heatmap => 200.0,
    };
    let scaled_default_h = theme.scaled_control_px(default_h);
    let base_style = TypedStyle::new()
        .width_pct(100.0)
        .min_width_px(0.0)
        .min_height_px(scaled_default_h)
        .color(theme.text.primary)
        .merge_opt(nv_style.as_ref());

    let label_for_a11y = aria_label.clone().or_else(|| title.clone());
    #[cfg(not(target_arch = "wasm32"))]
    let (style_w, style_h) = base_style.explicit_points_size();
    #[cfg(not(target_arch = "wasm32"))]
    let mut measured_size = use_signal(|| {
        let def_w = match spec.kind {
            ChartKind::Sparkline => 120.0,
            _ => 640.0,
        };
        (style_w.unwrap_or(def_w), style_h.unwrap_or(scaled_default_h))
    });
    #[cfg(not(target_arch = "wasm32"))]
    let spec_for_hit = on_select.as_ref().map(|_| spec.clone());
    let row = ChartRow {
        spec,
        palette: resolved_palette,
        title: title.unwrap_or_default(),
        aria_label: aria_label.unwrap_or_default(),
        selected,
    };
    let chart_table = table_attr::<nativeview_charts::Chart, _>(row, ChartRow::write);
    let listener_table = on_select.map(|_| {
        table_listener_attr::<nativeview_charts::Chart>(nativeview_abi::EventSet::one(ChartEvent::Select))
    });
    let combined_table = TableAttr::chain_opt(
        TableAttr::chain_opt(Some(chart_table), listener_table),
        nv_table,
    );

    let mut listeners: Vec<Attribute> = Vec::new();
    if let Some(cb) = on_select {
        listeners.push(nv_events::ontableevent(move |ev: TableEvent| {
            let data = ev.data();
            if data.table_key == nativeview_charts::Chart::KEY
                && <ChartEvent as nativeview_abi::EventEnum>::from_event_id(data.event_id)
                    == Some(ChartEvent::Select)
                && let Some(sel) = nativeview_charts::decode_chart_selection(&data.words)
            {
                cb.call(sel);
            }
        }));
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(hit_spec) = spec_for_hit {
            listeners.push(nv_events::onlayout(move |ev: RawNvEvent| {
                let w = ev.data().raw.payload_f32(2);
                let h = ev.data().raw.payload_f32(3);
                if w.is_finite() && h.is_finite() && w > 1.0 && h > 1.0 {
                    measured_size.set((w, h));
                }
            }));
            listeners.push(nv_events::onpointerdown(move |ev: PointerEvent| {
                let data = ev.data();
                if data.button != 0 {
                    return;
                }
                if let (Some(nx), Some(ny)) = (data.norm_x, data.norm_y) {
                    let (w, h) = *measured_size.peek();
                    if let Some(sel) =
                        nativeview_charts::hit_test_chart(&hit_spec, w, h, nx * w, ny * h)
                    {
                        cb.call(sel);
                    }
                }
            }));
        }
    }

    rsx! {
        view {
            test_id: test_id,
            accessibility_role: "region",
            accessibility_label: label_for_a11y,
            nv_table: combined_table,
            nv_style: base_style,
            ..listeners,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use nativeview_abi::{FrameId, SurfaceId};
    use crate::theme::Theme;
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_image::{read_image_src, Image as ImageTable, ImageFit, ImageSampling, ImageSrc, ImageSrcView};
    use nativeview_store::Rgba;
    use nativeview_tables::tables::{Accessibility, AriaRole};
    use nativeview_tables::TestIdExt;

    use super::*;

    #[test]
    fn image_component_handles_decorative_a11y_labelled_a11y_and_image_src_variants() {
        #[component]
        fn App() -> Element {
            let bytes = ImageSrc::EncodedBytes(Arc::from(&b"\x89PNG\r\n"[..]));
            rsx! {
                view {
                    Image {
                        test_id: Some("img-decorative".to_owned()),
                        src: "https://example.com/bg.png",
                        alt: Some(String::new()),
                    }
                    Image {
                        test_id: Some("img-labelled".to_owned()),
                        src: String::from("https://example.com/photo.png"),
                        alt: Some("Photo".to_owned()),
                        fit: ImageFit::Contain,
                        sampling: ImageSampling::High,
                        tint: Some(Theme::default().text.primary),
                        intrinsic_width: Some(640),
                        intrinsic_height: Some(480),
                    }
                    Image {
                        test_id: Some("img-explicit-a11y".to_owned()),
                        src: bytes,
                        alt: Some(String::new()),
                        accessibility_label: Some("Explicit Hero".to_owned()),
                    }
                    Image {
                        test_id: Some("img-empty-src".to_owned()),
                        src: "",
                    }
                }
            }
        }

        let mut surface = DioxusSurface::new(SurfaceId::ROOT, App);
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
            Some(Rgba::new(expected_tint.r, expected_tint.g, expected_tint.b, expected_tint.a))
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
        use nativeview_abi::{EventBatchBuf, EventFlags, InteractionEvent, TimestampUs, NV_POINTER_TYPE_MOUSE};
        use nativeview_charts::{ChartEventBufExt, chart_selection_of};

        fn sample_treemap() -> ChartSpec {
            ChartSpec::treemap().treemap_group(
                ChartTreemapGroup::new("Core", ChartColorSlot::Series0).items(vec![
                    ChartTreemapItem::new("abi", 80.0, ChartColorSlot::Series0).detail("L2"),
                    ChartTreemapItem::new("store", 40.0, ChartColorSlot::Series1).detail("L2"),
                ]),
            )
        }

        #[component]
        fn App() -> Element {
            let mut sel = use_signal(|| Some(ChartSelection::new(0, 0)));
            rsx! {
                view {
                    ChartView {
                        test_id: Some("interactive-chart".to_owned()),
                        spec: sample_treemap(),
                        selected: sel(),
                        on_select: move |next| sel.set(Some(next)),
                    }
                    ChartView {
                        test_id: Some("static-chart".to_owned()),
                        spec: sample_treemap(),
                    }
                }
            }
        }

        let mut surface = DioxusSurface::new(SurfaceId::ROOT, App);
        let mut backend = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut backend).expect("commit");

        let interactive = surface.store().find_by_test_id("interactive-chart").expect("interactive");
        let static_id = surface.store().find_by_test_id("static-chart").expect("static");

        let inter_row = surface.store().try_row::<nativeview_charts::Chart>(interactive).expect("row");
        assert!(inter_row.listeners().contains(ChartEvent::Select));
        assert_eq!(chart_selection_of(inter_row), Some(ChartSelection::new(0, 0)));

        let static_row = surface.store().try_row::<nativeview_charts::Chart>(static_id).expect("row");
        assert!(!static_row.listeners().contains(ChartEvent::Select));

        // 1. Direct ChartEvent::Select updates selected state.
        let mut batch = EventBatchBuf::new();
        batch.push_chart_select(SurfaceId::ROOT, interactive, TimestampUs(10), ChartSelection::new(0, 1));
        assert!(surface.dispatch_events(batch.as_validated()));
        surface.commit_to(FrameId(2), &mut backend).expect("commit");
        let after_ev = surface.store().try_row::<nativeview_charts::Chart>(interactive).expect("row");
        assert_eq!(chart_selection_of(after_ev), Some(ChartSelection::new(0, 1)));

        // 2. Native PointerDown with target-local norm hits tile (0, 0) after Layout sets chart size.
        let spec = sample_treemap();
        let (w, h) = (400.0f32, 240.0f32);
        let frame = nativeview_charts::geometry::compute_chart_frame(&spec, w, h);
        let layout = nativeview_charts::geometry::compute_treemap_for_spec(&spec, frame.plot);
        let t0 = layout.tiles.iter().find(|t| t.group_idx == 0 && t.item_idx == 0).expect("tile 0");
        let (tx, ty, tw, th) = t0.rect.to_pixels(frame.plot.x, frame.plot.y, frame.plot.w, frame.plot.h);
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
        let after_ptr = surface.store().try_row::<nativeview_charts::Chart>(interactive).expect("row");
        assert_eq!(chart_selection_of(after_ptr), Some(ChartSelection::new(0, 0)));
    }
}
