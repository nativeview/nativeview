//! Regression tests for queued Windows accessibility action epoch validation:
//! - Queued actions carry the originating `(scene_epoch, store_epoch)` across the C ABI.
//! - Paused actions whose scene is replaced (even with a reused `NodeId`) are dropped.
//! - Multi-item batches re-check epoch liveness before EACH item so a replacement triggered by
//!   item 1 drops item 2 from the stale epoch.
//! - Fresh actions stamped with the replacement epoch succeed (including initial `scene_epoch == 0`).

mod common;

use core::ffi::{c_char, c_void};
use std::sync::Mutex;

use accesskit::{Action, ActionRequest, TreeId};
use nativeview_accessibility::{encode_store_node_id, StoreEpoch};
use nativeview_accessibility_windows::ffi::{
    nv_a11y_win_activate, nv_a11y_win_create, nv_a11y_win_destroy,
    nv_a11y_win_is_action_epoch_live, nv_a11y_win_sync_scene, NvA11yWinHandle,
};
use nativeview_accessibility_windows::{is_action_epoch_live, NvA11yWinAction, NvA11yWinActionKind};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::{core_realization_order, Accessibility, AriaRole};

use common::PublishedScene;

#[derive(Debug, Clone, Copy)]
struct QueuedAction {
    node_id: u32,
    kind: u32,
    scene_epoch: u32,
    store_epoch: u32,
}

unsafe extern "C" fn push_queued_action(ctx: *mut c_void, act: *const NvA11yWinAction) {
    if ctx.is_null() || act.is_null() {
        return;
    }
    // SAFETY: `ctx` points to a live `Mutex<Vec<QueuedAction>>` for the duration of the test.
    let queue = unsafe { &*(ctx as *const Mutex<Vec<QueuedAction>>) };
    // SAFETY: `act` is a valid transient C-ABI action payload from `ActionBridge::dispatch`.
    let a = unsafe { &*act };
    queue.lock().unwrap().push(QueuedAction {
        node_id: a.node_id,
        kind: a.kind,
        scene_epoch: a.scene_epoch,
        store_epoch: a.store_epoch,
    });
}

fn build_two_button_scene(
    label_a: &str,
    label_b: &str,
) -> (NodeStore, ChangeSet, NodeId, NodeId) {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let (btn_a, btn_b) = {
        let mut tx = store.tx();
        let a = tx.create();
        let b = tx.create();
        tx.edit::<Accessibility>(a)
            .role(Some(AriaRole::Button))
            .label(label_a);
        tx.edit::<Accessibility>(b)
            .role(Some(AriaRole::Button))
            .label(label_b);
        tx.set_children(NodeId::ROOT, &[a, b]);
        tx.commit_into(&mut changes);
        (a, b)
    };
    (store, changes, btn_a, btn_b)
}

unsafe fn sync_handle(handle: *mut NvA11yWinHandle, store: &NodeStore, pub_scene: &PublishedScene) {
    let view = pub_scene.view(store);
    let title = b"EpochTest\0";
    // SAFETY: caller guarantees `handle` is live and `view` borrows `store` and `pub_scene`.
    let _ = unsafe {
        nv_a11y_win_sync_scene(
            handle,
            &view,
            None,
            core::ptr::null_mut(),
            None,
            core::ptr::null_mut(),
            0,
            1.0,
            title.as_ptr().cast::<c_char>(),
        )
    };
}

#[test]
fn paused_queued_action_is_dropped_after_scene_replacement_with_reused_node_id() {
    let queue: Mutex<Vec<QueuedAction>> = Mutex::new(Vec::new());
    // SAFETY: `queue` outlives `handle` until `nv_a11y_win_destroy`.
    let handle = unsafe {
        nv_a11y_win_create(
            core::ptr::null_mut(),
            1,
            Some(push_queued_action),
            (&queue as *const Mutex<Vec<QueuedAction>>).cast_mut().cast(),
        )
    };
    assert!(!handle.is_null());

    // Unsynced handle rejects actions and reports no live epoch.
    // SAFETY: `handle` is live.
    let h_ref = unsafe { &*handle };
    assert_eq!(h_ref.current_scene_epoch(), None);
    // SAFETY: `handle` is null or the live scene handle of this test.
    assert_eq!(unsafe { nv_a11y_win_is_action_epoch_live(handle, 0, 1) }, 0);
    assert_eq!(
        // SAFETY: `handle` is null or the live scene handle of this test.
        unsafe { nv_a11y_win_is_action_epoch_live(core::ptr::null(), 1, 1) },
        0
    );

    // Scene 1 at initial `scene_epoch == 0` (matching freshly initialized `SurfaceRuntime`).
    let (store1, changes1, btn_a1, _) = build_two_button_scene("Safe A", "Safe B");
    let pub1 = PublishedScene::build(&store1, &changes1, 1, 0, vec![]);
    // SAFETY: `handle`, `store1`, and `pub1` are live.
    unsafe {
        nv_a11y_win_activate(handle);
        sync_handle(handle, &store1, &pub1);
    }
    assert_eq!(h_ref.current_scene_epoch(), Some(0));
    let store_epoch_1 = h_ref.current_epoch();
    assert_eq!(store_epoch_1, StoreEpoch::INITIAL);

    // Enqueue a Click on button A while scene 1 is live, but pause before UI-thread drain.
    let ak_a1 = encode_store_node_id(store_epoch_1, btn_a1);
    h_ref.dispatch_test_action(&ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: ak_a1,
        data: None,
    });
    let paused = {
        let mut q = queue.lock().unwrap();
        assert_eq!(q.len(), 1);
        q.remove(0)
    };
    assert_eq!(paused.node_id, btn_a1.raw());
    assert_eq!(paused.kind, NvA11yWinActionKind::Click as u32);
    assert_eq!(paused.scene_epoch, 0);
    assert_eq!(paused.store_epoch, store_epoch_1.raw());
    assert_eq!(
        // SAFETY: `handle` is null or the live scene handle of this test.
        unsafe { nv_a11y_win_is_action_epoch_live(handle, paused.scene_epoch, paused.store_epoch) },
        1
    );

    // Replace the scene (`scene_epoch = 1`) with a brand new store that reuses the exact same
    // raw `NodeId` for a different button ("Delete Everything").
    let (store2, changes2, btn_a2, _) = build_two_button_scene("Delete Everything", "Cancel");
    assert_eq!(
        btn_a1.raw(),
        btn_a2.raw(),
        "replacement store must reuse the exact same raw NodeId"
    );
    let pub2 = PublishedScene::build(&store2, &changes2, 1, 1, vec![]);
    // SAFETY: `handle`, `store2`, and `pub2` are live.
    unsafe { sync_handle(handle, &store2, &pub2) };
    assert_eq!(h_ref.current_scene_epoch(), Some(1));
    let store_epoch_2 = h_ref.current_epoch();
    assert_ne!(store_epoch_2, store_epoch_1);

    // The paused action from scene 1 must be rejected at execution time.
    assert_eq!(
        // SAFETY: `handle` is null or the live scene handle of this test.
        unsafe { nv_a11y_win_is_action_epoch_live(handle, paused.scene_epoch, paused.store_epoch) },
        0,
        "paused action from replaced scene epoch must be dropped"
    );
    // Mismatched pairs and zero store_epoch must also be rejected.
    assert_eq!(
        // SAFETY: `handle` is null or the live scene handle of this test.
        unsafe { nv_a11y_win_is_action_epoch_live(handle, 1, store_epoch_1.raw()) },
        0
    );
    assert_eq!(
        // SAFETY: `handle` is null or the live scene handle of this test.
        unsafe { nv_a11y_win_is_action_epoch_live(handle, 0, store_epoch_2.raw()) },
        0
    );
    // SAFETY: `handle` is null or the live scene handle of this test.
    assert_eq!(unsafe { nv_a11y_win_is_action_epoch_live(handle, 1, 0) }, 0);
    assert!(!is_action_epoch_live(1, 0, 1, store_epoch_2.raw()));

    // A fresh action encoded for scene 2 succeeds.
    let ak_a2 = encode_store_node_id(store_epoch_2, btn_a2);
    h_ref.dispatch_test_action(&ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: ak_a2,
        data: None,
    });
    let fresh = {
        let mut q = queue.lock().unwrap();
        assert_eq!(q.len(), 1);
        q.remove(0)
    };
    assert_eq!(fresh.scene_epoch, 1);
    assert_eq!(fresh.store_epoch, store_epoch_2.raw());
    assert_eq!(
        // SAFETY: `handle` is null or the live scene handle of this test.
        unsafe { nv_a11y_win_is_action_epoch_live(handle, fresh.scene_epoch, fresh.store_epoch) },
        1
    );

    // SAFETY: `handle` is destroyed once before `queue` drops.
    unsafe { nv_a11y_win_destroy(handle) };
}

#[test]
fn multi_item_batch_rechecks_epoch_between_items_after_scene_replacement() {
    let queue: Mutex<Vec<QueuedAction>> = Mutex::new(Vec::new());
    // SAFETY: `queue` outlives `handle`.
    let handle = unsafe {
        nv_a11y_win_create(
            core::ptr::null_mut(),
            1,
            Some(push_queued_action),
            (&queue as *const Mutex<Vec<QueuedAction>>).cast_mut().cast(),
        )
    };
    assert!(!handle.is_null());
    // SAFETY: `handle` is live.
    let h_ref = unsafe { &*handle };

    let (store1, changes1, nav_btn, safe_b) = build_two_button_scene("Navigate", "Safe B");
    let pub1 = PublishedScene::build(&store1, &changes1, 1, 10, vec![]);
    // SAFETY: `handle`, `store1`, and `pub1` are live.
    unsafe {
        nv_a11y_win_activate(handle);
        sync_handle(handle, &store1, &pub1);
    }
    let epoch1 = h_ref.current_epoch();

    // Queue two actions from scene 1 into the same UI-thread drain batch.
    h_ref.dispatch_test_action(&ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: encode_store_node_id(epoch1, nav_btn),
        data: None,
    });
    h_ref.dispatch_test_action(&ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: encode_store_node_id(epoch1, safe_b),
        data: None,
    });
    let batch: Vec<QueuedAction> = core::mem::take(&mut *queue.lock().unwrap());
    assert_eq!(batch.len(), 2);

    // Replacement scene 2 reuses the exact same `NodeId` as `safe_b` for a destructive action.
    let (store2, changes2, _, delete_btn) = build_two_button_scene("Back", "Delete Account");
    assert_eq!(safe_b.raw(), delete_btn.raw());
    let pub2 = PublishedScene::build(&store2, &changes2, 1, 11, vec![]);

    // Drain the batch item-by-item, checking `nv_a11y_win_is_action_epoch_live` before EACH item.
    let mut executed = Vec::new();
    for item in &batch {
        // SAFETY: `handle` is live.
        let live = unsafe {
            nv_a11y_win_is_action_epoch_live(handle, item.scene_epoch, item.store_epoch)
        };
        if live == 0 {
            continue;
        }
        executed.push((item.node_id, item.scene_epoch));
        if item.node_id == nav_btn.raw() {
            // Item 1 triggers a scene replacement mid-batch!
            // SAFETY: `handle`, `store2`, and `pub2` are live.
            unsafe { sync_handle(handle, &store2, &pub2) };
        }
    }

    assert_eq!(
        executed,
        vec![(nav_btn.raw(), 10)],
        "item 1 must execute and item 2 from stale epoch 10 must be dropped after scene replacement"
    );

    // Fresh action targeting `delete_btn` under scene 2 (`scene_epoch = 11`) executes normally.
    let epoch2 = h_ref.current_epoch();
    assert_ne!(epoch2, epoch1);
    h_ref.dispatch_test_action(&ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: encode_store_node_id(epoch2, delete_btn),
        data: None,
    });
    let fresh_batch: Vec<QueuedAction> = core::mem::take(&mut *queue.lock().unwrap());
    assert_eq!(fresh_batch.len(), 1);
    assert_eq!(fresh_batch[0].scene_epoch, 11);
    assert_eq!(fresh_batch[0].store_epoch, epoch2.raw());
    assert_eq!(
        // SAFETY: `handle` is null or the live scene handle of this test.
        unsafe {
            nv_a11y_win_is_action_epoch_live(
                handle,
                fresh_batch[0].scene_epoch,
                fresh_batch[0].store_epoch,
            )
        },
        1
    );

    // SAFETY: `handle` is destroyed once before `queue` drops.
    unsafe { nv_a11y_win_destroy(handle) };
}
