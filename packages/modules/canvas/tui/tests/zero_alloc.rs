//! Zero-allocation steady-state paint guard for `nativeview-canvas-tui` covering both recorded
//! `DrawList` and `DirectCanvasRegistry` + `clip_rect`/`restore_clip` across multiple differently
//! sized canvas nodes.

use std::hint::black_box;

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{RasterProtocol, TuiBackend};
use nativeview_canvas::{Canvas, CanvasPainter, DirectCanvasRegistry, DrawListRecorder};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{FlexDirection, Layout, Visual};
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

fn run_zero_alloc_check(protocol: RasterProtocol) {
    let (_, ctrl) = measure_allocs(|| {
        black_box(Box::new(0xCAFE_BABEu64));
    });
    assert!(ctrl.allocs >= 1 && ctrl.bytes >= 8, "CountingAlloc control failed: {ctrl:?}");

    let mut rec = DrawListRecorder::new();
    rec.clear(ColorRgba::rgb(15, 23, 42))
        .fill_rounded_rect(6.0, 6.0, 68.0, 36.0, 8.0, ColorRgba::rgb(37, 99, 235))
        .fill_circle(40.0, 24.0, 12.0, ColorRgba::rgb(250, 204, 21));
    let dl = rec.finish();

    let direct = DirectCanvasRegistry::new();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let badge = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Row)
            .width(Length::points(24.0 * 8.0))
            .height(Length::points(6.0 * 16.0));

        // Canvas 1: recorded DrawList (10×4 cells).
        let n_rec = tx.create();
        tx.edit::<Layout>(n_rec)
            .width(Length::points(10.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        tx.edit::<Canvas>(n_rec)
            .draw_list_ephemeral(&dl)
            .generation(1);

        // Canvas 2: DirectCanvasRegistry of DIFFERENT size (8×5 cells) using clip_rect + restore_clip!
        let n_dir = tx.create();
        tx.edit::<Layout>(n_dir)
            .width(Length::points(8.0 * 8.0))
            .height(Length::points(5.0 * 16.0));
        direct.bind(&mut tx, n_dir, |p: &mut dyn CanvasPainter, sz| {
            p.clear(ColorRgba::rgb(16, 24, 48));
            p.clip_rect(0.0, 0.0, sz.width * 0.5, sz.height);
            p.fill_rect(0.0, 0.0, sz.width, sz.height, ColorRgba::rgb(250, 204, 21));
            p.restore_clip();
        });

        let sib = tx.create();
        tx.edit::<Layout>(sib)
            .width(Length::points(4.0 * 8.0))
            .height(Length::points(2.0 * 16.0));
        tx.edit::<Visual>(sib).background(Rgba::rgb(20, 30, 40));

        tx.set_children(NodeId::ROOT, &[n_rec, n_dir, sib]);
        tx.commit_into(&mut changes);
        sib
    };

    let mut backend = TuiBackend::new(24, 6);
    backend.set_raster_protocol(protocol);
    nativeview_canvas_tui::register_on_with_direct(&mut backend, direct);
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
        "steady-state multi-canvas (recorded + direct clip_rect) CanvasTuiSystem paint under {protocol:?} must not allocate"
    );
}

#[test]
fn steady_state_canvas_tui_paint_is_zero_alloc() {
    run_zero_alloc_check(RasterProtocol::default());
    run_zero_alloc_check(RasterProtocol::KittyDirect);
}
