use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_context_menu::{
    ContextMenu, ContextMenuDeferred, ContextMenuEventData, ContextMenuItem, ContextMenuSpec,
    ContextMenuValue, MenuAction, MenuItemState, MenuSubmenu, decode_context_menu_event,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

use crate::ContextMenuSkiaSystem;
use nativeview_context_menu::MenuRowKind;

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
        dismiss_revision: 0,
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
    assert!(popup.rows.iter().any(|r| matches!(r.kind, MenuRowKind::Action { id: 43, .. })));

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

#[test]
fn skia_cascading_submenu_hover_corridor_holds_diagonal_flips_and_clicks() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    let spec = ContextMenuSpec::new(vec![
        MenuSubmenu::new(
            10,
            "Export",
            vec![
                MenuAction::new(11, "PNG").into(),
                MenuAction::new(12, "JPEG").into(),
                MenuAction::new(13, "SVG").into(),
                MenuAction::new(14, "PDF").into(),
            ],
        )
        .into(),
        MenuSubmenu::new(
            20,
            "Share",
            vec![MenuAction::new(21, "Copy Link").into()],
        )
        .into(),
        MenuAction::new(30, "Rename").into(),
    ]);
    ContextMenuValue {
        spec: Some(spec),
        deferred_resolution: None,
        disabled: false,
        label: "File".to_owned(),
        dismiss_revision: 0,
    }
    .write(&mut tx, node);
    tx.commit_into(&mut ChangeSet::default());

    let sys = ContextMenuSkiaSystem::new();
    let mut events = EventBatchBuf::new();
    assert!(sys.open(
        &store,
        node,
        40.0,
        100.0,
        800.0,
        600.0,
        SurfaceId::ROOT,
        TimestampUs(10),
        &mut events,
    ));

    let popup = sys.active_popup().expect("open");
    let export_row_y = popup.origin_y + popup.rows[0].y + popup.rows[0].height * 0.5;
    let share_row_y = popup.origin_y + popup.rows[1].y + popup.rows[1].height * 0.5;
    let mid_x = popup.origin_x + popup.width * 0.6;
    let right_x = popup.origin_x + popup.width - 8.0;

    // Hover Export -> opens side-by-side cascade submenu to the right.
    assert!(sys.handle_pointer_move(mid_x, export_row_y));
    let popup = sys.active_popup().expect("open");
    let cascade = popup.cascade.as_ref().expect("Export cascade panel should open on hover");
    assert_eq!(cascade.submenu_id, 10);
    assert!(cascade.origin_x >= popup.origin_x + popup.width - 4.0);
    let pdf_x = cascade.origin_x + 20.0;
    let pdf_y = cascade.origin_y + cascade.rows[3].y + cascade.rows[3].height * 0.5;

    // Move diagonally across Share toward PDF inside Export's safe polygon -> Export stays open!
    let _ = sys.handle_pointer_move(right_x, share_row_y);
    let popup = sys.active_popup().expect("open");
    assert_eq!(
        popup.cascade.as_ref().map(|c| c.submenu_id),
        Some(10),
        "Export cascade must stay open during diagonal move across Share"
    );

    // Move straight down on the left side of Share (outside safe polygon) -> switches to Share!
    let _ = sys.handle_pointer_move(popup.origin_x + 12.0, share_row_y);
    let popup = sys.active_popup().expect("open");
    assert_eq!(
        popup.cascade.as_ref().map(|c| c.submenu_id),
        Some(20),
        "Moving outside safe polygon must switch immediately to Share"
    );

    // Re-open Export and click PDF inside the cascading submenu -> activates Action(14) & closes.
    let _ = sys.handle_pointer_move(mid_x, export_row_y);
    let _ = sys.handle_pointer_move(pdf_x, pdf_y);
    let mut ev_click = EventBatchBuf::new();
    assert!(sys.handle_pointer_down(
        pdf_x,
        pdf_y,
        SurfaceId::ROOT,
        TimestampUs(50),
        &mut ev_click,
    ));
    assert!(!sys.is_open());
    assert_eq!(
        decode_context_menu_event(&ev_click.as_validated().get(0).expect("pdf")),
        Some(ContextMenuEventData::Action { item_id: 14 })
    );
}
