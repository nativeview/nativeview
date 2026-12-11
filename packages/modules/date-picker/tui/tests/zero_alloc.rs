//! Zero-allocation steady-state paint guard for `nativeview-date-picker-tui`.

use std::hint::black_box;

use nativeview_backend_tui::TuiBackend;
use nativeview_date_picker::{pack_date, DatePickerValue, DATE_NONE};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{Accessibility, AriaTriState, FlexDirection, Layout};
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

#[test]
fn steady_state_date_picker_tui_paint_is_zero_alloc() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(32.0 * 8.0))
            .height(Length::points(13.0 * 16.0));

        let compact = tx.create();
        DatePickerValue {
            value: pack_date(2026, 12, 11).expect("valid date"),
            min: DATE_NONE,
            max: DATE_NONE,
            disabled: false,
            placeholder: "Date".into(),
            label: "Date".into(),
            tint: None,
        }
        .write(&mut tx, compact);

        let calendar = tx.create();
        tx.edit::<Accessibility>(calendar)
            .expanded(Some(AriaTriState::True));
        DatePickerValue {
            value: pack_date(2026, 12, 11).expect("valid date"),
            min: pack_date(2026, 12, 1).expect("valid min"),
            max: pack_date(2026, 12, 31).expect("valid max"),
            disabled: false,
            placeholder: "".into(),
            label: "Calendar".into(),
            tint: None,
        }
        .write(&mut tx, calendar);

        tx.set_children(NodeId::ROOT, &[compact, calendar]);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(32, 13);
    nativeview_date_picker_tui::register_on(&mut backend);
    backend.commit(&store, &changes).expect("warm commit");
    let mut ansi = Vec::with_capacity(16_384);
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
        "steady-state DatePickerTuiSystem paint must not allocate"
    );
}
