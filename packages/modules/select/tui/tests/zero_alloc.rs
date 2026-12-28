//! Zero-allocation steady-state measure + commit + paint + flush guard for
//! `nativeview-select-tui`.

use std::hint::black_box;

use nativeview_backend_tui::{CellTextMeasurer, TuiBackend};
use nativeview_engine::StoreBackend;
use nativeview_layout::{AvailableSpace, LeafMeasureContext, LeafMeasureHook, ResolvedTextStyle, Size};
use nativeview_select::{Select, SelectIndex, SelectOptionItem, SelectOptions, SelectValue};
use nativeview_select_tui::SelectTuiMeasureHook;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{Accessibility, AriaTriState, FlexDirection, Layout};
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

#[test]
fn steady_state_select_tui_paint_is_zero_alloc() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let closed;
    let open;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(40.0 * 8.0))
            .height(Length::points(10.0 * 16.0));

        closed = tx.create();
        SelectValue {
            options: Some(SelectOptions::new(vec![
                SelectOptionItem::new("us", "United States"),
                SelectOptionItem::new("de", "Germany"),
                SelectOptionItem::new("jp", "Japan"),
            ])),
            selected_index: SelectIndex(1),
            placeholder: "Country".into(),
            sizing_labels: String::new(),
            disabled: false,
            label: "Country".into(),
            tint: None,
        }
        .write(&mut tx, closed);

        open = tx.create();
        tx.edit::<Accessibility>(open)
            .expanded(Some(AriaTriState::True));
        SelectValue {
            options: Some(SelectOptions::new(vec![
                SelectOptionItem::new("a", "Alpha"),
                SelectOptionItem::new("b", "Beta"),
                SelectOptionItem::new("c", "Gamma"),
                SelectOptionItem::new("d", "Delta"),
            ])),
            selected_index: SelectIndex(2),
            placeholder: "Letter".into(),
            sizing_labels: String::new(),
            disabled: false,
            label: "Letter".into(),
            tint: None,
        }
        .write(&mut tx, open);

        tx.set_children(NodeId::ROOT, &[closed, open]);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(40, 10);
    nativeview_select_tui::register_on(&mut backend);
    backend.commit(&store, &changes).expect("warm commit");
    let mut ansi = Vec::with_capacity(8192);
    backend.flush(None, &mut ansi);

    // Pre-warm an incremental selection update so ChangeSet & scratch buffers are warm.
    {
        let mut tx = store.tx();
        tx.edit::<Select>(open).selected_index(SelectIndex(1));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("warm delta");
    backend.flush(None, &mut ansi);

    let hook = SelectTuiMeasureHook::new();
    let measurer = CellTextMeasurer::default();
    let resolved_text = ResolvedTextStyle::default();

    let mut total_dirty = 0usize;
    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for i in 0..32 {
            {
                let mut tx = store.tx();
                tx.edit::<Select>(open)
                    .selected_index(SelectIndex(if i % 2 == 0 { 2 } else { 1 }));
                tx.commit_into(&mut changes);
            }
            let ctx = LeafMeasureContext {
                store: &store,
                node: open,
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
    assert!(total_dirty > 0, "alternating selected_index must produce dirty cells");
    assert_eq!(
        (allocs, bytes),
        (0, 0),
        "steady-state SelectTuiSystem measure+commit+paint+flush must not allocate"
    );
}
