//! Zero-allocation steady-state paint guard for `nativeview-shader-tui` (CPU path).

use std::hint::black_box;

use nativeview_backend_tui::{RasterProtocol, TuiBackend};
use nativeview_engine::StoreBackend;
use nativeview_shader::{ShaderPreset, ShaderView};
use nativeview_shader_tui::ShaderTuiSystem;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::Layout;
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

fn run_zero_alloc_check(protocol: RasterProtocol, animate: bool) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(12.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        let node = ShaderView::preset(ShaderPreset::AuroraGlow)
            .time_s(0.5)
            .animate(animate)
            .create(&mut tx);
        tx.set_children(NodeId::ROOT, &[node]);
        tx.edit::<Layout>(node)
            .width(Length::points(8.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(12, 4);
    backend.set_raster_protocol(protocol);
    if animate {
        backend.register_table_system(ShaderTuiSystem::new());
    } else {
        backend.register_table_system(ShaderTuiSystem::with_fixed_time(0.5));
    }
    backend.commit(&store, &changes).expect("warm commit");
    let mut ansi = Vec::with_capacity(16_384);
    backend.flush(None, &mut ansi);

    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for _ in 0..16 {
            backend.paint_with_store(&store);
            ansi.clear();
            black_box(backend.flush(None, &mut ansi));
        }
    });
    assert_eq!(
        (allocs, bytes),
        (0, 0),
        "steady-state ShaderTuiSystem paint (protocol={protocol:?}, animate={animate}) must not allocate"
    );
}

#[test]
fn steady_state_shader_tui_paint_is_zero_alloc() {
    run_zero_alloc_check(RasterProtocol::default(), false);
    run_zero_alloc_check(RasterProtocol::default(), true);
    run_zero_alloc_check(RasterProtocol::KittyDirect, false);
}
