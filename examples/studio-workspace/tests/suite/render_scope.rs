//! Fine-grained reactive update scope guards: under mount-once `nativeview-view`, an interaction
//! updates only the specific `NodeStore` leaves subscribed to what it changed (zero node churn on
//! typing / recycled-slot scroll, zero mutations on unrelated subtrees), and host events update the
//! mounted surface in place without rebuilding the root.

use crate::common;

use std::collections::HashSet;

use crate::common::{MultiBackendHarness, register_studio_tables};
use nativeview_abi::{
    EventBatchBuf, FrameId, NodeId, NvMapEntry, NvPropsRef, NvValue, ROOT_NODE_ID, SurfaceId,
    TimestampUs,
};
use nativeview_engine::NvApp;
use nativeview_store::{ChangeSet, NodeStore};
use nativeview_system_env::{ColorScheme, ThemeSnapshot};
use nativeview_tables::TestIdExt;

fn subtree_ids(store: &NodeStore, root: NodeId) -> HashSet<NodeId> {
    let mut ids = HashSet::new();
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if ids.insert(id) {
            stack.extend_from_slice(store.children(id));
        }
    }
    ids
}

fn touched_ids(changes: &ChangeSet) -> HashSet<NodeId> {
    let mut set: HashSet<NodeId> = changes.touched.iter().copied().collect();
    for t in changes.tables() {
        for (id, _) in t.iter() {
            set.insert(id);
        }
    }
    set
}

fn assert_subtrees_untouched(label: &str, store: &NodeStore, changes: &ChangeSet, test_ids: &[&str]) {
    let touched = touched_ids(changes);
    for &tid in test_ids {
        let Some(root) = store.find_by_test_id(tid) else {
            continue;
        };
        let overlap: Vec<NodeId> = subtree_ids(store, root)
            .into_iter()
            .filter(|id| touched.contains(id))
            .collect();
        assert!(
            overlap.is_empty(),
            "[{label}] unrelated subtree '{tid}' must not be mutated (touched: {overlap:?})"
        );
    }
}

#[test]
fn typing_creating_and_panel_toggles_mutate_only_their_leaves() {
    let mut h = MultiBackendHarness::new(960.0, 640.0);

    // 1. Typing into the board draft input creates/removes 0 nodes and leaves sidebar,
    //    sync card, collab bar, and existing task cards completely untouched.
    h.type_text("board-new-task-input", "Ship");
    {
        let store = h.surface.surface().store();
        let changes = h.surface.surface().last_changes();
        assert!(changes.created.is_empty(), "typing must create 0 nodes");
        assert!(changes.removed.is_empty(), "typing must remove 0 nodes");
        let input_id = store.find_by_test_id("board-new-task-input").expect("input");
        assert!(
            touched_ids(changes).contains(&input_id),
            "typing must mutate board-new-task-input"
        );
        assert_subtrees_untouched(
            "type board draft",
            store,
            changes,
            &[
                "desktop-sidebar",
                "collab-online-roster",
                "collab-live-bar",
                "studio-sync-telemetry",
                "task-open-1",
                "task-status-1",
            ],
        );
    }

    // 2. Creating a new task mounts the new card without touching existing cards or sync/collab bars.
    let existing_task_1 = h.find_by_test_id("task-open-1").expect("task-open-1");
    h.press("btn-new-task");
    {
        let store = h.surface.surface().store();
        let changes = h.surface.surface().last_changes();
        assert!(
            !changes.created.is_empty(),
            "creating a task must mount the new card"
        );
        assert_eq!(
            store.find_by_test_id("task-open-1"),
            Some(existing_task_1),
            "existing task card must keep its NodeId"
        );
        assert_subtrees_untouched(
            "create task",
            store,
            changes,
            &[
                "collab-online-roster",
                "collab-live-bar",
                "studio-sync-telemetry",
                "task-open-1",
                "task-status-1",
            ],
        );
    }

    // 3. Closing the docked panel removes `studio-panel` without touching board or collab bars.
    h.press("btn-toggle-studio");
    assert!(h.find_by_test_id("studio-panel").is_none());
    {
        let store = h.surface.surface().store();
        let changes = h.surface.surface().last_changes();
        assert!(
            !changes.removed.is_empty(),
            "closing studio panel must unmount its nodes"
        );
        assert_subtrees_untouched(
            "close studio panel",
            store,
            changes,
            &["board-list", "collab-online-roster", "collab-live-bar"],
        );
    }

    // 4. Typing into the channel composer creates/removes 0 nodes and leaves sidebar/collab untouched.
    h.press("nav-engineering");
    h.type_text("chat-composer-input", "Hello");
    {
        let store = h.surface.surface().store();
        let changes = h.surface.surface().last_changes();
        assert!(changes.created.is_empty());
        assert!(changes.removed.is_empty());
        assert_subtrees_untouched(
            "type channel draft",
            store,
            changes,
            &["desktop-sidebar", "collab-online-roster", "collab-live-bar"],
        );
    }

    // 5. Typing into inline doc block editor and new-block composer creates/removes 0 nodes.
    h.press("nav-docs");
    h.press("doc-block-edit-1");
    h.type_text("doc-block-input-1", "Edited");
    {
        let store = h.surface.surface().store();
        let changes = h.surface.surface().last_changes();
        assert!(changes.created.is_empty());
        assert!(changes.removed.is_empty());
        assert_subtrees_untouched(
            "type doc block edit",
            store,
            changes,
            &[
                "desktop-sidebar",
                "collab-online-roster",
                "collab-live-bar",
                "docs-composer",
            ],
        );
    }
    h.type_text("doc-new-block-input", "New");
    {
        let store = h.surface.surface().store();
        let changes = h.surface.surface().last_changes();
        assert!(changes.created.is_empty());
        assert!(changes.removed.is_empty());
        assert_subtrees_untouched(
            "type new doc block",
            store,
            changes,
            &[
                "desktop-sidebar",
                "collab-online-roster",
                "collab-live-bar",
                "doc-block-1",
            ],
        );
    }
}

#[test]
fn host_scroll_and_theme_events_update_the_mounted_surface_in_place() {
    register_studio_tables();
    let mut module = common::headless_module(SurfaceId::ROOT);
    let entries = [NvMapEntry::new("view", NvValue::from_str("stream"))];
    // SAFETY: `entries` outlives `props`.
    let props = unsafe { NvPropsRef::from_slice(&entries) };
    assert!(module.set_props(props));
    let _ = module.render(FrameId(1));
    let root = module
        .surface()
        .store()
        .find_by_test_id("workspace-root")
        .expect("workspace-root");
    let sidebar = module
        .surface()
        .store()
        .find_by_test_id("desktop-sidebar")
        .expect("desktop-sidebar");

    // 1. Host scroll updates the 100k recycled viewport in place (0 remounted panes, sidebar untouched).
    let mut scroll = EventBatchBuf::new();
    scroll.push_scroll(nativeview_abi::ScrollEventInput { surface: SurfaceId::ROOT, node: ROOT_NODE_ID, timestamp: TimestampUs(1_000), x: 0.0, y: 4_000.0, content_width: 960.0, content_height: 2_000_000.0 });
    assert!(module.dispatch_events(scroll.as_validated()));
    let _ = module.render(FrameId(2));
    assert_eq!(
        module.state_snapshot().current.stream.scroll_offset_y,
        4_000
    );
    {
        let store = module.surface().store();
        let changes = module.surface().last_changes();
        // Scrolling away from y=0 adds only the top-overscan slots inside `stream-viewport`.
        let viewport = store
            .find_by_test_id("stream-viewport")
            .expect("stream-viewport");
        let vp_nodes = subtree_ids(store, viewport);
        assert!(
            changes.created.iter().all(|id| vp_nodes.contains(id)),
            "host scroll may only add overscan slots inside stream-viewport"
        );
        assert_subtrees_untouched(
            "host scroll (initial overscan)",
            store,
            changes,
            &[
                "desktop-sidebar",
                "collab-online-roster",
                "collab-live-bar",
                "studio-sync-telemetry",
            ],
        );
    }

    // Steady-state scroll (both top & bottom overscan active) recycles every slot with 0 churn!
    let mut scroll2 = EventBatchBuf::new();
    scroll2.push_scroll(nativeview_abi::ScrollEventInput { surface: SurfaceId::ROOT, node: ROOT_NODE_ID, timestamp: TimestampUs(2_000), x: 0.0, y: 400_000.0, content_width: 960.0, content_height: 2_000_000.0 });
    assert!(module.dispatch_events(scroll2.as_validated()));
    let _ = module.render(FrameId(3));
    assert_eq!(
        module.state_snapshot().current.stream.scroll_offset_y,
        400_000
    );
    {
        let store = module.surface().store();
        let changes = module.surface().last_changes();
        assert!(
            changes.created.is_empty() && changes.removed.is_empty(),
            "steady-state recycled 100k stream scroll must create/remove 0 nodes (created={}, removed={})",
            changes.created.len(),
            changes.removed.len()
        );
        assert_subtrees_untouched(
            "host scroll (steady-state recycle)",
            store,
            changes,
            &[
                "desktop-sidebar",
                "collab-online-roster",
                "collab-live-bar",
                "studio-sync-telemetry",
            ],
        );
    }

    // 2. Host theme push updates the mounted surface in place without recreating root or sidebar.
    let os = module.state_snapshot().system_env.theme;
    let flipped = if os.color_scheme == Some(ColorScheme::Dark) {
        ColorScheme::Light
    } else {
        ColorScheme::Dark
    };
    let theme = ThemeSnapshot {
        color_scheme: Some(flipped),
        ..os
    };
    let raw_theme = theme.to_repr_c_bytes();
    assert!(module.dispatch_direct_event(
        nativeview_system_env::NV_MOD_SYSTEM_ENV_SERVICE_ID,
        nativeview_system_env::EVENT_THEME_CHANGED,
        nativeview_abi::NV_DIRECT_EVENT_FLAG_RETAINED,
        &raw_theme,
    ));
    let _ = module.render(FrameId(4));

    let store = module.surface().store();
    let changes = module.surface().last_changes();
    assert!(
        changes.created.is_empty() && changes.removed.is_empty(),
        "host theme change must update styles in place without remounting nodes"
    );
    assert!(
        touched_ids(changes).contains(&root),
        "host theme change must repaint workspace-root"
    );
    assert_eq!(
        store.find_by_test_id("workspace-root"),
        Some(root),
        "root node survives host events"
    );
    assert_eq!(
        store.find_by_test_id("desktop-sidebar"),
        Some(sidebar),
        "pane nodes survive host events"
    );
    assert_eq!(module.state_snapshot().color_scheme(), flipped);
}
