//! Extended outbox drain correctness, non-optimistic RPCs, >256-op `applied_floor_hlc`
//! eviction protection, poison-pill draining, envelope hardening, and macro hygiene tests.

use std::fs;

use nativeview_abi::NvModStatus;
use nativeview_codec::NvEncode;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_widgets::{
    decode_op_envelope, encode_op_envelope, register_widget_tables,
    validate_live_activity_state_bytes, widget_action, widget_rpc, HttpActionCompletion,
    HttpCompletionErrorKind, OpId, OutboxError, OutboxOpEnvelope, OutboxOpKind, RpcWidgetIntent,
    WidgetAction, WidgetActionBinding, WidgetActionCodec, WidgetActionRequest, WidgetActionResult,
    WidgetActionRouter, WidgetOutboxStore, WidgetStateSnapshot, MAX_APPLIED_OP_IDS,
    MAX_LIVE_ACTIVITY_STATE_BYTES, MAX_OP_BYTES, MAX_PENDING_OPS, WIDGET_ACTION_OPENS_APP,
};

use super::{temp_container, CompleteTask, CompleteTaskArgs, TodoDomain, TodoOp};

#[widget_rpc(procedure = CompleteTask, reload = "todos")]
fn complete_task_no_optimistic(id: u64) -> RpcWidgetIntent<CompleteTask, TodoOp> {
    RpcWidgetIntent::new(CompleteTaskArgs { id, done: true })
}

#[widget_action(
    name = "todos.v1.open_detail",
    reload = "todos",
    opens_app = true,
    route = "/todos/detail"
)]
fn open_todo_detail(id: u64) -> TodoOp {
    TodoOp::Increment { delta: id }
}

#[doc = include_str!("../../README.md")]
#[allow(clippy::too_many_arguments, clippy::toplevel_ref_arg)]
#[deprecated(note = "testing attribute preservation")]
#[cfg(not(target_arch = "wasm32"))]
#[widget_action(name = "todos.v1.hygiene", reload = "todos")]
fn hygiene_action(
    mut invoke: u64,
    toggle_value: u32,
    ref __r: String,
    __w: u8,
    #[toggle_value] on: bool,
) -> TodoOp {
    invoke = invoke.saturating_add(u64::from(toggle_value) + u64::from(__w));
    if on {
        TodoOp::Rename {
            id: invoke,
            title: __r.clone(),
        }
    } else {
        TodoOp::Increment { delta: invoke }
    }
}

#[test]
fn crash_replay_at_every_drain_step_and_concurrent_fold_zero_double_apply() {
    let dir = temp_container("crash_replay");
    let store = WidgetOutboxStore::new(&dir);

    let append_inc = |delta: u64, wall: u64| {
        let op_bytes = TodoOp::Increment { delta }.encode_to_vec().unwrap();
        store
            .append_op(OutboxOpKind::Apply { op_bytes }, wall)
            .unwrap()
    };

    append_inc(10, 1_000);
    append_inc(20, 2_000);
    append_inc(30, 3_000);

    fs::write(store.outbox_dir().join(".stray.tmp"), b"partial").unwrap();
    fs::write(
        store
            .outbox_dir()
            .join("99999999999999999999-0000000000-00000001.nv-op"),
        b"bad",
    )
    .unwrap();

    // Crash after Step 1+2.
    let mut canonical = WidgetStateSnapshot::<TodoDomain>::default();
    let (_p1, _f1) = store.prepare_drain(&canonical, 4_000).unwrap();
    assert_eq!(store.fold_state::<TodoDomain>(4_000).unwrap().domain.total_edits, 60);

    // Crash after Step 3 (published, BEFORE unlinking any file).
    let (prepared, drained_files) = store.prepare_drain(&canonical, 4_000).unwrap();
    store.publish_snapshot(&prepared).unwrap();
    assert_eq!(
        store.fold_state::<TodoDomain>(4_500).unwrap().domain.total_edits,
        60
    );

    // Concurrent new op arrives before unlink.
    append_inc(5, 5_000);
    assert_eq!(
        store.fold_state::<TodoDomain>(5_100).unwrap().domain.total_edits,
        65
    );

    // Crash mid-unlink.
    store.unlink_drained_files(&drained_files[..1]).unwrap();
    assert_eq!(
        store.fold_state::<TodoDomain>(5_200).unwrap().domain.total_edits,
        65
    );

    canonical = store.read_snapshot::<TodoDomain>().unwrap().unwrap();
    let drained_count = store.drain_into_snapshot(&mut canonical, 6_000).unwrap();
    assert!(drained_count >= 2);
    assert_eq!(canonical.domain.total_edits, 65);

    // Empty outbox short-circuit: zero version bump and zero rewrite.
    let ver_before = canonical.snapshot_version;
    let drained_empty = store.drain_into_snapshot(&mut canonical, 7_000).unwrap();
    assert_eq!(drained_empty, 0);
    assert_eq!(canonical.snapshot_version, ver_before);

    let final_fold = store.fold_state::<TodoDomain>(7_100).unwrap();
    assert_eq!(final_fold.domain.total_edits, 65);
    assert_eq!(final_fold.folded_op_count, 0);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn non_optimistic_rpc_70_consecutive_calls_and_orphaned_controls_never_leak_or_deadlock() {
    let dir = temp_container("non_opt_rpc_70");
    let router = WidgetActionRouter::builder()
        .rpc(complete_task_no_optimistic::descriptor())
        .build()
        .expect("router");
    let store = WidgetOutboxStore::new(&dir);
    let mut canonical = WidgetStateSnapshot::<TodoDomain>::default();

    // 70 consecutive non-optimistic RPCs (> MAX_PENDING_OPS = 64) must NEVER hit QueueFull.
    for i in 0..70u64 {
        let call = complete_task_no_optimistic(i);
        let req = WidgetActionRequest {
            action_id: call.spec().action_id,
            schema_hash: call.spec().schema_hash,
            payload: call.payload_bytes().to_vec(),
            toggle_value: None,
            now_ns: 1_000 + i * 10,
        };
        let WidgetActionResult::PerformHttp { op_id, .. } =
            router.dispatch(&dir, &req).expect("dispatch non-opt rpc")
        else {
            panic!("expected PerformHttp");
        };
        router
            .complete_http_action(
                &dir,
                &HttpActionCompletion {
                    op_id,
                    reload_kind: "todos".to_owned(),
                    http_status: 200,
                    err_kind: HttpCompletionErrorKind::None,
                    body: Vec::new(),
                },
                1_005 + i * 10,
            )
            .expect("complete non-opt rpc");
    }
    assert_eq!(store.scan_outbox().unwrap().len(), 0);
    assert_eq!(store.drain_into_snapshot(&mut canonical, 10_000).unwrap(), 0);

    // Direct orphaned CommitPending/RollbackOp files (e.g. target already evicted) also drain cleanly.
    for i in 0..70u64 {
        let target_op_id = OpId {
            hlc_ns: i + 1,
            logical_seq: 0,
            writer_nonce: 99,
        };
        let kind = if i % 2 == 0 {
            OutboxOpKind::CommitPending { target_op_id }
        } else {
            OutboxOpKind::RollbackOp { target_op_id }
        };
        store.append_op(kind, 20_000 + i).unwrap();
    }
    assert_eq!(store.scan_outbox().unwrap().len(), 70);
    let drained = store.drain_into_snapshot(&mut canonical, 30_000).unwrap();
    assert_eq!(drained, 70);
    assert_eq!(store.scan_outbox().unwrap().len(), 0);

    // Subsequent normal op succeeds cleanly (zero QueueFull deadlock).
    let op_bytes = TodoOp::Increment { delta: 1 }.encode_to_vec().unwrap();
    store
        .append_op(OutboxOpKind::Apply { op_bytes }, 31_000)
        .expect("normal op after orphan drain");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn replay_after_256_evictions_blocked_by_applied_floor_hlc() {
    let dir = temp_container("floor_eviction");
    let store = WidgetOutboxStore::new(&dir);
    let mut canonical = WidgetStateSnapshot::<TodoDomain>::default();
    let mut first_op_id = None;

    // Drain 272 ops in batches of 32 so `applied_op_ids` evicts the oldest 16 ops.
    for batch in 0..9u64 {
        for j in 0..32u64 {
            let wall = 10_000 + batch * 1_000 + j;
            let op_bytes = TodoOp::Increment { delta: 1 }.encode_to_vec().unwrap();
            let id = store
                .append_op(OutboxOpKind::Apply { op_bytes }, wall)
                .unwrap();
            if first_op_id.is_none() {
                first_op_id = Some(id);
            }
        }
        store
            .drain_into_snapshot(&mut canonical, 100_000 + batch * 1_000)
            .unwrap();
    }

    let first_id = first_op_id.unwrap();
    assert_eq!(canonical.domain.total_edits, 288);
    assert_eq!(canonical.applied_op_ids.len(), MAX_APPLIED_OP_IDS);
    assert!(canonical.applied_floor_hlc.is_some_and(|f| first_id <= f));
    assert!(!canonical.applied_op_ids.contains(&first_id));
    assert!(canonical.is_applied(first_id));

    // Re-materialize the evicted `first_id` file on disk (simulating crash/restore replay).
    let replay_env = OutboxOpEnvelope {
        id: first_id,
        kind: OutboxOpKind::Apply {
            op_bytes: TodoOp::Increment { delta: 100 }.encode_to_vec().unwrap(),
        },
    };
    let framed = encode_op_envelope(&replay_env.encode_to_vec().unwrap()).unwrap();
    fs::write(store.outbox_dir().join(first_id.filename()), framed).unwrap();

    // `fold_state` MUST NOT double-apply it.
    let folded = store.fold_state::<TodoDomain>(200_000).unwrap();
    assert_eq!(folded.domain.total_edits, 288);

    // `drain_into_snapshot` MUST NOT double-apply or bump `snapshot_version`, and MUST unlink it.
    let ver_before = canonical.snapshot_version;
    let drained = store.drain_into_snapshot(&mut canonical, 200_000).unwrap();
    assert_eq!(drained, 1);
    assert_eq!(canonical.domain.total_edits, 288);
    assert_eq!(canonical.snapshot_version, ver_before);
    assert_eq!(store.scan_outbox().unwrap().len(), 0);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn pending_commit_rollback_expired_and_poison_pill_in_drain_into_snapshot() {
    let dir = temp_container("pending_and_poison");
    let store = WidgetOutboxStore::new(&dir);
    let mut canonical = WidgetStateSnapshot::<TodoDomain>::default();

    // 1. Committed PendingApply (+ CommitPending).
    let committed_id = store
        .append_op(
            OutboxOpKind::PendingApply {
                expires_at_ns: 10_000,
                op_bytes: TodoOp::Increment { delta: 7 }.encode_to_vec().unwrap(),
            },
            1_000,
        )
        .unwrap();
    store
        .append_op(
            OutboxOpKind::CommitPending {
                target_op_id: committed_id,
            },
            1_500,
        )
        .unwrap();

    // 2. Rolled-back PendingApply (+ RollbackOp).
    let rb_id = store
        .append_op(
            OutboxOpKind::PendingApply {
                expires_at_ns: 10_000,
                op_bytes: TodoOp::Increment { delta: 50 }.encode_to_vec().unwrap(),
            },
            2_000,
        )
        .unwrap();
    store
        .append_op(OutboxOpKind::RollbackOp { target_op_id: rb_id }, 2_500)
        .unwrap();

    // 3. Expired PendingApply (TTL 3_000 < now 5_000).
    let _expired_id = store
        .append_op(
            OutboxOpKind::PendingApply {
                expires_at_ns: 3_000,
                op_bytes: TodoOp::Increment { delta: 99 }.encode_to_vec().unwrap(),
            },
            2_600,
        )
        .unwrap();

    // 4. Still-active unsettled PendingApply (TTL 20_000 > now 5_000) -> persisted in pending_suffix!
    let active_id = store
        .append_op(
            OutboxOpKind::PendingApply {
                expires_at_ns: 20_000,
                op_bytes: TodoOp::Increment { delta: 3 }.encode_to_vec().unwrap(),
            },
            2_700,
        )
        .unwrap();

    // 5. Poison-pill undecodable Apply op -> must be skipped & drained without wedging!
    store
        .append_op(
            OutboxOpKind::Apply {
                op_bytes: vec![0xDE, 0xAD, 0xFF, 0xFF, 0xFF],
            },
            2_800,
        )
        .unwrap();

    // Simulate crash after `publish_snapshot` and before `unlink_drained_files` on rolled-back/expired:
    let (prepared, _files) = store.prepare_drain(&canonical, 5_000).unwrap();
    assert_eq!(prepared.domain.total_edits, 7);
    assert_eq!(prepared.pending_suffix.len(), 1);
    assert_eq!(prepared.pending_suffix[0].id, active_id);
    let ver_after_first_prepare = prepared.snapshot_version;
    store.publish_snapshot(&prepared).unwrap();

    // Re-running `prepare_drain` before unlink MUST NOT bump `snapshot_version` again!
    let (replayed, replayed_files) = store.prepare_drain(&prepared, 5_000).unwrap();
    assert_eq!(replayed.snapshot_version, ver_after_first_prepare);
    assert_eq!(replayed_files.len(), 7);

    // Finish draining cleanly.
    canonical = store.read_snapshot::<TodoDomain>().unwrap().unwrap();
    let drained = store.drain_into_snapshot(&mut canonical, 5_000).unwrap();
    assert_eq!(drained, 7);
    assert_eq!(canonical.domain.total_edits, 7);
    assert_eq!(canonical.snapshot_version, ver_after_first_prepare);
    assert_eq!(canonical.pending_suffix.len(), 1);
    assert!(store.has_pending_op(active_id).unwrap());
    // Outbox is empty while active unsettled `PendingApply` remains replayable via `pending_suffix`.
    assert_eq!(store.scan_outbox().unwrap().len(), 0);
    assert_eq!(store.fold_state::<TodoDomain>(5_000).unwrap().domain.total_edits, 10);
    // Draining again while still unsettled short-circuits (0 drained, 0 version bump).
    assert_eq!(store.drain_into_snapshot(&mut canonical, 5_500).unwrap(), 0);
    assert_eq!(canonical.snapshot_version, ver_after_first_prepare);
    // Once TTL expires, drain clears `pending_suffix` even with an empty outbox.
    assert_eq!(store.drain_into_snapshot(&mut canonical, 25_000).unwrap(), 0);
    assert!(canonical.pending_suffix.is_empty());
    assert!(!store.has_pending_op(active_id).unwrap());
    assert_eq!(store.fold_state::<TodoDomain>(25_000).unwrap().domain.total_edits, 7);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn limits_envelopes_opens_app_write_to_and_macro_hygiene() {
    let dir = temp_container("limits_hygiene");
    let store = WidgetOutboxStore::new(&dir);

    for i in 0..MAX_PENDING_OPS {
        let op_bytes = TodoOp::Increment { delta: 1 }.encode_to_vec().unwrap();
        store
            .append_op(OutboxOpKind::Apply { op_bytes }, 1_000 + i as u64)
            .expect("within MAX_PENDING_OPS");
    }
    let overflow_bytes = TodoOp::Increment { delta: 1 }.encode_to_vec().unwrap();
    assert!(matches!(
        store.append_op(OutboxOpKind::Apply { op_bytes: overflow_bytes }, 99_999),
        Err(OutboxError::QueueFull { .. })
    ));
    store
        .append_op(
            OutboxOpKind::RollbackOp {
                target_op_id: OpId::ZERO,
            },
            100_000,
        )
        .expect("control rollback allowed at queue cap");

    // `MAX_OP_BYTES` (> 4096 B) rejection + checksum tamper + non-zero `reserved` bytes rejection.
    assert!(matches!(
        encode_op_envelope(&vec![0u8; MAX_OP_BYTES + 1]),
        Err(OutboxError::PayloadTooLarge { .. })
    ));
    let mut env = encode_op_envelope(b"hello widget").unwrap();
    assert_eq!(decode_op_envelope(&env).unwrap(), b"hello widget");
    let mut bad_reserved = env.clone();
    bad_reserved[12] = 1;
    assert!(matches!(
        decode_op_envelope(&bad_reserved),
        Err(OutboxError::Corrupt(_))
    ));
    let last = env.len() - 1;
    env[last] ^= 0x01;
    assert!(decode_op_envelope(&env).is_err());

    // Live Activity 2,400 B cap.
    assert_eq!(
        validate_live_activity_state_bytes(&vec![0u8; MAX_LIVE_ACTIVITY_STATE_BYTES]),
        Ok(())
    );
    assert_eq!(
        validate_live_activity_state_bytes(&vec![0u8; MAX_LIVE_ACTIVITY_STATE_BYTES + 1]),
        Err(NvModStatus::InvalidArg)
    );

    // `opens_app = true` + `route` + `WidgetActionBinding::write_to`.
    let open_call = open_todo_detail(42);
    assert_ne!(open_call.spec().flags & WIDGET_ACTION_OPENS_APP, 0);
    assert_eq!(open_call.spec().route, "/todos/detail");
    assert_eq!(open_call.spec().codec, WidgetActionCodec::NvCodec);

    register_widget_tables();
    let mut node_store = NodeStore::new();
    let mut tx = node_store.tx();
    let n = tx.create();
    tx.set_children(NodeId::ROOT, &[n]);
    assert!(open_call.write_to(&mut tx, n));
    tx.commit_into(&mut ChangeSet::default());
    let row = node_store.try_row::<WidgetAction>(n).expect("action row");
    assert_eq!(row.action_id(), open_todo_detail::ACTION_ID);
    assert_eq!(row.codec(), WidgetActionCodec::NvCodec);
    assert_eq!(row.route(), "/todos/detail");

    let open_dir = temp_container("opens_app_router");
    let router = WidgetActionRouter::builder()
        .action::<TodoDomain>(open_todo_detail::descriptor())
        .build()
        .unwrap();
    let open_res = router
        .dispatch(
            &open_dir,
            &WidgetActionRequest {
                action_id: open_call.spec().action_id,
                schema_hash: open_call.spec().schema_hash,
                payload: open_call.payload_bytes().to_vec(),
                toggle_value: None,
                now_ns: 1_000,
            },
        )
        .unwrap();
    assert_eq!(
        open_res,
        WidgetActionResult::OpenApp {
            route: "/todos/detail".to_owned(),
        }
    );

    // Macro hygiene: `mut invoke`, `toggle_value`, `ref __r`, `__w`, `#[toggle_value]`, attributes.
    #[allow(deprecated)]
    let hyg = hygiene_action(10, 5, "ok".to_owned(), 2);
    assert_eq!(
        hyg.invoke(true).unwrap(),
        TodoOp::Rename {
            id: 17,
            title: "ok".to_owned(),
        }
    );
    assert_eq!(hyg.invoke(false).unwrap(), TodoOp::Increment { delta: 17 });

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&open_dir);
}
