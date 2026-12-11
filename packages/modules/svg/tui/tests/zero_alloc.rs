//! Zero-allocation steady-state paint & measure guard for `nativeview-svg-tui`.

use std::hint::black_box;
use std::sync::Arc;

use nativeview_backend_tui::{RasterProtocol, TuiBackend};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_svg::{Svg, SvgPicture};
use nativeview_svg_tui::SvgTuiCache;
use nativeview_tables::tables::{FlexDirection, Layout, Visual};
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

fn run_zero_alloc_check(protocol: RasterProtocol) {
    let (_, ctrl) = measure_allocs(|| {
        black_box(Box::new(0xABCD_1234u64));
    });
    assert!(ctrl.allocs >= 1 && ctrl.bytes >= 8, "CountingAlloc control failed: {ctrl:?}");

    let icon_a = SvgPicture::from_stroked_paths(24.0, 24.0, 2.0, &["M5 13l4 4L19 7"]);
    let icon_b = SvgPicture::from_paths(32.0, 32.0, &["M4 4 L28 4 L28 28 L4 28 Z"]);
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let badge = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Row)
            .width(Length::points(24.0 * 8.0))
            .height(Length::points(6.0 * 16.0));
        let a = tx.create();
        tx.edit::<Layout>(a)
            .width(Length::points(10.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        tx.edit::<Svg>(a)
            .picture(Some(&icon_a))
            .tint(Some(Rgba::rgb(34, 197, 94)));

        // Second SVG relies on `SvgTuiMeasureHook` for intrinsic sizing.
        let b = tx.create();
        tx.edit::<Svg>(b)
            .picture(Some(&icon_b))
            .tint(Some(Rgba::rgb(59, 130, 246)));

        let sib = tx.create();
        tx.edit::<Layout>(sib)
            .width(Length::points(4.0 * 8.0))
            .height(Length::points(2.0 * 16.0));
        tx.edit::<Visual>(sib).background(Rgba::rgb(20, 30, 40));

        tx.set_children(NodeId::ROOT, &[a, b, sib]);
        tx.commit_into(&mut changes);
        sib
    };

    let mut backend = TuiBackend::new(24, 6);
    backend.set_raster_protocol(protocol);
    nativeview_svg_tui::register_on_with_cache(
        &mut backend,
        Arc::new(SvgTuiCache::new(16, 1024 * 1024)),
    );
    backend.commit(&store, &changes).expect("warm commit");
    let mut ansi = Vec::with_capacity(32_768);
    backend.flush(None, &mut ansi);

    let mut c_even = ChangeSet::default();
    let mut c_odd = ChangeSet::default();
    for step in 0..2 {
        let mut tx = store.tx();
        let bg = if step == 0 {
            Rgba::rgb(40, 60, 80)
        } else {
            Rgba::rgb(80, 40, 60)
        };
        tx.edit::<Visual>(badge).background(bg);
        let cs = if step == 0 { &mut c_even } else { &mut c_odd };
        tx.commit_into(cs);
        backend.commit(&store, cs).expect("warm toggle");
        ansi.clear();
        backend.flush(None, &mut ansi);
    }

    let (total_dirty, AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        let mut dirty_sum = 0usize;
        for step in 0..16 {
            let cs = if step % 2 == 0 { &mut c_even } else { &mut c_odd };
            {
                let mut tx = store.tx();
                let bg = if step % 2 == 0 {
                    Rgba::rgb(40, 60, 80)
                } else {
                    Rgba::rgb(80, 40, 60)
                };
                tx.edit::<Visual>(badge).background(bg);
                tx.commit_into(cs);
            }
            backend.commit(&store, cs).expect("steady commit");
            ansi.clear();
            let d = backend.flush(None, &mut ansi);
            assert!(d > 0 && !ansi.is_empty(), "flush must emit dirty ANSI bytes");
            dirty_sum += d;
        }
        black_box(dirty_sum)
    });
    assert!(total_dirty > 0);
    assert_eq!(
        (allocs, bytes),
        (0, 0),
        "steady-state multi-SVG SvgTuiSystem paint under {protocol:?} must not allocate"
    );
}

#[test]
fn steady_state_svg_tui_paint_is_zero_alloc() {
    run_zero_alloc_check(RasterProtocol::default());
    run_zero_alloc_check(RasterProtocol::KittyDirect);
}
