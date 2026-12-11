//! Zero-allocation steady-state measure + commit + paint + flush guard for
//! `nativeview-time-picker-tui`.

use std::hint::black_box;

use nativeview_backend_tui::{CellTextMeasurer, TuiBackend};
use nativeview_engine::StoreBackend;
use nativeview_layout::{AvailableSpace, LeafMeasureContext, LeafMeasureHook, ResolvedTextStyle, Size};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{Accessibility, AriaTriState, FlexDirection, Layout};
use nativeview_test_support::{measure_allocs, AllocStats};
use nativeview_time_picker::{pack_time, TimePicker, TimePickerValue, TIME_NONE};
use nativeview_time_picker_tui::TimePickerTuiMeasureHook;

nativeview_test_support::install_counting_allocator!();

#[test]
fn steady_state_time_picker_tui_paint_is_zero_alloc() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let popup;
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

        popup = tx.create();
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

    let t1 = pack_time(14, 30, 45).expect("t1");
    let t2 = pack_time(14, 31, 0).expect("t2");
    {
        let mut tx = store.tx();
        tx.edit::<TimePicker>(popup).value(t2);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("warm delta");
    backend.flush(None, &mut ansi);

    let hook = TimePickerTuiMeasureHook::new();
    let measurer = CellTextMeasurer::default();
    let resolved_text = ResolvedTextStyle::default();

    let mut total_dirty = 0usize;
    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for i in 0..32 {
            {
                let mut tx = store.tx();
                tx.edit::<TimePicker>(popup)
                    .value(if i % 2 == 0 { t1 } else { t2 });
                tx.commit_into(&mut changes);
            }
            let ctx = LeafMeasureContext {
                store: &store,
                node: popup,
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
    assert!(total_dirty > 0, "alternating time value must produce dirty cells");
    assert_eq!(
        (allocs, bytes),
        (0, 0),
        "steady-state TimePickerTuiSystem measure+commit+paint+flush must not allocate"
    );
}
