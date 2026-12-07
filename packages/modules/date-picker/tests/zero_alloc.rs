//! `CountingAlloc` guard: steady-state `nativeview-date-picker` reads, calendar math, ISO
//! formatting/parsing, and `DatePickerMeasureHook` make zero heap allocations.

use std::hint::black_box;

use nativeview_date_picker::{
    DatePicker, DatePickerMeasureHook, DatePickerValue, add_days_packed, add_months_packed,
    clamp_date, format_iso_date, parse_iso_date,
};
use nativeview_layout::{
    AvailableSpace, HeuristicTextMeasurer, LeafMeasureContext, LeafMeasureHook, ResolvedTextStyle,
    Size,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn date_picker_steady_state_reads_iso_math_and_measure_hook_are_zero_alloc() {
    nativeview_tables::tables::register_core_tables();
    let (_, probe) = count_allocs(|| black_box(Box::new(1u8)));
    assert!(probe >= 1, "CountingAlloc positive control must observe >= 1 allocation");

    let mut store = NodeStore::new();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        DatePickerValue {
            value: 20261207,
            min: 20260101,
            max: 20261231,
            disabled: false,
            placeholder: "YYYY-MM-DD".to_owned(),
            label: "Event date".to_owned(),
            tint: Some(Rgba::rgb(37, 99, 235)),
        }
        .write(&mut tx, n);
        tx.commit_into(&mut ChangeSet::default());
        n
    };

    let (acc, read_allocs) = count_allocs(|| {
        let mut total = 0usize;
        let mut buf = [0u8; 10];
        for _ in 0..64 {
            if let Some(row) = store.try_row::<DatePicker>(black_box(node)) {
                let c = clamp_date(row.value(), row.min(), row.max());
                if let Some(iso) = format_iso_date(c, &mut buf) {
                    total += iso.len();
                    if let Some(parsed) = parse_iso_date(iso) {
                        let next_day = add_days_packed(parsed, 1).unwrap_or(0);
                        let next_month = add_months_packed(parsed, 1).unwrap_or(0);
                        total += ((next_day ^ next_month) & 0xFF) as usize;
                    }
                }
            }
        }
        total
    });
    assert!(acc > 0);
    assert_eq!(
        read_allocs, 0,
        "`DatePicker` reads, ISO format/parse, and calendar math must make 0 heap allocations"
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
    let (measured, measure_allocs) =
        count_allocs(|| DatePickerMeasureHook.measure(black_box(&ctx)));
    let sz = measured.expect("standalone date picker intrinsic size");
    assert!(sz.width > 0.0 && sz.height > 0.0, "{sz:?}");
    assert_eq!(
        measure_allocs, 0,
        "`DatePickerMeasureHook::measure` must make 0 heap allocations"
    );
}
