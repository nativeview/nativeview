//! `CountingAlloc` guard: steady-state `nativeview-stepper` reads, range/step math, and
//! `StepperMeasureHook` make zero heap allocations.

use std::hint::black_box;

use nativeview_layout::{
    AvailableSpace, HeuristicTextMeasurer, LeafMeasureContext, LeafMeasureHook, ResolvedTextStyle,
    Size,
};
use nativeview_stepper::{
    Stepper, StepperMeasureHook, StepperValue, can_decrement, can_increment, clamp_stepper_value,
    resolve_stepper_nav_key, step_stepper_value,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn stepper_steady_state_reads_math_and_measure_hook_are_zero_alloc() {
    nativeview_tables::tables::register_core_tables();
    let (_, probe) = count_allocs(|| black_box(Box::new(1u8)));
    assert!(probe >= 1, "CountingAlloc positive control must observe >= 1 allocation");

    let mut store = NodeStore::new();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        StepperValue {
            value: 4.0,
            min: 0.0,
            max: 10.0,
            step: 1.0,
            wraps: false,
            disabled: false,
            label: "Quantity".to_owned(),
            tint: Some(Rgba::rgb(37, 99, 235)),
        }
        .write(&mut tx, n);
        tx.commit_into(&mut ChangeSet::default());
        n
    };

    let (acc, read_allocs) = count_allocs(|| {
        let mut total = 0.0f32;
        for _ in 0..64 {
            if let Some(row) = store.try_row::<Stepper>(black_box(node)) {
                let c = clamp_stepper_value(row.value(), row.min(), row.max());
                let dec = can_decrement(c, row.min(), row.max(), row.wraps(), row.disabled());
                let inc = can_increment(c, row.min(), row.max(), row.wraps(), row.disabled());
                if dec && inc {
                    let s = step_stepper_value(c, row.min(), row.max(), row.step(), row.wraps(), 1)
                        .unwrap_or(c);
                    let k = resolve_stepper_nav_key(
                        "ArrowUp",
                        s,
                        row.min(),
                        row.max(),
                        row.step(),
                        row.wraps(),
                        false,
                    )
                    .unwrap_or(s);
                    total += k;
                }
            }
        }
        total
    });
    assert!(acc > 0.0);
    assert_eq!(
        read_allocs, 0,
        "`Stepper` reads and stepping math must make 0 heap allocations"
    );

    let measurer = HeuristicTextMeasurer;
    let resolved = ResolvedTextStyle::default();
    let ctx = LeafMeasureContext {
        store: &store,
        node,
        known_dimensions: Size { width: None, height: None },
        available_space: Size {
            width: AvailableSpace::MaxContent,
            height: AvailableSpace::MaxContent,
        },
        text_measurer: &measurer,
        resolved_text: &resolved,
        aspect_ratio: None,
    };
    let (measured, measure_allocs) = count_allocs(|| StepperMeasureHook.measure(black_box(&ctx)));
    let sz = measured.expect("standalone stepper intrinsic size");
    assert!(sz.width > 0.0 && sz.height > 0.0, "{sz:?}");
    assert_eq!(
        measure_allocs, 0,
        "`StepperMeasureHook::measure` must make 0 heap allocations"
    );
}
