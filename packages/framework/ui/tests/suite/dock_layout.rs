//! Integration, binary-persistence, accessibility, no-remount-on-resize, and zero-allocation
//! tests for [`DockTreeState`], [`DockHandle`], and [`DockLayout`].

use std::cell::{Cell, RefCell};
use std::hint::black_box;
use std::rc::Rc;
use std::sync::Mutex;

use nativeview_abi::{EventBatchBuf, EventFlags, FrameId, InteractionEvent, SurfaceId, TimestampUs};
use nativeview_backend_web::WebBackend;
use nativeview_codec::ByteWriter;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{Accessibility, AriaRelations, DebugId, TextContent};
use nativeview_tables::TestIdExt;
use nativeview_test_support::count_allocs;
use nativeview_ui::prelude::*;
use nativeview_view::{AnyView, Node, ReactiveSurface, Text};

static DOCK_ALLOC_LOCK: Mutex<()> = Mutex::new(());

fn collect_texts(store: &NodeStore) -> Vec<String> {
    let mut out = Vec::new();
    for (idx, row) in store.node_rows().iter().enumerate().skip(1) {
        if !row.is_live() {
            continue;
        }
        let id = NodeId::new(idx as u32, row.generation);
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

#[test]
fn dock_tree_state_split_merge_move_reorder_close_maximize_and_drop_zones() {
    // Drop-zone geometric classification (edges, center, corners, invalid inputs).
    assert_eq!(hit_test_drop_zone(10.0, 100.0, 200.0, 200.0), DockZone::Left);
    assert_eq!(hit_test_drop_zone(190.0, 100.0, 200.0, 200.0), DockZone::Right);
    assert_eq!(hit_test_drop_zone(100.0, 10.0, 200.0, 200.0), DockZone::Top);
    assert_eq!(hit_test_drop_zone(100.0, 190.0, 200.0, 200.0), DockZone::Bottom);
    assert_eq!(hit_test_drop_zone(100.0, 100.0, 200.0, 200.0), DockZone::Center);
    assert_eq!(hit_test_drop_zone(f32::NAN, 10.0, 200.0, 200.0), DockZone::Center);
    assert_eq!(hit_test_drop_zone(10.0, 10.0, 0.0, 200.0), DockZone::Center);

    // Build nested split tree; verify deduplication & unique IDs.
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

    // Duplicate panel add rejected.
    assert!(tree
        .add_panel(right_gid, DockPanel::new("editor".to_owned(), "Dup"), DockZone::Center)
        .is_none());

    // Self-split of a single-panel group must be rejected (prevents empty pane).
    assert!(!tree.move_panel(&"explorer".to_owned(), left_gid, DockZone::Bottom));

    // Move "terminal" from right group to Bottom of right group -> splits right into 2 groups.
    assert!(tree.move_panel(&"terminal".to_owned(), right_gid, DockZone::Bottom));
    assert_eq!(tree.group_count(), 3);
    let (term_gid, _) = tree.find_panel(&"terminal".to_owned()).unwrap();
    assert_ne!(term_gid, right_gid);

    // Move "terminal" (sole panel in term_gid) into left_gid Center -> term_gid auto-collapses!
    assert!(tree.move_panel(&"terminal".to_owned(), left_gid, DockZone::Center));
    assert_eq!(tree.group_count(), 2);
    assert_eq!(tree.active_panel(left_gid), Some(&"terminal".to_owned()));

    // Reorder tabs inside left_gid while keeping active tab ("terminal") active.
    assert!(tree.reorder_tab(left_gid, 1, 0));
    assert_eq!(tree.active_panel(left_gid), Some(&"terminal".to_owned()));

    // Non-closable panel refuses close; closable panel closes and clamps active cleanly.
    assert!(!tree.close_panel(&"explorer".to_owned()));
    assert!(tree.close_panel(&"terminal".to_owned()));
    assert_eq!(tree.active_panel(left_gid), Some(&"explorer".to_owned()));

    // Maximize right_gid, then close its sole panel ("editor") -> collapses split & clears maximize!
    assert!(tree.toggle_maximize(right_gid));
    assert_eq!(tree.maximized_group(), Some(right_gid));
    assert!(tree.close_panel(&"editor".to_owned()));
    assert_eq!(tree.group_count(), 1);
    assert_eq!(tree.maximized_group(), None);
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
    let decoded = DockTreeState::decode_binary(&bytes).expect("decode binary");
    assert_eq!(decoded, tree);

    // Reject corrupted magic, unsupported version, trailing bytes, and duplicate panel IDs.
    assert!(DockTreeState::decode_binary(b"BAD!").is_err());
    let mut bad_ver = bytes.clone();
    bad_ver[4] = 99;
    assert!(DockTreeState::decode_binary(&bad_ver).is_err());
    let mut trailing = bytes.clone();
    trailing.push(0xFF);
    assert!(DockTreeState::decode_binary(&trailing).is_err());

    let mut dup_w = ByteWriter::new();
    dup_w.write_bytes(b"NVDK").unwrap();
    dup_w.write_u8(1);
    dup_w.write_u32(0);
    dup_w.write_u8(1); // TAG_GROUP
    dup_w.write_u32(1);
    dup_w.write_u32(0);
    dup_w.write_u32(2); // 2 panels with duplicate id
    dup_w.write_str("dup").unwrap();
    dup_w.write_str("A").unwrap();
    dup_w.write_bool(true);
    dup_w.write_str("dup").unwrap();
    dup_w.write_str("B").unwrap();
    dup_w.write_bool(true);
    assert!(DockTreeState::decode_binary(dup_w.as_slice()).is_err());
}

#[test]
fn dock_layout_renders_aria_relations_resizes_without_remount_and_maximizes() {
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
        ]);
        let dock = use_dock_state(DockTreeState::split(Orientation::Horizontal, 0.5, left, right));
        *dock_capture.borrow_mut() = Some(dock);

        let em = Rc::clone(&explorer_mounts_c);
        let acts = Rc::clone(&actions_c);
        ThemeProvider::builder()
            .children(
                DockLayout::builder()
                    .dock(dock)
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

    let texts = collect_texts(surface.store());
    assert!(texts.contains(&"BODY:explorer".to_owned()), "{texts:?}");
    assert!(texts.contains(&"BODY:editor".to_owned()), "{texts:?}");
    assert!(!texts.contains(&"BODY:terminal".to_owned()), "{texts:?}");
    assert_eq!(explorer_mounts.get(), 1);

    // Verify ARIA IDREF resolution (aria-controls -> tabpanel debug_id, aria-labelledby -> tab debug_id).
    let tab_node = surface.store().find_by_test_id("ide-tab-2-0").expect("editor tab");
    let panel_node = surface.store().find_by_test_id("ide-panel-2").expect("right tabpanel");
    let tab_a11y = surface.store().try_row::<Accessibility>(tab_node).expect("tab a11y");
    let tab_rel = surface
        .store()
        .resource::<AriaRelations>(tab_a11y.relations())
        .expect("tab relations");
    assert_eq!(find_by_debug_id(surface.store(), tab_rel.controls()), Some(panel_node));
    let panel_a11y = surface
        .store()
        .try_row::<Accessibility>(panel_node)
        .expect("panel a11y");
    let panel_rel = surface
        .store()
        .resource::<AriaRelations>(panel_a11y.relations())
        .expect("panel relations");
    assert_eq!(find_by_debug_id(surface.store(), panel_rel.labelled_by()), Some(tab_node));

    // Verify Web SSR emits matching id / aria-controls / aria-labelledby / role="separator".
    let ssr = WebBackend::new().render_html(surface.store());
    assert!(ssr.contains("id=\"ide-tab-2-0\""), "missing tab id in SSR");
    assert!(ssr.contains("aria-controls=\"ide-panel-2\""), "missing aria-controls in SSR");
    assert!(ssr.contains("id=\"ide-panel-2\""), "missing panel id in SSR");
    assert!(ssr.contains("aria-labelledby=\"ide-tab-2-0\""), "missing aria-labelledby in SSR");
    assert!(ssr.contains("role=\"separator\""), "missing separator role in SSR");

    // Verify non-closable Explorer has no close button while closable Editor does.
    assert!(surface.store().find_by_test_id("ide-close-1-0").is_none());
    assert!(surface.store().find_by_test_id("ide-close-2-0").is_some());

    // Keyboard resize on separator divider updates ratio with ZERO panel remounts!
    let divider = surface.store().find_by_test_id("ide-divider-1").expect("split divider");
    let mut key_ev = EventBatchBuf::new();
    key_ev.push_key(
        SurfaceId::new(1, 0),
        divider,
        TimestampUs(10),
        InteractionEvent::KeyDown,
        "ArrowRight",
        "ArrowRight",
        EventFlags::EMPTY,
        0,
    );
    surface.dispatch_events(key_ev.as_validated());
    let _ = surface.reconcile(FrameId(2));

    let dock = dock_slot.borrow().expect("dock handle");
    let ratio = surface.runtime().run(|| dock.split_ratio(DockSplitId(1)).unwrap());
    assert!((ratio - 0.55).abs() < 1e-4, "expected ratio 0.55, got {ratio}");
    assert_eq!(
        explorer_mounts.get(),
        1,
        "divider resize must NOT remount Explorer panel!"
    );

    // Switch right tab to Terminal via press -> sibling Explorer still NOT remounted!
    let term_tab = surface.store().find_by_test_id("ide-tab-2-1").expect("terminal tab");
    let mut press_ev = EventBatchBuf::new();
    press_ev.push_press(SurfaceId::new(1, 0), term_tab, TimestampUs(20), 0.0, 0.0);
    surface.dispatch_events(press_ev.as_validated());
    let _ = surface.reconcile(FrameId(3));

    let after_tab = collect_texts(surface.store());
    assert!(after_tab.contains(&"BODY:terminal".to_owned()), "{after_tab:?}");
    assert!(!after_tab.contains(&"BODY:editor".to_owned()), "{after_tab:?}");
    assert_eq!(explorer_mounts.get(), 1, "tab switch in right group must NOT remount Explorer!");

    // Maximize right group -> hides Explorer; Restore brings Explorer back.
    let max_btn = surface.store().find_by_test_id("ide-maximize-2").expect("maximize btn");
    let mut max_ev = EventBatchBuf::new();
    max_ev.push_press(SurfaceId::new(1, 0), max_btn, TimestampUs(30), 0.0, 0.0);
    surface.dispatch_events(max_ev.as_validated());
    let _ = surface.reconcile(FrameId(4));

    let max_texts = collect_texts(surface.store());
    assert!(max_texts.contains(&"BODY:terminal".to_owned()));
    assert!(!max_texts.contains(&"BODY:explorer".to_owned()));
    assert!(max_texts.contains(&"Restore".to_owned()));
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
