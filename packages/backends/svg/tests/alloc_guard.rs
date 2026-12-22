//! Steady-state zero-allocation guard for warm `SvgBackend::export_svg_into_with_options`.

use std::sync::Arc;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_svg::{SvgBackend, SvgExportOptions};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::filter::{Filter, FilterList, FilterListRes};
use nativeview_tables::paint::{BackgroundFill, GradientStop};
use nativeview_tables::tables::{
    BackgroundFillRes, BoxShadow, BoxShadows, CornerCurve, FlexDirection, Layout, Overflow, Visual,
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
