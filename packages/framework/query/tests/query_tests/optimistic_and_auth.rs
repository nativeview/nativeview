//! Comprehensive tests for `QuerySnapshot::optimistic_count` / `is_optimistic()`,
//! `OptimisticTx::{upsert_query, seed_query}`, `ActionKey`, `OptimisticAction`, and centralized
//! `QueryClient::notify_unauthorized` 401 storm deduplication & stale-epoch guards.

use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll, Waker};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use nativeview_query::{
    ActionKey, Entity, EntityId, EntityOptimisticTx, EntityStore, ManualClock, OptimisticAction,
    OptimisticTx, QueryClient, QueryClientConfig, QueryOptions, RecordKey, Shared,
    UnauthorizedEvent, UnauthorizedSource,
};
use nativeview_rpc::{
    procedures, BoxFuture, CallReply, CborCodec, Procedure, RawCall, RawReply, ReplyKind,
    RpcCodec, RpcError, RpcStatus, Tag64, Transport, TransportError,
};
use nativeview_test_support::count_allocs;

use crate::{block_on, DemoErr, GetItem, Item, ListItems, RenameInput, RenameItem, ScriptedTransport};

#[derive(Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct NonCloneDetail {
    #[n(0)]
    id: u64,
    #[n(1)]
    label: String,
}

procedures! {
    query GetNonClone = "opt.v1.Items/GetNonClone" (u64) -> NonCloneDetail, DemoErr,
        tags |id, sink| {
            sink.push(Tag64::keyed("nc", *id));
        };
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct BoardItem {
    id: String,
    title: String,
}

impl Entity for BoardItem {
    const TABLE: &'static str = "board_items";

    fn entity_id(&self) -> EntityId {
        EntityId::new(self.id.clone())
    }
}

impl OptimisticAction<CborCodec> for RenameItem {
    fn action_key(args: &Self::Args) -> ActionKey {
        ActionKey::record("board_items", &args.id.to_string())
    }

    fn apply_optimistic(args: &Self::Args, tx: &mut OptimisticTx<'_, CborCodec>) {
        let title = args.title.clone();
        let id = args.id;
        let _ = tx.upsert_query::<GetItem>(&id, move |cur| Item {
            id,
            title: title.clone(),
            closed: cur.is_some_and(|c| c.closed),
        });
    }

    fn apply_entity_optimistic(args: &Self::Args, tx: &mut EntityOptimisticTx<'_>) {
        let title = args.title.clone();
        tx.patch::<BoardItem>(args.id.to_string(), move |item| {
            item.title = title.clone();
        });
    }
}

#[test]
fn optimistic_count_overlapping_mutations_and_upsert_seed_on_unloaded_slots() {
    let clock = Shared::new(ManualClock::new(1_000));
    let client = QueryClient::with_clock(
        ScriptedTransport::default(),
        CborCodec::default(),
        clock,
        QueryClientConfig::default(),
    );

    let wakes = Arc::new(AtomicUsize::new(0));
    let w_cb = Arc::clone(&wakes);
    let _wt = client.set_wake_callback(Shared::new(move || {
        w_cb.fetch_add(1, Ordering::Relaxed);
    }));

    // 1. `seed_query` works on a completely unloaded slot and accepts non-`Clone` outputs.
    let h_nc_seed = client.apply_optimistic(|tx| {
        tx.seed_query::<GetNonClone>(
            &7,
            NonCloneDetail {
                id: 7,
                label: "Draft Seed".into(),
            },
        )
        .unwrap();
    });
    assert_eq!(h_nc_seed.touched_count(), 1);
    let h_nc = client
        .subscribe::<GetNonClone>(&7, QueryOptions::default())
        .unwrap();
    let snap_nc = client.read::<GetNonClone>(h_nc);
    assert!(snap_nc.is_optimistic());
    assert_eq!(snap_nc.optimistic_count, 1);
    assert_eq!(snap_nc.data.as_ref().unwrap().label, "Draft Seed");
    assert!(snap_nc.is_stale, "uncommitted optimistic seed stays stale until server commit");

    // Rolling back `seed_query` on an unloaded slot cleanly resets data -> None and wakes UI.
    let before_rb = wakes.load(Ordering::Relaxed);
    client.rollback_optimistic(&h_nc_seed);
    assert!(wakes.load(Ordering::Relaxed) > before_rb);
    let snap_nc_after = client.read::<GetNonClone>(h_nc);
    assert!(!snap_nc_after.is_optimistic());
    assert_eq!(snap_nc_after.optimistic_count, 0);
    assert!(snap_nc_after.data.is_none());
    assert!(snap_nc_after.is_pending());

    // 2. `upsert_query` on unloaded slot + stacked `update_query` + partial rollback keeps sibling!
    let opt_create = client.apply_optimistic(|tx| {
        tx.upsert_query::<GetItem>(&99, |cur| {
            assert!(cur.is_none(), "unloaded slot passes None to upsert_query");
            Item {
                id: 99,
                title: "Created Draft".into(),
                closed: false,
            }
        })
        .unwrap();
    });
    let h99 = client
        .subscribe::<GetItem>(&99, QueryOptions::default())
        .unwrap();
    let s1 = client.read::<GetItem>(h99);
    assert!(s1.is_optimistic());
    assert_eq!(s1.optimistic_count, 1);
    assert_eq!(s1.data.as_ref().unwrap().title, "Created Draft");

    // Stack a second overlapping optimistic mutation (`update_query`) on top of the seeded slot!
    let opt_close = client.apply_optimistic(|tx| {
        tx.update_query::<GetItem>(&99, |item| Item {
            closed: true,
            ..item.clone()
        })
        .unwrap();
    });
    let s2 = client.read::<GetItem>(h99);
    assert_eq!(s2.optimistic_count, 2);
    assert_eq!(s2.data.as_ref().unwrap().title, "Created Draft");
    assert!(s2.data.as_ref().unwrap().closed);

    // Partial rollback of `opt_close` preserves `opt_create` intact!
    client.rollback_optimistic(&opt_close);
    let s3 = client.read::<GetItem>(h99);
    assert_eq!(s3.optimistic_count, 1);
    assert!(s3.is_optimistic());
    assert_eq!(s3.data.as_ref().unwrap().title, "Created Draft");
    assert!(!s3.data.as_ref().unwrap().closed);

    // Settling `opt_create` keeps it visible until post-action refetch commits server truth.
    let to_refetch = client.settle_optimistic(&opt_create);
    assert_eq!(to_refetch, vec![h99]);
    let s_settled_pending = client.read::<GetItem>(h99);
    assert!(s_settled_pending.is_optimistic());
    assert_eq!(s_settled_pending.data.as_ref().unwrap().title, "Created Draft");

    let (ticket, _) = client.begin_fetch_for::<GetItem>(h99).unwrap();
    let srv_item = Item {
        id: 99,
        title: "Server Confirmed".into(),
        closed: false,
    };
    let mut raw = Vec::new();
    CborCodec::default().encode_into(&srv_item, &mut raw).unwrap();
    assert!(client.complete_fetch::<GetItem>(
        ticket,
        Ok(CallReply {
            value: srv_item,
            raw_body: Bytes::from(raw),
            invalidated_tags: Vec::new(),
            invalidate_all: false,
        })
    ));
    let s_final = client.read::<GetItem>(h99);
    assert!(!s_final.is_optimistic());
    assert_eq!(s_final.optimistic_count, 0);
    assert_eq!(s_final.data.as_ref().unwrap().title, "Server Confirmed");
}

#[test]
fn action_key_const_hashing_zero_alloc_and_optimistic_action_execution() {
    const KEY_A: ActionKey = ActionKey::from_str("tasks:rename");
    assert_ne!(KEY_A, ActionKey::ALL);
    assert_eq!(ActionKey::from_u64(42).raw(), 42);
    assert_eq!(ActionKey::from(42u64), ActionKey::from_u64(42));
    assert_eq!(ActionKey::from(42u32), ActionKey::from_u64(42));
    assert_eq!(ActionKey::from(-1i64).raw(), u64::MAX);
    assert_eq!(ActionKey::from("tasks:rename"), KEY_A);
    let eid = EntityId::new("tasks:rename");
    assert_eq!(ActionKey::from(&eid), KEY_A);
    let rk = RecordKey::new("tasks", "42");
    assert_eq!(ActionKey::from(&rk), ActionKey::record("tasks", "42"));
    // Length-delimited record key prevents boundary collision (`a_b`/`c` vs `a`/`b_c`).
    assert_ne!(ActionKey::record("a_b", "c"), ActionKey::record("a", "b_c"));
    assert_ne!(ActionKey::of(&("tasks", 1u64)), ActionKey::of(&("tasks", 2u64)));

    // Positive control + 0-alloc guard on `ActionKey::record` and `ActionKey::of`.
    let (_, pos) = count_allocs(|| {
        let _s = String::from("probe");
    });
    assert!(pos > 0);
    let (_, allocs) = count_allocs(|| {
        let _ = ActionKey::record("board_items", "item-123");
        let _ = ActionKey::of(&123u64);
        let _ = ActionKey::from_str("board_items:123");
    });
    assert_eq!(allocs, 0, "ActionKey hashing must allocate 0 bytes");

    // End-to-end `OptimisticAction` executing against both `QueryClient` and `EntityStore`.
    let clock = Shared::new(ManualClock::new(2_000));
    let transport = ScriptedTransport::default();
    let client = QueryClient::with_clock(
        transport.clone(),
        CborCodec::default(),
        clock.clone(),
        QueryClientConfig::default(),
    );
    let store = EntityStore::with_clock(clock);
    store.upsert(BoardItem {
        id: "5".into(),
        title: "Original".into(),
    });
    let h = client.subscribe::<GetItem>(&5, QueryOptions::default()).unwrap();

    // 1. Domain error rolls back BOTH query cache and EntityStore overlays!
    transport.action_fail.store(1, Ordering::Relaxed);
    let input = RenameInput {
        id: 5,
        title: "Renamed".into(),
    };
    assert_eq!(RenameItem::action_key(&input), ActionKey::record("board_items", "5"));
    let err = block_on(client.execute_optimistic_action_with_entities::<RenameItem>(&input, &store));
    assert!(err.is_err());
    assert!(client.read::<GetItem>(h).data.is_none());
    assert_eq!(store.get::<BoardItem>("5").unwrap().title, "Original");

    // 2. Success settles both cleanly and `clock()` matches configured clock.
    assert_eq!(client.clock().now_ms(), 2_000);
    transport.action_fail.store(0, Ordering::Relaxed);
    let (reply, refetch) =
        block_on(client.execute_optimistic_action_with_entities::<RenameItem>(&input, &store))
            .expect("rename ok");
    assert_eq!(reply.value.title, "Renamed");
    assert!(refetch.contains(&h));
    assert_eq!(store.get::<BoardItem>("5").unwrap().title, "Original");
    assert!(!store.record_status::<BoardItem>("5").is_optimistic);
}

#[derive(Clone)]
struct Controllable401Transport {
    gate: Arc<Mutex<Vec<Arc<AtomicBool>>>>,
    force_401: Arc<AtomicBool>,
}

impl Controllable401Transport {
    fn new() -> Self {
        Self {
            gate: Arc::new(Mutex::new(Vec::new())),
            force_401: Arc::new(AtomicBool::new(true)),
        }
    }

    fn release_all(&self) {
        for flag in self.gate.lock().expect("gate lock").drain(..) {
            flag.store(true, Ordering::Release);
        }
    }
}

struct GateFuture {
    ready: Arc<AtomicBool>,
    return_401: bool,
}

impl Future for GateFuture {
    type Output = Result<RawReply, TransportError>;

    fn poll(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Self::Output> {
        if !self.ready.load(Ordering::Acquire) {
            return Poll::Pending;
        }
        if self.return_401 {
            Poll::Ready(Ok(RawReply {
                http_status: 401,
                kind: ReplyKind::Protocol,
                invalidated_tags: Vec::new(),
                invalidate_all: false,
                body: Bytes::from_static(
                    br#"{"code":"unauthenticated","message":"session expired"}"#,
                ),
            }))
        } else {
            let item = Item {
                id: 1,
                title: "Fresh".into(),
                closed: false,
            };
            let mut body = Vec::new();
            CborCodec::default()
                .encode_into(&item, &mut body)
                .expect("encode item");
            Poll::Ready(Ok(RawReply {
                http_status: 200,
                kind: ReplyKind::Ok,
                invalidated_tags: Vec::new(),
                invalidate_all: false,
                body: Bytes::from(body),
            }))
        }
    }
}

impl Transport for Controllable401Transport {
    fn call_raw<'a>(&'a self, _req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
        let ready = Arc::new(AtomicBool::new(false));
        self.gate.lock().expect("gate lock").push(Arc::clone(&ready));
        let return_401 = self.force_401.load(Ordering::Acquire);
        Box::pin(GateFuture { ready, return_401 })
    }
}

#[test]
fn unauthorized_storm_deduplicates_per_clear_epoch_and_ignores_stale_401s() {
    let clock = Shared::new(ManualClock::new(1_000));
    let transport = Controllable401Transport::new();
    let client = QueryClient::with_clock(
        transport.clone(),
        CborCodec::default(),
        clock,
        QueryClientConfig::default(),
    );

    let events: Arc<Mutex<Vec<UnauthorizedEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let ev_cb = Arc::clone(&events);
    let client_for_cb = client.clone();
    let clear_on_first = Arc::new(AtomicBool::new(false));
    let clear_flag = Arc::clone(&clear_on_first);

    let tok = client.set_unauthorized_callback(Shared::new(move |ev| {
        ev_cb.lock().unwrap().push(ev);
        if clear_flag.load(Ordering::Acquire) {
            // Must NOT deadlock when calling `client.clear()` synchronously inside the callback!
            client_for_cb.clear();
        }
    }));

    // 1. Storm of 5 concurrent 401s across Query, Action, Realtime, Outbox in epoch 0 -> fires ONCE!
    let h1 = client.subscribe::<GetItem>(&1, QueryOptions::default()).unwrap();
    let h2 = client.subscribe::<GetItem>(&2, QueryOptions::default()).unwrap();
    let (t1, _) = client.begin_fetch_for::<GetItem>(h1).unwrap();
    let (t2, _) = client.begin_fetch_for::<GetItem>(h2).unwrap();

    let unauth_err = || RpcError::Protocol {
        status: RpcStatus::Unauthenticated,
        message: "expired".into(),
    };
    assert!(client.complete_fetch::<GetItem>(t1, Err(unauth_err())));
    assert!(client.complete_fetch::<GetItem>(t2, Err(unauth_err())));
    assert!(!client.notify_unauthorized(UnauthorizedSource::Realtime, 0));
    assert!(!client.notify_unauthorized(UnauthorizedSource::Outbox, 0));

    let act_input = RenameInput {
        id: 1,
        title: "X".into(),
    };
    let mut act_fut = std::pin::pin!(client.execute_action::<RenameItem>(&act_input));
    let waker = Waker::noop();
    let mut cx = Context::from_waker(waker);
    assert!(act_fut.as_mut().poll(&mut cx).is_pending());
    transport.release_all();
    let act_res = match act_fut.as_mut().poll(&mut cx) {
        Poll::Ready(r) => r,
        Poll::Pending => panic!("action should finish after gate release"),
    };
    assert!(matches!(
        act_res,
        Err(RpcError::Protocol {
            status: RpcStatus::Unauthenticated,
            ..
        })
    ));

    assert_eq!(
        events.lock().unwrap().len(),
        1,
        "5 concurrent 401s in one clear_epoch must invoke callback exactly ONCE"
    );
    assert_eq!(
        events.lock().unwrap()[0],
        UnauthorizedEvent {
            source: UnauthorizedSource::Query(GetItem::ID),
            status: RpcStatus::Unauthenticated,
            clear_epoch: 0,
        }
    );

    // 2. Start an in-flight action in epoch 0, then `client.clear()` bumps epoch 0 -> 1.
    //    When that pre-clear 401 finishes, it MUST be ignored in epoch 1!
    let stale_input = RenameInput {
        id: 2,
        title: "Stale".into(),
    };
    let mut stale_act = std::pin::pin!(client.execute_action::<RenameItem>(&stale_input));
    assert!(stale_act.as_mut().poll(&mut cx).is_pending());
    let h_list = client.subscribe::<ListItems>(&1, QueryOptions::default()).unwrap();
    let (t_stale, _) = client.begin_fetch_for::<ListItems>(h_list).unwrap();

    client.clear();
    assert_eq!(client.clear_epoch(), 1);

    // Late pre-clear query completion is rejected by epoch guard and does not notify.
    assert!(!client.complete_fetch::<ListItems>(t_stale, Err(unauth_err())));
    // Late pre-clear action completion carries start_clear_epoch == 0 != 1 -> ignored!
    transport.release_all();
    assert!(matches!(
        stale_act.as_mut().poll(&mut cx),
        Poll::Ready(Err(RpcError::Protocol {
            status: RpcStatus::Unauthenticated,
            ..
        }))
    ));
    // Direct stale-epoch notify is also ignored!
    assert!(!client.notify_unauthorized(UnauthorizedSource::Realtime, 0));
    assert_eq!(
        events.lock().unwrap().len(),
        1,
        "stale epoch-0 401s must NEVER fire in epoch 1"
    );

    // 3. A fresh epoch-1 401 fires ONCE, and calling `clear()` synchronously inside it bumps to 2!
    clear_on_first.store(true, Ordering::Release);
    assert!(client.notify_unauthorized(UnauthorizedSource::Outbox, 1));
    assert_eq!(events.lock().unwrap().len(), 2);
    assert_eq!(events.lock().unwrap()[1].source, UnauthorizedSource::Outbox);
    assert_eq!(events.lock().unwrap()[1].clear_epoch, 1);
    assert_eq!(client.clear_epoch(), 2);

    // Detaching callback stops further notifications.
    client.clear_unauthorized_callback(tok);
    assert!(!client.notify_unauthorized(UnauthorizedSource::Realtime, 2));
    assert_eq!(events.lock().unwrap().len(), 2);
}

#[test]
fn optimistic_action_on_settled_commits_server_truth_before_retiring_overlay() {
    use nativeview_rpc::procedures;

    procedures! {
        action CommitBoardItem = "opt.v1.Board/Commit" (RenameInput) -> Item, DemoErr;
    }

    impl OptimisticAction<CborCodec> for CommitBoardItem {
        fn apply_entity_optimistic(
            args: &Self::Args,
            tx: &mut nativeview_query::EntityOptimisticTx<'_>,
        ) {
            tx.insert(BoardItem {
                id: args.id.to_string(),
                title: format!("Optimistic:{}", args.title),
            });
        }

        fn on_settled(
            _args: &Self::Args,
            output: &Self::Output,
            entities: &nativeview_query::EntityStore,
        ) {
            // Must run while overlay is still active (zero flicker before overlay retires!).
            assert!(
                entities
                    .record_status::<BoardItem>(&output.id.to_string())
                    .is_optimistic
            );
            entities.upsert(BoardItem {
                id: output.id.to_string(),
                title: format!("Confirmed:{}", output.title),
            });
        }
    }

    struct CommitTransport;
    impl Transport for CommitTransport {
        fn call_raw<'a>(&'a self, req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
            Box::pin(async move {
                let input: RenameInput = CborCodec::default().decode_bounded(&req.body).unwrap();
                let mut body = Vec::new();
                CborCodec::default()
                    .encode_into(
                        &Item {
                            id: input.id,
                            title: input.title,
                            closed: false,
                        },
                        &mut body,
                    )
                    .unwrap();
                Ok(RawReply {
                    http_status: 200,
                    kind: ReplyKind::Ok,
                    invalidated_tags: Vec::new(),
                    invalidate_all: false,
                    body: Bytes::from(body),
                })
            })
        }
    }

    let clock = Shared::new(ManualClock::new(1_000));
    let client = QueryClient::with_clock(
        CommitTransport,
        CborCodec::default(),
        clock,
        QueryClientConfig::default(),
    );
    let store = nativeview_query::EntityStore::with_clock(client.clock());
    let input = RenameInput {
        id: 42,
        title: "Shipped".into(),
    };
    let (reply, _) =
        block_on(client.execute_optimistic_action_with_entities::<CommitBoardItem>(&input, &store))
            .expect("commit ok");
    assert_eq!(reply.value.title, "Shipped");
    assert_eq!(
        store.get::<BoardItem>("42").unwrap().title,
        "Confirmed:Shipped"
    );
    assert!(!store.record_status::<BoardItem>("42").is_optimistic);
}
