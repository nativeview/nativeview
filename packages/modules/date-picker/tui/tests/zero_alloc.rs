//! Zero-allocation steady-state measure + commit + paint + flush guard for
//! `nativeview-date-picker-tui`.

use std::hint::black_box;

use nativeview_backend_tui::{CellTextMeasurer, TuiBackend};
use nativeview_date_picker::{pack_date, DatePicker, DatePickerValue, DATE_NONE};
use nativeview_date_picker_tui::DatePickerTuiMeasureHook;
use nativeview_engine::StoreBackend;
use nativeview_layout::{AvailableSpace, LeafMeasureContext, LeafMeasureHook, ResolvedTextStyle, Size};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{Accessibility, AriaTriState, FlexDirection, Layout};
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

#[test]
fn steady_state_date_picker_tui_paint_is_zero_alloc() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let calendar;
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

        calendar = tx.create();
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

    let d1 = pack_date(2026, 12, 11).expect("d1");
    let d2 = pack_date(2026, 12, 12).expect("d2");
    {
        let mut tx = store.tx();
        tx.edit::<DatePicker>(calendar).value(d2);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("warm delta");
    backend.flush(None, &mut ansi);

    let hook = DatePickerTuiMeasureHook::new();
    let measurer = CellTextMeasurer::default();
    let resolved_text = ResolvedTextStyle::default();

    let mut total_dirty = 0usize;
    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for i in 0..32 {
            {
                let mut tx = store.tx();
                tx.edit::<DatePicker>(calendar)
                    .value(if i % 2 == 0 { d1 } else { d2 });
                tx.commit_into(&mut changes);
            }
            let ctx = LeafMeasureContext {
                store: &store,
                node: calendar,
                known_dimensions: Size {
                    width: None,
                    height: None,
                },
                available_space: Size {
                    width: AvailableSpace::MaxContent,
                    height: AvailableSpace::MaxContent,
                },
                text_measurer: &measurer,
                resolved_text: &resolved_text,
                aspect_ratio: None,
            };
            black_box(hook.measure(&ctx));
            let _ = backend.commit(&store, &changes);
            ansi.clear();
            total_dirty += backend.flush(None, &mut ansi);
        }
    });
    assert!(total_dirty > 0, "alternating date value must produce dirty cells");
    assert_eq!(
        (allocs, bytes),
        (0, 0),
        "steady-state DatePickerTuiSystem measure+commit+paint+flush must not allocate"
    );
}
