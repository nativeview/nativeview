//! `widgets-action-and-outbox-safety` integration tests:
//! - `#[widget_action]` & `#[widget_rpc]` schema hash sensitivity, hygiene & `#[toggle_value]`
//! - Canonical length-prefixed `WidgetActionPayload` validation (rejecting non-zero padding)
//! - Clock-jump-proof HLC `OpId` monotonicity & overflow guard
//! - Crash-replay at every step of 4-step drain/publish/unlink + `applied_floor_hlc` eviction guard
//! - Non-optimistic RPCs, pending TTL expiry, `RollbackOp`, `CommitPending`, and poison-pill drain
//! - Live Activity `MAX_LIVE_ACTIVITY_STATE_BYTES = 2400` cap

mod compaction_invariants;
mod drain_and_hygiene;

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use minicbor::{Decode, Encode};
use nativeview_codec::{NvCodec, NvEncode};
use nativeview_rpc::{Action, CborCodec, DomainStatus, Procedure, RpcCodec};
use nativeview_store::{ChangeSet, FlatResource, NodeId, NodeStore};
use nativeview_widgets::{
    register_widget_tables, widget_action, widget_rpc, DispatchError, HttpActionCompletion,
    HttpCompletionErrorKind, OpId, OutboxOpKind, RpcWidgetIntent, WidgetActionBinding,
    WidgetActionCodec, WidgetActionPayload, WidgetActionRequest, WidgetActionResult,
    WidgetActionRow, WidgetActionRouter, WidgetDomain, WidgetOutboxStore,
    MAX_ACTION_PAYLOAD_BYTES,
};

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

pub(crate) fn temp_container(label: &str) -> PathBuf {
    let n = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let dir = std::env::temp_dir().join(format!("nv_widgets_test_{label}_{pid}_{n}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp container");
    dir
}

#[derive(Debug, Clone, PartialEq, Eq, Default, NvCodec)]
pub(crate) struct TodoDomain {
    pub(crate) done_mask: u64,
    pub(crate) total_edits: u64,
    pub(crate) last_note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, NvCodec)]
pub(crate) enum TodoOp {
    SetDone { id: u64, done: bool },
    Rename { id: u64, title: String },
    Increment { delta: u64 },
}

impl WidgetDomain for TodoDomain {
    type Op = TodoOp;

    fn apply(&mut self, op: &Self::Op) {
        match op {
            TodoOp::SetDone { id, done } => {
                if *id < 64 {
                    if *done {
                        self.done_mask |= 1u64 << *id;
                    } else {
                        self.done_mask &= !(1u64 << *id);
                    }
                }
                self.total_edits += 1;
            }
            TodoOp::Rename { id, title } => {
                self.last_note = format!("{id}:{title}");
                self.total_edits += 1;
            }
            TodoOp::Increment { delta } => {
                self.total_edits += *delta;
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub(crate) struct CompleteTaskArgs {
    #[n(0)]
    pub(crate) id: u64,
    #[n(1)]
    pub(crate) done: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub(crate) struct CompleteTaskErr;

impl DomainStatus for CompleteTaskErr {}

pub(crate) struct CompleteTask;

impl Procedure for CompleteTask {
    const NAME: &'static str = "todos.v1.Todos/Complete";
    type Effect = Action;
    type Args = CompleteTaskArgs;
    type Output = ();
    type Error = CompleteTaskErr;
}

#[widget_action(name = "todos.v1.set_done", reload = "todos")]
fn set_todo_done(todo_id: u64, #[toggle_value] done: bool) -> TodoOp {
    TodoOp::SetDone { id: todo_id, done }
}

#[widget_action(name = "todos.v1.set_done_mid", reload = "todos")]
fn set_todo_done_mid(#[toggle_value] done: bool, todo_id: u64) -> TodoOp {
    TodoOp::SetDone { id: todo_id, done }
}

#[widget_action(name = "todos.v1.rename_a", reload = "todos")]
fn rename_order_a(id: u64, title: String) -> TodoOp {
    TodoOp::Rename { id, title }
}

#[widget_action(name = "todos.v1.rename_a", reload = "todos")]
fn rename_order_swapped(title: String, id: u64) -> TodoOp {
    TodoOp::Rename { id, title }
}

#[widget_action(name = "todos.v1.rename_a", reload = "todos")]
fn rename_type_changed(id: u32, title: String) -> TodoOp {
    TodoOp::Rename {
        id: u64::from(id),
        title,
    }
}

#[widget_rpc(procedure = CompleteTask, reload = "todos")]
pub(crate) fn complete_task(
    id: u64,
    #[toggle_value] done: bool,
) -> RpcWidgetIntent<CompleteTask, TodoOp> {
    RpcWidgetIntent::new(CompleteTaskArgs { id, done })
        .optimistic(TodoOp::SetDone { id, done })
}

#[test]
fn macro_schema_hash_flips_on_arg_type_or_order_and_toggle_splices() {
    assert_eq!(rename_order_a::ACTION_ID, rename_order_swapped::ACTION_ID);
    assert_eq!(rename_order_a::ACTION_ID, rename_type_changed::ACTION_ID);
    assert_ne!(
        rename_order_a::SCHEMA_HASH,
        rename_order_swapped::SCHEMA_HASH
    );
    assert_ne!(
        rename_order_a::SCHEMA_HASH,
        rename_type_changed::SCHEMA_HASH
    );
    assert_ne!(
        rename_order_swapped::SCHEMA_HASH,
        rename_type_changed::SCHEMA_HASH
    );
    assert_eq!(complete_task::SPEC.codec, WidgetActionCodec::NvCodec);

    let call_last = set_todo_done(7);
    assert_eq!(
        call_last.invoke(true).expect("invoke true"),
        TodoOp::SetDone { id: 7, done: true }
    );
    assert_eq!(
        call_last.invoke(false).expect("invoke false"),
        TodoOp::SetDone { id: 7, done: false }
    );

    let call_first = set_todo_done_mid(9);
    assert_eq!(
        call_first.invoke(true).expect("invoke true"),
        TodoOp::SetDone { id: 9, done: true }
    );

    let err = set_todo_done::decode_and_invoke(call_last.payload_bytes(), None)
        .expect_err("missing toggle value must error");
    assert_eq!(err, DispatchError::MissingToggleValue);
}

#[test]
fn router_checks_schema_hash_before_decode_and_rejects_duplicates() {
    let dir = temp_container("router_schema");
    let router = WidgetActionRouter::builder()
        .action::<TodoDomain>(set_todo_done::descriptor())
        .action::<TodoDomain>(rename_order_a::descriptor())
        .build()
        .expect("build router");

    let dup = WidgetActionRouter::builder()
        .action::<TodoDomain>(rename_order_a::descriptor())
        .action::<TodoDomain>(rename_order_swapped::descriptor())
        .build();
    assert!(matches!(dup, Err(DispatchError::DuplicateActionId { .. })));

    let req = WidgetActionRequest {
        action_id: nativeview_widgets::WidgetActionId(rename_order_a::ACTION_ID),
        schema_hash: rename_type_changed::SCHEMA_HASH,
        payload: vec![0xFF, 0xFF],
        toggle_value: None,
        now_ns: 1_000,
    };
    let err = router
        .dispatch(&dir, &req)
        .expect_err("schema mismatch expected");
    assert_eq!(
        err,
        DispatchError::SchemaMismatch {
            action_id: rename_order_a::ACTION_ID,
            expected: rename_order_a::SCHEMA_HASH,
            actual: rename_type_changed::SCHEMA_HASH,
        }
    );

    let binding = set_todo_done(3);
    let ok_req = WidgetActionRequest {
        action_id: binding.spec().action_id,
        schema_hash: binding.spec().schema_hash,
        payload: binding.payload_bytes().to_vec(),
        toggle_value: Some(true),
        now_ns: 2_000,
    };
    let res = router.dispatch(&dir, &ok_req).expect("dispatch toggle");
    assert_eq!(
        res,
        WidgetActionResult::Completed {
            reload_kind: Some("todos".to_owned())
        }
    );

    let store = WidgetOutboxStore::new(&dir);
    let folded = store.fold_state::<TodoDomain>(3_000).expect("fold");
    assert_eq!(folded.domain.done_mask, 1u64 << 3);
    assert_eq!(folded.domain.total_edits, 1);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn rpc_widget_intent_optimistic_commit_rollback_and_ttl_expiry() {
    let dir = temp_container("rpc_http");
    let ttl_ns = 10_000u64;
    let router = WidgetActionRouter::builder()
        .pending_op_ttl_ns(ttl_ns)
        .rpc(complete_task::descriptor())
        .build()
        .expect("build rpc router");

    let call = complete_task(4);
    let req = WidgetActionRequest {
        action_id: call.spec().action_id,
        schema_hash: call.spec().schema_hash,
        payload: call.payload_bytes().to_vec(),
        toggle_value: Some(true),
        now_ns: 1_000,
    };
    let res = router.dispatch(&dir, &req).expect("dispatch rpc");
    let WidgetActionResult::PerformHttp {
        op_id,
        reload_kind,
        method,
        path,
        content_type,
        body,
        reload_optimistic,
    } = res
    else {
        panic!("expected PerformHttp, got {res:?}");
    };
    assert_eq!(reload_kind, "todos");
    assert_eq!(method, "POST");
    assert_eq!(path, "/rpc/todos.v1.Todos/Complete");
    assert_eq!(content_type, "application/cbor");
    assert!(reload_optimistic);

    let decoded_args: CompleteTaskArgs = CborCodec::default()
        .decode_bounded(body.as_slice())
        .expect("valid CBOR procedure args");
    assert_eq!(decoded_args, CompleteTaskArgs { id: 4, done: true });

    let store = WidgetOutboxStore::new(&dir);
    let folded_before = store.fold_state::<TodoDomain>(5_000).expect("fold before");
    assert_eq!(folded_before.domain.done_mask, 1u64 << 4);
    assert_eq!(folded_before.expired_pending_count, 0);

    let folded_expired = store
        .fold_state::<TodoDomain>(1_000 + ttl_ns + 1)
        .expect("fold expired");
    assert_eq!(folded_expired.domain.done_mask, 0);
    assert_eq!(folded_expired.expired_pending_count, 1);

    let fail_completion = HttpActionCompletion {
        op_id,
        reload_kind: "todos".to_owned(),
        http_status: 500,
        err_kind: HttpCompletionErrorKind::None,
        body: Vec::new(),
    };
    router
        .complete_http_action(&dir, &fail_completion, 2_000)
        .expect("complete failure");
    let folded_rb = store.fold_state::<TodoDomain>(3_000).expect("fold rollback");
    assert_eq!(folded_rb.domain.done_mask, 0);
    assert_eq!(folded_rb.rolled_back_count, 1);

    let call2 = complete_task(5);
    let req2 = WidgetActionRequest {
        action_id: call2.spec().action_id,
        schema_hash: call2.spec().schema_hash,
        payload: call2.payload_bytes().to_vec(),
        toggle_value: Some(true),
        now_ns: 4_000,
    };
    let WidgetActionResult::PerformHttp { op_id: op_id_2, .. } =
        router.dispatch(&dir, &req2).expect("dispatch rpc 2")
    else {
        panic!("expected PerformHttp");
    };
    router
        .complete_http_action(
            &dir,
            &HttpActionCompletion {
                op_id: op_id_2,
                reload_kind: "todos".to_owned(),
                http_status: 200,
                err_kind: HttpCompletionErrorKind::None,
                body: Vec::new(),
            },
            5_000,
        )
        .expect("complete ok");

    let folded_committed = store
        .fold_state::<TodoDomain>(1_000_000)
        .expect("fold committed");
    assert_eq!(folded_committed.domain.done_mask, 1u64 << 5);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn widget_action_payload_rejects_non_canonical_and_nonzero_padding() {
    register_widget_tables();

    for len in [0usize, 1, 2, 3, 4, 5, 7, 8, 63, MAX_ACTION_PAYLOAD_BYTES] {
        let data: Vec<u8> = (0..len).map(|i| ((i * 37) % 251) as u8).collect();
        let res = WidgetActionPayload::new(data.clone());
        let mut words = Vec::new();
        assert!(res.write_words(&mut words), "write_words len={len}");
        assert!(WidgetActionPayload::validate(&words), "validate len={len}");

        let mut raw_le = Vec::with_capacity(words.len() * 4);
        for w in &words {
            raw_le.extend_from_slice(&w.to_le_bytes());
        }
        assert_eq!(
            WidgetActionPayload::decode_canonical_bytes(&raw_le),
            Some(data.as_slice())
        );
    }

    let too_big = WidgetActionPayload::new(vec![0xAA; MAX_ACTION_PAYLOAD_BYTES + 1]);
    let mut tmp = Vec::new();
    assert!(!too_big.write_words(&mut tmp));
    assert!(!WidgetActionPayload::validate(&[
        (MAX_ACTION_PAYLOAD_BYTES + 1) as u32
    ]));
    assert!(!WidgetActionPayload::validate(&[]));
    assert!(!WidgetActionPayload::validate(&[5, 0x0102_0304]));
    assert!(!WidgetActionPayload::validate(&[1, 0x0000_00AA, 0]));
    assert!(!WidgetActionPayload::validate(&[1, 0x0000_01AA]));
    assert!(!WidgetActionPayload::validate(&[2, 0x0001_BBAA]));
    assert!(!WidgetActionPayload::validate(&[3, 0x01CC_BBAA]));
    let bad_raw = [1u32.to_le_bytes(), 0x0000_01AAu32.to_le_bytes()].concat();
    assert_eq!(WidgetActionPayload::decode_canonical_bytes(&bad_raw), None);

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    tx.set_children(NodeId::ROOT, &[n]);
    assert!(WidgetActionRow::write(
        &mut tx,
        n,
        &WidgetActionRow {
            action_id: nativeview_widgets::WidgetActionId(42),
            schema_hash: 99,
            flags: 0,
            codec: WidgetActionCodec::NvCodec,
            route: "/todo/1".to_owned(),
            payload: vec![1, 2, 3],
        },
    ));
    tx.commit_into(&mut ChangeSet::default());
    let row = store.try_row::<nativeview_widgets::WidgetAction>(n).expect("row");
    assert_eq!(
        store.resource::<WidgetActionPayload>(row.payload()),
        Some(&[1u8, 2, 3][..])
    );
}

#[test]
fn hlc_op_id_survives_backward_clock_jumps_and_filenames_sort() {
    let dir = temp_container("hlc_clock_jump");
    let store = WidgetOutboxStore::new(&dir);

    let wall_times = [100_000u64, 50_000, 10_000, 10_000, 0, 99_999, 100_000, 200_000, 5];
    let mut ids = Vec::new();
    for (idx, &wall) in wall_times.iter().enumerate() {
        let op_bytes = TodoOp::Increment { delta: 1 }
            .encode_to_vec()
            .expect("encode");
        let id = store
            .append_op(OutboxOpKind::Apply { op_bytes }, wall)
            .expect("append op");
        if let Some(&prev) = ids.last() {
            assert!(id > prev, "step {idx}: {id:?} must exceed {prev:?}");
            assert!(id.filename() > prev.filename());
        }
        ids.push(id);
    }

    let scanned = store.scan_outbox().expect("scan");
    let scanned_ids: Vec<OpId> = scanned.iter().map(|s| s.envelope.id).collect();
    assert_eq!(scanned_ids, ids);

    // Overflow guard at (u64::MAX, u32::MAX): `try_advance` returns None, `advance` never regresses.
    let max_id = OpId {
        hlc_ns: u64::MAX,
        logical_seq: u32::MAX,
        writer_nonce: 7,
    };
    assert_eq!(OpId::try_advance(max_id, u64::MAX, 1), None);
    let sat = OpId::advance(max_id, 0, 1);
    assert!(sat >= max_id, "OpId::advance must never regress at max boundary");
    assert_eq!(sat.logical_seq, u32::MAX);

    let _ = fs::remove_dir_all(&dir);
}
