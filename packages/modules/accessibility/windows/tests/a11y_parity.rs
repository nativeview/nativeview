//! End-to-end parity tests for `nativeview-accessibility-windows` `WinA11yBridge` and C ABI entry points.

use core::ffi::{c_char, c_int, c_void};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};

mod common;

use common::PublishedScene;

use accesskit::{Action, ActionData, ActionRequest, Live, Orientation, Role, TreeId};
use nativeview_abi::NvScrollOffset;
use nativeview_accessibility::{SetSemantics, TableSemantics};
use nativeview_accessibility_windows::ffi::{
    nv_a11y_win_activate, nv_a11y_win_create, nv_a11y_win_destroy,
    nv_a11y_win_handle_wm_getobject, nv_a11y_win_is_active, nv_a11y_win_set_window_focus,
    nv_a11y_win_sync_scene, nv_a11y_win_wants_wm_getobject,
};
use nativeview_accessibility_windows::{
    NvA11yWinAction, NvA11yWinActionKind, ResourceReader, WinA11yBridge,
};
use nativeview_store::{ChangeSet, FlatResource, NodeId, NodeStore, ResourceId};
use nativeview_tables::tables::{
    core_realization_order, Accessibility, AriaCurrent, AriaLive, AriaOrientation, AriaRelations,
    AriaRole, DebugId, Interaction, Scroll, ScrollAxes, TextContent,
};
use nativeview_text_input::TextInput;

struct MapResources(HashMap<u32, (u64, Vec<u8>)>);

impl MapResources {
    fn from_store(store: &NodeStore, ids: &[(ResourceId, u64)]) -> Self {
        let mut map = HashMap::new();
        for &(rid, kind) in ids {
            if let Some(words) = store.resources().raw_words(rid) {
                let mut bytes = Vec::with_capacity(words.len() * 4);
                for &w in words {
                    bytes.extend_from_slice(&w.to_le_bytes());
                }
                map.insert(rid.0, (kind, bytes));
            }
        }
        Self(map)
    }
}

impl ResourceReader for MapResources {
    fn read(&self, resource_id: u32, expected_kind: u64) -> Option<&[u8]> {
        self.0
            .get(&resource_id)
            .filter(|(k, _)| *k == expected_kind)
            .map(|(_, b)| b.as_slice())
    }
}

#[test]
fn mirror_projects_aria_relations_inputs_scroll_and_incremental_updates() {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();

    let (title_node, dialog, input, scroller, rel_id) = {
        let mut tx = store.tx();
        let title_node = tx.create();
        tx.edit::<DebugId>(title_node).id("dlg-title");
        tx.edit::<TextContent>(title_node).text("Confirm Delete");

        let dialog = tx.create();
        tx.edit::<Accessibility>(dialog)
            .role(Some(AriaRole::Dialog))
            .modal(true)
            .live(Some(AriaLive::Assertive))
            .orientation(Some(AriaOrientation::Vertical))
            .current(Some(AriaCurrent::Page))
            .relations(Some(&AriaRelations {
                labelled_by: "dlg-title".into(),
                ..AriaRelations::default()
            }));

        let input = tx.create();
        tx.edit::<TextInput>(input)
            .value("secret")
            .placeholder("Password")
            .secure(true)
            .read_only(false);
        tx.edit::<Interaction>(input).focusable(true);

        let scroller = tx.create();
        tx.edit::<Scroll>(scroller).axes(ScrollAxes::Vertical);
        let item = tx.create();
        tx.edit::<TextContent>(item).text("Row 1");
        tx.set_children(scroller, &[item]);

        tx.set_children(dialog, &[title_node, input]);
        tx.set_children(NodeId::ROOT, &[dialog, scroller]);
        tx.commit_into(&mut changes);
        let rel_id = store
            .try_row::<Accessibility>(dialog)
            .map_or(ResourceId::NONE, |a| a.relations());
        (title_node, dialog, input, scroller, rel_id)
    };

    let resources = MapResources::from_store(&store, &[(rel_id, AriaRelations::KIND.0)]);
    let pub1 = PublishedScene::build(
        &store,
        &changes,
        1,
        1,
        vec![NvScrollOffset {
            node_id: scroller.raw(),
            x: 0.0,
            y: 12.0,
        }],
    );
    let view1 = pub1.view(&store);

    let mut mirror = WinA11yBridge::new();
    mirror.activate();
    // SAFETY: `view1` references live slices owned by `store` and `pub1`.
    let upd1 = unsafe { mirror.sync_scene(&view1, &resources, input.raw(), 2.0, "WinHost") };
    assert!(upd1.is_some(), "expected initial TreeUpdate");
    let Some(upd1) = upd1 else {
        return;
    };

    let dialog_ak = mirror.encode_store_node_id(dialog);
    let title_ak = mirror.encode_store_node_id(title_node);
    let input_ak = mirror.encode_store_node_id(input);
    let scroll_ak = mirror.encode_store_node_id(scroller);

    assert_eq!(upd1.focus, input_ak);
    let dialog_node = upd1.nodes.iter().find(|(id, _)| *id == dialog_ak).map(|(_, n)| n);
    assert!(dialog_node.is_some());
    if let Some(dn) = dialog_node {
        assert_eq!(dn.role(), Role::Dialog);
        assert!(dn.is_modal());
        assert_eq!(dn.live(), Some(Live::Assertive));
        assert_eq!(dn.orientation(), Some(Orientation::Vertical));
        assert_eq!(dn.aria_current(), Some(accesskit::AriaCurrent::Page));
        assert_eq!(dn.labelled_by(), &[title_ak]);
    }
    let input_node = upd1.nodes.iter().find(|(id, _)| *id == input_ak).map(|(_, n)| n);
    assert!(input_node.is_some());
    if let Some(in_node) = input_node {
        assert_eq!(in_node.role(), Role::PasswordInput);
        assert_eq!(in_node.placeholder(), Some("Password"));
        assert_eq!(in_node.value(), Some("••••••"));
    }
    let scroll_node = upd1.nodes.iter().find(|(id, _)| *id == scroll_ak).map(|(_, n)| n);
    assert!(scroll_node.is_some());
    if let Some(sn) = scroll_node {
        assert_eq!(sn.scroll_y(), Some(12.0));
    }

    // Incremental single-label edit + scroll offset change on frame 2.
    {
        let mut tx = store.tx();
        tx.edit::<Accessibility>(dialog).label("Updated Dialog");
        tx.commit_into(&mut changes);
    }
    let pub2 = PublishedScene::build(
        &store,
        &changes,
        2,
        1,
        vec![NvScrollOffset {
            node_id: scroller.raw(),
            x: 0.0,
            y: 48.0,
        }],
    );
    let view2 = pub2.view(&store);
    // SAFETY: `view2` references live slices owned by `store` and `pub2`.
    let upd2 = unsafe { mirror.sync_scene(&view2, &resources, input.raw(), 2.0, "WinHost") };
    assert!(upd2.is_some(), "expected incremental TreeUpdate");
    let Some(upd2) = upd2 else {
        return;
    };
    assert!(upd2.tree.is_none(), "incremental update should not resend TreeInfo");
    assert!(upd2
        .nodes
        .iter()
        .any(|(id, n)| *id == dialog_ak && n.label() == Some("Updated Dialog")));
    assert!(upd2
        .nodes
        .iter()
        .any(|(id, n)| *id == scroll_ak && n.scroll_y() == Some(48.0)));

    // Scene epoch bump invalidates prior AccessKit IDs so stale actions are rejected.
    let stale_req = ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: dialog_ak,
        data: None,
    };
    assert!(mirror.translate_action(&stale_req).is_some());

    let pub3 = PublishedScene::build(&store, &changes, 1, 2, vec![]);
    let view3 = pub3.view(&store);
    // SAFETY: `view3` references live slices owned by `store` and `pub3`.
    let upd3 = unsafe { mirror.sync_scene(&view3, &resources, 0, 1.0, "WinHost") };
    assert!(upd3.is_some());
    assert!(
        mirror.translate_action(&stale_req).is_none(),
        "stale epoch action must be rejected after scene_epoch change"
    );
}

#[test]
fn c_abi_lifecycle_wm_getobject_and_action_dispatch() {
    assert_eq!(nv_a11y_win_wants_wm_getobject(-25), 1);
    assert_eq!(nv_a11y_win_wants_wm_getobject(-4), 1);
    assert_eq!(nv_a11y_win_wants_wm_getobject(-1), 0); // OBJID_SYSMENU

    struct CallbackState {
        calls: AtomicUsize,
        last_node: AtomicUsize,
        last_kind: AtomicUsize,
        last_scene_epoch: AtomicUsize,
        last_store_epoch: AtomicUsize,
        last_text_len: AtomicUsize,
    }
    unsafe extern "C" fn on_action(ctx: *mut c_void, act: *const NvA11yWinAction) {
        if ctx.is_null() || act.is_null() {
            return;
        }
        // SAFETY: `ctx` points to `CallbackState` alive for the test; `act` is valid for call.
        let st = unsafe { &*(ctx as *const CallbackState) };
        // SAFETY: `act` is a valid C-ABI struct passed by `ActionBridge::dispatch`.
        let a = unsafe { &*act };
        st.calls.fetch_add(1, Ordering::SeqCst);
        st.last_node.store(a.node_id as usize, Ordering::SeqCst);
        st.last_kind.store(a.kind as usize, Ordering::SeqCst);
        st.last_scene_epoch
            .store(a.scene_epoch as usize, Ordering::SeqCst);
        st.last_store_epoch
            .store(a.store_epoch as usize, Ordering::SeqCst);
        st.last_text_len.store(a.text_len, Ordering::SeqCst);
    }

    let state = CallbackState {
        calls: AtomicUsize::new(0),
        last_node: AtomicUsize::new(0),
        last_kind: AtomicUsize::new(0),
        last_scene_epoch: AtomicUsize::new(0),
        last_store_epoch: AtomicUsize::new(0),
        last_text_len: AtomicUsize::new(0),
    };

    // SAFETY: portable test handle creation with valid `state` pointer.
    let handle = unsafe {
        nv_a11y_win_create(
            core::ptr::null_mut(),
            1,
            Some(on_action),
            (&state as *const CallbackState).cast_mut().cast(),
        )
    };
    assert!(!handle.is_null());
    // SAFETY: `handle` is live.
    assert_eq!(unsafe { nv_a11y_win_is_active(handle) }, 0);

    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let input = {
        let mut tx = store.tx();
        let inp = tx.create();
        tx.edit::<TextInput>(inp).value("hello");
        tx.set_children(NodeId::ROOT, &[inp]);
        tx.commit_into(&mut changes);
        inp
    };
    let pub1 = PublishedScene::build(&store, &changes, 1, 1, vec![]);
    let view1 = pub1.view(&store);
    let title = b"Title\0";

    // SAFETY: `handle` and `view1` are live; inactive handle skips work and returns 0.
    let skipped = unsafe {
        nv_a11y_win_sync_scene(
            handle,
            &view1,
            None,
            core::ptr::null_mut(),
            None,
            core::ptr::null_mut(),
            input.raw(),
            1.0,
            title.as_ptr().cast::<c_char>(),
        )
    };
    assert_eq!(skipped, 0);

    // Activate, sync, handle WM_GETOBJECT, focus toggle, and verify action translation.
    let mut lres: isize = 0;
    // SAFETY: `handle` and `view1` are live.
    unsafe {
        nv_a11y_win_activate(handle);
        assert_eq!(nv_a11y_win_is_active(handle), 1);
        let synced = nv_a11y_win_sync_scene(
            handle,
            &view1,
            None,
            core::ptr::null_mut(),
            None,
            core::ptr::null_mut(),
            input.raw(),
            1.0,
            title.as_ptr().cast::<c_char>(),
        );
        // On Windows, pre-`WM_GETOBJECT` sync mirrors into the replica store without firing UIA
        // updates until `handle_wm_getobject` activates `accesskit_windows::Adapter` (returns 0).
        // On non-Windows test builds without an OS UIA adapter, `sync_scene` emits immediately (1).
        #[cfg(windows)]
        assert_eq!(synced, 0);
        #[cfg(not(windows))]
        assert_eq!(synced, 1);
        assert_eq!(nv_a11y_win_handle_wm_getobject(handle, 0, -25, &mut lres), 1);
        assert_eq!(nv_a11y_win_handle_wm_getobject(handle, 0, -1, &mut lres), 0);
        nv_a11y_win_set_window_focus(handle, 0);
        nv_a11y_win_set_window_focus(handle, 1);
    }

    // After `WM_GETOBJECT` activates the adapter, a subsequent scene mutation emits an incremental
    // update (returns 1 on every platform, including live Windows UIA).
    let mut changes2 = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<TextInput>(input).value("updated");
        tx.commit_into(&mut changes2);
    }
    let pub2 = PublishedScene::build(&store, &changes2, 2, 1, vec![]);
    let view2 = pub2.view(&store);
    // SAFETY: `handle` and `view2` are live.
    let synced2 = unsafe {
        nv_a11y_win_sync_scene(
            handle,
            &view2,
            None,
            core::ptr::null_mut(),
            None,
            core::ptr::null_mut(),
            input.raw(),
            1.0,
            title.as_ptr().cast::<c_char>(),
        )
    };
    assert_eq!(synced2, 1);

    // Dispatch a SetValue action through the handle's ActionBridge.
    // SAFETY: `handle` is live.
    let h_ref = unsafe { &*handle };
    let ak_id = nativeview_accessibility::encode_store_node_id(h_ref.current_epoch(), input);
    h_ref.dispatch_test_action(&ActionRequest {
        action: Action::SetValue,
        target_tree: TreeId::ROOT,
        target_node: ak_id,
        data: Some(ActionData::Value("world".into())),
    });
    assert_eq!(state.calls.load(Ordering::SeqCst), 1);
    assert_eq!(state.last_node.load(Ordering::SeqCst), input.raw() as usize);
    assert_eq!(
        state.last_kind.load(Ordering::SeqCst),
        NvA11yWinActionKind::SetValue as usize
    );
    assert_eq!(state.last_scene_epoch.load(Ordering::SeqCst), 1);
    assert_eq!(
        state.last_store_epoch.load(Ordering::SeqCst),
        h_ref.current_epoch().raw() as usize
    );
    assert_eq!(state.last_text_len.load(Ordering::SeqCst), 5);

    // SAFETY: `handle` was created by `nv_a11y_win_create` and is destroyed once.
    unsafe { nv_a11y_win_destroy(handle) };
    let _ = (0 as c_int, lres);
}

#[test]
fn moved_container_updates_descendant_bounds_and_skipped_frame_rebuilds() {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();

    let (container, child, alt_title, rel_id) = {
        let mut tx = store.tx();
        let container = tx.create();
        tx.edit::<Accessibility>(container)
            .role(Some(AriaRole::Region))
            .relations(Some(&AriaRelations {
                labelled_by: "orig-lbl".into(),
                ..AriaRelations::default()
            }));
        let child = tx.create();
        tx.edit::<DebugId>(child).id("orig-lbl");
        tx.edit::<TextContent>(child).text("Nested Item");
        let alt_title = tx.create();
        tx.edit::<DebugId>(alt_title).id("new-lbl");
        tx.edit::<TextContent>(alt_title).text("New Label");
        tx.set_children(container, &[child]);
        tx.set_children(NodeId::ROOT, &[container, alt_title]);
        tx.commit_into(&mut changes);
        let rel_id = store
            .try_row::<Accessibility>(container)
            .map_or(ResourceId::NONE, |a| a.relations());
        (container, child, alt_title, rel_id)
    };

    let mut resources = MapResources::from_store(&store, &[(rel_id, AriaRelations::KIND.0)]);
    let pub1 = PublishedScene::build(&store, &changes, 1, 1, vec![]);
    let view1 = pub1.view(&store);

    let mut mirror = WinA11yBridge::new();
    mirror.activate();
    // SAFETY: `view1` references live local slices.
    let upd1 = unsafe { mirror.sync_scene(&view1, &resources, 0, 1.0, "MoveTest") };
    assert!(upd1.is_some());

    // Frame 2: only `container` is in `moved_indices`, while BOTH `container` and `child` shift
    // down by +120px in `rects` (matching `nativeview-runtime`'s parent-relative `moved_indices` contract).
    let empty_changes = ChangeSet::default();
    let mut pub2 = PublishedScene::build(&store, &empty_changes, 2, 1, vec![]);
    pub2.rects[container.index()].y += 120.0;
    pub2.rects[child.index()].y += 120.0;
    pub2.moved_indices = vec![container.index() as u32];
    let expected_child_y0 = f64::from(pub2.rects[child.index()].y);
    let view2 = pub2.view(&store);

    // SAFETY: `view2` references live local slices.
    let upd2 = unsafe { mirror.sync_scene(&view2, &resources, 0, 1.0, "MoveTest") };
    let child_ak = mirror.encode_store_node_id(child);
    let container_ak = mirror.encode_store_node_id(container);
    let alt_ak = mirror.encode_store_node_id(alt_title);
    assert!(upd2.is_some(), "moved container must emit incremental bounds update");
    if let Some(u) = upd2 {
        assert!(u.tree.is_none(), "moved subtree update should stay incremental");
        let child_node = u.nodes.iter().find(|(id, _)| *id == child_ak).map(|(_, n)| n);
        assert!(
            child_node.is_some(),
            "descendant of moved container must be re-emitted with updated bounds"
        );
        if let Some(cn) = child_node {
            let bounds = cn.bounds().unwrap_or_default();
            assert!((bounds.y0 - expected_child_y0).abs() < 1e-3);
        }
    }

    // Frame 3: in-place `dirty_resources` update on `AriaRelations` refreshes `container` even
    // though `dirty_indices` is empty.
    let mut temp_store = NodeStore::new();
    temp_store.set_realization_order(core_realization_order());
    let mut temp_changes = ChangeSet::default();
    let new_rel_bytes = {
        let mut tx = temp_store.tx();
        let n = tx.create();
        tx.edit::<Accessibility>(n).relations(Some(&AriaRelations {
            labelled_by: "new-lbl".into(),
            ..AriaRelations::default()
        }));
        tx.commit_into(&mut temp_changes);
        let temp_rid = temp_store
            .try_row::<Accessibility>(n)
            .map_or(ResourceId::NONE, |a| a.relations());
        let mut bytes = Vec::new();
        if let Some(words) = temp_store.resources().raw_words(temp_rid) {
            for &w in words {
                bytes.extend_from_slice(&w.to_le_bytes());
            }
        }
        bytes
    };
    resources.0.insert(rel_id.0, (AriaRelations::KIND.0, new_rel_bytes));
    let mut pub3 = PublishedScene::build(&store, &empty_changes, 3, 1, vec![]);
    pub3.dirty_resources = vec![rel_id.0];
    let view3 = pub3.view(&store);
    // SAFETY: `view3` references live local slices.
    let upd3 = unsafe { mirror.sync_scene(&view3, &resources, 0, 1.0, "MoveTest") };
    assert!(upd3.is_some(), "dirty_resources AriaRelations update must emit TreeUpdate");
    if let Some(u) = upd3 {
        let cn = u.nodes.iter().find(|(id, _)| *id == container_ak).map(|(_, n)| n);
        assert!(cn.is_some());
        if let Some(cn) = cn {
            assert_eq!(cn.labelled_by(), &[alt_ak]);
        }
    }

    // Frame 6 (skipped frames 4 & 5, empty dirty_indices): forces full rebuild so mutations
    // performed during skipped frames are reflected without losing synchronization.
    {
        let mut tx = store.tx();
        tx.edit::<TextContent>(child).text("Updated After Skip");
        tx.commit_into(&mut changes);
    }
    let pub_skip = PublishedScene::build(&store, &empty_changes, 6, 1, vec![]);
    let view_skip = pub_skip.view(&store);
    // SAFETY: `view_skip` references live local slices.
    let upd_skip = unsafe { mirror.sync_scene(&view_skip, &resources, 0, 1.0, "MoveTest") };
    assert!(upd_skip.is_some(), "skipped frame_id must trigger full rebuild");
    if let Some(u) = upd_skip {
        assert!(u.tree.is_some(), "skipped frame_id must emit a full TreeInfo update");
        assert!(u
            .nodes
            .iter()
            .any(|(id, n)| *id == child_ak && n.value() == Some("Updated After Skip") || n.label() == Some("Updated After Skip")));
    }
}

#[test]
fn windows_bridge_mirrors_set_semantics_and_table_semantics() {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let (tree, item, cell) = {
        let mut tx = store.tx();
        let tree = tx.create();
        let item = tx.create();
        let cell = tx.create();
        tx.set_children(NodeId::ROOT, &[tree, cell]);
        tx.set_children(tree, &[item]);
        tx.edit::<Accessibility>(tree).role(Some(AriaRole::Tree)).label("Files");
        tx.edit::<Accessibility>(item)
            .role(Some(AriaRole::TreeItem))
            .level(Some(2))
            .label("main.rs");
        tx.edit::<SetSemantics>(item).pos_in_set(3).set_size(8);
        tx.edit::<Accessibility>(cell).role(Some(AriaRole::Cell)).label("42");
        tx.edit::<TableSemantics>(cell)
            .row_count(10)
            .col_count(4)
            .row_index(nativeview_accessibility::AriaTableIndex(2))
            .col_index(nativeview_accessibility::AriaTableIndex(3));
        tx.commit_into(&mut changes);
        (tree, item, cell)
    };

    let mut mirror = WinA11yBridge::new();
    mirror.activate();
    let pub1 = PublishedScene::build(&store, &changes, 1, 1, vec![]);
    let view1 = pub1.view(&store);
    let resources = MapResources(HashMap::new());
    // SAFETY: `view1` borrows live local slices for this call.
    let upd = unsafe { mirror.sync_scene(&view1, &resources, 0, 1.0, "SemanticsTest") }
        .expect("initial tree update");

    let tree_ak = mirror.encode_store_node_id(tree);
    let item_ak = mirror.encode_store_node_id(item);
    let cell_ak = mirror.encode_store_node_id(cell);

    let tree_node = upd.nodes.iter().find(|(id, _)| *id == tree_ak).map(|(_, n)| n).unwrap();
    assert_eq!(tree_node.role(), Role::Tree);

    let item_node = upd.nodes.iter().find(|(id, _)| *id == item_ak).map(|(_, n)| n).unwrap();
    assert_eq!(item_node.role(), Role::TreeItem);
    assert_eq!(item_node.position_in_set(), Some(2));
    assert_eq!(item_node.size_of_set(), Some(8));

    let cell_node = upd.nodes.iter().find(|(id, _)| *id == cell_ak).map(|(_, n)| n).unwrap();
    assert_eq!(cell_node.role(), Role::Cell);
    assert_eq!(cell_node.row_index(), Some(1));
    assert_eq!(cell_node.column_index(), Some(2));
}

#[test]
fn windows_bridge_list_item_set_position_excludes_box_kind_none_items() {
    use nativeview_abi::{NV_BOX_KIND_BOX, NV_BOX_KIND_NONE};

    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let (list, a, b, c) = {
        let mut tx = store.tx();
        let [list, a, b, c] = [(); 4].map(|_| tx.create());
        tx.set_children(NodeId::ROOT, &[list]);
        tx.set_children(list, &[a, b, c]);
        tx.edit::<Accessibility>(list).role(Some(AriaRole::List)).ordered(true);
        for (li, lbl) in [(a, "Alpha"), (b, "Beta"), (c, "Gamma")] {
            tx.edit::<Accessibility>(li).role(Some(AriaRole::ListItem)).label(lbl);
        }
        tx.commit_into(&mut changes);
        (list, a, b, c)
    };

    let mut kinds = vec![NV_BOX_KIND_BOX; store.node_rows().len()];
    kinds[b.index()] = NV_BOX_KIND_NONE; // `@media` / state-hidden item.
    let pub1 = PublishedScene::build(&store, &changes, 1, 1, vec![]).with_box_kinds(kinds.clone());
    let mut mirror = WinA11yBridge::new();
    mirror.activate();
    let resources = MapResources(HashMap::new());
    let view1 = pub1.view(&store);
    // SAFETY: `view1` borrows live local slices for this call.
    let upd1 = unsafe { mirror.sync_scene(&view1, &resources, 0, 1.0, "ListTest") }.expect("initial");
    fn find<'a>(u: &'a accesskit::TreeUpdate, m: &WinA11yBridge, nid: NodeId) -> Option<&'a accesskit::Node> {
        let ak = m.encode_store_node_id(nid);
        u.nodes.iter().find(|(id, _)| *id == ak).map(|(_, n)| n)
    }
    assert_eq!(find(&upd1, &mirror, list).unwrap().role(), Role::List);
    assert!(find(&upd1, &mirror, b).is_none(), "NV_BOX_KIND_NONE item omitted from tree");
    assert_eq!((find(&upd1, &mirror, a).unwrap().position_in_set(), find(&upd1, &mirror, a).unwrap().size_of_set()), (Some(0), Some(2)));
    assert_eq!((find(&upd1, &mirror, c).unwrap().position_in_set(), find(&upd1, &mirror, c).unwrap().size_of_set()), (Some(1), Some(2)));

    // Unhiding `b` via SceneFact::BoxKinds renumbers `a`, `b`, `c` to 0/3, 1/3, 2/3.
    kinds[b.index()] = NV_BOX_KIND_BOX;
    changes = ChangeSet::default();
    let pub2 = PublishedScene::build(&store, &changes, 2, 1, vec![]).with_box_kinds(kinds);
    let view2 = pub2.view(&store);
    // SAFETY: `view2` borrows live local slices for this call.
    let upd2 = unsafe { mirror.sync_scene(&view2, &resources, 0, 1.0, "ListTest") }.expect("renumber");
    assert_eq!((find(&upd2, &mirror, b).unwrap().position_in_set(), find(&upd2, &mirror, b).unwrap().size_of_set()), (Some(1), Some(3)));
    assert_eq!((find(&upd2, &mirror, c).unwrap().position_in_set(), find(&upd2, &mirror, c).unwrap().size_of_set()), (Some(2), Some(3)));
}

#[test]
fn windows_bridge_list_item_excludes_aria_hidden_visibility_hidden_and_respects_set_semantics() {
    use nativeview_tables::tables::{Visibility, Visual};

    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let (list, a, b, c, d) = {
        let mut tx = store.tx();
        let [list, a, b, c, d] = [(); 5].map(|_| tx.create());
        tx.set_children(NodeId::ROOT, &[list]);
        tx.set_children(list, &[a, b, c, d]);
        tx.edit::<Accessibility>(list).role(Some(AriaRole::List)).ordered(true);
        for (li, lbl) in [(a, "One"), (b, "Two"), (c, "Three"), (d, "Four")] {
            tx.edit::<Accessibility>(li).role(Some(AriaRole::ListItem)).label(lbl);
        }
        tx.edit::<Accessibility>(b).hidden(true);
        tx.edit::<Visual>(c).visibility(Visibility::Hidden);
        // Explicit override on `d` wins over computed position while `a` uses computed 1 of 2.
        tx.edit::<SetSemantics>(d).pos_in_set(7).set_size(12);
        tx.commit_into(&mut changes);
        (list, a, b, c, d)
    };

    let pub1 = PublishedScene::build(&store, &changes, 1, 1, vec![]);
    let mut mirror = WinA11yBridge::new();
    mirror.activate();
    let resources = MapResources(HashMap::new());
    let view1 = pub1.view(&store);
    // SAFETY: `view1` borrows live local slices for this call.
    let upd1 = unsafe { mirror.sync_scene(&view1, &resources, 0, 1.0, "WinList") }.expect("initial");
    fn find<'a>(u: &'a accesskit::TreeUpdate, m: &WinA11yBridge, nid: NodeId) -> Option<&'a accesskit::Node> {
        let ak = m.encode_store_node_id(nid);
        u.nodes.iter().find(|(id, _)| *id == ak).map(|(_, n)| n)
    }
    assert_eq!(find(&upd1, &mirror, list).unwrap().role(), Role::List);
    assert!(find(&upd1, &mirror, b).is_none(), "aria-hidden item omitted");
    assert!(find(&upd1, &mirror, c).is_none(), "visibility:hidden item omitted");
    let na = find(&upd1, &mirror, a).expect("a");
    let nd = find(&upd1, &mirror, d).expect("d");
    assert_eq!((na.position_in_set(), na.size_of_set()), (Some(0), Some(2)));
    assert_eq!((nd.position_in_set(), nd.size_of_set()), (Some(6), Some(12)));

    // Frame 2: incremental Visual::visibility(Visible) on `c` must not be dropped as
    // composite-only and must renumber `a` (0/3), insert `c` (1/3), and keep explicit `d` (6/12).
    changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(c).visibility(Visibility::Visible);
        tx.commit_into(&mut changes);
    }
    let pub2 = PublishedScene::build(&store, &changes, 2, 1, vec![]);
    let view2 = pub2.view(&store);
    // SAFETY: `view2` borrows live local slices for this call.
    let upd2 = unsafe { mirror.sync_scene(&view2, &resources, 0, 1.0, "WinList") }
        .expect("incremental Visual::visibility(Visible) must emit TreeUpdate");
    let na2 = find(&upd2, &mirror, a).expect("a updated");
    let nc2 = find(&upd2, &mirror, c).expect("c entered");
    assert_eq!((na2.position_in_set(), na2.size_of_set()), (Some(0), Some(3)));
    assert_eq!((nc2.position_in_set(), nc2.size_of_set()), (Some(1), Some(3)));

    // Frame 3: incremental Visual::visibility(Hidden) on `c` must re-hide `c` and restore `a` (0/2).
    changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(c).visibility(Visibility::Hidden);
        tx.commit_into(&mut changes);
    }
    let pub3 = PublishedScene::build(&store, &changes, 3, 1, vec![]);
    let view3 = pub3.view(&store);
    // SAFETY: `view3` borrows live local slices for this call.
    let upd3 = unsafe { mirror.sync_scene(&view3, &resources, 0, 1.0, "WinList") }
        .expect("incremental Visual::visibility(Hidden) must emit TreeUpdate");
    assert!(find(&upd3, &mirror, c).is_none(), "c re-hidden");
    let na3 = find(&upd3, &mirror, a).expect("a restored");
    assert_eq!((na3.position_in_set(), na3.size_of_set()), (Some(0), Some(2)));
}

#[test]
fn windows_bridge_projects_key_shortcuts_and_computed_accessible_names() {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let (vis_lbl, hid_lbl, mixed_btn, child_btn, rel_id) = {
        let mut tx = store.tx();
        let vis_lbl = tx.create();
        tx.edit::<DebugId>(vis_lbl).id("vis-lbl");
        tx.edit::<TextContent>(vis_lbl).text("Export");

        let hid_lbl = tx.create();
        tx.edit::<DebugId>(hid_lbl).id("hid-lbl");
        tx.edit::<Accessibility>(hid_lbl).hidden(true);
        tx.edit::<TextContent>(hid_lbl).text("report");

        let mixed_btn = tx.create();
        tx.edit::<Accessibility>(mixed_btn)
            .role(Some(AriaRole::Button))
            .label("Fallback label overridden by labelledby")
            .key_shortcuts("Control+Shift+E")
            .relations(Some(&AriaRelations {
                labelled_by: "vis-lbl hid-lbl".into(),
                ..AriaRelations::default()
            }));

        let child_btn = tx.create();
        tx.edit::<Accessibility>(child_btn)
            .role(Some(AriaRole::Button))
            .key_shortcuts("Control+S");
        let btn_txt = tx.create();
        tx.edit::<TextContent>(btn_txt).text("Save draft");
        let btn_icon = tx.create();
        tx.edit::<Accessibility>(btn_icon).hidden(true);
        tx.edit::<TextContent>(btn_icon).text("icon");
        tx.set_children(child_btn, &[btn_txt, btn_icon]);

        tx.set_children(NodeId::ROOT, &[vis_lbl, hid_lbl, mixed_btn, child_btn]);
        tx.commit_into(&mut changes);
        let rel_id = store
            .try_row::<Accessibility>(mixed_btn)
            .map_or(ResourceId::NONE, |a| a.relations());
        (vis_lbl, hid_lbl, mixed_btn, child_btn, rel_id)
    };
    let _ = (vis_lbl, hid_lbl);

    let resources = MapResources::from_store(&store, &[(rel_id, AriaRelations::KIND.0)]);
    let pub1 = PublishedScene::build(&store, &changes, 1, 1, vec![]);
    let view1 = pub1.view(&store);

    let mut mirror = WinA11yBridge::new();
    mirror.activate();
    // SAFETY: `view1` borrows live local slices for this call.
    let upd1 = unsafe { mirror.sync_scene(&view1, &resources, 0, 1.0, "AccNameTest") }
        .expect("initial tree update");

    let mixed_ak = mirror.encode_store_node_id(mixed_btn);
    let child_ak = mirror.encode_store_node_id(child_btn);
    let mixed_node = upd1.nodes.iter().find(|(id, _)| *id == mixed_ak).map(|(_, n)| n).unwrap();
    assert_eq!(mixed_node.keyboard_shortcut(), Some("Control+Shift+E"));
    assert_eq!(mixed_node.label(), Some("Export report"));

    let child_node = upd1.nodes.iter().find(|(id, _)| *id == child_ak).map(|(_, n)| n).unwrap();
    assert_eq!(child_node.keyboard_shortcut(), Some("Control+S"));
    assert_eq!(child_node.label(), Some("Save draft"));

    // Clearing key_shortcuts on frame 2 clears keyboard_shortcut() in incremental update.
    changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Accessibility>(child_btn).key_shortcuts("");
        tx.commit_into(&mut changes);
    }
    let pub2 = PublishedScene::build(&store, &changes, 2, 1, vec![]);
    let view2 = pub2.view(&store);
    // SAFETY: `view2` borrows live local slices for this call.
    let upd2 = unsafe { mirror.sync_scene(&view2, &resources, 0, 1.0, "AccNameTest") }
        .expect("incremental key_shortcuts clear");
    let child_node2 = upd2.nodes.iter().find(|(id, _)| *id == child_ak).map(|(_, n)| n).unwrap();
    assert_eq!(child_node2.keyboard_shortcut(), None);

    // Frame 3: incremental edit on visible target `vis-lbl` (without resizing) refreshes
    // `mixed_btn`'s baked `aria-labelledby` label (`"Export report"` -> `"Share report"`).
    changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<TextContent>(vis_lbl).text("Share");
        tx.commit_into(&mut changes);
    }
    let pub3 = PublishedScene::build(&store, &changes, 3, 1, vec![]);
    let view3 = pub3.view(&store);
    // SAFETY: `view3` borrows live local slices for this call.
    let upd3 = unsafe { mirror.sync_scene(&view3, &resources, 0, 1.0, "AccNameTest") }
        .expect("incremental visible aria-labelledby target update");
    let mixed_node3 = upd3.nodes.iter().find(|(id, _)| *id == mixed_ak).map(|(_, n)| n).unwrap();
    assert_eq!(mixed_node3.label(), Some("Share report"));
}
