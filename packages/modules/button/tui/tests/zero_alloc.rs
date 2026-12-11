//! Zero-allocation steady-state paint & measure guard for `nativeview-button-tui`.

use std::hint::black_box;

use nativeview_backend_tui::TuiBackend;
use nativeview_button::{ButtonSize, ButtonValue, ButtonVariant};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{FlexDirection, Layout};
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

#[test]
fn steady_state_button_tui_paint_is_zero_alloc() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let btn;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Row)
            .width(Length::points(40.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        btn = tx.create();
        ButtonValue {
            label: "Confirm".into(),
            variant: ButtonVariant::Primary,
            size: ButtonSize::Md,
            ..ButtonValue::default()
        }
        .write(&mut tx, btn);
        tx.set_children(NodeId::ROOT, &[btn]);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(40, 4);
    nativeview_button_tui::register_on(&mut backend);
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
    assert_eq!((allocs, bytes), (0, 0), "steady-state ButtonTuiSystem paint must not allocate");
}
