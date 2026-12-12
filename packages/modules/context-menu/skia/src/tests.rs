use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_context_menu::{
    ContextMenu, ContextMenuDeferred, ContextMenuEventData, ContextMenuItem, ContextMenuSpec,
    ContextMenuValue, MenuAction, MenuItemState, MenuSubmenu, decode_context_menu_event,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

use crate::{ContextMenuSkiaSystem, SkiaMenuRowKind};

#[test]
fn skia_popup_keyboard_pointer_submenu_and_deferred_resolution() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    let spec = ContextMenuSpec::new(vec![
        MenuAction::new(1, "Pin")
            .state(MenuItemState::On)
            .keeps_menu_presented()
            .into(),
        MenuSubmenu::new(
            10,
            "More",
            vec![MenuAction::new(11, "Archive").into()],
        )
        .into(),
        ContextMenuItem::Separator,
        ContextMenuItem::Deferred { deferred_id: 42 },
        MenuAction::new(99, "Delete").destructive().into(),
    ])
    .title("Actions");
    ContextMenuValue {
        spec: Some(spec),
        deferred_resolution: None,
        disabled: false,
        label: "Menu".to_owned(),
    }
    .write(&mut tx, node);
    tx.commit_into(&mut ChangeSet::default());

    let sys = ContextMenuSkiaSystem::new();
    let mut events = EventBatchBuf::new();
    assert!(sys.open(
        &store,
        node,
        20.0,
        20.0,
        800.0,
        600.0,
        SurfaceId::ROOT,
        TimestampUs(10),
        &mut events,
    ));
    assert!(sys.is_open());

    // WillOpen + DeferredRequest(42) + DidOpen emitted.
    let v = events.as_validated();
    assert_eq!(v.len(), 3);
    assert_eq!(decode_context_menu_event(&v.get(0).expect("e0")), Some(ContextMenuEventData::WillOpen));
    assert_eq!(
        decode_context_menu_event(&v.get(1).expect("e1")),
        Some(ContextMenuEventData::DeferredRequest { deferred_id: 42 })
    );
    assert_eq!(decode_context_menu_event(&v.get(2).expect("e2")), Some(ContextMenuEventData::DidOpen));

    // Resolve deferred 42 live in store and notify prepare_batch.
    {
        let mut tx = store.tx();
        let def = ContextMenuDeferred::single(
            1,
            42,
            vec![MenuAction::new(43, "Translate").into()],
        );
        tx.set_resource(node, ContextMenu::DEFERRED_RESOLUTION, Some(&def));
        tx.commit_into(&mut ChangeSet::default());
    }
    nativeview_backend_skia::SkiaTableSystem::prepare_batch(&sys, &store, &[node], &[]);
    let popup = sys.active_popup().expect("popup still open");
    assert!(popup.rows.iter().any(|r| matches!(r.kind, SkiaMenuRowKind::Action { id: 43, .. })));

    // Enter on "Pin" emits Action(1) and keeps menu presented.
    let mut ev2 = EventBatchBuf::new();
    assert!(sys.handle_key("Enter", SurfaceId::ROOT, TimestampUs(20), &mut ev2));
    assert!(sys.is_open());
    assert_eq!(
        decode_context_menu_event(&ev2.as_validated().get(0).expect("act")),
        Some(ContextMenuEventData::Action { item_id: 1 })
    );

    // ArrowDown -> submenu "More", ArrowRight enters submenu, Enter activates "Archive" and closes.
    let mut ev3 = EventBatchBuf::new();
    assert!(sys.handle_key("ArrowDown", SurfaceId::ROOT, TimestampUs(30), &mut ev3));
    assert!(sys.handle_key("ArrowRight", SurfaceId::ROOT, TimestampUs(31), &mut ev3));
    // First interactive row in submenu is Back, ArrowDown moves to "Archive".
    assert!(sys.handle_key("ArrowDown", SurfaceId::ROOT, TimestampUs(32), &mut ev3));
    assert!(sys.handle_key("Enter", SurfaceId::ROOT, TimestampUs(33), &mut ev3));
    assert!(!sys.is_open());
    let v3 = ev3.as_validated();
    assert_eq!(
        decode_context_menu_event(&v3.get(0).expect("a")),
        Some(ContextMenuEventData::Action { item_id: 11 })
    );
    assert_eq!(
        decode_context_menu_event(&v3.get(1).expect("wc")),
        Some(ContextMenuEventData::WillClose)
    );
    assert_eq!(
        decode_context_menu_event(&v3.get(2).expect("dc")),
        Some(ContextMenuEventData::DidClose)
    );
}
