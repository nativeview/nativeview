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
    layout_batch.push_layout(nativeview_abi::LayoutEventInput { surface: SurfaceId::ROOT, node: interactive, timestamp: TimestampUs(20), x: 0.0, y: 0.0, width: w, height: h });
    assert!(surface.dispatch_events(layout_batch.as_validated()));
    surface.commit_to(FrameId(3), &mut backend).expect("commit");

    let mut ptr_batch = EventBatchBuf::new();
    ptr_batch.push_pointer(nativeview_abi::PointerEventInput { surface: SurfaceId::ROOT, node: interactive, timestamp: TimestampUs(30), event: InteractionEvent::PointerDown, x: tx + tw * 0.5, y: ty + th * 0.5, pointer_id: 1, buttons: 1, pointer_type: NV_POINTER_TYPE_MOUSE, primary: true, flags: EventFlags::EMPTY, norm: Some((nx, ny)) });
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
