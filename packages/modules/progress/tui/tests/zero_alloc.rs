//! Zero-allocation steady-state paint guard for `nativeview-progress-tui`.

use std::hint::black_box;

use nativeview_backend_tui::{CellTextMeasurer, TuiBackend};
use nativeview_engine::StoreBackend;
use nativeview_layout::{
    AvailableSpace, LeafMeasureContext, LeafMeasureHook, ResolvedTextStyle, Size,
};
use nativeview_progress::{Progress, ProgressValue};
use nativeview_progress_tui::ProgressTuiMeasureHook;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{FlexDirection, Layout};
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

#[test]
fn steady_state_progress_tui_paint_is_zero_alloc() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let det;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(32.0 * 8.0))
            .height(Length::points(6.0 * 16.0));
        det = tx.create();
        ProgressValue {
            value: 0.63,
            total: 1.0,
            ..Default::default()
        }
        .write(&mut tx, det);
        let ind = tx.create();
        ProgressValue {
            indeterminate: true,
            ..Default::default()
        }
        .write(&mut tx, ind);
        tx.set_children(NodeId::ROOT, &[det, ind]);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(32, 6);
    nativeview_progress_tui::register_on(&mut backend);
    let measure_hook = ProgressTuiMeasureHook::new(backend.metrics());
    let measurer = CellTextMeasurer::new(backend.metrics(), true);
    let resolved = ResolvedTextStyle::default();
    backend.commit(&store, &changes).expect("warm commit");
    assert!(backend.needs_next_frame(), "indeterminate progress must require ticks");
    let mut ansi = Vec::with_capacity(8192);
    backend.flush(None, &mut ansi);

    // Warm value-mutation transaction + animation step so scratch buffers are at steady capacity.
    {
        let mut tx = store.tx();
        tx.edit::<Progress>(det).value(0.25);
        tx.commit_into(&mut changes);
    }
    let _ = backend.advance_animations(&store, 0.1);
    backend.flush(None, &mut ansi);

    let mut total_dirty = 0usize;
    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for step in 0..64usize {
            let val = if step % 2 == 0 { 0.75 } else { 0.25 };
            {
                let mut tx = store.tx();
                tx.edit::<Progress>(det).value(val);
                tx.commit_into(&mut changes);
            }
            let ctx = LeafMeasureContext {
                store: &store,
                node: det,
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
            black_box(backend.advance_animations(&store, 0.1));
            ansi.clear();
            total_dirty += black_box(backend.flush(None, &mut ansi));
        }
    });
    assert!(total_dirty > 0, "zero_alloc guard must flush non-zero dirty cells");
    assert_eq!(
        (allocs, bytes),
        (0, 0),
        "steady-state ProgressTuiSystem advance_animations+paint+measure+flush must not allocate"
    );
}
