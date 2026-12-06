#![cfg(not(target_arch = "wasm32"))]
//! Integration tests for `use_action`: `run_optimistic`, automatic optimistic rollback on error,
//! and tag-based cache invalidation triggering live `use_query` refetch.

use core::cell::RefCell;
use core::future::poll_fn;
use core::sync::atomic::{AtomicUsize, Ordering};
use core::task::{Poll, Waker};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use nativeview_abi::SurfaceId;
use nativeview_query::{ManualClock, QueryClientConfig, Shared};
use nativeview_query_view::prelude::*;
use nativeview_rpc::{
    procedures, BoxFuture, CborCodec, DomainStatus, Procedure, RawCall, RawReply, ReplyKind,
    RpcCodec, RpcStatus, Tag64, Transport, TransportError,
};
use std::collections::VecDeque;

use nativeview_reactive::try_use_context;
use nativeview_tables::tables::TextContent;
use nativeview_view::{Node, ReactiveSurface, Text};

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct Todo {
    #[n(0)]
    id: u64,
    #[n(1)]
    title: String,
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct RenameArgs {
    #[n(0)]
    id: u64,
    #[n(1)]
    title: String,
    #[n(2)]
    fail: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
enum TodoErr {
    #[n(0)]
    Rejected,
}

impl DomainStatus for TodoErr {
    fn rpc_status(&self) -> RpcStatus {
        RpcStatus::PermissionDenied
    }
}

procedures! {
    query GetTodo = "test.v1.Todos/Get" (u64) -> Todo, TodoErr,
        tags |id, sink| {
            sink.push(Tag64::keyed("todo", *id));
        };
    action RenameTodo = "test.v1.Todos/Rename" (RenameArgs) -> Todo, TodoErr,
        invalidates |args, sink| {
            sink.push(Tag64::keyed("todo", args.id));
        };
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
struct ActionTestTransport {
    inner: Arc<ActionTestState>,
}

struct ActionTestState {
    server_title: Mutex<String>,
    get_calls: AtomicUsize,
    action_gates: Mutex<VecDeque<Arc<Gate>>>,
}

impl ActionTestTransport {
    fn new(initial: &str) -> Self {
        Self {
            inner: Arc::new(ActionTestState {
                server_title: Mutex::new(initial.to_owned()),
                get_calls: AtomicUsize::new(0),
                action_gates: Mutex::new(VecDeque::new()),
            }),
        }
    }

    fn arm_action_gate(&self) -> Arc<Gate> {
        let g = Gate::new();
        self.inner
            .action_gates
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(Arc::clone(&g));
        g
    }

    fn get_calls(&self) -> usize {
        self.inner.get_calls.load(Ordering::Relaxed)
    }
}

impl Transport for ActionTestTransport {
    fn call_raw<'a>(&'a self, req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let codec = CborCodec::default();
            if req.name == GetTodo::NAME {
                inner.get_calls.fetch_add(1, Ordering::Relaxed);
                let id: u64 = codec
                    .decode_bounded(&req.body)
                    .map_err(|e| TransportError::new(e.to_string()))?;
                let title = inner
                    .server_title
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone();
                let mut body = Vec::new();
                codec
                    .encode_into(&Todo { id, title }, &mut body)
                    .map_err(|e| TransportError::new(e.to_string()))?;
                return Ok(RawReply {
                    http_status: 200,
                    kind: ReplyKind::Ok,
                    invalidated_tags: Vec::new(),
                    invalidate_all: false,
                    body: Bytes::from(body),
                });
            }
            if req.name == RenameTodo::NAME {
                let gate = inner
                    .action_gates
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .pop_front();
                if let Some(g) = gate {
                    g.wait().await;
                }
                let args: RenameArgs = codec
                    .decode_bounded(&req.body)
                    .map_err(|e| TransportError::new(e.to_string()))?;
                if args.fail {
                    let mut body = Vec::new();
                    codec
                        .encode_into(&TodoErr::Rejected, &mut body)
                        .map_err(|e| TransportError::new(e.to_string()))?;
                    return Ok(RawReply {
                        http_status: 403,
                        kind: ReplyKind::Domain,
                        invalidated_tags: Vec::new(),
                        invalidate_all: false,
                        body: Bytes::from(body),
                    });
                }
                *inner.server_title.lock().unwrap_or_else(|e| e.into_inner()) = args.title.clone();
                let mut body = Vec::new();
                codec
                    .encode_into(
                        &Todo {
                            id: args.id,
                            title: args.title,
                        },
                        &mut body,
                    )
                    .map_err(|e| TransportError::new(e.to_string()))?;
                return Ok(RawReply {
                    http_status: 200,
                    kind: ReplyKind::Ok,
                    invalidated_tags: vec![Tag64::keyed("todo", args.id)],
                    invalidate_all: false,
                    body: Bytes::from(body),
                });
            }
            Err(TransportError::new("unknown procedure"))
        })
    }
}

fn pump_settled(surface: &mut ReactiveSurface, frame: &mut u64) {
    let noop = Waker::noop();
    for _ in 0..32 {
        let work = surface.poll_work(noop);
        *frame += 1;
        let _ = surface.reconcile(nativeview_abi::FrameId(*frame));
        if !work && !surface.has_dirty_work() {
            break;
        }
    }
}

fn all_text(surface: &ReactiveSurface) -> String {
    let mut out = String::new();
    for id in surface.store().live_nodes() {
        if let Some(t) = surface.store().try_row::<TextContent>(id) {
            out.push_str(t.text());
            out.push('|');
        }
    }
    out
}

#[test]
fn use_action_optimistic_rollback_and_tag_invalidation_refetch() {
    let clock = Shared::new(ManualClock::new(1_000));
    let transport = ActionTestTransport::new("Original");
    let client =
        erased_query_client_with_clock(transport.clone(), clock, QueryClientConfig::default());

    let action_slot: Rc<RefCell<Option<UseAction<RenameTodo>>>> = Rc::new(RefCell::new(None));
    let action_capture = Rc::clone(&action_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client, move || {
            let q = use_query::<GetTodo>(1u64);
            let act = use_action::<RenameTodo>();
            *action_capture.borrow_mut() = Some(act);
            Node::new().child(Text(move || {
                let title = q
                    .data()
                    .map(|t| t.title.clone())
                    .unwrap_or_else(|| "loading".to_owned());
                let pending = if act.is_pending() { "pending" } else { "idle" };
                let err = if act.error().is_some() { "err" } else { "ok" };
                format!("{title}:{pending}:{err}")
            }))
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    assert!(
        all_text(&surface).contains("Original:idle:ok"),
        "initial query must render Original:idle:ok, got: {}",
        all_text(&surface)
    );
    assert_eq!(transport.get_calls(), 1);

    let act = action_slot.borrow().expect("captured UseAction");

    // 1. Optimistic failure: immediately renders optimistic title + `pending`, then rolls back to
    //    `Original` and sets `err` when the server rejects!
    let fail_gate = transport.arm_action_gate();
    surface.run_in_runtime(|| {
        act.run_optimistic(
            RenameArgs {
                id: 1,
                title: "Will Fail".to_owned(),
                fail: true,
            },
            |tx| {
                let _ = tx.update_query::<GetTodo>(&1u64, |prev| Todo {
                    id: prev.id,
                    title: "Optimistic Fail Preview".to_owned(),
                });
            },
        );
    });
    pump_settled(&mut surface, &mut frame);
    assert!(
        all_text(&surface).contains("Optimistic Fail Preview:pending:ok"),
        "optimistic patch must appear immediately while pending, got: {}",
        all_text(&surface)
    );

    fail_gate.open();
    pump_settled(&mut surface, &mut frame);
    assert!(
        all_text(&surface).contains("Original:idle:err"),
        "failed optimistic action must roll back query cache and expose error, got: {}",
        all_text(&surface)
    );

    // 2. Optimistic success + tag invalidation: immediately shows optimistic title, then settles
    //    and triggers automatic tag-based `GetTodo` refetch!
    let ok_gate = transport.arm_action_gate();
    surface.run_in_runtime(|| {
        act.run_optimistic(
            RenameArgs {
                id: 1,
                title: "Committed Title".to_owned(),
                fail: false,
            },
            |tx| {
                let _ = tx.update_query::<GetTodo>(&1u64, |prev| Todo {
                    id: prev.id,
                    title: "Optimistic Next".to_owned(),
                });
            },
        );
    });
    pump_settled(&mut surface, &mut frame);
    assert!(
        all_text(&surface).contains("Optimistic Next:pending:ok"),
        "got: {}",
        all_text(&surface)
    );

    ok_gate.open();
    pump_settled(&mut surface, &mut frame);
    assert!(
        all_text(&surface).contains("Committed Title:idle:ok"),
        "committed action + tag invalidation must update live query, got: {}",
        all_text(&surface)
    );
    assert!(
        transport.get_calls() >= 2,
        "tag invalidation must trigger automatic GetTodo refetch"
    );
}

#[test]
fn use_action_ignores_stale_out_of_order_settlements_and_post_reset_clobbering() {
    let clock = Shared::new(ManualClock::new(1_000));
    let transport = ActionTestTransport::new("Initial");
    let client =
        erased_query_client_with_clock(transport.clone(), clock, QueryClientConfig::default());

    let action_slot: Rc<RefCell<Option<UseAction<RenameTodo>>>> = Rc::new(RefCell::new(None));
    let action_capture = Rc::clone(&action_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client, move || {
            let act = use_action::<RenameTodo>();
            *action_capture.borrow_mut() = Some(act);
            Text("action-race")
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    let act = action_slot.borrow().expect("captured UseAction");

    // 1. Out-of-order settlement: req1 starts, req2 starts, req2 settles first ("Second"),
    //    then req1 settles late (with Err) -> req1 MUST NOT overwrite req2's data or set error!
    let gate1 = transport.arm_action_gate();
    let gate2 = transport.arm_action_gate();
    surface.run_in_runtime(|| {
        act.run(RenameArgs {
            id: 1,
            title: "Stale First".to_owned(),
            fail: true,
        });
        act.run(RenameArgs {
            id: 1,
            title: "Fresh Second".to_owned(),
            fail: false,
        });
    });
    pump_settled(&mut surface, &mut frame);
    assert!(surface.run_in_runtime(|| act.is_pending()));

    gate2.open();
    pump_settled(&mut surface, &mut frame);
    assert_eq!(
        surface.run_in_runtime(|| act.data().map(|d| d.title.clone())),
        Some("Fresh Second".to_owned())
    );
    assert!(surface.run_in_runtime(|| act.error().is_none()));
    assert!(surface.run_in_runtime(|| act.is_pending()));

    gate1.open();
    pump_settled(&mut surface, &mut frame);
    assert_eq!(
        surface.run_in_runtime(|| act.data().map(|d| d.title.clone())),
        Some("Fresh Second".to_owned()),
        "late stale settlement must not clobber newer action data"
    );
    assert!(
        surface.run_in_runtime(|| act.error().is_none()),
        "late stale error must not clobber newer action success"
    );
    assert!(!surface.run_in_runtime(|| act.is_pending()));

    // 2. Same race with late Ok settling after a newer Ok -> newer data still wins!
    let gate3 = transport.arm_action_gate();
    let gate4 = transport.arm_action_gate();
    surface.run_in_runtime(|| {
        act.run(RenameArgs {
            id: 1,
            title: "Stale Ok".to_owned(),
            fail: false,
        });
        act.run(RenameArgs {
            id: 1,
            title: "Newer Ok".to_owned(),
            fail: false,
        });
    });
    pump_settled(&mut surface, &mut frame);
    gate4.open();
    pump_settled(&mut surface, &mut frame);
    gate3.open();
    pump_settled(&mut surface, &mut frame);
    assert_eq!(
        surface.run_in_runtime(|| act.data().map(|d| d.title.clone())),
        Some("Newer Ok".to_owned())
    );

    // 3. `reset()` mid-flight prevents late Ok AND late Err from repopulating data/error!
    let gate_ok = transport.arm_action_gate();
    surface.run_in_runtime(|| {
        act.run(RenameArgs {
            id: 1,
            title: "Should Not Appear".to_owned(),
            fail: false,
        });
    });
    pump_settled(&mut surface, &mut frame);
    surface.run_in_runtime(|| act.reset());
    assert!(surface.run_in_runtime(|| act.data().is_none()));
    assert!(surface.run_in_runtime(|| act.error().is_none()));

    gate_ok.open();
    pump_settled(&mut surface, &mut frame);
    assert!(
        surface.run_in_runtime(|| act.data().is_none()),
        "late Ok after reset() must not repopulate data"
    );
    assert!(surface.run_in_runtime(|| act.error().is_none()));
    assert!(!surface.run_in_runtime(|| act.is_pending()));

    let gate_err = transport.arm_action_gate();
    surface.run_in_runtime(|| {
        act.run(RenameArgs {
            id: 1,
            title: "Should Not Err".to_owned(),
            fail: true,
        });
    });
    pump_settled(&mut surface, &mut frame);
    surface.run_in_runtime(|| act.reset());
    gate_err.open();
    pump_settled(&mut surface, &mut frame);
    assert!(surface.run_in_runtime(|| act.data().is_none()));
    assert!(
        surface.run_in_runtime(|| act.error().is_none()),
        "late Err after reset() must not repopulate error"
    );
    assert!(!surface.run_in_runtime(|| act.is_pending()));
}

#[test]
fn query_bridge_run_optimistic_action_flushes_immediately_and_commits() {
    let clock = Shared::new(ManualClock::new(1_000));
    let transport = ActionTestTransport::new("Before");
    let client =
        erased_query_client_with_clock(transport.clone(), clock, QueryClientConfig::default());

    let bridge_slot: Rc<RefCell<Option<QueryBridge>>> = Rc::new(RefCell::new(None));
    let bridge_capture = Rc::clone(&bridge_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client, move || {
            let q = use_query::<GetTodo>(1u64);
            *bridge_capture.borrow_mut() = try_use_context::<QueryBridge>();
            Node::new().child(Text(move || {
                q.data()
                    .map(|t| t.title.clone())
                    .unwrap_or_else(|| "loading".to_owned())
            }))
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    assert!(all_text(&surface).contains("Before"));

    let bridge = bridge_slot.borrow().clone().expect("QueryBridge");
    let gate = transport.arm_action_gate();
    let spawned = surface.run_in_runtime(|| {
        bridge.run_optimistic_action::<RenameTodo, _>(
            RenameArgs {
                id: 1,
                title: "Committed Via Bridge".to_owned(),
                fail: false,
            },
            |tx| {
                let _ = tx.update_query::<GetTodo>(&1u64, |prev| Todo {
                    id: prev.id,
                    title: "Optimistic Bridge Preview".to_owned(),
                });
            },
        )
    });
    assert!(spawned);
    // Notice: without waiting for `poll_work` wake, `reconcile` alone already sees the flushed
    // trigger notification from `run_optimistic_action`!
    frame += 1;
    let _ = surface.reconcile(nativeview_abi::FrameId(frame));
    assert!(
        all_text(&surface).contains("Optimistic Bridge Preview"),
        "run_optimistic_action must flush dirty slots synchronously, got: {}",
        all_text(&surface)
    );

    gate.open();
    pump_settled(&mut surface, &mut frame);
    assert!(
        all_text(&surface).contains("Committed Via Bridge"),
        "got: {}",
        all_text(&surface)
    );
}
