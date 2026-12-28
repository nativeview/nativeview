//! Native unit tests for `StorageOutboxLock` (fenced lease acquire, renew, expiry takeover,
//! monotonic fencing across release, stale-token rejection), SSE-to-Realtime conversions, and
//! `BrowserDataLifecycleDriver`.

use core::cell::RefCell;
use std::collections::BTreeMap;

use nativeview_http_web::{
    attach_browser_data_lifecycle, sse_error_to_realtime, sse_event_to_realtime,
    sse_state_to_realtime, BrowserDataLifecycleDriver, SseConnectionState, SseEvent,
    SseStreamError, StorageBackend, StorageOutboxLock,
};
use nativeview_query::{
    default_tag_decoder, EntityId, EntityStore, EntityValue, ManualClock, MemoryPersister,
    MemoryRealtimeSource, MutationKind, MutationQueue, OutboxError, OutboxLock, QueryClient,
    QueryClientConfig, QueryOptions, RealtimeBridge, RealtimeBridgeConfig,
    RealtimeConnectionState, RealtimeError, Shared,
};
use nativeview_rpc::{
    procedures, BoxFuture, CborCodec, RawCall, RawReply, ReplyKind, Transport, TransportError,
};

#[derive(Default)]
struct MemStorage(RefCell<BTreeMap<String, String>>);

impl StorageBackend for MemStorage {
    fn get_item(&self, key: &str) -> Result<Option<String>, String> {
        Ok(self.0.borrow().get(key).cloned())
    }

    fn set_item(&self, key: &str, value: &str) -> Result<(), String> {
        self.0
            .borrow_mut()
            .insert(key.to_owned(), value.to_owned());
        Ok(())
    }

    fn remove_item(&self, key: &str) -> Result<(), String> {
        self.0.borrow_mut().remove(key);
        Ok(())
    }
}

#[test]
fn storage_outbox_lock_acquire_renew_expiry_takeover_and_stale_fence_rejection() {
    let lock = StorageOutboxLock::new(MemStorage::default());
    let persister = MemoryPersister::new();

    // 1. Tab A acquires lease (supports colons in owner_id cleanly!).
    let lease_a = lock
        .try_acquire("outbox:tenant1", "tab:A:1", 5_000, 1_000)
        .expect("tab A acquires");
    assert_eq!(lease_a.fencing_token, 1);
    assert_eq!(lease_a.expires_at_ms, 6_000);
    assert_eq!(lock.holder("outbox:tenant1", 2_000), Some(lease_a.clone()));

    // 2. Tab B is blocked while Tab A's lease is unexpired.
    assert!(lock
        .try_acquire("outbox:tenant1", "tab:B:2", 5_000, 5_999)
        .is_none());

    // 3. Tab A renews lease cleanly before expiry.
    let lease_a_renewed = lock
        .renew(&lease_a, 5_000, 4_000)
        .expect("tab A renews");
    assert_eq!(lease_a_renewed.fencing_token, 1);
    assert_eq!(lease_a_renewed.expires_at_ms, 9_000);

    // 4. Fenced write succeeds for active lease, fails for mismatched storage key!
    lock.write_fenced(&persister, "outbox:tenant1", &lease_a_renewed, 4_500, b"v1")
        .expect("fenced write succeeds");
    assert_eq!(
        lock.write_fenced(&persister, "other-key", &lease_a_renewed, 4_500, b"bad"),
        Err(OutboxError::LeaseLost)
    );

    // 5. After expiry (`now_ms == 9_000`), Tab A cannot renew or write; Tab B takes over with
    //    strictly higher fencing token `2`!
    assert!(lock.renew(&lease_a_renewed, 5_000, 9_000).is_none());
    assert_eq!(
        lock.write_fenced(&persister, "outbox:tenant1", &lease_a_renewed, 9_000, b"stale"),
        Err(OutboxError::LeaseLost)
    );
    let lease_b = lock
        .try_acquire("outbox:tenant1", "tab:B:2", 5_000, 9_000)
        .expect("tab B takes over after expiry");
    assert_eq!(lease_b.fencing_token, 2);

    // 6. Tab B executes `renew_and_write_fenced`; stale Tab A is rejected even at an earlier clock!
    let lease_b2 = lock
        .renew_and_write_fenced(&persister, "outbox:tenant1", &lease_b, 5_000, 10_000, b"v2")
        .expect("tab B fenced write + renew");
    assert_eq!(lease_b2.expires_at_ms, 15_000);
    assert_eq!(
        lock.write_fenced(&persister, "outbox:tenant1", &lease_a_renewed, 4_500, b"zombie"),
        Err(OutboxError::LeaseLost)
    );
    assert!(!lock.release(&lease_a_renewed));

    // 7. Releasing Tab B frees lock while keeping fencing tokens strictly monotonic (`3`).
    assert!(lock.release(&lease_b2));
    assert!(lock.holder("outbox:tenant1", 10_500).is_none());
    let lease_c = lock
        .try_acquire("outbox:tenant1", "tab:C", 5_000, 10_500)
        .expect("tab C acquires after release");
    assert_eq!(lease_c.fencing_token, 3);

    // 8. End-to-end `EntityStore` persist + adopt integration using `StorageOutboxLock`!
    let store1 = EntityStore::with_outbox(
        Shared::new(ManualClock::new(20_000)),
        MutationQueue::with_client_id(111),
    );
    let mut fields = BTreeMap::new();
    fields.insert("name".to_owned(), EntityValue::Text("Draft".into()));
    let _ = store1
        .enqueue_outbox("items", EntityId::temp("1"), MutationKind::Insert { fields })
        .unwrap();
    let l1 = lock
        .try_acquire("outbox:e2e", "tab1", 5_000, 20_000)
        .unwrap();
    store1
        .persist_outbox_fenced(&persister, "outbox:e2e", &lock, &l1)
        .unwrap();
    assert!(lock.release(&l1));

    let store2 = EntityStore::with_clock(Shared::new(ManualClock::new(21_000)));
    let adopted = store2
        .adopt_outbox(&persister, "outbox:e2e", &lock, "tab2", 5_000)
        .unwrap();
    assert!(adopted.is_some());
    assert_eq!(store2.outbox_summary().total, 1);
}

#[test]
fn sse_to_realtime_mapping_helpers_cover_all_variants() {
    assert_eq!(
        sse_state_to_realtime(SseConnectionState::Connecting),
        RealtimeConnectionState::Connecting
    );
    assert_eq!(
        sse_state_to_realtime(SseConnectionState::Connected),
        RealtimeConnectionState::Connected
    );
    assert_eq!(
        sse_state_to_realtime(SseConnectionState::Reconnecting {
            attempt: 3,
            delay_ms: 1_500,
        }),
        RealtimeConnectionState::Reconnecting {
            attempt: 3,
            delay_ms: 1_500,
        }
    );
    assert_eq!(
        sse_state_to_realtime(SseConnectionState::Paused),
        RealtimeConnectionState::Paused
    );
    assert_eq!(
        sse_state_to_realtime(SseConnectionState::Closed),
        RealtimeConnectionState::Closed
    );

    assert_eq!(
        sse_error_to_realtime(&SseStreamError::Unauthorized(401)),
        RealtimeError::Unauthorized(401)
    );
    assert_eq!(
        sse_error_to_realtime(&SseStreamError::Forbidden(403)),
        RealtimeError::Forbidden(403)
    );
    assert_eq!(
        sse_error_to_realtime(&SseStreamError::HttpStatus(503)),
        RealtimeError::HttpStatus(503)
    );
    assert_eq!(
        sse_error_to_realtime(&SseStreamError::Transport("reset".into())),
        RealtimeError::Transport("reset".into())
    );
    assert_eq!(
        sse_error_to_realtime(&SseStreamError::FrameTooLarge),
        RealtimeError::FrameTooLarge
    );

    let ev_with_id = sse_event_to_realtime(SseEvent {
        event: "invalidate".into(),
        data: "*".into(),
        id: "evt-9".into(),
        retry_ms: None,
    });
    assert_eq!(ev_with_id.event, "invalidate");
    assert_eq!(ev_with_id.data, "*");
    assert_eq!(ev_with_id.id.as_deref(), Some("evt-9"));

    let ev_no_id = sse_event_to_realtime(SseEvent {
        event: "ping".into(),
        data: String::new(),
        id: String::new(),
        retry_ms: None,
    });
    assert_eq!(ev_no_id.id, None);
}

procedures! {
    query Ping = "hw.v1.Ping/Get" (()) -> u32, ();
}

struct NoopTransport;
impl Transport for NoopTransport {
    fn call_raw<'a>(&'a self, _req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
        Box::pin(async {
            Ok(RawReply {
                http_status: 200,
                kind: ReplyKind::Ok,
                invalidated_tags: Vec::new(),
                invalidate_all: false,
                body: bytes::Bytes::new(),
            })
        })
    }
}

#[test]
fn browser_data_lifecycle_driver_coordinates_queries_outbox_and_realtime() {
    let clock = Shared::new(ManualClock::new(1_000));
    let client = QueryClient::with_clock(
        NoopTransport,
        CborCodec::default(),
        clock.clone(),
        QueryClientConfig::default(),
    );
    let h = client
        .subscribe::<Ping>(
            &(),
            QueryOptions::default()
                .stale_time_ms(0)
                .refetch_on_focus(true)
                .refetch_on_reconnect(true),
        )
        .unwrap();
    client.set_query_data::<Ping>(&(), 1).unwrap();
    clock.advance(50);

    let store = EntityStore::with_clock(clock);
    let src = Shared::new(MemoryRealtimeSource::new());
    let rt = RealtimeBridge::attach(
        &client,
        Some(store.clone()),
        Shared::clone(&src),
        default_tag_decoder(),
        RealtimeBridgeConfig::default(),
    );
    src.set_state(RealtimeConnectionState::Connected);

    let driver = BrowserDataLifecycleDriver::new(
        client.clone(),
        Some(store.clone()),
        Some(rt.clone()),
        false,
        false,
    );

    // Hidden pauses realtime while leaving outbox online.
    driver.on_hidden();
    assert_eq!(rt.state(), RealtimeConnectionState::Paused);
    assert!(!store.is_offline());

    // Offline while hidden sets outbox offline; online while still hidden clears outbox offline
    // WITHOUT prematurely resuming realtime!
    driver.on_offline();
    assert!(store.is_offline());
    driver.on_online();
    assert!(!store.is_offline());
    assert_eq!(
        rt.state(),
        RealtimeConnectionState::Paused,
        "hidden tab must keep realtime paused on online until visible"
    );

    // Becoming visible while online resumes realtime AND invalidates stale focus queries!
    let ver_before = client.read::<Ping>(h).invalidation_version;
    driver.on_focus();
    assert_eq!(rt.state(), RealtimeConnectionState::Connecting);
    src.set_state(RealtimeConnectionState::Connected);
    assert!(client.read::<Ping>(h).invalidation_version > ver_before);

    // Offline while visible pauses realtime; focus while still offline keeps realtime paused!
    driver.on_offline();
    assert!(store.is_offline());
    assert_eq!(rt.state(), RealtimeConnectionState::Paused);
    driver.on_focus();
    assert_eq!(
        rt.state(),
        RealtimeConnectionState::Paused,
        "offline tab must keep realtime paused on focus until online"
    );
    driver.on_online();
    assert!(!store.is_offline());
    assert_eq!(rt.state(), RealtimeConnectionState::Connecting);

    // Native inert guard smoke check.
    let _guard = attach_browser_data_lifecycle(client.clone(), Some(store), Some(rt));
    client.unsubscribe(h);
}
