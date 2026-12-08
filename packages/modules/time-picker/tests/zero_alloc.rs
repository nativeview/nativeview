//! `CountingAlloc` guard: steady-state `nativeview-time-picker` reads, time math, ISO/display
//! formatting/parsing, and `TimePickerMeasureHook` make zero heap allocations.

use std::hint::black_box;

use nativeview_layout::{
    AvailableSpace, HeuristicTextMeasurer, LeafMeasureContext, LeafMeasureHook, ResolvedTextStyle,
    Size,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
use nativeview_test_support::count_allocs;
use nativeview_time_picker::{
    TimePicker, TimePickerMeasureHook, TimePickerValue, clamp_time, format_display_time,
    format_iso_time, parse_iso_time, step_time_seconds,
};

nativeview_test_support::install_counting_allocator!();

#[test]
fn time_picker_steady_state_reads_math_and_measure_hook_are_zero_alloc() {
    nativeview_tables::tables::register_core_tables();
    let (_, probe) = count_allocs(|| black_box(Box::new(1u8)));
    assert!(probe >= 1, "CountingAlloc positive control must observe >= 1 allocation");

    let mut store = NodeStore::new();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        TimePickerValue {
            value: 52_245,
            min: 32_400,
            max: 61_200,
            step_seconds: 15,
            use_24h: false,
            disabled: false,
            placeholder: "HH:MM".to_owned(),
            label: "Meeting time".to_owned(),
            tint: Some(Rgba::rgb(37, 99, 235)),
        }
        .write(&mut tx, n);
        tx.commit_into(&mut ChangeSet::default());
        n
    };

    let (acc, read_allocs) = count_allocs(|| {
        let mut total = 0usize;
        let mut iso_buf = [0u8; 8];
        let mut disp_buf = [0u8; 11];
        for _ in 0..64 {
            if let Some(row) = store.try_row::<TimePicker>(black_box(node)) {
                let c = clamp_time(row.value(), row.min(), row.max());
                if let Some(iso) = format_iso_time(c, true, &mut iso_buf) {
                    total += iso.len();
                    if let Some(parsed) = parse_iso_time(iso) {
                        let stepped = step_time_seconds(parsed, row.min(), row.max(), row.step_seconds(), 1)
                            .unwrap_or(parsed);
                        if let Some(disp) = format_display_time(stepped, row.use_24h(), true, &mut disp_buf) {
                            total += disp.len();
                        }
                    }
                }
            }
        }
        total
    });
    assert!(acc > 0);
    assert_eq!(
        read_allocs, 0,
        "`TimePicker` reads, ISO/display format/parse, and time math must make 0 heap allocations"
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
        count_allocs(|| TimePickerMeasureHook.measure(black_box(&ctx)));
    let sz = measured.expect("standalone time picker intrinsic size");
    assert!(sz.width > 0.0 && sz.height > 0.0, "{sz:?}");
    assert_eq!(
        measure_allocs, 0,
        "`TimePickerMeasureHook::measure` must make 0 heap allocations"
    );
}
