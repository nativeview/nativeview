//! Zero-allocation steady-state paint & measure guard for `nativeview-checkbox-tui`.

use std::hint::black_box;

use nativeview_backend_tui::{CellTextMeasurer, TuiBackend};
use nativeview_checkbox::{Checkbox, CheckboxState, CheckboxValue};
use nativeview_checkbox_tui::CheckboxTuiMeasureHook;
use nativeview_engine::StoreBackend;
use nativeview_layout::{AvailableSpace, LeafMeasureContext, LeafMeasureHook, ResolvedTextStyle, Size};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{FlexDirection, Layout};
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

#[test]
fn steady_state_checkbox_tui_paint_is_zero_alloc() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let id;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(32.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        id = tx.create();
        CheckboxValue {
            state: CheckboxState::Checked,
            disabled: false,
            label: "Enable alerts".into(),
            tint: None,
        }
        .write(&mut tx, id);
        tx.set_children(NodeId::ROOT, &[id]);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(32, 4);
    nativeview_checkbox_tui::register_on(&mut backend);
    backend.commit(&store, &changes).expect("warm commit");
    let mut ansi = Vec::with_capacity(8192);
    backend.flush(None, &mut ansi);

    // Pre-warm a state toggle commit so ChangeSet and compositor scratch buffers are warm.
    {
        let mut tx = store.tx();
        tx.edit::<Checkbox>(id).state(CheckboxState::Unchecked);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("warm toggle");
    backend.flush(None, &mut ansi);

    let hook = CheckboxTuiMeasureHook::new();
    let measurer = CellTextMeasurer::default();
    let resolved_text = ResolvedTextStyle::default();

    let mut total_dirty = 0usize;
    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for i in 0..32 {
            {
                let mut tx = store.tx();
                let next = if i % 2 == 0 {
                    CheckboxState::Checked
                } else {
                    CheckboxState::Unchecked
                };
                tx.edit::<Checkbox>(id).state(next);
                tx.commit_into(&mut changes);
            }
            let measure_ctx = LeafMeasureContext {
                store: &store,
                node: id,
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
            black_box(hook.measure(&measure_ctx));
            let _ = backend.commit(&store, &changes);
            ansi.clear();
            total_dirty += backend.flush(None, &mut ansi);
        }
    });
    assert!(total_dirty > 0, "toggling checkbox state must produce dirty cells");
    assert_eq!(
        (allocs, bytes),
        (0, 0),
        "steady-state CheckboxTuiSystem measure+commit+paint+flush must not allocate"
    );
}
