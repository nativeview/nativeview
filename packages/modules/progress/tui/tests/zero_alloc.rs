//! Zero-allocation steady-state paint guard for `nativeview-progress-tui`.

use std::hint::black_box;

use nativeview_backend_tui::TuiBackend;
use nativeview_engine::StoreBackend;
use nativeview_progress::ProgressValue;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{FlexDirection, Layout};
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

#[test]
fn steady_state_progress_tui_paint_is_zero_alloc() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(32.0 * 8.0))
            .height(Length::points(6.0 * 16.0));
        let det = tx.create();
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
    backend.commit(&store, &changes).expect("warm commit");
    let mut ansi = Vec::with_capacity(8192);
    backend.flush(None, &mut ansi);

    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for _ in 0..64 {
            backend.paint_with_store(&store);
            ansi.clear();
            black_box(backend.flush(None, &mut ansi));
        }
    });
    assert_eq!(
        (allocs, bytes),
        (0, 0),
        "steady-state ProgressTuiSystem paint must not allocate"
    );
}
