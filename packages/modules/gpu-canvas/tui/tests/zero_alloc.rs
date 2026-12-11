//! Non-vacuous zero-allocation steady-state guard for `nativeview-gpu-canvas-tui`.

use std::hint::black_box;
use std::sync::Arc;

use nativeview_backend_tui::{CellTextMeasurer, TuiBackend};
use nativeview_engine::StoreBackend;
use nativeview_gpu_canvas::{cpu_rgba_lease, GpuSurface, GpuSurfaceFrameHub};
use nativeview_gpu_canvas_tui::GpuCanvasTuiMeasureHook;
use nativeview_layout::{
    AvailableSpace, LeafMeasureContext, LeafMeasureHook, ResolvedTextStyle, Size,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::Layout;
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

#[test]
fn steady_state_gpu_canvas_tui_paint_is_zero_alloc() {
    let hub = Arc::new(GpuSurfaceFrameHub::new());
    let frame_a = cpu_rgba_lease(1, 16, 12, 1, [40u8, 160, 240, 255].repeat(16 * 12))
        .expect("frame_a lease");
    let frame_b = cpu_rgba_lease(1, 16, 12, 2, [240u8, 120, 60, 255].repeat(16 * 12))
        .expect("frame_b lease");
    assert!(hub.publish_surface(1, frame_a.clone()));

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(20.0 * 8.0))
            .height(Length::points(8.0 * 16.0));
        node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        tx.edit::<Layout>(node)
            .width(Length::points(20.0 * 8.0))
            .height(Length::points(8.0 * 16.0));
        tx.edit::<GpuSurface>(node).surface_id(1).frame_rev(1);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(20, 8);
    nativeview_gpu_canvas_tui::register_on_with_hub(&mut backend, Arc::clone(&hub));
    let measure_hook = GpuCanvasTuiMeasureHook::new(backend.metrics());
    let measurer = CellTextMeasurer::new(backend.metrics(), true);
    let resolved = ResolvedTextStyle::default();

    let mut ansi = Vec::with_capacity(32_768);
    backend.commit(&store, &changes).expect("warm commit");
    backend.paint_with_store(&store);
    backend.flush(None, &mut ansi);

    // Warm one frame swap + revision bump so ChangeSet scratch capacity is settled.
    assert!(hub.publish_surface(1, frame_b.clone()));
    {
        let mut tx = store.tx();
        tx.edit::<GpuSurface>(node).frame_rev(2);
        tx.commit_into(&mut changes);
    }
    backend.paint_with_store(&store);
    ansi.clear();
    backend.flush(None, &mut ansi);

    let mut total_dirty = 0usize;
    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for step in 0..32usize {
            let lease = if step % 2 == 0 {
                frame_a.clone()
            } else {
                frame_b.clone()
            };
            hub.publish_surface(1, lease);
            {
                let mut tx = store.tx();
                tx.edit::<GpuSurface>(node).frame_rev((step + 3) as u32);
                tx.commit_into(&mut changes);
            }
            let ctx = LeafMeasureContext {
                store: &store,
                node,
                known_dimensions: Size {
                    width: None,
                    height: None,
                },
                available_space: Size {
                    width: AvailableSpace::MaxContent,
                    height: AvailableSpace::MaxContent,
                },
                text_measurer: &measurer,
                resolved_text: &resolved,
                aspect_ratio: None,
            };
            black_box(measure_hook.measure(&ctx));
            backend.paint_with_store(&store);
            ansi.clear();
            total_dirty += black_box(backend.flush(None, &mut ansi));
        }
    });
    assert!(total_dirty > 0, "zero_alloc guard must flush non-zero dirty cells");
    assert_eq!(
        (allocs, bytes),
        (0, 0),
        "steady-state GpuCanvasTuiSystem paint+measure+flush must not allocate"
    );
}
