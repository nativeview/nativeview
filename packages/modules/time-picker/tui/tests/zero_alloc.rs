//! Zero-allocation steady-state paint guard for `nativeview-time-picker-tui`.

use std::hint::black_box;

use nativeview_backend_tui::TuiBackend;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{Accessibility, AriaTriState, FlexDirection, Layout};
use nativeview_test_support::{measure_allocs, AllocStats};
use nativeview_time_picker::{pack_time, TimePickerValue, TIME_NONE};

nativeview_test_support::install_counting_allocator!();

#[test]
fn steady_state_time_picker_tui_paint_is_zero_alloc() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(28.0 * 8.0))
            .height(Length::points(9.0 * 16.0));

        let compact = tx.create();
        TimePickerValue {
            value: pack_time(14, 30, 0).expect("valid time"),
            min: TIME_NONE,
            max: TIME_NONE,
            step_seconds: 60,
            use_24h: true,
            disabled: false,
            placeholder: "".into(),
            label: "24h".into(),
            tint: None,
        }
        .write(&mut tx, compact);

        let popup = tx.create();
        tx.edit::<Accessibility>(popup)
            .expanded(Some(AriaTriState::True));
        TimePickerValue {
            value: pack_time(14, 30, 45).expect("valid time"),
            min: TIME_NONE,
            max: TIME_NONE,
            step_seconds: 15,
            use_24h: false,
            disabled: false,
            placeholder: "".into(),
            label: "12h".into(),
            tint: None,
        }
        .write(&mut tx, popup);

        tx.set_children(NodeId::ROOT, &[compact, popup]);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(28, 9);
    nativeview_time_picker_tui::register_on(&mut backend);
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
        "steady-state TimePickerTuiSystem paint must not allocate"
    );
}
