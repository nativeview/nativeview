//! Zero-allocation steady-state paint guard for `nativeview-stepper-tui`.

use std::hint::black_box;

use nativeview_backend_tui::TuiBackend;
use nativeview_engine::StoreBackend;
use nativeview_stepper::StepperValue;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{FlexDirection, Layout};
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

#[test]
fn steady_state_stepper_tui_paint_is_zero_alloc() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(24.0 * 8.0))
            .height(Length::points(6.0 * 16.0));
        let a = tx.create();
        StepperValue {
            value: 42.0,
            min: 0.0,
            max: 100.0,
            step: 1.0,
            ..Default::default()
        }
        .write(&mut tx, a);
        let b = tx.create();
        StepperValue {
            value: 3.25,
            min: 0.0,
            max: 10.0,
            step: 0.25,
            ..Default::default()
        }
        .write(&mut tx, b);
        tx.set_children(NodeId::ROOT, &[a, b]);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(24, 6);
    nativeview_stepper_tui::register_on(&mut backend);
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
        "steady-state StepperTuiSystem paint must not allocate"
    );
}
