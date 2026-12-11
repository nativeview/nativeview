//! Zero-allocation steady-state paint guard for `nativeview-stepper-tui`.

use std::hint::black_box;

use nativeview_backend_tui::{CellTextMeasurer, TuiBackend};
use nativeview_engine::StoreBackend;
use nativeview_layout::{
    AvailableSpace, LeafMeasureContext, LeafMeasureHook, ResolvedTextStyle, Size,
};
use nativeview_stepper::{Stepper, StepperValue};
use nativeview_stepper_tui::StepperTuiMeasureHook;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{FlexDirection, Layout};
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

#[test]
fn steady_state_stepper_tui_paint_is_zero_alloc() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let a;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(24.0 * 8.0))
            .height(Length::points(6.0 * 16.0));
        a = tx.create();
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
    let measure_hook = StepperTuiMeasureHook::new(backend.metrics());
    let measurer = CellTextMeasurer::new(backend.metrics(), true);
    let resolved = ResolvedTextStyle::default();
    backend.commit(&store, &changes).expect("warm commit");
    let mut ansi = Vec::with_capacity(8192);
    backend.flush(None, &mut ansi);

    // Warm value-mutation transaction so scratch buffers are at steady capacity.
    {
        let mut tx = store.tx();
        tx.edit::<Stepper>(a).value(17.0);
        tx.commit_into(&mut changes);
    }
    backend.paint_with_store(&store);
    backend.flush(None, &mut ansi);

    let mut total_dirty = 0usize;
    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for step in 0..64usize {
            let val = if step % 2 == 0 { 88.0 } else { 17.0 };
            {
                let mut tx = store.tx();
                tx.edit::<Stepper>(a).value(val);
                tx.commit_into(&mut changes);
            }
            let ctx = LeafMeasureContext {
                store: &store,
                node: a,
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
        "steady-state StepperTuiSystem paint+measure+flush must not allocate"
    );
}
