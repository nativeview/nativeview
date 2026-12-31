use std::sync::Arc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_image::{
    Image as ImageTable, ImageFit, ImageSampling, ImageSrc, ImageSrcView, read_image_src,
};
use nativeview_reactive::LocalSignal;
use nativeview_store::Rgba;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{Accessibility, AriaRole};
use nativeview_view::{ReactiveSurface, view};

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

    let exp_id = store
        .find_by_test_id("img-explicit-a11y")
        .expect("explicit");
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
        EventBatchBuf, EventFlags, InteractionEvent, NV_POINTER_TYPE_MOUSE, TimestampUs,
    };
    use nativeview_charts::{ChartEventBufExt, chart_selection_of};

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
    layout_batch.push_layout(nativeview_abi::LayoutEventInput {
        surface: SurfaceId::ROOT,
        node: interactive,
        timestamp: TimestampUs(20),
        x: 0.0,
        y: 0.0,
        width: w,
        height: h,
    });
    assert!(surface.dispatch_events(layout_batch.as_validated()));
    surface.commit_to(FrameId(3), &mut backend).expect("commit");

    let mut ptr_batch = EventBatchBuf::new();
    ptr_batch.push_pointer(nativeview_abi::PointerEventInput {
        surface: SurfaceId::ROOT,
        node: interactive,
        timestamp: TimestampUs(30),
        event: InteractionEvent::PointerDown,
        x: tx + tw * 0.5,
        y: ty + th * 0.5,
        pointer_id: 1,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: Some((nx, ny)),
    });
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

#[test]
fn chart_view_supports_cartesian_hover_custom_formatter_tooltip_and_donut_center_slot() {
    use nativeview_abi::{
        EventBatchBuf, EventFlags, InteractionEvent, NV_POINTER_TYPE_MOUSE, TimestampUs,
    };
    use nativeview_charts::{ChartEventBufExt, chart_hover_of};
    use nativeview_view::AnyView;
    use std::sync::{Arc, Mutex};

    let spec = ChartSpec::donut()
        .center_metric("$128k", "Total")
        .pie_slice("Pro", 60.0, ChartColorSlot::Series0)
        .pie_slice("Team", 40.0, ChartColorSlot::Series1);

    let last_hover: Arc<Mutex<Option<ChartHoverEvent>>> = Arc::new(Mutex::new(None));
    let hover_sink = Arc::clone(&last_hover);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let hover_sink = Arc::clone(&hover_sink);
        view! {
            ChartView(
                test_id: "donut-chart",
                spec: spec.clone(),
                on_hover: move |ev: Option<ChartHoverEvent>| {
                    *hover_sink.lock().expect("lock") = ev;
                },
                format_value: move |(_series, val): (usize, f32)| format!("${val:.0}k"),
                render_tooltip: move |ctx: ChartTooltipContext| {
                    AnyView::new(view! {
                        Text(test_id: "custom-tip", format!("{}: {}", ctx.point_label, ctx.formatted_value))
                    })
                },
                center_content: AnyView::new(view! {
                    Text(test_id: "donut-center-slot", "$128k")
                }),
            )
        }
    });
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("commit");

    let chart_id = surface
        .store()
        .find_by_test_id("donut-chart")
        .expect("donut node");
    assert!(
        surface
            .store()
            .find_by_test_id("donut-center-slot")
            .is_some()
    );

    let (w, h) = (280.0f32, 280.0f32);
    let mut lb = EventBatchBuf::new();
    lb.push_layout(nativeview_abi::LayoutEventInput {
        surface: SurfaceId::ROOT,
        node: chart_id,
        timestamp: TimestampUs(10),
        x: 0.0,
        y: 0.0,
        width: w,
        height: h,
    });
    assert!(surface.dispatch_events(lb.as_validated()));
    surface.commit_to(FrameId(2), &mut backend).expect("commit");

    // Hover right side of donut (slice 0) -> triggers hover event & custom tooltip.
    let mut mv = EventBatchBuf::new();
    mv.push_pointer(nativeview_abi::PointerEventInput {
        surface: SurfaceId::ROOT,
        node: chart_id,
        timestamp: TimestampUs(20),
        event: InteractionEvent::PointerMove,
        x: w * 0.8,
        y: h * 0.5,
        pointer_id: 1,
        buttons: 0,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: Some((0.8, 0.5)),
    });
    assert!(surface.dispatch_events(mv.as_validated()));
    surface.commit_to(FrameId(3), &mut backend).expect("commit");
    let row = surface
        .store()
        .try_row::<nativeview_charts::Chart>(chart_id)
        .expect("chart row");
    assert_eq!(chart_hover_of(row), Some(ChartSelection::new(0, 0)));
    assert!(surface.store().find_by_test_id("custom-tip").is_some());

    // Hovering left side moves to slice 1, and PointerLeave clears hover state.
    let mut mv2 = EventBatchBuf::new();
    mv2.push_pointer(nativeview_abi::PointerEventInput {
        surface: SurfaceId::ROOT,
        node: chart_id,
        timestamp: TimestampUs(30),
        event: InteractionEvent::PointerMove,
        x: w * 0.2,
        y: h * 0.5,
        pointer_id: 1,
        buttons: 0,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: Some((0.2, 0.5)),
    });
    assert!(surface.dispatch_events(mv2.as_validated()));
    surface.commit_to(FrameId(4), &mut backend).expect("commit");
    let row2 = surface
        .store()
        .try_row::<nativeview_charts::Chart>(chart_id)
        .expect("row2");
    assert_eq!(chart_hover_of(row2), Some(ChartSelection::new(0, 1)));

    let mut leave = EventBatchBuf::new();
    leave.push_pointer(nativeview_abi::PointerEventInput {
        surface: SurfaceId::ROOT,
        node: chart_id,
        timestamp: TimestampUs(40),
        event: InteractionEvent::PointerLeave,
        x: 0.0,
        y: 0.0,
        pointer_id: 1,
        buttons: 0,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: None,
    });
    assert!(surface.dispatch_events(leave.as_validated()));
    surface.commit_to(FrameId(5), &mut backend).expect("commit");
    let row3 = surface
        .store()
        .try_row::<nativeview_charts::Chart>(chart_id)
        .expect("row3");
    assert_eq!(chart_hover_of(row3), None);
    assert_eq!(*last_hover.lock().expect("lock"), None);

    // Duplicate Hover / HoverLeave events are deduplicated against active_hit.
    let mut h_batch = EventBatchBuf::new();
    let h_ev = ChartHoverEvent {
        selection: ChartSelection::new(0, 0),
        anchor_x: 100.0,
        anchor_y: 80.0,
        value: 42.0,
    };
    h_batch.push_chart_hover(SurfaceId::ROOT, chart_id, TimestampUs(50), h_ev);
    h_batch.push_chart_hover(SurfaceId::ROOT, chart_id, TimestampUs(51), h_ev);
    assert!(surface.dispatch_events(h_batch.as_validated()));
    assert_eq!(*last_hover.lock().expect("lock"), Some(h_ev));
}

#[test]
fn chart_view_preserves_spec_show_crosshair_when_prop_omitted() {
    use nativeview_charts::{Chart, ChartColorSlot, ChartSeries, ChartSpec};

    let spec = ChartSpec::line()
        .show_crosshair(false)
        .series(ChartSeries::from_ys(
            "S",
            ChartColorSlot::Series0,
            [1.0, 2.0, 3.0],
        ));
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        view! {
            ChartView(test_id: "no-crosshair", spec: spec.clone())
        }
    });
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("commit");
    let id = surface
        .store()
        .find_by_test_id("no-crosshair")
        .expect("node");
    let row = surface.store().try_row::<Chart>(id).expect("chart row");
    let decoded = surface
        .store()
        .resource::<ChartSpec>(row.spec())
        .expect("spec")
        .to_owned();
    assert!(
        !decoded.show_crosshair,
        "omitted show_crosshair prop must preserve spec.show_crosshair"
    );
}

#[test]
fn image_inset_ring_zero_wrapper_when_false_and_polarity_overlay_when_true() {
    use crate::theme::ThemeProvider;
    use nativeview_tables::tables::{BoxShadows, CornerCurve, Interaction, PointerEvents, Visual};

    type TogglePair = (LocalSignal<bool>, LocalSignal<bool>);
    let handles: std::rc::Rc<std::cell::Cell<Option<TogglePair>>> =
        std::rc::Rc::new(std::cell::Cell::new(None));
    let handles_init = std::rc::Rc::clone(&handles);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let ring_on = LocalSignal::new(true);
        let dark = LocalSignal::new(false);
        handles_init.set(Some((ring_on, dark)));
        view! {
            ThemeProvider(theme: move || if dark.get() { Theme::DARK } else { Theme::LIGHT }) {
                Node {
                    Image(
                        test_id: "img-plain",
                        src: "https://example.com/a.png",
                        alt: "Plain",
                    )
                    Image(
                        test_id: "img-ringed",
                        src: "https://example.com/b.png",
                        alt: "Ringed",
                        inset_ring: ring_on,
                        nv_style: TypedStyle::new()
                            .width_px(120.0)
                            .height_px(80.0)
                            .radius(14.0)
                            .squircle(),
                    )
                }
            }
        }
    });
    let mut backend = HeadlessBackend::new();
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("frame 1");
    let (ring_on, dark) = handles.get().expect("signals initialized");

    // Static `inset_ring: false` (default) emits zero wrapper nodes: single LeafNode with ImageTable.
    let plain_id = surface.store().find_by_test_id("img-plain").expect("plain");
    assert!(surface.store().try_row::<ImageTable>(plain_id).is_some());
    assert!(surface.store().children(plain_id).is_empty());

    // `inset_ring: true` wraps media + pointer-events:none aria-hidden inset BoxShadow overlay.
    let frame_id = surface
        .store()
        .find_by_test_id("img-ringed")
        .expect("ringed");
    let kids = surface.store().children(frame_id);
    assert_eq!(kids.len(), 2, "frame holds media leaf + inset ring overlay");
    let media_id = kids[0];
    let ring_id = kids[1];
    assert!(surface.store().try_row::<ImageTable>(media_id).is_some());
    assert!(
        surface
            .store()
            .try_row::<Accessibility>(ring_id)
            .is_some_and(|a| a.hidden())
    );
    assert_eq!(
        surface
            .store()
            .try_row::<Interaction>(ring_id)
            .and_then(|i| i.pointer_events()),
        Some(PointerEvents::None)
    );

    let ring_vis = surface
        .store()
        .try_row::<Visual>(ring_id)
        .expect("ring vis");
    assert_eq!(
        ring_vis.border_radius(),
        14.0,
        "overlay inherits outer radius"
    );
    assert_eq!(
        ring_vis.corner_curve(),
        CornerCurve::Continuous,
        "overlay inherits squircle"
    );
    let light_shadow = surface
        .store()
        .resource::<BoxShadows>(ring_vis.box_shadows())
        .and_then(|s| s.get(0))
        .expect("light inset shadow");
    assert!(light_shadow.inset);
    assert_eq!(light_shadow.spread_radius, 1.0);
    assert_eq!(light_shadow.color, Rgba::new(0, 0, 0, 24));

    // Dark polarity flips rim to translucent white.
    surface.run_in_runtime(|| dark.set(true));
    surface
        .commit_to(FrameId(2), &mut backend)
        .expect("frame 2");
    let dark_vis = surface
        .store()
        .try_row::<Visual>(ring_id)
        .expect("dark vis");
    let dark_shadow = surface
        .store()
        .resource::<BoxShadows>(dark_vis.box_shadows())
        .and_then(|s| s.get(0))
        .expect("dark inset shadow");
    assert!(dark_shadow.inset);
    assert_eq!(dark_shadow.color, Rgba::new(255, 255, 255, 34));

    // Reactive `inset_ring: false` clears the inset shadow cleanly.
    surface.run_in_runtime(|| ring_on.set(false));
    surface
        .commit_to(FrameId(3), &mut backend)
        .expect("frame 3");
    let off_vis = surface.store().try_row::<Visual>(ring_id).expect("off vis");
    assert!(
        surface
            .store()
            .resource::<BoxShadows>(off_vis.box_shadows())
            .is_none_or(|s| s.is_empty()),
        "disabling inset_ring clears box_shadows"
    );
}

#[test]
fn image_on_error_attaches_to_image_media_leaf_with_and_without_inset_ring() {
    use std::cell::Cell;
    use std::rc::Rc;

    use nativeview_abi::{EventBatchBuf, TimestampUs};
    use crate::ThemeProvider;

    for use_ring in [false, true] {
        let hits = Rc::new(Cell::new(0u32));
        let hits_cb = Rc::clone(&hits);
        let mut backend = HeadlessBackend::new();
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let hits_cb = Rc::clone(&hits_cb);
            ThemeProvider::builder()
                .theme(Theme::LIGHT)
                .children(AnyView::new(view! {
                    Node {
                        Image(
                            src: ImageSrc::Url("https://broken.invalid/cover.png".into()),
                            inset_ring: use_ring,
                            on_error: move |()| hits_cb.set(hits_cb.get() + 1),
                        )
                    }
                }))
                .build()
        });
        surface.commit_to(FrameId(1), &mut backend).expect("frame 1");

        // Find the actual `nv.image` leaf node (not the `image-frame` wrapper when `inset_ring=true`).
        let image_leaf = {
            let store = surface.store();
            let mut stack = vec![nativeview_store::NodeId::ROOT];
            let mut found = None;
            while let Some(id) = stack.pop() {
                if store.try_row::<ImageTable>(id).is_some() {
                    found = Some(id);
                    break;
                }
                stack.extend_from_slice(store.children(id));
            }
            found.expect("nv.image leaf node mounted")
        };

        // Non-bubbling custom "error" on the nv.image leaf must reach `on_error` directly.
        let mut batch = EventBatchBuf::new();
        batch.push_custom(SurfaceId::ROOT, image_leaf, TimestampUs(10), "error", &[]);
        let _ = surface.dispatch_events(batch.as_validated());
        assert_eq!(
            hits.get(),
            1,
            "on_error must fire directly on nv.image leaf (inset_ring={use_ring})"
        );
    }
}
