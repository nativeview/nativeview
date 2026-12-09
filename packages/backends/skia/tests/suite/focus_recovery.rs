use nativeview_abi::NodeId;
use nativeview_backend_skia::{FocusModality, SkiaBackend};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::tables::{
    register_core_tables, Accessibility, AriaRole, Display, Interaction, Layout, Overlay,
    OverlayFlags, OverlayLayer,
};

#[test]
fn skia_backend_recovers_focus_across_unmount_disable_display_none_modals_and_roving() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();

    // Create 3 rows with focusable buttons + 1 text-capturing node + 1 closed modal overlay.
    let (list, rows, btns, input, modal, modal_btn) = {
        let mut tx = store.tx();
        let list = tx.create();
        let mut rows = Vec::new();
        let mut btns = Vec::new();
        for _ in 0..3 {
            let row = tx.create();
            let btn = tx.create();
            tx.edit::<Layout>(btn)
                .width(Length::points(80.0))
                .height(Length::points(32.0));
            tx.edit::<Interaction>(btn).focusable(true);
            tx.set_children(row, &[btn]);
            rows.push(row);
            btns.push(btn);
        }
        tx.set_children(list, &rows);

        let input = tx.create();
        tx.edit::<Layout>(input)
            .width(Length::points(140.0))
            .height(Length::points(32.0));
        tx.edit::<Interaction>(input)
            .focusable(true)
            .captures_text_keys(true);

        let modal = tx.create();
        tx.edit::<Overlay>(modal)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::EMPTY);
        let modal_btn = tx.create();
        tx.edit::<Interaction>(modal_btn).focusable(true).autofocus(true);
        tx.set_children(modal, &[modal_btn]);

        tx.set_children(NodeId::ROOT, &[list, input, modal]);
        tx.commit_into(&mut changes);
        (list, rows, btns, input, modal, modal_btn)
    };
    backend.commit(&store, &changes).expect("initial commit");

    // 1. Pointer focus on a text-key-capturing node ALWAYS shows FOCUS_VISIBLE; pointer focus on Button does NOT.
    backend.set_focused_node_with_modality(&store, Some(input), FocusModality::Pointer);
    assert_eq!(
        backend.interaction_state(input),
        InteractionState::FOCUS | InteractionState::FOCUS_VISIBLE | InteractionState::FOCUS_WITHIN
    );
    backend.set_focused_node_with_modality(&store, Some(btns[1]), FocusModality::Pointer);
    assert_eq!(
        backend.interaction_state(btns[1]),
        InteractionState::FOCUS | InteractionState::FOCUS_WITHIN
    );

    // 2. Keyboard focus on row 1 -> unmount row 1 -> recovers to row 2 with FOCUS_VISIBLE!
    backend.set_focused_node_with_modality(&store, Some(btns[1]), FocusModality::Keyboard);
    assert_eq!(
        backend.interaction_state(btns[1]),
        InteractionState::FOCUS | InteractionState::FOCUS_VISIBLE | InteractionState::FOCUS_WITHIN
    );
    {
        let mut tx = store.tx();
        tx.set_children(list, &[rows[0], rows[2]]);
        tx.remove(rows[1]);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("unmount row 1");
    assert_eq!(backend.focused_node(), Some(btns[2]));
    assert_eq!(
        backend.interaction_state(btns[2]),
        InteractionState::FOCUS | InteractionState::FOCUS_VISIBLE | InteractionState::FOCUS_WITHIN
    );
    assert_eq!(
        backend.take_focus_transition(),
        Some((Some(btns[1]), Some(btns[2]), true))
    );

    // 3. Unmount last item (row 2) -> recovers to preceding sibling (row 0).
    {
        let mut tx = store.tx();
        tx.set_children(list, &[rows[0]]);
        tx.remove(rows[2]);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("unmount last row");
    assert_eq!(backend.focused_node(), Some(btns[0]));
    assert_eq!(
        backend.take_focus_transition(),
        Some((Some(btns[2]), Some(btns[0]), true))
    );

    // 4. Open modal -> moves focus into modal_btn; close modal -> restores focus to btns[0]!
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(modal).options(OverlayFlags::OPEN);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("open modal");
    assert_eq!(backend.focused_node(), Some(modal_btn));
    assert_eq!(
        backend.take_focus_transition(),
        Some((Some(btns[0]), Some(modal_btn), true))
    );

    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(modal).options(OverlayFlags::EMPTY);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("close modal");
    assert_eq!(backend.focused_node(), Some(btns[0]));
    assert_eq!(
        backend.take_focus_transition(),
        Some((Some(modal_btn), Some(btns[0]), true))
    );

    // 5. Disable & display:none recovery + roving tabindex demotion.
    let (tab0, tab1) = {
        let mut tx = store.tx();
        let tablist = tx.create();
        tx.edit::<Accessibility>(tablist).role(Some(AriaRole::TabList));
        let t0 = tx.create();
        tx.edit::<Interaction>(t0).focusable(true).tab_index(Some(0));
        let t1 = tx.create();
        tx.edit::<Interaction>(t1).focusable(true).tab_index(Some(-1));
        tx.set_children(tablist, &[t0, t1]);
        tx.set_children(NodeId::ROOT, &[list, input, modal, tablist]);
        tx.commit_into(&mut changes);
        (t0, t1)
    };
    backend.commit(&store, &changes).expect("add tablist");
    backend.set_focused_node_with_modality(&store, Some(tab0), FocusModality::Keyboard);
    {
        let mut tx = store.tx();
        tx.edit::<Interaction>(tab0).tab_index(Some(-1));
        tx.edit::<Interaction>(tab1).tab_index(Some(0));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("roving shift");
    assert_eq!(backend.focused_node(), Some(tab1));
    assert_eq!(
        backend.take_focus_transition(),
        Some((Some(tab0), Some(tab1), true))
    );

    // Hide tab1 -> recovers to tab0, and a subsequent Unchanged commit preserves the un-drained
    // focus transition (so batched remote wire frames never drop Blur/Focus dispatch).
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(tab1).display(Display::None);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("hide tab1");
    assert_eq!(backend.focused_node(), Some(tab0));

    // Second no-op commit before draining must NOT wipe the pending transition.
    backend.commit(&store, &ChangeSet::default()).expect("noop commit");
    assert_eq!(
        backend.take_focus_transition(),
        Some((Some(tab1), Some(tab0), true))
    );
    assert_eq!(backend.take_focus_transition(), None);
}
