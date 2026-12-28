//! Integration tests for `UseQuery::is_optimistic`/`optimistic_count`, `use_query_of` reactive
//! args, `UseAction` `clear_epoch` session isolation and per-key `ActionKey` tracking,
//! `use_optimistic_action::<P>()` across both `QueryClient` and `EntityStore` (with zero-flicker
//! `on_settled` and rollback on error/drop), and `ActionForm::optimistic` /
//! `ActionForm::with_default_optimism` / `UseActionForm::submit_optimistic_with_args`.

use core::cell::RefCell;
use core::future::poll_fn;
use core::sync::atomic::{AtomicUsize, Ordering};
use core::task::{Poll, Waker};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use nativeview_abi::{EventBatchBuf, KeyEventInput, SurfaceId, TimestampUs};
use nativeview_query::{
    ActionKey, Entity, EntityId, EntityOptimisticTx, EntityStore, ManualClock, OptimisticAction,
    OptimisticTx, QueryClientConfig, QueryOptions, Shared,
};
use nativeview_query_view::prelude::*;
use nativeview_reactive::{Callback, Signal};
use nativeview_rpc::{
    procedures, BoxFuture, CborCodec, DomainStatus, FieldErrors, FormDecode, FormPairs, Procedure,
    RawCall, RawReply, ReplyKind, RpcCodec, RpcStatus, Tag64, Transport, TransportError,
};
use nativeview_tables::TestIdExt;
use nativeview_test_support::text::live_texts;
use nativeview_view::{Node, ReactiveSurface, Text};
use nativeview_web_html::HtmlFormEventBufExt;

use crate::common::pump_settled;

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct TaskItem {
    #[n(0)]
    id: u64,
    #[n(1)]
    title: String,
    #[n(2)]
    done: bool,
}

impl Entity for TaskItem {
    const TABLE: &'static str = "tasks";

    fn entity_id(&self) -> EntityId {
        EntityId::new(format!("task-{}", self.id))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct UpdateTaskArgs {
    #[n(0)]
    id: u64,
    #[n(1)]
    title: String,
    #[n(2)]
    done: bool,
    #[n(3)]
    fail: bool,
}

impl FormDecode for UpdateTaskArgs {
    fn from_form(pairs: &FormPairs) -> Result<Self, FieldErrors> {
        let mut errs = FieldErrors::new();
        let id = pairs
            .get("id")
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(1);
        let title = pairs.get("title").unwrap_or("").trim().to_owned();
        if title.is_empty() {
            errs.push("title", "Title is required");
        }
        let done = pairs.get("done").is_some_and(|v| v == "true");
        let fail = pairs.get("fail").is_some_and(|v| v == "true");
        if !errs.is_empty() {
            return Err(errs);
        }
        Ok(Self {
            id,
            title,
            done,
            fail,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
enum TaskErr {
    #[n(0)]
    Rejected,
    #[n(1)]
    Validation(#[n(0)] FieldErrors),
}

impl DomainStatus for TaskErr {
    fn rpc_status(&self) -> RpcStatus {
        match self {
            Self::Rejected => RpcStatus::PermissionDenied,
            Self::Validation(_) => RpcStatus::InvalidArgument,
        }
    }

    fn field_errors(&self) -> Option<&FieldErrors> {
        match self {
            Self::Validation(fe) => Some(fe),
            _ => None,
        }
    }
}

procedures! {
    query GetTask = "opt_test.v1.Tasks/Get" (u64) -> TaskItem, TaskErr,
        tags |id, sink| {
            sink.push(Tag64::keyed("task", *id));
        };
    action UpdateTask = "opt_test.v1.Tasks/Update" (UpdateTaskArgs) -> TaskItem, TaskErr,
        invalidates |args, sink| {
            sink.push(Tag64::keyed("task", args.id));
        };
}

impl OptimisticAction<CborCodec> for UpdateTask {
    fn action_key(args: &Self::Args) -> ActionKey {
        ActionKey::record(TaskItem::TABLE, &format!("task-{}", args.id))
    }

    fn apply_optimistic(args: &Self::Args, tx: &mut OptimisticTx<'_, CborCodec>) {
        let title = args.title.clone();
        let done = args.done;
        let _ = tx.update_query::<GetTask>(&args.id, move |prev| TaskItem {
            id: prev.id,
            title: title.clone(),
            done,
        });
    }

    fn apply_entity_optimistic(args: &Self::Args, tx: &mut EntityOptimisticTx<'_>) {
        let title = args.title.clone();
        let done = args.done;
        tx.patch::<TaskItem>(format!("task-{}", args.id), move |t| {
            t.title = title.clone();
            t.done = done;
        });
    }

    fn on_settled(_args: &Self::Args, output: &Self::Output, entities: &EntityStore) {
        entities.upsert(TaskItem {
            id: output.id,
            title: format!("{} (confirmed)", output.title),
            done: output.done,
        });
    }
}

struct Gate {
    done: Mutex<bool>,
    waker: Mutex<Option<Waker>>,
}

impl Gate {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            done: Mutex::new(false),
            waker: Mutex::new(None),
        })
    }
    fn open(&self) {
        *self.done.lock().unwrap_or_else(|e| e.into_inner()) = true;
        if let Some(w) = self.waker.lock().unwrap_or_else(|e| e.into_inner()).take() {
            w.wake();
        }
    }
    async fn wait(self: Arc<Self>) {
        poll_fn(|cx| {
            if *self.done.lock().unwrap_or_else(|e| e.into_inner()) {
                return Poll::Ready(());
            }
            *self.waker.lock().unwrap_or_else(|e| e.into_inner()) = Some(cx.waker().clone());
            Poll::Pending
        })
        .await
    }
}

#[derive(Clone)]
struct TaskTransport {
    server_titles: Arc<Mutex<std::collections::BTreeMap<u64, (String, bool)>>>,
    gates: Arc<Mutex<VecDeque<Arc<Gate>>>>,
    get_calls: Arc<AtomicUsize>,
}

impl TaskTransport {
    fn new(seed: &[(u64, &str, bool)]) -> Self {
        let mut map = std::collections::BTreeMap::new();
        for &(id, title, done) in seed {
            map.insert(id, (title.to_owned(), done));
        }
        Self {
            server_titles: Arc::new(Mutex::new(map)),
            gates: Arc::new(Mutex::new(VecDeque::new())),
            get_calls: Arc::new(AtomicUsize::new(0)),
        }
    }

    fn arm_gate(&self) -> Arc<Gate> {
        let g = Gate::new();
        self.gates
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(Arc::clone(&g));
        g
    }
}

impl Transport for TaskTransport {
    fn call_raw<'a>(&'a self, req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
        let server_titles = Arc::clone(&self.server_titles);
        let gates = Arc::clone(&self.gates);
        let get_calls = Arc::clone(&self.get_calls);
        Box::pin(async move {
            let codec = CborCodec::default();
            if req.name == GetTask::NAME {
                get_calls.fetch_add(1, Ordering::Relaxed);
                let id: u64 = codec
                    .decode_bounded(&req.body)
                    .map_err(|e| TransportError::new(e.to_string()))?;
                let (title, done) = server_titles
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| (format!("Task#{id}"), false));
                let mut body = Vec::new();
                codec
                    .encode_into(&TaskItem { id, title, done }, &mut body)
                    .map_err(|e| TransportError::new(e.to_string()))?;
                return Ok(RawReply {
                    http_status: 200,
                    kind: ReplyKind::Ok,
                    invalidated_tags: Vec::new(),
                    invalidate_all: false,
                    body: Bytes::from(body),
                });
            }
            if req.name == UpdateTask::NAME {
                let gate = gates
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .pop_front();
                if let Some(g) = gate {
                    g.wait().await;
                }
                let args: UpdateTaskArgs = codec
                    .decode_bounded(&req.body)
                    .map_err(|e| TransportError::new(e.to_string()))?;
                if args.fail {
                    let mut fe = FieldErrors::new();
                    fe.push("title", "Server rejected title");
                    let mut body = Vec::new();
                    codec
                        .encode_into(&TaskErr::Validation(fe), &mut body)
                        .map_err(|e| TransportError::new(e.to_string()))?;
                    return Ok(RawReply {
                        http_status: 422,
                        kind: ReplyKind::Domain,
                        invalidated_tags: Vec::new(),
                        invalidate_all: false,
                        body: Bytes::from(body),
                    });
                }
                server_titles
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(args.id, (args.title.clone(), args.done));
                let mut body = Vec::new();
                codec
                    .encode_into(
                        &TaskItem {
                            id: args.id,
                            title: args.title,
                            done: args.done,
                        },
                        &mut body,
                    )
                    .map_err(|e| TransportError::new(e.to_string()))?;
                return Ok(RawReply {
                    http_status: 200,
                    kind: ReplyKind::Ok,
                    invalidated_tags: vec![Tag64::keyed("task", args.id)],
                    invalidate_all: false,
                    body: Bytes::from(body),
                });
            }
            Err(TransportError::new("unexpected procedure"))
        })
    }
}

#[test]
fn use_query_of_reactive_args_and_optimistic_status_indicators() {
    let clock = Shared::new(ManualClock::new(1_000));
    let transport = TaskTransport::new(&[(1, "Alpha", false), (2, "Beta", true)]);
    let client =
        erased_query_client_with_clock(transport.clone(), clock, QueryClientConfig::default());

    let selected_slot: Rc<RefCell<Option<Signal<u64>>>> = Rc::new(RefCell::new(None));
    let q_slot: Rc<RefCell<Option<UseQuery<GetTask>>>> = Rc::new(RefCell::new(None));
    let sel_cap = Rc::clone(&selected_slot);
    let q_cap = Rc::clone(&q_slot);
    let client_mount = client.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client_mount, move || {
            let selected = Signal::new(1u64);
            let q = use_query_of_with(
                GetTask,
                move || selected.get(),
                QueryOptions::default().stale_time_ms(60_000),
            );
            *sel_cap.borrow_mut() = Some(selected);
            *q_cap.borrow_mut() = Some(q);
            Text(move || {
                let title = q.data().map_or_else(|| "none".into(), |t| t.title.clone());
                format!("{title}:opt={}:cnt={}", q.is_optimistic(), q.optimistic_count())
            })
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("Alpha:opt=false:cnt=0"));

    let q = q_slot.borrow().expect("query");
    let selected = selected_slot.borrow().expect("selected");

    // Apply two stacked optimistic layers on task 1 -> `is_optimistic() == true`, `optimistic_count() == 2`!
    let h1 = client.apply_optimistic(|tx| {
        let _ = tx.update_query::<GetTask>(&1u64, |p| TaskItem {
            id: p.id,
            title: "Opt1".into(),
            done: p.done,
        });
    });
    let h2 = client.apply_optimistic(|tx| {
        let _ = tx.update_query::<GetTask>(&1u64, |p| TaskItem {
            id: p.id,
            title: format!("{}+2", p.title),
            done: true,
        });
    });
    pump_settled(&mut surface, &mut frame);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("Opt1+2:opt=true:cnt=2"));
    assert!(surface.run_in_runtime(|| q.is_optimistic()));
    assert_eq!(surface.run_in_runtime(|| q.optimistic_count()), 2);

    // Partial rollback of h1 leaves h2 intact (`optimistic_count() == 1`).
    client.rollback_optimistic(&h1);
    pump_settled(&mut surface, &mut frame);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("Alpha+2:opt=true:cnt=1"));

    // Switching reactive signal `1 -> 2` automatically rebinds `use_query_of_with` without manual
    // `create_effect` + `rebind`!
    surface.run_in_runtime(|| selected.set(2));
    pump_settled(&mut surface, &mut frame);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("Beta:opt=false:cnt=0"));

    client.rollback_optimistic(&h2);
}

#[test]
fn use_action_clear_epoch_isolation_and_per_key_concurrency() {
    let clock = Shared::new(ManualClock::new(1_000));
    let transport = TaskTransport::new(&[(1, "A", false), (2, "B", false)]);
    let client =
        erased_query_client_with_clock(transport.clone(), clock, QueryClientConfig::default());

    let act_slot: Rc<RefCell<Option<UseAction<UpdateTask>>>> = Rc::new(RefCell::new(None));
    let bridge_slot: Rc<RefCell<Option<QueryBridge>>> = Rc::new(RefCell::new(None));
    let act_cap = Rc::clone(&act_slot);
    let br_cap = Rc::clone(&bridge_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client, move || {
            let act = use_action::<UpdateTask>();
            *act_cap.borrow_mut() = Some(act);
            *br_cap.borrow_mut() = Some(use_query_bridge());
            Text(move || {
                format!(
                    "p={}:a={}:b={}:ea={}:eb={}",
                    act.pending_count(),
                    act.is_pending_key("task-a"),
                    act.is_pending_key("task-b"),
                    act.error_for_key("task-a").is_some(),
                    act.error_for_key("task-b").is_some(),
                )
            })
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    let act = act_slot.borrow().expect("act");
    let bridge = bridge_slot.borrow().clone().expect("bridge");

    // 1. Concurrent keyed actions A (will fail) and B (will succeed).
    let gate_a = transport.arm_gate();
    let gate_b = transport.arm_gate();
    surface.run_in_runtime(|| {
        act.run_keyed(
            "task-a",
            UpdateTaskArgs {
                id: 1,
                title: "BadA".into(),
                done: false,
                fail: true,
            },
        );
        act.run_keyed(
            "task-b",
            UpdateTaskArgs {
                id: 2,
                title: "GoodB".into(),
                done: true,
                fail: false,
            },
        );
    });
    pump_settled(&mut surface, &mut frame);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("p=2:a=true:b=true:ea=false:eb=false"));

    // A fails while B is still pending -> error attaches ONLY to key A, B stays pending!
    gate_a.open();
    pump_settled(&mut surface, &mut frame);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("p=1:a=false:b=true:ea=true:eb=false"));

    // B succeeds -> A's error remains intact and independent of B's success!
    gate_b.open();
    pump_settled(&mut surface, &mut frame);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("p=0:a=false:b=false:ea=true:eb=false"));
    assert_eq!(
        surface.run_in_runtime(|| act.data().map(|d| d.title.clone())),
        Some("GoodB".into())
    );

    // Clear key A error cleanly.
    surface.run_in_runtime(|| act.clear_error_for_key("task-a"));
    pump_settled(&mut surface, &mut frame);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("p=0:a=false:b=false:ea=false:eb=false"));

    // 2. Same-key out-of-order responses: older failing call for "task-a" settles AFTER newer
    //    succeeding call for "task-a" -> must NOT clobber newer success or set error!
    let g_old = transport.arm_gate();
    let g_new = transport.arm_gate();
    surface.run_in_runtime(|| {
        act.run_keyed(
            "task-a",
            UpdateTaskArgs {
                id: 1,
                title: "StaleFail".into(),
                done: false,
                fail: true,
            },
        );
        act.run_keyed(
            "task-a",
            UpdateTaskArgs {
                id: 1,
                title: "FreshOk".into(),
                done: true,
                fail: false,
            },
        );
    });
    pump_settled(&mut surface, &mut frame);
    g_new.open();
    pump_settled(&mut surface, &mut frame);
    g_old.open();
    pump_settled(&mut surface, &mut frame);
    assert!(surface.run_in_runtime(|| act.error_for_key("task-a").is_none()));
    assert_eq!(
        surface.run_in_runtime(|| act.data().map(|d| d.title.clone())),
        Some("FreshOk".into())
    );

    // 3. `clear_epoch` session isolation: start pre-logout action, call `reset_session()`, start
    //    new-session action, then settle pre-logout action -> pre-logout data/error MUST NOT leak
    //    into new session OR decrement new session's `pending_count`!
    let pre_logout_gate = transport.arm_gate();
    surface.run_in_runtime(|| {
        act.run_keyed(
            "task-a",
            UpdateTaskArgs {
                id: 1,
                title: "UserA Secret".into(),
                done: true,
                fail: false,
            },
        );
    });
    pump_settled(&mut surface, &mut frame);
    assert_eq!(surface.run_in_runtime(|| act.pending_count()), 1);

    // Sign out!
    surface.run_in_runtime(|| bridge.reset_session());
    pump_settled(&mut surface, &mut frame);
    assert_eq!(surface.run_in_runtime(|| act.pending_count()), 0);
    assert!(surface.run_in_runtime(|| act.data().is_none()));
    assert!(surface.run_in_runtime(|| act.error().is_none()));
    assert!(!surface.run_in_runtime(|| act.is_pending_key("task-a")));

    // New session starts its own in-flight action on the same key.
    let new_session_gate = transport.arm_gate();
    surface.run_in_runtime(|| {
        act.run_keyed(
            "task-a",
            UpdateTaskArgs {
                id: 1,
                title: "UserB New".into(),
                done: false,
                fail: false,
            },
        );
    });
    pump_settled(&mut surface, &mut frame);
    assert_eq!(surface.run_in_runtime(|| act.pending_count()), 1);

    // Pre-logout UserA action completes now -> MUST be completely ignored!
    pre_logout_gate.open();
    pump_settled(&mut surface, &mut frame);
    assert_eq!(
        surface.run_in_runtime(|| act.pending_count()),
        1,
        "stale pre-logout guard drop must not decrement new session pending_count"
    );
    assert!(
        surface.run_in_runtime(|| act.data().is_none()),
        "pre-logout action data must never leak into new session"
    );

    // Now UserB's action completes cleanly.
    new_session_gate.open();
    pump_settled(&mut surface, &mut frame);
    assert_eq!(surface.run_in_runtime(|| act.pending_count()), 0);
    assert_eq!(
        surface.run_in_runtime(|| act.data().map(|d| d.title.clone())),
        Some("UserB New".into())
    );
}

#[test]
fn use_optimistic_action_sync_update_zero_flicker_on_settled_and_rollback_on_error_and_unmount() {
    let clock = Shared::new(ManualClock::new(1_000));
    let transport = TaskTransport::new(&[(1, "Original", false)]);
    let client =
        erased_query_client_with_clock(transport.clone(), clock, QueryClientConfig::default());
    let entity_store = EntityStore::with_clock(client.clock());
    entity_store.upsert(TaskItem {
        id: 1,
        title: "Original".into(),
        done: false,
    });

    let opt_slot: Rc<RefCell<Option<UseOptimisticAction<UpdateTask>>>> = Rc::new(RefCell::new(None));
    let opt_cap = Rc::clone(&opt_slot);
    let client_mount = client.clone();
    let entities_mount = entity_store.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client_mount, move || {
            let q = use_query_of_with(
                GetTask,
                1u64,
                QueryOptions::default().stale_time_ms(60_000),
            );
            let ent = use_entity::<TaskItem, _>(EntityId::new("task-1"));
            let act = use_optimistic_action::<UpdateTask>();
            *opt_cap.borrow_mut() = Some(act);
            Text(move || {
                let qt = q.data().map_or_else(|| "none".into(), |t| t.title.clone());
                let et = ent.get().map_or_else(|| "none".into(), |t| t.title.clone());
                let eo = ent.is_optimistic();
                let pk = act.is_pending_key(ActionKey::record("tasks", "task-1"));
                format!("q={qt}|e={et}|eo={eo}|pk={pk}")
            })
        })
        .entity_store(entities_mount)
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("q=Original|e=Original|eo=false|pk=false"));

    let act = opt_slot.borrow().expect("optimistic action");

    // 1. Overlapping sibling optimistic mutations: M1 fails, M2 succeeds -> M1 rollback preserves M2!
    let g1 = transport.arm_gate();
    let g2 = transport.arm_gate();
    surface.run_in_runtime(|| {
        act.run(UpdateTaskArgs {
            id: 1,
            title: "WillFail".into(),
            done: false,
            fail: true,
        });
    });
    // Synchronous 0ms update on the very next reconcile (without waiting for transport!).
    frame += 1;
    let _ = surface.reconcile(nativeview_abi::FrameId(frame));
    assert!(live_texts(surface.store())
        .join("|")
        .contains("q=WillFail|e=WillFail|eo=true|pk=true"));

    surface.run_in_runtime(|| {
        act.run(UpdateTaskArgs {
            id: 1,
            title: "SiblingOk".into(),
            done: true,
            fail: false,
        });
    });
    frame += 1;
    let _ = surface.reconcile(nativeview_abi::FrameId(frame));
    assert!(live_texts(surface.store())
        .join("|")
        .contains("q=SiblingOk|e=SiblingOk|eo=true|pk=true"));

    // M1 fails -> rolls back M1 while preserving M2's optimistic overlay on BOTH stores!
    g1.open();
    pump_settled(&mut surface, &mut frame);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("q=SiblingOk|e=SiblingOk|eo=true|pk=true"));

    // M2 succeeds -> `on_settled` commits "SiblingOk (confirmed)" BEFORE overlay retires (0 flicker!)
    g2.open();
    pump_settled(&mut surface, &mut frame);
    assert!(
        live_texts(surface.store())
            .join("|")
            .contains("q=SiblingOk|e=SiblingOk (confirmed)|eo=false|pk=false"),
        "got: {}",
        live_texts(surface.store()).join("|")
    );

    // 2. Unmount / drop while in-flight rolls back BOTH QueryClient and EntityStore atomically!
    let _stuck_gate = transport.arm_gate();
    surface.run_in_runtime(|| {
        act.run(UpdateTaskArgs {
            id: 1,
            title: "CancelledOnUnmount".into(),
            done: false,
            fail: false,
        });
    });
    frame += 1;
    let _ = surface.reconcile(nativeview_abi::FrameId(frame));
    assert_eq!(
        entity_store.get::<TaskItem>("task-1").unwrap().title,
        "CancelledOnUnmount"
    );
    assert!(entity_store.record_status::<TaskItem>("task-1").is_optimistic);

    // Dropping the surface unmounts QueryClientProvider -> cancels task -> rolls back BOTH stores!
    drop(surface);
    assert_eq!(
        entity_store.get::<TaskItem>("task-1").unwrap().title,
        "SiblingOk (confirmed)"
    );
    assert!(!entity_store.record_status::<TaskItem>("task-1").is_optimistic);
    let h = client
        .subscribe::<GetTask>(&1u64, QueryOptions::default())
        .unwrap();
    let snap = client.read::<GetTask>(h);
    assert_eq!(snap.optimistic_count, 0);
    assert_eq!(snap.data.unwrap().title, "SiblingOk");
    client.unsubscribe(h);
}

#[test]
fn action_form_optimistic_with_args_and_with_default_optimism_and_rollback() {
    let clock = Shared::new(ManualClock::new(1_000));
    let transport = TaskTransport::new(&[(1, "InitialForm", false)]);
    let client =
        erased_query_client_with_clock(transport.clone(), clock, QueryClientConfig::default());
    let entity_store = EntityStore::with_clock(client.clock());
    entity_store.upsert(TaskItem {
        id: 1,
        title: "InitialForm".into(),
        done: false,
    });

    let ctrl_slot: Rc<RefCell<Option<UseActionForm<UpdateTask>>>> = Rc::new(RefCell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);
    let seen_args: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let seen_cap = Rc::clone(&seen_args);
    let client_mount = client.clone();
    let entities_mount = entity_store.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client_mount, move || {
            let q = use_query_of_with(
                GetTask,
                1u64,
                QueryOptions::default().stale_time_ms(60_000),
            );
            let ent = use_entity::<TaskItem, _>(EntityId::new("task-1"));
            let ctrl = use_action_form::<UpdateTask>();
            ctrl.register_field("id", "1");
            ctrl.register_field("title", "");
            *ctrl_cap.borrow_mut() = Some(ctrl);
            let seen_for_opt = Rc::clone(&seen_cap);
            Node::new()
                .child(Text(move || {
                    let qt = q.data().map_or_else(|| "none".into(), |t| t.title.clone());
                    let et = ent.get().map_or_else(|| "none".into(), |t| t.title.clone());
                    format!("q={qt}|e={et}|err={}", ctrl.field_error("title").unwrap_or_default())
                }))
                .child(
                    ActionForm::<UpdateTask>::new("/rpc/update")
                        .test_id("opt-form")
                        .controller(ctrl)
                        .optimistic(move |args, tx| {
                            seen_for_opt.borrow_mut().push(args.title.clone());
                            let title = args.title.clone();
                            let _ = tx.update_query::<GetTask>(&args.id, move |p| TaskItem {
                                id: p.id,
                                title: format!("FormOpt:{title}"),
                                done: p.done,
                            });
                        })
                        .child(
                            Node::new()
                                .test_id("title-field")
                                .with(ctrl.bind_field_control("title", "title-err", false, false)),
                        ),
                )
                .child(
                    ActionForm::<UpdateTask>::new("/rpc/update-default")
                        .test_id("default-opt-form")
                        .controller(ctrl)
                        .with_default_optimism(),
                )
        })
        .entity_store(entities_mount)
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    let ctrl = ctrl_slot.borrow().expect("ctrl");

    // 1. Custom `ActionForm::optimistic` receives validated `&P::Args`, updates immediately, and
    //    rolls back + surfaces server field error on failure!
    let gate_err = transport.arm_gate();
    let form_node = surface
        .store()
        .get_by_test_id("opt-form")
        .expect("opt-form");
    surface.run_in_runtime(|| {
        ctrl.set_field("title", "RejectedDraft");
        ctrl.set_field("fail", "true");
    });
    let mut submit_err_batch = EventBatchBuf::new();
    submit_err_batch.push_form_submit(SurfaceId::ROOT, form_node, TimestampUs(1), "");
    assert!(surface.dispatch_events(submit_err_batch.as_validated()));
    frame += 1;
    let _ = surface.reconcile(nativeview_abi::FrameId(frame));
    assert_eq!(seen_args.borrow().as_slice(), &["RejectedDraft"]);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("q=FormOpt:RejectedDraft|e=InitialForm|err="));

    gate_err.open();
    pump_settled(&mut surface, &mut frame);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("q=InitialForm|e=InitialForm|err=Server rejected title"));

    // 2. `ActionForm::with_default_optimism()` updates BOTH query + entity synchronously via
    //    `OptimisticAction`, then commits `on_settled`!
    let gate_ok = transport.arm_gate();
    let default_form_node = surface
        .store()
        .get_by_test_id("default-opt-form")
        .expect("default-opt-form");
    surface.run_in_runtime(|| {
        ctrl.set_field("title", "DefaultOptTitle");
        ctrl.set_field("fail", "false");
    });
    let mut submit_ok_batch = EventBatchBuf::new();
    submit_ok_batch.push_form_submit(SurfaceId::ROOT, default_form_node, TimestampUs(2), "");
    assert!(surface.dispatch_events(submit_ok_batch.as_validated()));
    frame += 1;
    let _ = surface.reconcile(nativeview_abi::FrameId(frame));
    assert!(live_texts(surface.store())
        .join("|")
        .contains("q=DefaultOptTitle|e=DefaultOptTitle|err="));

    gate_ok.open();
    pump_settled(&mut surface, &mut frame);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("q=DefaultOptTitle|e=DefaultOptTitle (confirmed)|err="));

    // 3. `UseActionForm::submit_optimistic_with_args` + Enter submission path!
    let gate_args = transport.arm_gate();
    let ok_flag = Rc::new(RefCell::new(false));
    let ok_cb_flag = Rc::clone(&ok_flag);
    let ok_cb = surface.run_in_runtime(|| {
        Callback::new(move |_out: TaskItem| {
            *ok_cb_flag.borrow_mut() = true;
        })
    });
    surface.run_in_runtime(|| {
        ctrl.set_field("title", "WithArgsTitle");
        ctrl.submit_optimistic_with_args(
            false,
            |args, tx| {
                let preview = format!("Preview:{}", args.title);
                let _ = tx.update_query::<GetTask>(&args.id, move |p| TaskItem {
                    id: p.id,
                    title: preview.clone(),
                    done: p.done,
                });
            },
            Some(ok_cb),
            None,
        );
    });
    frame += 1;
    let _ = surface.reconcile(nativeview_abi::FrameId(frame));
    assert!(live_texts(surface.store())
        .join("|")
        .contains("q=Preview:WithArgsTitle"));
    gate_args.open();
    pump_settled(&mut surface, &mut frame);
    assert!(*ok_flag.borrow());
    assert!(live_texts(surface.store())
        .join("|")
        .contains("q=WithArgsTitle"));

    // 4. Enter key inside field bound to `.optimistic(...)` form ALSO runs optimistic closure!
    let gate_enter = transport.arm_gate();
    let field_node = surface
        .store()
        .get_by_test_id("title-field")
        .expect("title-field");
    surface.run_in_runtime(|| {
        ctrl.set_field("title", "EnterSubmit");
    });
    let mut enter_batch = EventBatchBuf::new();
    enter_batch.push_key_down(KeyEventInput::new(
        SurfaceId::ROOT,
        field_node,
        TimestampUs(3),
        "Enter",
    ));
    assert!(surface.dispatch_events(enter_batch.as_validated()));
    frame += 1;
    let _ = surface.reconcile(nativeview_abi::FrameId(frame));
    assert!(live_texts(surface.store())
        .join("|")
        .contains("q=FormOpt:EnterSubmit"));
    gate_enter.open();
    pump_settled(&mut surface, &mut frame);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("q=EnterSubmit"));
}
