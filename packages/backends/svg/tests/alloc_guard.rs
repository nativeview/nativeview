//! Steady-state zero-allocation guard for warm `SvgBackend::export_svg_into_with_options`.

use std::sync::Arc;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_svg::{SvgBackend, SvgExportOptions};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::filter::{Filter, FilterList, FilterListRes};
use nativeview_tables::paint::{BackgroundFill, GradientStop};
use nativeview_tables::tables::{
    BackgroundFillRes, BoxShadow, BoxShadows, CornerCurve, Display, FlexDirection, Layout,
    Overflow, TextContent, Typography, Visual,
};
use nativeview_test_support::{install_counting_allocator, measure_allocs};

install_counting_allocator!();

#[test]
fn warm_reexport_allocates_zero_heap_bytes() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(480.0))
            .height(Length::points(240.0))
            .flex_direction(FlexDirection::Row);
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(12, 14, 20));
        let linear = BackgroundFillRes(BackgroundFill::linear(
            180.0,
            vec![
                GradientStop::new(0.0, ColorRgba::rgb(32, 36, 48)),
                GradientStop::new(1.0, ColorRgba::rgb(16, 18, 26)),
            ],
        ));
        let radial = BackgroundFillRes(BackgroundFill::radial(
            0.5,
            0.46,
            0.95,
            vec![
                GradientStop::new(0.0, ColorRgba::rgba(255, 180, 40, 64)),
                GradientStop::new(1.0, ColorRgba::TRANSPARENT),
            ],
        ));
        let shadows = BoxShadows(Arc::from([
            BoxShadow::new(0.0, 8.0, 18.0, Rgba::new(0, 0, 0, 110)),
            BoxShadow::new(0.0, 1.0, 0.0, Rgba::new(255, 255, 255, 24)).inset(),
        ]));
        let filter = FilterListRes(FilterList::from_slice(&[
            Filter::Blur(1.5),
            Filter::Saturate(1.1),
        ]));

        let mut c1 = tx.spawn();
        c1.edit::<Layout>()
            .width(Length::points(200.0))
            .height(Length::points(200.0));
        c1.edit::<Visual>()
            .background_fill(Some(&linear))
            .border_radius(22.0)
            .corner_curve(CornerCurve::Continuous)
            .border_width(1.0)
            .border_color(Rgba::new(255, 255, 255, 32))
            .overflow_x(Overflow::Clip)
            .overflow_y(Overflow::Clip)
            .box_shadows(Some(&shadows));
        let id1 = c1.id();

        let mut c2 = tx.spawn();
        c2.edit::<Layout>()
            .width(Length::points(200.0))
            .height(Length::points(200.0));
        c2.edit::<Visual>()
            .background_fill(Some(&radial))
            .border_radius(22.0)
            .corner_curve(CornerCurve::Continuous)
            .opacity(0.92)
            .filter(Some(&filter));
        let id2 = c2.id();

        tx.set_children(NodeId::ROOT, &[id1, id2]);
        tx.commit_into(&mut changes);
    }

    let mut backend = SvgBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 480.0,
            height: 240.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("commit");

    let opts = SvgExportOptions::with_clear_color(ColorRgba::rgb(8, 10, 14));
    let mut out = String::with_capacity(64 * 1024);

    // Warm-up pass populates internal staging buffers and hash tables.
    backend.export_svg_into_with_options(&store, opts, &mut out);
    assert!(out.starts_with("<svg ") && out.ends_with("</svg>"));
    let first = out.clone();

    let (_, stats) = measure_allocs(|| {
        backend.export_svg_into_with_options(&store, opts, &mut out);
    });
    assert_eq!(out, first, "re-export must be byte-for-byte deterministic");
    assert_eq!(
        stats.allocs, 0,
        "warm re-export must perform 0 heap allocations, got {stats:?}"
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn warm_reexport_with_text_allocates_zero_heap_bytes() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(320.0))
            .height(Length::points(120.0))
            .flex_direction(FlexDirection::Column)
            .row_gap(Length::points(8.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(12, 14, 20));

        let mut heading = tx.spawn();
        heading
            .edit::<Layout>()
            .width(Length::points(280.0))
            .height(Length::points(28.0));
        heading.edit::<TextContent>().text("NativeView Camera");
        heading
            .edit::<Typography>()
            .font_size(18.0)
            .font_weight(700)
            .color(Rgba::rgb(245, 247, 252));
        let heading_id = heading.id();

        let mut para = tx.spawn();
        para.edit::<Layout>()
            .width(Length::points(280.0))
            .height(Length::points(32.0));
        let para_id = para.id();

        let mut span = tx.spawn();
        span.edit::<Layout>().display(Display::Inline);
        span.edit::<TextContent>().text("camera.capture()");
        span.edit::<Typography>()
            .font_family(Some(&nativeview_store::TextRes::from("ui-monospace, monospace")))
            .font_size(13.0)
            .font_weight(500)
            .color(Rgba::rgb(251, 191, 36));
        let span_id = span.id();

        tx.set_children(para_id, &[span_id]);
        tx.set_children(NodeId::ROOT, &[heading_id, para_id]);
        tx.commit_into(&mut changes);
    }

    let engine = nativeview_export_fonts::bundled_export_text_engine();
    let mut backend = SvgBackend::with_text_engine(engine);
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 320.0,
            height: 120.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("commit");

    let opts = SvgExportOptions::with_clear_color(ColorRgba::rgb(12, 14, 20)).with_id_prefix("warm-");
    let mut out = String::with_capacity(128 * 1024);

    // Warm-up shapes text, extracts outlines, and primes all internal hash tables and buffers.
    backend.export_svg_into_with_options(&store, opts, &mut out);
    assert!(out.contains("<use href=\"#warm-p") && !out.contains("<text"));
    let first = out.clone();

    let (_, stats) = measure_allocs(|| {
        backend.export_svg_into_with_options(&store, opts, &mut out);
    });
    assert_eq!(out, first);
    assert_eq!(
        stats.allocs, 0,
        "warm re-export with text must perform 0 heap allocations, got {stats:?}"
    );
}

#[test]
fn warm_masks_and_directional_groups_reuse_storage_for_long_prefixes() {
    use nativeview_backend_svg::{SvgDocumentBuffers, SvgReplaySink};
    use nativeview_engine::LayoutRect;
    use nativeview_compositor::ReplaySink;
    use nativeview_tables::tables::MaskImage;

    let mut buffers=SvgDocumentBuffers::new();
    buffers.set_id_prefix(&"long-prefix".repeat(12));
    let rect=LayoutRect{x:1.,y:2.,width:50.,height:40.};
    let stages=FilterList::from([Filter::Blur(1.),Filter::DirectionalBlur{angle:37.,blur:4.},Filter::Saturate(0.5)]).lower();
    let mask=MaskImage::linear(45.,[GradientStop::new(0.,ColorRgba::WHITE),GradientStop::new(1.,ColorRgba::TRANSPARENT)]);
    let mut persp = nativeview_tables::transform::Mat4::perspective(300.).mul(&nativeview_tables::transform::Mat4::rotate_y(45.)).0;
    persp[12] = 20.;
    let mut render=|out:&mut String| {
        buffers.clear();
        let mut s=SvgReplaySink::new(&mut buffers,1.);
        s.push_transform_3d(persp);
        s.push_mask_layer(rect,&mask);
        s.push_filter(&stages);
        s.paint_backdrop(rect,ColorRgba::WHITE);
        s.pop_filter();
        s.pop_mask_layer();
        s.pop_transform();
        out.clear();
        buffers.finish_into(100.,100.,None,false,out);
    };
    let mut out=String::new();
    render(&mut out);
    let expected=out.clone();
    let (_,stats)=measure_allocs(||render(&mut out));
    assert_eq!(out,expected);
    assert_eq!(stats.allocs,0,"{stats:?}");
}
