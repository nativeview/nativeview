//! Zero-allocation steady-state paint guard for `nativeview-canvas-tui`.

use std::hint::black_box;

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{RasterProtocol, TuiBackend};
use nativeview_canvas::{Canvas, DrawListRecorder};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::Layout;
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

fn run_zero_alloc_check(protocol: RasterProtocol) {
    let mut rec = DrawListRecorder::new();
    rec.clear(ColorRgba::rgb(15, 23, 42))
        .fill_rounded_rect(6.0, 6.0, 68.0, 36.0, 8.0, ColorRgba::rgb(37, 99, 235))
        .fill_circle(40.0, 24.0, 12.0, ColorRgba::rgb(250, 204, 21))
        .stroke_polyline(
            &[(8.0, 40.0), (40.0, 16.0), (72.0, 32.0)],
            2.0,
            ColorRgba::WHITE,
        );
    let dl = rec.finish();

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(16.0 * 8.0))
            .height(Length::points(6.0 * 16.0));
        let node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        tx.edit::<Layout>(node)
            .width(Length::points(10.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        tx.edit::<Canvas>(node)
            .draw_list_ephemeral(&dl)
            .generation(1);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(16, 6);
    backend.set_raster_protocol(protocol);
    nativeview_canvas_tui::register_on(&mut backend);
    backend.commit(&store, &changes).expect("warm commit");
    let mut ansi = Vec::with_capacity(16_384);
    backend.flush(None, &mut ansi);

    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for _ in 0..32 {
            backend.paint_with_store(&store);
            ansi.clear();
            black_box(backend.flush(None, &mut ansi));
        }
    });
    assert_eq!(
        (allocs, bytes),
        (0, 0),
        "steady-state CanvasTuiSystem paint under {protocol:?} must not allocate"
    );
}

#[test]
fn steady_state_canvas_tui_paint_is_zero_alloc() {
    run_zero_alloc_check(RasterProtocol::default());
    run_zero_alloc_check(RasterProtocol::KittyDirect);
}
