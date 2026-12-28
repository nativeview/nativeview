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

#[test]
fn browser_data_lifecycle_driver_preserves_user_paused_realtime() {
    let clock = Shared::new(ManualClock::new(1_000));
    let client = QueryClient::with_clock(
        NoopTransport,
        CborCodec::default(),
        clock.clone(),
        QueryClientConfig::default(),
    );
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

    // User explicitly pauses realtime -> visibility & network cycles MUST keep it `Paused`!
    rt.pause();
    assert_eq!(rt.state(), RealtimeConnectionState::Paused);
    assert_eq!(src.resume_count(), 0);

    driver.on_hidden();
    assert_eq!(rt.state(), RealtimeConnectionState::Paused);
    driver.on_focus();
    assert_eq!(
        rt.state(),
        RealtimeConnectionState::Paused,
        "on_focus() must not resume a user-paused realtime bridge"
    );
    assert_eq!(src.resume_count(), 0);

    driver.on_offline();
    assert!(store.is_offline());
    assert_eq!(rt.state(), RealtimeConnectionState::Paused);
    driver.on_online();
    assert!(!store.is_offline());
    assert_eq!(
        rt.state(),
        RealtimeConnectionState::Paused,
        "on_online() must not resume a user-paused realtime bridge"
    );
    assert_eq!(src.resume_count(), 0);

    // Constructing a driver while initially hidden/offline with an already-paused bridge also
    // respects the user pause once the tab returns online and visible!
    let hidden_driver = BrowserDataLifecycleDriver::new(
        client,
        Some(store),
        Some(rt.clone()),
        true,
        true,
    );
    hidden_driver.on_focus();
    hidden_driver.on_online();
    assert_eq!(rt.state(), RealtimeConnectionState::Paused);
    assert_eq!(src.resume_count(), 0);

    // Once the user resumes manually, normal lifecycle pause/resume takes over again.
    rt.resume();
    assert_eq!(src.resume_count(), 1);
    src.set_state(RealtimeConnectionState::Connected);

    driver.on_hidden();
    assert_eq!(rt.state(), RealtimeConnectionState::Paused);
    driver.on_focus();
    assert_eq!(rt.state(), RealtimeConnectionState::Connecting);
    assert_eq!(src.resume_count(), 2);
}

#[test]
fn storage_outbox_lock_preserves_concurrent_same_lease_renewal_during_save() {
    use core::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use nativeview_query::{OutboxLockLease, PersistError, QueryPersister};

    #[derive(Clone, Default)]
    struct SharedMemStorage(Arc<Mutex<BTreeMap<String, String>>>);

    impl StorageBackend for SharedMemStorage {
        fn get_item(&self, key: &str) -> Result<Option<String>, String> {
            Ok(self
                .0
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(key)
                .cloned())
        }

        fn set_item(&self, key: &str, value: &str) -> Result<(), String> {
            self.0
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(key.to_owned(), value.to_owned());
            Ok(())
        }

        fn remove_item(&self, key: &str) -> Result<(), String> {
            self.0
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(key);
            Ok(())
        }
    }

    struct RenewingPersister {
        inner: MemoryPersister,
        lock: StorageOutboxLock<SharedMemStorage>,
        lease: Mutex<Option<OutboxLockLease>>,
        renew_now_ms: AtomicU64,
        renew_ttl_ms: AtomicU64,
    }

    impl QueryPersister for RenewingPersister {
        fn load(&self, key: &str) -> Result<Option<Vec<u8>>, PersistError> {
            self.inner.load(key)
        }

        fn save(&self, key: &str, bytes: &[u8]) -> Result<(), PersistError> {
            self.inner.save(key, bytes)?;
            if let Some(ref lease) = *self.lease.lock().unwrap_or_else(|e| e.into_inner()) {
                let renewed = self
                    .lock
                    .renew(
                        lease,
                        self.renew_ttl_ms.load(Ordering::Relaxed),
                        self.renew_now_ms.load(Ordering::Relaxed),
                    )
                    .expect("concurrent same-lease renewal during save");
                assert_eq!(renewed.fencing_token, lease.fencing_token);
            }
            Ok(())
        }

        fn remove(&self, key: &str) -> Result<(), PersistError> {
            self.inner.remove(key)
        }
    }

    let storage = SharedMemStorage::default();
    let lock = StorageOutboxLock::new(storage);
    let persister = RenewingPersister {
        inner: MemoryPersister::new(),
        lock: lock.clone(),
        lease: Mutex::new(None),
        renew_now_ms: AtomicU64::new(5_000),
        renew_ttl_ms: AtomicU64::new(20_000),
    };

    // 1. `write_fenced`: concurrent renewal sets `expires_at_ms = 25_000` during `save()`;
    //    `write_fenced` MUST preserve `25_000` instead of overwriting with stale `6_000`!
    let lease = lock
        .try_acquire("outbox:concurrent", "tab-1", 5_000, 1_000)
        .expect("acquire");
    assert_eq!(lease.expires_at_ms, 6_000);
    *persister.lease.lock().unwrap_or_else(|e| e.into_inner()) = Some(lease.clone());

    lock.write_fenced(&persister, "outbox:concurrent", &lease, 2_000, b"payload-1")
        .expect("write_fenced succeeds");
    assert_eq!(
        lock.holder("outbox:concurrent", 2_000)
            .expect("holder")
            .expires_at_ms,
        25_000,
        "write_fenced must preserve concurrent same-lease expires_at_ms renewal"
    );

    // 2. `renew_and_write_fenced`: concurrent renewal extends `expires_at_ms = 40_000` during
    //    `save()` while our call only requested `now(3_000) + ttl(5_000) = 8_000`; `40_000` MUST
    //    be preserved in both stored record and returned lease!
    persister.renew_now_ms.store(20_000, Ordering::Relaxed);
    persister.renew_ttl_ms.store(20_000, Ordering::Relaxed);
    let updated = lock
        .renew_and_write_fenced(
            &persister,
            "outbox:concurrent",
            &lease,
            5_000,
            3_000,
            b"payload-2",
        )
        .expect("renew_and_write_fenced succeeds");
    assert_eq!(
        updated.expires_at_ms, 40_000,
        "renew_and_write_fenced must not regress a concurrent same-lease renewal"
    );
    assert_eq!(
        lock.holder("outbox:concurrent", 3_000)
            .expect("holder after renew_and_write_fenced")
            .expires_at_ms,
        40_000
    );
}
