use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_context_menu::{
    ContextMenu, ContextMenuDeferred, ContextMenuEventData, ContextMenuItem, ContextMenuSpec,
    ContextMenuValue, MenuAction, MenuItemState, MenuSubmenu, decode_context_menu_event,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

use crate::ContextMenuTuiSystem;

#[test]
fn tui_context_menu_keyboard_navigation_submenus_and_deferred_sync() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    let spec = ContextMenuSpec::new(vec![
        MenuAction::new(1, "Pin")
            .state(MenuItemState::On)
            .keeps_menu_presented()
            .into(),
        MenuSubmenu::new(10, "Share", vec![MenuAction::new(11, "Copy Link").into()]).into(),
        ContextMenuItem::Separator,
        ContextMenuItem::Deferred { deferred_id: 7 },
        MenuAction::new(9, "Delete").destructive().into(),
    ])
    .title("Actions");
    ContextMenuValue {
        spec: Some(spec),
        deferred_resolution: None,
        disabled: false,
        label: "Actions".to_owned(),
        dismiss_revision: 0,
    }
    .write(&mut tx, node);
    tx.commit_into(&mut ChangeSet::default());

    let sys = ContextMenuTuiSystem::new();
    let mut events = EventBatchBuf::new();
    assert!(sys.open(&store, node, SurfaceId::ROOT, TimestampUs(1), &mut events));
    assert!(sys.is_open());

    let v = events.as_validated();
    assert_eq!(decode_context_menu_event(&v.get(0).expect("e0")), Some(ContextMenuEventData::WillOpen));
    assert_eq!(
        decode_context_menu_event(&v.get(1).expect("e1")),
        Some(ContextMenuEventData::DeferredRequest { deferred_id: 7 })
    );
    assert_eq!(decode_context_menu_event(&v.get(2).expect("e2")), Some(ContextMenuEventData::DidOpen));

    // Live resolve deferred 7.
    {
        let mut tx = store.tx();
        let def = ContextMenuDeferred::single(
            1,
            7,
            vec![MenuAction::new(70, "Translate").into()],
        );
        tx.set_resource(node, ContextMenu::DEFERRED_RESOLUTION, Some(&def));
        tx.commit_into(&mut ChangeSet::default());
    }
    sys.sync_from_store(&store);

    // ArrowDown -> Share, ArrowRight -> enter, ArrowDown -> Copy Link, Enter -> Action(11) + Close.
    let mut ev2 = EventBatchBuf::new();
    assert!(sys.handle_key("ArrowDown", SurfaceId::ROOT, TimestampUs(2), &mut ev2));
    assert!(sys.handle_key("ArrowRight", SurfaceId::ROOT, TimestampUs(3), &mut ev2));
    assert!(sys.handle_key("ArrowDown", SurfaceId::ROOT, TimestampUs(4), &mut ev2));
    assert!(sys.handle_key("Enter", SurfaceId::ROOT, TimestampUs(5), &mut ev2));
    assert!(!sys.is_open());

    let v2 = ev2.as_validated();
    assert_eq!(
        decode_context_menu_event(&v2.get(0).expect("a")),
        Some(ContextMenuEventData::Action { item_id: 11 })
    );
    assert_eq!(
        decode_context_menu_event(&v2.get(1).expect("wc")),
        Some(ContextMenuEventData::WillClose)
    );
    assert_eq!(
        decode_context_menu_event(&v2.get(2).expect("dc")),
        Some(ContextMenuEventData::DidClose)
    );
}
