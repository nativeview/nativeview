//! Integration, binary-persistence, accessibility, no-remount-on-resize/maximize, pointer drag,
//! keyboard navigation, and zero-allocation tests for [`DockTreeState`], [`DockHandle`], and
//! [`DockLayout`].

use std::cell::{Cell, RefCell};
use std::hint::black_box;
use std::rc::Rc;
use std::sync::Mutex;

use nativeview_abi::{EventBatchBuf, EventFlags, FrameId, InteractionEvent, SurfaceId, TimestampUs};
use nativeview_backend_web::WebBackend;
use nativeview_codec::{ByteWriter, CodecError};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{
    Accessibility, AriaRelations, DebugId, Display, Interaction, Layout, TextContent,
};
use nativeview_tables::TestIdExt;
use nativeview_test_support::count_allocs;
use nativeview_ui::prelude::*;
use nativeview_view::{AnyView, Node, ReactiveSurface, Text};

static DOCK_ALLOC_LOCK: Mutex<()> = Mutex::new(());

fn has_hidden_ancestor(store: &NodeStore, mut node: NodeId) -> bool {
    loop {
        if store
            .try_row::<Layout>(node)
            .is_some_and(|l| l.display() == Display::None)
        {
            return true;
        }
        match store.parent(node) {
            Some(parent) if parent != node => node = parent,
            _ => return false,
        }
    }
}

fn collect_visible_texts(store: &NodeStore) -> Vec<String> {
    let mut out = Vec::new();
    for (idx, row) in store.node_rows().iter().enumerate().skip(1) {
        if !row.is_live() {
            continue;
        }
        let id = NodeId::new(idx as u32, row.generation);
        if has_hidden_ancestor(store, id) {
            continue;
        }
        if let Some(t) = store.try_row::<TextContent>(id)
            && !t.text().is_empty()
        {
            out.push(t.text().to_owned());
        }
    }
    out
}

fn find_by_debug_id(store: &NodeStore, target: &str) -> Option<NodeId> {
    for (idx, row) in store.node_rows().iter().enumerate().skip(1) {
        if !row.is_live() {
            continue;
        }
        let id = NodeId::new(idx as u32, row.generation);
        if store
            .try_row::<DebugId>(id)
            .is_some_and(|d| d.id() == target)
        {
            return Some(id);
        }
    }
    None
}

fn is_ancestor(store: &NodeStore, ancestor: NodeId, mut node: NodeId) -> bool {
    while let Some(parent) = store.parent(node) {
        if parent == ancestor {
            return true;
        }
        if parent == node {
            break;
        }
        node = parent;
    }
    false
}

fn send_key(
    surface: &mut ReactiveSurface,
    target: NodeId,
    ts: u64,
    key: &str,
    flags: EventFlags,
) {
    let mut batch = EventBatchBuf::new();
    batch.push_key(InteractionEvent::KeyDown, nativeview_abi::KeyEventInput { surface: SurfaceId::new(1, 0), node: target, timestamp: TimestampUs(ts), key, code: key, flags, key_code: 0 });
    surface.dispatch_events(batch.as_validated());
}

#[test]
fn dock_tree_state_split_merge_move_reorder_close_maximize_and_depth_cap() {
    assert_eq!(hit_test_drop_zone(10.0, 100.0, 200.0, 200.0), DockZone::Left);
    assert_eq!(hit_test_drop_zone(190.0, 100.0, 200.0, 200.0), DockZone::Right);
    assert_eq!(hit_test_drop_zone(100.0, 10.0, 200.0, 200.0), DockZone::Top);
    assert_eq!(hit_test_drop_zone(100.0, 190.0, 200.0, 200.0), DockZone::Bottom);
    assert_eq!(hit_test_drop_zone(100.0, 100.0, 200.0, 200.0), DockZone::Center);
    assert_eq!(hit_test_drop_zone(f32::NAN, 10.0, 200.0, 200.0), DockZone::Center);
    assert_eq!(hit_test_drop_zone(10.0, 10.0, 0.0, 200.0), DockZone::Center);

    let left = DockTreeState::single(vec![
        DockPanel::new("explorer".to_owned(), "Explorer").closable(false),
        DockPanel::new("explorer".to_owned(), "Duplicate Ignored"),
    ]);
    let right = DockTreeState::single(vec![
        DockPanel::new("editor".to_owned(), "Editor"),
        DockPanel::new("terminal".to_owned(), "Terminal"),
    ]);
    let mut tree = DockTreeState::split(Orientation::Horizontal, 0.3, left, right);
    assert_eq!(tree.group_count(), 2);
    assert_eq!(tree.panel_count(), 3);

    let (left_gid, _) = tree.find_panel(&"explorer".to_owned()).unwrap();
    let (right_gid, _) = tree.find_panel(&"editor".to_owned()).unwrap();
    assert_ne!(left_gid, right_gid);

    // P2 #2: empty first branch of split clears maximized_group consistently.
    let mut max_second = DockTreeState::single(vec![DockPanel::new("only".to_owned(), "Only")]);
    assert!(max_second.toggle_maximize(DockGroupId(1)));
    let composed = DockTreeState::split(
        Orientation::Horizontal,
        0.5,
        DockTreeState::empty(),
        max_second,
    );
    assert_eq!(composed.maximized_group(), None);

    assert!(tree
        .add_panel(right_gid, DockPanel::new("editor".to_owned(), "Dup"), DockZone::Center)
        .is_none());
    assert!(!tree.move_panel(&"explorer".to_owned(), left_gid, DockZone::Bottom));
    assert!(tree.move_panel(&"terminal".to_owned(), right_gid, DockZone::Bottom));
    assert_eq!(tree.group_count(), 3);
    let (term_gid, _) = tree.find_panel(&"terminal".to_owned()).unwrap();
    assert_ne!(term_gid, right_gid);

    assert!(tree.move_panel(&"terminal".to_owned(), left_gid, DockZone::Center));
    assert_eq!(tree.group_count(), 2);
    assert_eq!(tree.active_panel(left_gid), Some(&"terminal".to_owned()));

    assert!(tree.reorder_tab(left_gid, 1, 0));
    assert_eq!(tree.active_panel(left_gid), Some(&"terminal".to_owned()));

    assert!(!tree.close_panel(&"explorer".to_owned()));
    assert!(tree.close_panel(&"terminal".to_owned()));
    assert_eq!(tree.active_panel(left_gid), Some(&"explorer".to_owned()));

    assert!(tree.toggle_maximize(right_gid));
    assert_eq!(tree.maximized_group(), Some(right_gid));
    assert!(tree.close_panel(&"editor".to_owned()));
    assert_eq!(tree.group_count(), 1);
    assert_eq!(tree.maximized_group(), None);

    // P0 #6: MAX_DOCK_DEPTH enforced across add_panel, move_panel, and split.
    let mut deep = DockTreeState::single(vec![DockPanel::new("p0".to_owned(), "P0")]);
    let mut deepest_gid = DockGroupId(1);
    for i in 1..=MAX_DOCK_DEPTH {
        deepest_gid = deep
            .add_panel(
                deepest_gid,
                DockPanel::new(format!("p{i}"), format!("P{i}")),
                DockZone::Right,
            )
            .expect("within MAX_DOCK_DEPTH");
    }
    assert_eq!(deep.depth(), MAX_DOCK_DEPTH);
    assert!(deep
        .add_panel(deepest_gid, DockPanel::new("overflow".to_owned(), "X"), DockZone::Right)
        .is_none());
    // Center merge at MAX_DOCK_DEPTH still succeeds.
    assert_eq!(
        deep.add_panel(deepest_gid, DockPanel::new("merged".to_owned(), "M"), DockZone::Center),
        Some(deepest_gid)
    );
    // move_panel splitting at MAX_DOCK_DEPTH must reject WITHOUT losing panel.
    let count_before = deep.panel_count();
    assert!(!deep.move_panel(&"merged".to_owned(), deepest_gid, DockZone::Bottom));
    assert_eq!(deep.panel_count(), count_before);
    assert!(deep.find_panel(&"merged".to_owned()).is_some());
    // DockTreeState::split clamps child depth so encode_binary always succeeds.
    let extra = DockTreeState::single(vec![DockPanel::new("extra".to_owned(), "Extra")]);
    let clamped = DockTreeState::split(Orientation::Horizontal, 0.5, deep, extra);
    assert!(clamped.depth() <= MAX_DOCK_DEPTH);
    assert_eq!(clamped.panel_count(), count_before + 1);
    assert!(clamped.encode_binary().is_ok());
}

#[test]
fn dock_tree_binary_persistence_roundtrip_and_adversarial_rejection() {
    let left = DockTreeState::single(vec![
        DockPanel::new("files".to_owned(), "Files").closable(false),
    ]);
    let top_right = DockTreeState::single(vec![
        DockPanel::new("main.rs".to_owned(), "main.rs"),
        DockPanel::new("lib.rs".to_owned(), "lib.rs"),
    ]);
    let bottom_right = DockTreeState::single(vec![
        DockPanel::new("output".to_owned(), "Output"),
    ]);
    let right = DockTreeState::split(Orientation::Vertical, 0.72, top_right, bottom_right);
    let mut tree = DockTreeState::split(Orientation::Horizontal, 0.25, left, right);
    let (ed_gid, _) = tree.find_panel(&"lib.rs".to_owned()).unwrap();
    assert!(tree.select_tab(ed_gid, 1));
    assert!(tree.toggle_maximize(ed_gid));

    let bytes = tree.encode_binary().expect("encode binary");
    // P0 #5: raw 4-byte magic at bytes 0..4 and version at byte 4.
    assert_eq!(&bytes[0..4], b"NVDK");
    assert_eq!(bytes[4], 1);
    let decoded = DockTreeState::decode_binary(&bytes).expect("decode binary");
    assert_eq!(decoded, tree);

    // Exact CodecError variants for bad magic, bad version, trailing bytes.
    assert!(matches!(
        DockTreeState::decode_binary(b"BAD!"),
        Err(CodecError::BadMagic)
    ));
    let mut bad_ver = bytes.clone();
    bad_ver[4] = 99;
    assert!(matches!(
        DockTreeState::decode_binary(&bad_ver),
        Err(CodecError::BadVersion(99))
    ));
    let mut trailing = bytes.clone();
    trailing.push(0xFF);
    assert!(matches!(
        DockTreeState::decode_binary(&trailing),
        Err(CodecError::TrailingBytes { .. })
    ));

    // P0 #4: raw_id == 0 and raw_id == u32::MAX rejected (both group and split).
    for bad_id in [0u32, u32::MAX] {
        let mut w = ByteWriter::new();
        w.write_raw(b"NVDK");
        w.write_u8(1);
        w.write_u32(0);
        w.write_u8(1); // TAG_GROUP
        w.write_u32(bad_id);
        w.write_u32(0);
        w.write_u32(1);
        w.write_str("a").unwrap();
        w.write_str("A").unwrap();
        w.write_bool(true);
        assert!(matches!(
            DockTreeState::decode_binary(w.as_slice()),
            Err(CodecError::BadEnum { ty: "DockGroupId", .. })
        ));

        let mut ws = ByteWriter::new();
        ws.write_raw(b"NVDK");
        ws.write_u8(1);
        ws.write_u32(0);
        ws.write_u8(2); // TAG_SPLIT
        ws.write_u32(bad_id);
        ws.write_u8(0);
        ws.write_f32(0.5);
        assert!(matches!(
            DockTreeState::decode_binary(ws.as_slice()),
            Err(CodecError::BadEnum { ty: "DockSplitId", .. })
        ));
    }

    // P0 #7: count == 0 rejected, and short payload claiming 4096 panels rejected pre-alloc.
    let mut zero_w = ByteWriter::new();
    zero_w.write_raw(b"NVDK");
    zero_w.write_u8(1);
    zero_w.write_u32(0);
    zero_w.write_u8(1);
    zero_w.write_u32(1);
    zero_w.write_u32(0);
    zero_w.write_u32(0);
    assert!(matches!(
        DockTreeState::decode_binary(zero_w.as_slice()),
        Err(CodecError::BadEnum { ty: "DockGroupPanelCount", .. })
    ));

    let mut dos_w = ByteWriter::new();
    dos_w.write_raw(b"NVDK");
    dos_w.write_u8(1);
    dos_w.write_u32(0);
    dos_w.write_u8(1);
    dos_w.write_u32(1);
    dos_w.write_u32(0);
    dos_w.write_u32(4_096);
    assert!(matches!(
        DockTreeState::decode_binary(dos_w.as_slice()),
        Err(CodecError::Truncated { .. })
    ));

    // Bad orientation rejected.
    let mut bad_o = ByteWriter::new();
    bad_o.write_raw(b"NVDK");
    bad_o.write_u8(1);
    bad_o.write_u32(0);
    bad_o.write_u8(2);
    bad_o.write_u32(1);
    bad_o.write_u8(7);
    assert!(matches!(
        DockTreeState::decode_binary(bad_o.as_slice()),
        Err(CodecError::BadEnum { ty: "Orientation", .. })
    ));

    // Depth overflow rejected on decode.
    let mut deep_w = ByteWriter::new();
    deep_w.write_raw(b"NVDK");
    deep_w.write_u8(1);
    deep_w.write_u32(0);
    for i in 1..=(MAX_DOCK_DEPTH + 2) as u32 {
        deep_w.write_u8(2);
        deep_w.write_u32(i);
        deep_w.write_u8(0);
        deep_w.write_f32(0.5);
    }
    assert!(matches!(
        DockTreeState::decode_binary(deep_w.as_slice()),
        Err(CodecError::DepthExceeded { .. })
    ));

    // Duplicate panel IDs rejected.
    let mut dup_w = ByteWriter::new();
    dup_w.write_raw(b"NVDK");
    dup_w.write_u8(1);
    dup_w.write_u32(0);
    dup_w.write_u8(1);
    dup_w.write_u32(1);
    dup_w.write_u32(0);
    dup_w.write_u32(2);
    dup_w.write_str("dup").unwrap();
    dup_w.write_str("A").unwrap();
    dup_w.write_bool(true);
    dup_w.write_str("dup").unwrap();
    dup_w.write_str("B").unwrap();
    dup_w.write_bool(true);
    assert!(matches!(
        DockTreeState::decode_binary(dup_w.as_slice()),
        Err(CodecError::BadEnum { ty: "DockPanelDuplicateId", .. })
    ));
}

#[test]
fn dock_layout_aria_keyboard_pan_drag_maximize_restore_and_close() {
    let explorer_mounts = Rc::new(Cell::new(0u32));
    let actions: Rc<RefCell<Vec<DockAction<String>>>> = Rc::new(RefCell::new(Vec::new()));
    let dock_slot: Rc<RefCell<Option<DockHandle<String>>>> = Rc::new(RefCell::new(None));

    let explorer_mounts_c = Rc::clone(&explorer_mounts);
    let actions_c = Rc::clone(&actions);
    let dock_capture = Rc::clone(&dock_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        let left = DockTreeState::single(vec![
            DockPanel::new("explorer".to_owned(), "Explorer").closable(false),
        ]);
        let right = DockTreeState::single(vec![
            DockPanel::new("editor".to_owned(), "Editor"),
            DockPanel::new("terminal".to_owned(), "Terminal"),
            DockPanel::new("debug".to_owned(), "Debug"),
        ]);
        let dock = use_dock_state(DockTreeState::split(Orientation::Horizontal, 0.5, left, right));
        *dock_capture.borrow_mut() = Some(dock);

        let em = Rc::clone(&explorer_mounts_c);
        let acts = Rc::clone(&actions_c);
        ThemeProvider::builder()
            .children(
                DockLayout::builder()
                    .dock(dock)
                    .divider_size(10.0)
                    .test_id("ide")
                    .render_panel(move |id: String| {
                        if id == "explorer" {
                            em.set(em.get() + 1);
                        }
                        AnyView::new(Node::new().child(Text(format!("BODY:{id}"))))
                    })
                    .on_action(move |a| acts.borrow_mut().push(a))
                    .build(),
            )
            .build()
    });
    let _ = surface.reconcile(FrameId(1));

    let dock = dock_slot.borrow().expect("dock handle");
    assert_eq!(explorer_mounts.get(), 1);

    // P1 #2: Close button MUST be a sibling OUTSIDE role="tab" (never a child of role="tab").
    let tab0 = surface.store().find_by_test_id("ide-tab-2-0").expect("editor tab");
    let close0 = surface.store().find_by_test_id("ide-close-2-0").expect("editor close btn");
    assert!(!is_ancestor(surface.store(), tab0, close0), "close button must not be nested inside role=tab");
    assert!(surface.store().find_by_test_id("ide-close-1-0").is_none());

    // P1 #1 & #2: TabList has roving_focus_group + aria-label, TabPanel has tab_index(0),
    // Separator has aria-controls + aria-valuetext, maximize button has aria-pressed.
    let tablist = surface.store().find_by_test_id("ide-tablist-2").expect("tablist");
    assert!(surface
        .store()
        .try_row::<Interaction>(tablist)
        .is_some_and(|i| i.roving_focus_group()));
    let panel_node = surface.store().find_by_test_id("ide-panel-2").expect("tabpanel");
    assert_eq!(
        surface
            .store()
            .try_row::<Interaction>(panel_node)
            .and_then(|i| i.tab_index()),
        Some(0)
    );
    let ssr = WebBackend::new().render_html(surface.store());
    assert!(ssr.contains("aria-controls=\"ide-panel-2\""), "tab aria-controls");
    assert!(ssr.contains("aria-labelledby=\"ide-tab-2-0\""), "panel aria-labelledby");
    assert!(ssr.contains("aria-controls=\"ide-pane-1-first\""), "separator aria-controls");
    assert!(ssr.contains("aria-valuetext=\"50%\""), "separator aria-valuetext");
    assert!(ssr.contains("aria-label=\"Dock group 2 panels\""), "tablist aria-label");
    assert!(ssr.contains("aria-pressed=\"false\""), "maximize aria-pressed");

    let tab_a11y = surface.store().try_row::<Accessibility>(tab0).expect("tab a11y");
    let tab_rel = surface
        .store()
        .resource::<AriaRelations>(tab_a11y.relations())
        .expect("tab relations");
    assert_eq!(find_by_debug_id(surface.store(), tab_rel.controls()), Some(panel_node));

    // P1 #1: Multi-step keyboard tab navigation traverses ALL 3 tabs (0 -> 1 -> 2 -> 0 -> 2 -> 0).
    let tab1 = surface.store().find_by_test_id("ide-tab-2-1").expect("tab1");
    let tab2 = surface.store().find_by_test_id("ide-tab-2-2").expect("tab2");
    send_key(&mut surface, tab0, 10, "ArrowRight", EventFlags::EMPTY);
    let _ = surface.reconcile(FrameId(2));
    assert_eq!(surface.runtime().run(|| dock.active_panel(DockGroupId(2))), Some("terminal".to_owned()));
    assert_eq!(surface.store().try_row::<Interaction>(tab1).and_then(|i| i.tab_index()), Some(0));

    send_key(&mut surface, tab1, 11, "ArrowRight", EventFlags::EMPTY);
    let _ = surface.reconcile(FrameId(3));
    assert_eq!(surface.runtime().run(|| dock.active_panel(DockGroupId(2))), Some("debug".to_owned()));
    assert_eq!(surface.store().try_row::<Interaction>(tab2).and_then(|i| i.tab_index()), Some(0));

    send_key(&mut surface, tab2, 12, "ArrowRight", EventFlags::EMPTY);
    let _ = surface.reconcile(FrameId(4));
    assert_eq!(surface.runtime().run(|| dock.active_panel(DockGroupId(2))), Some("editor".to_owned()));

    send_key(&mut surface, tab0, 13, "End", EventFlags::EMPTY);
    let _ = surface.reconcile(FrameId(5));
    assert_eq!(surface.runtime().run(|| dock.active_panel(DockGroupId(2))), Some("debug".to_owned()));

    send_key(&mut surface, tab2, 14, "Home", EventFlags::EMPTY);
    let _ = surface.reconcile(FrameId(6));
    assert_eq!(surface.runtime().run(|| dock.active_panel(DockGroupId(2))), Some("editor".to_owned()));
    assert_eq!(explorer_mounts.get(), 1);

    // P1 #4: Pointer pan drag subtracts divider_size (extent 210 - divider 10 = 200 usable -> +40px = +0.20)
    // and PanPhase::Cancel reverts back to drag_start_ratio (0.50).
    let split_node = surface.store().find_by_test_id("ide-split-1").expect("split");
    let divider = surface.store().find_by_test_id("ide-divider-1").expect("divider");
    let mut lay = EventBatchBuf::new();
    lay.push_layout(nativeview_abi::LayoutEventInput { surface: SurfaceId::new(1, 0), node: split_node, timestamp: TimestampUs(15), x: 0.0, y: 0.0, width: 210.0, height: 400.0 });
    surface.dispatch_events(lay.as_validated());

    let mut pan_ev = EventBatchBuf::new();
    pan_ev.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 1, buttons: 1, pointer_type: 0, flags: EventFlags::EMPTY, ..nativeview_abi::PointerEventInput::at(SurfaceId::new(1, 0), divider, TimestampUs(20), InteractionEvent::PointerDown, 100.0, 50.0) });
    pan_ev.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 1, buttons: 1, pointer_type: 0, flags: EventFlags::EMPTY, ..nativeview_abi::PointerEventInput::at(SurfaceId::new(1, 0), divider, TimestampUs(21), InteractionEvent::PointerMove, 140.0, 50.0) });
    surface.dispatch_events(pan_ev.as_validated());
    let _ = surface.reconcile(FrameId(7));
    let dragged_ratio = surface.runtime().run(|| dock.split_ratio(DockSplitId(1)).unwrap());
    assert!((dragged_ratio - 0.70).abs() < 1e-3, "expected 0.70 after +40/(210-10), got {dragged_ratio}");

    let mut cancel_ev = EventBatchBuf::new();
    cancel_ev.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 1, buttons: 0, pointer_type: 0, flags: EventFlags::EMPTY, ..nativeview_abi::PointerEventInput::at(SurfaceId::new(1, 0), divider, TimestampUs(22), InteractionEvent::PointerCancel, 140.0, 50.0) });
    surface.dispatch_events(cancel_ev.as_validated());
    let _ = surface.reconcile(FrameId(8));
    let reverted = surface.runtime().run(|| dock.split_ratio(DockSplitId(1)).unwrap());
    assert!((reverted - 0.50).abs() < 1e-3, "PanPhase::Cancel must revert ratio to 0.50, got {reverted}");
    assert_eq!(explorer_mounts.get(), 1);

    // P1 #3: Maximize hides Explorer via Display::None and Restore reveals it with ZERO remounts!
    let max_btn = surface.store().find_by_test_id("ide-maximize-2").expect("maximize btn");
    let mut max_ev = EventBatchBuf::new();
    max_ev.push_press(SurfaceId::new(1, 0), max_btn, TimestampUs(30), 0.0, 0.0);
    surface.dispatch_events(max_ev.as_validated());
    let _ = surface.reconcile(FrameId(9));

    let vis_max = collect_visible_texts(surface.store());
    assert!(vis_max.contains(&"BODY:editor".to_owned()));
    assert!(!vis_max.contains(&"BODY:explorer".to_owned()), "Explorer hidden while maximized: {vis_max:?}");
    assert!(vis_max.contains(&"Restore".to_owned()));
    assert!(WebBackend::new().render_html(surface.store()).contains("aria-pressed=\"true\""));
    assert_eq!(explorer_mounts.get(), 1, "Maximize must NOT remount Explorer!");

    let mut restore_ev = EventBatchBuf::new();
    restore_ev.push_press(SurfaceId::new(1, 0), max_btn, TimestampUs(31), 0.0, 0.0);
    surface.dispatch_events(restore_ev.as_validated());
    let _ = surface.reconcile(FrameId(10));

    let vis_restored = collect_visible_texts(surface.store());
    assert!(vis_restored.contains(&"BODY:explorer".to_owned()));
    assert!(vis_restored.contains(&"Maximize".to_owned()));
    assert_eq!(explorer_mounts.get(), 1, "Restore must NOT remount Explorer!");

    // P1 #3: bump_structure does NOT bump tab_rev or ratio_rev.
    let tab_rev_before = surface.runtime().run(|| dock.tab_rev_signal().peek());
    let ratio_rev_before = surface.runtime().run(|| dock.ratio_rev_signal().peek());
    // Close Debug via close button click.
    let close_debug = surface.store().find_by_test_id("ide-close-2-2").expect("debug close");
    let mut close_ev = EventBatchBuf::new();
    close_ev.push_press(SurfaceId::new(1, 0), close_debug, TimestampUs(40), 0.0, 0.0);
    surface.dispatch_events(close_ev.as_validated());
    let _ = surface.reconcile(FrameId(11));
    assert_eq!(surface.runtime().run(|| dock.panel_count()), 3);
    assert_eq!(surface.runtime().run(|| dock.tab_rev_signal().peek()), tab_rev_before);
    assert_eq!(surface.runtime().run(|| dock.ratio_rev_signal().peek()), ratio_rev_before);

    // P1 #2: Delete closes closable tab via keyboard.
    let editor_tab = surface.store().find_by_test_id("ide-tab-2-0").expect("editor tab after close");
    send_key(&mut surface, editor_tab, 41, "Delete", EventFlags::EMPTY);
    let _ = surface.reconcile(FrameId(12));
    assert_eq!(surface.runtime().run(|| dock.panel_count()), 2);
}

#[test]
fn dock_steady_state_resize_tab_switch_and_drop_zone_are_zero_allocation() {
    let _guard = DOCK_ALLOC_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let (_, probe) = count_allocs(|| {
        let boxed = black_box(Box::new(77_u64));
        black_box(*boxed)
    });
    assert!(probe >= 1, "positive control must record >= 1 alloc");

    let left = DockTreeState::single(vec![DockPanel::new(1u32, "Left")]);
    let right = DockTreeState::single(vec![
        DockPanel::new(2u32, "Tab A"),
        DockPanel::new(3u32, "Tab B"),
    ]);
    let mut tree = DockTreeState::split(Orientation::Horizontal, 0.5, left, right);
    let (right_gid, _) = tree.find_panel(&2u32).unwrap();

    let (_, allocs) = count_allocs(|| {
        for i in 0..1_000_u32 {
            let x = (i % 200) as f32;
            let y = ((i * 7) % 200) as f32;
            let _ = black_box(hit_test_drop_zone(x, y, 200.0, 200.0));
            let delta = if i % 2 == 0 { 12.0 } else { -12.0 };
            let _ = black_box(tree.resize_split_delta(DockSplitId(1), delta, 800.0));
            let _ = black_box(tree.select_tab(right_gid, (i as usize) & 1));
        }
    });

    assert_eq!(
        allocs, 0,
        "steady-state DockTreeState resize/tab/hit-test allocated {allocs} times"
    );
}
