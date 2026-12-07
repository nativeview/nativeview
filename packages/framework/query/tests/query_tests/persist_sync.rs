//! Integration, edge-case, race-condition, and `CountingAlloc` tests for offline query
//! persistence (`NVQP` v1) and multi-tab cache synchronization (`NVQB` v1).

use std::sync::atomic::{AtomicUsize, Ordering};

use nativeview_query::persist::{
    buster_hash, decode_persist_envelope, encode_persist_envelope, MemoryPersister, PersistConfig,
    PersistError, QueryPersister, MAX_PERSIST_ENVELOPE_BYTES, MAX_PERSIST_PAYLOAD_BYTES,
    NVQP_MAGIC, NVQP_VERSION,
};
use nativeview_query::sync::{
    decode_sync_packet, encode_sync_packet, with_encoded_sync_packet, MemoryBroadcastBus,
    QuerySyncBridge, SyncError, SyncMessage, SyncMessageRef, MAX_SYNC_ARGS_BYTES,
    MAX_SYNC_FUTURE_SKEW_MS, MAX_SYNC_TAGS, NVQB_MAGIC, NVQB_VERSION,
};
use nativeview_query::{
    DehydrateCursor, DehydrateError, ManualClock, QueryClient, QueryClientConfig, QueryOptions,
    Shared,
};
use nativeview_rpc::{CborCodec, Procedure, RpcError, RpcStatus, Tag64};

use crate::{block_on, DemoErr, GetItem, Item, ListItems, RenameInput, RenameItem, ScriptedTransport};

fn make_client(
    clock: Shared<ManualClock>,
    transport: ScriptedTransport,
) -> QueryClient<ScriptedTransport, CborCodec> {
    QueryClient::with_clock(
        transport,
        CborCodec::default(),
        clock,
        QueryClientConfig::default(),
    )
}

#[derive(Clone)]
struct DomainErrTransport {
    body: bytes::Bytes,
}

impl nativeview_rpc::Transport for DomainErrTransport {
    fn call_raw<'a>(
        &'a self,
        _req: nativeview_rpc::RawCall,
    ) -> nativeview_rpc::BoxFuture<'a, Result<nativeview_rpc::RawReply, nativeview_rpc::TransportError>>
    {
        let body = self.body.clone();
        Box::pin(async move {
            Ok(nativeview_rpc::RawReply {
                http_status: 422,
                kind: nativeview_rpc::ReplyKind::Domain,
                invalidated_tags: Vec::new(),
                invalidate_all: false,
                body,
            })
        })
    }
}

#[test]
fn persist_roundtrip_offline_age_adjustment_and_stale_revalidation() {
    let clock_a = Shared::new(ManualClock::new(10_000));
    let client_a = make_client(Shared::clone(&clock_a), ScriptedTransport::default());
    let h_a = client_a
        .subscribe::<GetItem>(&1, QueryOptions::default().stale_time_ms(5_000))
        .unwrap();
    block_on(client_a.fetch_handle::<GetItem>(h_a)).unwrap();
    let expected = client_a.read::<GetItem>(h_a).data.unwrap();

    // Advance 2s before persisting (`entry.age_ms = 2_000`, `saved_at_ms = 12_000`).
    clock_a.advance(2_000);
    let persister = MemoryPersister::new();
    let cfg = PersistConfig::new("app.cache.v1", "schema-v1", 60_000);
    let written = client_a.persist_to(&persister, &cfg).unwrap();
    assert!(written > 33);
    assert_eq!(persister.len(), 1);

    // Boot client B 2s later (`t = 14_000`): total age = 2_000 + 2_000 = 4_000 < stale_time 5_000.
    let clock_b = Shared::new(ManualClock::new(14_000));
    let transport_b = ScriptedTransport::default();
    let client_b = make_client(Shared::clone(&clock_b), transport_b.clone());
    assert_eq!(client_b.restore_from(&persister, &cfg).unwrap(), 1);

    let h_b = client_b
        .subscribe::<GetItem>(&1, QueryOptions::default().stale_time_ms(5_000))
        .unwrap();
    let snap_b = client_b.read::<GetItem>(h_b);
    assert_eq!(snap_b.data.as_deref(), Some(expected.as_ref()));
    assert!(!snap_b.is_stale, "4000ms total age must stay fresh under 5000ms stale_time");
    assert!(!client_b.needs_fetch(h_b));
    assert_eq!(transport_b.calls.load(Ordering::Relaxed), 0);

    // Boot client C 3s after save (`t = 15_000`): total age = 2_000 + 3_000 = 5_000 >= stale_time 5_000.
    // Even though `hydration_grace_ms` defaults to 5_000ms, offline restore MUST NOT hide staleness!
    let clock_c = Shared::new(ManualClock::new(15_000));
    let client_c = make_client(Shared::clone(&clock_c), ScriptedTransport::default());
    assert_eq!(client_c.restore_from(&persister, &cfg).unwrap(), 1);

    let h_c = client_c
        .subscribe::<GetItem>(&1, QueryOptions::default().stale_time_ms(5_000))
        .unwrap();
    let snap_c = client_c.read::<GetItem>(h_c);
    assert_eq!(
        snap_c.data.as_deref(),
        Some(expected.as_ref()),
        "stale offline cache must still render immediately"
    );
    assert!(
        snap_c.is_stale,
        "offline-restored entry past stale_time_ms must trigger background revalidation"
    );
    assert!(client_c.needs_fetch(h_c));

    // Restoring from an empty/removed key returns Ok(0).
    persister.remove(&cfg.key).unwrap();
    assert!(persister.is_empty());
    assert_eq!(client_c.restore_from(&persister, &cfg).unwrap(), 0);
}

#[test]
fn persist_rejects_buster_mismatch_expiry_clock_skew_and_corrupt_envelopes() {
    let clock = Shared::new(ManualClock::new(50_000));
    let client = make_client(Shared::clone(&clock), ScriptedTransport::default());
    client
        .set_query_data::<GetItem>(
            &1,
            Item {
                id: 1,
                title: "Cached".into(),
                closed: false,
            },
        )
        .unwrap();

    let blob = client.persist_bytes("v1.0", 10_000).unwrap();

    // Verify zero-copy envelope header fields.
    let env = decode_persist_envelope(&blob).unwrap();
    assert_eq!(env.buster_hash, buster_hash("v1.0"));
    assert_eq!(env.saved_at_ms, 50_000);
    assert_eq!(env.max_age_ms, 10_000);

    // 1. Buster mismatch.
    let fresh = make_client(Shared::new(ManualClock::new(51_000)), ScriptedTransport::default());
    assert_eq!(
        fresh.restore_persisted_bytes(&blob, "v2.0"),
        Err(PersistError::BusterMismatch)
    );

    // 2. Expired snapshot (`elapsed = 10_001 > 10_000`).
    let expired_client = make_client(
        Shared::new(ManualClock::new(60_001)),
        ScriptedTransport::default(),
    );
    assert_eq!(
        expired_client.restore_persisted_bytes(&blob, "v1.0"),
        Err(PersistError::Expired {
            age_ms: 10_001,
            max_age_ms: 10_000,
        })
    );

    // 2b. `restore_from` enforces stricter `cfg.max_age_ms` cap than envelope.
    let persister = MemoryPersister::new();
    persister.save("k", &blob).unwrap();
    let cap_client = make_client(
        Shared::new(ManualClock::new(55_000)),
        ScriptedTransport::default(),
    );
    let tight_cfg = PersistConfig::new("k", "v1.0", 2_000);
    assert_eq!(
        cap_client.restore_from(&persister, &tight_cfg),
        Err(PersistError::Expired {
            age_ms: 5_000,
            max_age_ms: 2_000,
        })
    );

    // 3. Clock skew (`saved_at_ms > now_ms` and negative `saved_at_ms`).
    let skewed_client = make_client(
        Shared::new(ManualClock::new(49_999)),
        ScriptedTransport::default(),
    );
    assert_eq!(
        skewed_client.restore_persisted_bytes(&blob, "v1.0"),
        Err(PersistError::ClockSkew {
            saved_at_ms: 50_000,
            now_ms: 49_999,
        })
    );
    let neg_blob = encode_persist_envelope("v1.0", -5, 10_000, env.payload).unwrap();
    assert_eq!(
        fresh.restore_persisted_bytes(&neg_blob, "v1.0"),
        Err(PersistError::ClockSkew {
            saved_at_ms: -5,
            now_ms: 51_000,
        })
    );

    // 4. Corrupt / bad magic / unknown version / truncated / trailing bytes.
    assert_eq!(decode_persist_envelope(&[]), Err(PersistError::Truncated));
    assert_eq!(decode_persist_envelope(b"BAD!"), Err(PersistError::InvalidMagic));
    let mut bad_magic = blob.clone();
    bad_magic[0] = b'X';
    assert_eq!(decode_persist_envelope(&bad_magic), Err(PersistError::InvalidMagic));

    let mut bad_ver = blob.clone();
    bad_ver[4] = NVQP_VERSION + 1;
    assert_eq!(
        decode_persist_envelope(&bad_ver),
        Err(PersistError::UnsupportedVersion(NVQP_VERSION + 1))
    );

    let truncated = &blob[..blob.len() - 1];
    assert_eq!(decode_persist_envelope(truncated), Err(PersistError::Truncated));

    let mut trailing = blob.clone();
    trailing.push(0xFF);
    assert_eq!(
        decode_persist_envelope(&trailing),
        Err(PersistError::TrailingBytes(1))
    );

    // 5. Corrupt inner NV0Q payload inside valid NVQP envelope.
    let bad_inner = encode_persist_envelope("v1.0", 50_000, 10_000, b"NOT_NV0Q").unwrap();
    assert!(matches!(
        fresh.restore_persisted_bytes(&bad_inner, "v1.0"),
        Err(PersistError::Dehydrate(_))
    ));
}

#[test]
fn persist_fill_only_monotonic_and_excludes_transient_errors_and_stream_pending() {
    let clock = Shared::new(ManualClock::new(10_000));
    let client_a = make_client(Shared::clone(&clock), ScriptedTransport::default());

    // Slot 1: settled Ok.
    client_a
        .set_query_data::<GetItem>(
            &1,
            Item {
                id: 1,
                title: "Offline v1".into(),
                closed: false,
            },
        )
        .unwrap();
    // Slot 2: transient ProtocolErr (must NEVER be persisted).
    let h2 = client_a
        .subscribe::<GetItem>(&2, QueryOptions::default())
        .unwrap();
    let (t2, _) = client_a.begin_fetch(h2).unwrap();
    client_a.complete_fetch::<GetItem>(
        t2,
        Err(RpcError::Protocol {
            status: RpcStatus::Unavailable,
            message: "offline".into(),
        }),
    );
    // Slot 3: DomainErr (populated via raw NV0Q hydration so RawErrorWire::Domain is stored;
    // excluded by default, opt-in via PersistConfig::with_domain_errors(true)).
    let mut domain_body = Vec::new();
    use nativeview_rpc::RpcCodec as _;
    CborCodec::default()
        .encode_into(&DemoErr::Rejected, &mut domain_body)
        .unwrap();
    let domain_transport = DomainErrTransport {
        body: bytes::Bytes::from(domain_body),
    };
    let domain_src = QueryClient::with_clock(
        domain_transport,
        CborCodec::default(),
        clock.clone(),
        QueryClientConfig::default(),
    );
    let h3_src = domain_src
        .subscribe::<GetItem>(&3, QueryOptions::default())
        .unwrap();
    assert!(block_on(domain_src.fetch_handle::<GetItem>(h3_src)).is_err());
    // Default persist_bytes excludes DomainErr.
    let domain_default_blob = domain_src.persist_bytes("b1", 60_000).unwrap();
    let dst_no_domain = make_client(Shared::clone(&clock), ScriptedTransport::default());
    assert_eq!(
        dst_no_domain
            .restore_persisted_bytes(&domain_default_blob, "b1")
            .unwrap(),
        0,
        "DomainErr must be excluded from offline persistence by default"
    );
    // Opt-in via PersistConfig::with_domain_errors(true) persists and restores DomainErr cleanly.
    let domain_persister = MemoryPersister::new();
    let domain_cfg = PersistConfig::new("dom.cache", "b1", 60_000).with_domain_errors(true);
    domain_src
        .persist_to(&domain_persister, &domain_cfg)
        .unwrap();
    let dst_with_domain = make_client(Shared::clone(&clock), ScriptedTransport::default());
    assert_eq!(
        dst_with_domain
            .restore_from(&domain_persister, &domain_cfg)
            .unwrap(),
        1
    );
    let hd3 = dst_with_domain
        .subscribe::<GetItem>(&3, QueryOptions::default())
        .unwrap();
    assert!(matches!(
        dst_with_domain.read::<GetItem>(hd3).error.as_deref(),
        Some(RpcError::Domain {
            error: DemoErr::Rejected,
            ..
        })
    ));
    // Slot 4: pending (unsettled) — must NOT be persisted.
    let h4 = client_a
        .subscribe::<GetItem>(&4, QueryOptions::default())
        .unwrap();

    // Default persist_bytes includes ONLY slot 1 (Ok).
    let blob = client_a.persist_bytes("b1", 60_000).unwrap();

    // Client B already has fresher in-memory data for slot 1 -> fill-only monotonic guard MUST NOT
    // clobber it!
    let client_b = make_client(Shared::clone(&clock), ScriptedTransport::default());
    let hb1 = client_b
        .set_query_data::<GetItem>(
            &1,
            Item {
                id: 1,
                title: "Live Fresher".into(),
                closed: true,
            },
        )
        .unwrap();
    assert_eq!(client_b.restore_persisted_bytes(&blob, "b1").unwrap(), 0);
    assert_eq!(
        client_b.read::<GetItem>(hb1).data.unwrap().title,
        "Live Fresher"
    );

    // Fresh client C receives slot 1 only (not slot 2 ProtocolErr or slot 4 pending).
    let client_c = make_client(Shared::clone(&clock), ScriptedTransport::default());
    assert_eq!(client_c.restore_persisted_bytes(&blob, "b1").unwrap(), 1);
    let hc1 = client_c
        .subscribe::<GetItem>(&1, QueryOptions::default())
        .unwrap();
    let hc2 = client_c
        .subscribe::<GetItem>(&2, QueryOptions::default())
        .unwrap();
    assert_eq!(client_c.read::<GetItem>(hc1).data.unwrap().title, "Offline v1");
    assert!(client_c.read::<GetItem>(hc2).is_pending());

    // Even if ProtocolErr + StreamPending markers are smuggled inside an NVQP payload, offline
    // restore skips BOTH and applies ONLY the 1 Ok entry!
    let mut cursor = DehydrateCursor::new();
    let stream_nv0q = client_a
        .dehydrate_initial_stream_chunk(&[h4], &mut cursor)
        .unwrap();
    let smuggled = encode_persist_envelope("b1", 10_000, 60_000, &stream_nv0q).unwrap();
    let client_d = make_client(Shared::clone(&clock), ScriptedTransport::default());
    let applied = client_d.restore_persisted_bytes(&smuggled, "b1").unwrap();
    assert_eq!(
        applied, 1,
        "offline restore must skip ProtocolErr and StreamPending and apply only the 1 Ok entry"
    );
    let hd2 = client_d
        .subscribe::<GetItem>(&2, QueryOptions::default())
        .unwrap();
    assert!(
        client_d.read::<GetItem>(hd2).is_pending(),
        "smuggled ProtocolErr must never be hydrated by offline restore"
    );
    let hd4 = client_d
        .subscribe::<GetItem>(&4, QueryOptions::default())
        .unwrap();
    assert!(
        client_d.read::<GetItem>(hd4).is_pending()
            && !client_d.read::<GetItem>(hd4).is_stream_pending,
        "offline restore must never wedge slots in StreamPending"
    );

    // Smuggled DomainErr inside a persisted blob is also skipped unless include_domain_errors=true.
    let domain_raw_nv0q = domain_src.dehydrate_bytes().unwrap();
    let domain_smuggled = encode_persist_envelope("b1", 10_000, 60_000, &domain_raw_nv0q).unwrap();
    let client_e = make_client(Shared::clone(&clock), ScriptedTransport::default());
    assert_eq!(
        client_e
            .restore_persisted_bytes(&domain_smuggled, "b1")
            .unwrap(),
        0,
        "default offline restore must skip smuggled DomainErr"
    );
    assert_eq!(
        client_e
            .restore_persisted_bytes_with_options(&domain_smuggled, "b1", true)
            .unwrap(),
        1,
        "opt-in offline restore must accept DomainErr"
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn file_persister_atomic_write_restart_and_adversarial_keys() {
    use nativeview_query::FilePersister;

    let unique = format!(
        "nv_query_file_persist_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let dir = std::env::temp_dir().join(unique);
    let persister = FilePersister::new(&dir);

    let clock = Shared::new(ManualClock::new(20_000));
    let client_a = make_client(Shared::clone(&clock), ScriptedTransport::default());
    client_a
        .set_query_data::<GetItem>(
            &99,
            Item {
                id: 99,
                title: "Disk persisted".into(),
                closed: false,
            },
        )
        .unwrap();

    // Adversarial key with traversal / separators / NUL must map safely inside `dir`.
    let cfg = PersistConfig::new("../../escape:key\0name", "disk-v1", 60_000);
    let path = persister.path_for_key(&cfg.key);
    assert_eq!(path.parent(), Some(dir.as_path()));

    client_a.persist_to(&persister, &cfg).unwrap();
    assert!(path.exists());
    // Ensure no leftover `.tmp` files remain after atomic rename.
    let tmp_files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(tmp_files.is_empty(), "orphan tmp files found: {tmp_files:?}");

    // Simulate restart: brand-new FilePersister + QueryClient.
    let persister_restarted = FilePersister::new(&dir);
    let clock_b = Shared::new(ManualClock::new(21_000));
    let client_b = make_client(Shared::clone(&clock_b), ScriptedTransport::default());
    assert_eq!(client_b.restore_from(&persister_restarted, &cfg).unwrap(), 1);
    let hb = client_b
        .subscribe::<GetItem>(&99, QueryOptions::default().stale_time_ms(30_000))
        .unwrap();
    assert_eq!(
        client_b.read::<GetItem>(hb).data.unwrap().title,
        "Disk persisted"
    );

    persister_restarted.remove(&cfg.key).unwrap();
    assert!(!path.exists());
    // Idempotent second remove.
    persister_restarted.remove(&cfg.key).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn nvqb_packet_codec_roundtrip_and_malformed_rejection() {
    let tags = [Tag64::of("items.list"), Tag64::keyed("item", 7)];
    let p_tags = encode_sync_packet(42, 12_345, SyncMessageRef::InvalidateTags(&tags)).unwrap();
    let decoded = decode_sync_packet(&p_tags).unwrap();
    assert_eq!(decoded.sender_id, 42);
    assert_eq!(decoded.sent_at_ms, 12_345);
    assert_eq!(decoded.message, SyncMessage::InvalidateTags(tags.to_vec()));

    let p_all = encode_sync_packet(7, 99, SyncMessageRef::InvalidateAll).unwrap();
    assert_eq!(decode_sync_packet(&p_all).unwrap().message, SyncMessage::InvalidateAll);

    let p_rem = encode_sync_packet(
        9,
        100,
        SyncMessageRef::RemoveSlot {
            proc_id: GetItem::ID,
            encoded_args: &[1, 2, 3],
        },
    )
    .unwrap();
    assert_eq!(
        decode_sync_packet(&p_rem).unwrap().message,
        SyncMessage::RemoveSlot {
            proc_id: GetItem::ID,
            encoded_args: vec![1, 2, 3],
        }
    );

    // Malformed checks.
    assert_eq!(decode_sync_packet(&[]), Err(SyncError::Truncated));
    assert_eq!(decode_sync_packet(b"XXXX"), Err(SyncError::InvalidMagic));
    let mut bad_ver = p_all.clone();
    bad_ver[4] = NVQB_VERSION + 1;
    assert_eq!(
        decode_sync_packet(&bad_ver),
        Err(SyncError::UnsupportedVersion(NVQB_VERSION + 1))
    );
    let mut bad_kind = p_all.clone();
    bad_kind[21] = 99;
    assert_eq!(decode_sync_packet(&bad_kind), Err(SyncError::UnknownKind(99)));
    let mut trailing = p_all.clone();
    trailing.push(0xAA);
    assert_eq!(decode_sync_packet(&trailing), Err(SyncError::TrailingBytes(1)));
    assert_eq!(&p_all[..4], &NVQB_MAGIC);
    assert_eq!(&NVQP_MAGIC, b"NVQP");
}

#[test]
fn multi_tab_sync_propagates_data_invalidations_actions_removals_and_suppresses_loops() {
    let clock = Shared::new(ManualClock::new(10_000));
    let bus = Shared::new(MemoryBroadcastBus::new());

    let transport_a = ScriptedTransport::default();
    let transport_b = ScriptedTransport::default();
    let transport_c = ScriptedTransport::default();

    let client_a = make_client(Shared::clone(&clock), transport_a.clone());
    let client_b = make_client(Shared::clone(&clock), transport_b.clone());
    let client_c = make_client(Shared::clone(&clock), transport_c.clone());

    let wakes_b = Shared::new(AtomicUsize::new(0));
    let wakes_b_cb = Shared::clone(&wakes_b);
    client_b.set_wake_callback(Shared::new(move || {
        wakes_b_cb.fetch_add(1, Ordering::Relaxed);
    }));

    let _sync_a = QuerySyncBridge::attach_with_sender_id(&client_a, Shared::clone(&bus), 101);
    let sync_b = client_b.attach_sync_with_sender_id(Shared::clone(&bus), 202);
    let _sync_c = client_c.attach_sync_with_sender_id(Shared::clone(&bus), 303);
    assert_eq!(bus.subscriber_count(), 3);
    assert_eq!(sync_b.sender_id(), 202);

    // Subscribe B to GetItem(1) before A fetches; C has no active subscriber.
    let ha = client_a
        .subscribe::<GetItem>(&1, QueryOptions::default().stale_time_ms(60_000))
        .unwrap();
    let hb = client_b
        .subscribe::<GetItem>(&1, QueryOptions::default().stale_time_ms(60_000))
        .unwrap();
    assert!(client_b.read::<GetItem>(hb).is_pending());

    // 1. Tab A fetches GetItem(1) -> propagates QuerySettled to Tab B & Tab C with ZERO transport
    //    calls on B or C, and exactly ONE packet sent (no ping-pong!).
    block_on(client_a.fetch_handle::<GetItem>(ha)).unwrap();
    assert_eq!(bus.sent_count(), 1, "exactly one QuerySettled broadcast (zero loops)");
    assert_eq!(transport_a.calls.load(Ordering::Relaxed), 1);
    assert_eq!(transport_b.calls.load(Ordering::Relaxed), 0);
    assert_eq!(transport_c.calls.load(Ordering::Relaxed), 0);
    assert!(wakes_b.load(Ordering::Relaxed) >= 1);

    let snap_b = client_b.read::<GetItem>(hb);
    assert_eq!(snap_b.data.as_deref().unwrap().title, "Item 1 v0");
    assert!(!snap_b.is_stale);

    // Tab C (which wasn't subscribed yet) also received the slot in its cache.
    let hc = client_c
        .subscribe::<GetItem>(&1, QueryOptions::default().stale_time_ms(60_000))
        .unwrap();
    assert_eq!(client_c.read::<GetItem>(hc).data.unwrap().title, "Item 1 v0");
    client_c.unsubscribe(hc);

    // 2. Tab A invalidates by tag -> Tab B's slot becomes invalidated live, still 1 packet only.
    let _ = client_a.invalidate_tags(&[Tag64::keyed("item", 1)]);
    assert_eq!(bus.sent_count(), 2);
    assert!(client_b.read::<GetItem>(hb).is_invalidated);

    // 3. Post-invalidation refetch (+1ms) propagates to Tab B cleanly.
    clock.advance(1);
    block_on(client_a.fetch_handle::<GetItem>(ha)).unwrap();
    assert_eq!(bus.sent_count(), 3);
    let snap_b2 = client_b.read::<GetItem>(hb);
    assert!(!snap_b2.is_invalidated);
    assert_eq!(snap_b2.data.unwrap().title, "Item 1 v1");

    // 4. Tab A executes RenameItem action -> action invalidation propagates to Tab B!
    let _ = block_on(client_a.execute_action::<RenameItem>(&RenameInput {
        id: 1,
        title: "Renamed".into(),
    }))
    .unwrap();
    assert_eq!(bus.sent_count(), 4);
    assert!(client_b.read::<GetItem>(hb).is_invalidated);

    // 5. Tab A invalidates all -> Tab B's wildcard epoch advances!
    let _ = client_a.invalidate_all();
    assert_eq!(bus.sent_count(), 5);
    assert!(client_b.read::<GetItem>(hb).is_invalidated);

    // 6. Tab A removes slot -> Tab B clears subscribed slot while keeping handle live,
    //    Tab C evicts inactive slot.
    assert!(client_a.remove_query::<GetItem>(&1).unwrap());
    assert_eq!(bus.sent_count(), 6);
    assert!(client_b.read::<GetItem>(hb).is_pending());
    assert_eq!(client_c.live_slot_count(), 0);

    // 7. Dropping Tab B's RAII QuerySyncHandle detaches cleanly.
    drop(sync_b);
    assert_eq!(bus.subscriber_count(), 2);

    clock.advance(1_000);
    client_a
        .set_query_data::<GetItem>(
            &1,
            Item {
                id: 1,
                title: "After drop".into(),
                closed: false,
            },
        )
        .unwrap();
    assert_eq!(bus.sent_count(), 7);
    assert!(
        client_b.read::<GetItem>(hb).is_pending(),
        "detached Tab B must not receive further broadcasts"
    );

    // Detached Tab B writes must not post onto the bus.
    client_b
        .set_query_data::<GetItem>(
            &1,
            Item {
                id: 1,
                title: "Local B only".into(),
                closed: false,
            },
        )
        .unwrap();
    assert_eq!(bus.sent_count(), 7);
}

#[test]
fn multi_tab_sync_guards_against_stale_timestamps_optimistic_layers_and_in_flight_fetches() {
    let clock_a = Shared::new(ManualClock::new(5_000));
    let clock_b = Shared::new(ManualClock::new(10_000));
    let bus = Shared::new(MemoryBroadcastBus::new());

    let client_a = make_client(Shared::clone(&clock_a), ScriptedTransport::default());
    let client_b = make_client(Shared::clone(&clock_b), ScriptedTransport::default());

    let _sync_a = client_a.attach_sync_with_sender_id(Shared::clone(&bus), 1);
    let _sync_b = client_b.attach_sync_with_sender_id(Shared::clone(&bus), 2);

    // Client B has newer data at t = 10_000.
    let hb = client_b
        .subscribe::<GetItem>(&1, QueryOptions::default().stale_time_ms(60_000))
        .unwrap();
    client_b
        .set_query_data::<GetItem>(
            &1,
            Item {
                id: 1,
                title: "Newer B (10s)".into(),
                closed: false,
            },
        )
        .unwrap();

    // 1. Slower Client A commits at t = 5_000 -> Client B MUST reject it.
    client_a
        .set_query_data::<GetItem>(
            &1,
            Item {
                id: 1,
                title: "Stale A (5s)".into(),
                closed: false,
            },
        )
        .unwrap();
    assert_eq!(
        client_b.read::<GetItem>(hb).data.unwrap().title,
        "Newer B (10s)"
    );

    // 2. Equal timestamp (t = 10_000) on non-invalidated slot -> Client B MUST reject it.
    clock_a.set(10_000);
    client_a
        .set_query_data::<GetItem>(
            &1,
            Item {
                id: 1,
                title: "Equal A (10s)".into(),
                closed: false,
            },
        )
        .unwrap();
    assert_eq!(
        client_b.read::<GetItem>(hb).data.unwrap().title,
        "Newer B (10s)"
    );

    // 3. Active optimistic layer on Client B -> even fresher remote t = 12_000 MUST NOT clobber!
    let opt = client_b.apply_optimistic(|tx| {
        tx.update_query::<GetItem>(&1, |item| Item {
            id: item.id,
            title: "Optimistic B".into(),
            closed: true,
        })
        .unwrap();
    });
    assert_eq!(client_b.read::<GetItem>(hb).data.unwrap().title, "Optimistic B");
    clock_a.set(12_000);
    client_a
        .set_query_data::<GetItem>(
            &1,
            Item {
                id: 1,
                title: "Remote A (12s)".into(),
                closed: false,
            },
        )
        .unwrap();
    assert_eq!(
        client_b.read::<GetItem>(hb).data.unwrap().title,
        "Optimistic B",
        "remote QuerySettled must not clobber local optimistic overlay"
    );
    client_b.rollback_optimistic(&opt);

    // 4. Active in-flight fetch on Client B -> remote t = 13_000 MUST NOT clobber mid-fetch!
    let (ticket, _) = client_b.begin_fetch(hb).unwrap();
    clock_a.set(13_000);
    client_a
        .set_query_data::<GetItem>(
            &1,
            Item {
                id: 1,
                title: "Remote A (13s)".into(),
                closed: false,
            },
        )
        .unwrap();
    assert_eq!(
        client_b.read::<GetItem>(hb).data.unwrap().title,
        "Newer B (10s)",
        "remote QuerySettled must not clobber active local in-flight fetch"
    );
    // Complete cancelled fetch cleanly so slot is idle again.
    client_b.complete_fetch::<GetItem>(
        ticket,
        Err(RpcError::Transport(
            nativeview_rpc::TransportError::cancelled("done"),
        )),
    );

    // 5. Once idle, strictly fresher remote t = 14_000 updates Client B!
    clock_a.set(14_000);
    clock_b.set(14_000);
    client_a
        .set_query_data::<GetItem>(
            &1,
            Item {
                id: 1,
                title: "Fresher A (14s)".into(),
                closed: true,
            },
        )
        .unwrap();
    assert_eq!(
        client_b.read::<GetItem>(hb).data.unwrap().title,
        "Fresher A (14s)"
    );
}

#[test]
fn remove_query_and_remote_remove_slot_clear_in_flight_fetch_flag_without_wedging() {
    let clock = Shared::new(ManualClock::new(10_000));
    let bus = Shared::new(MemoryBroadcastBus::new());
    let client_a = make_client(Shared::clone(&clock), ScriptedTransport::default());
    let client_b = make_client(Shared::clone(&clock), ScriptedTransport::default());
    let _sync_a = client_a.attach_sync_with_sender_id(Shared::clone(&bus), 1);
    let _sync_b = client_b.attach_sync_with_sender_id(Shared::clone(&bus), 2);

    let ha = client_a
        .subscribe::<GetItem>(&1, QueryOptions::default().stale_time_ms(60_000))
        .unwrap();
    let hb = client_b
        .subscribe::<GetItem>(&1, QueryOptions::default().stale_time_ms(60_000))
        .unwrap();

    // Start in-flight fetches on BOTH A and B.
    let (ticket_a, _) = client_a.begin_fetch(ha).unwrap();
    let (ticket_b, _) = client_b.begin_fetch(hb).unwrap();
    assert!(client_a.read::<GetItem>(ha).is_fetching);
    assert!(client_b.read::<GetItem>(hb).is_fetching);

    // Local remove_query on A (also broadcasting RemoveSlot to B) MUST clear FLAG_IS_FETCHING!
    assert!(client_a.remove_query::<GetItem>(&1).unwrap());
    assert!(
        !client_a.read::<GetItem>(ha).is_fetching,
        "local remove_query must clear FLAG_IS_FETCHING on subscribed slot"
    );
    assert!(
        !client_b.read::<GetItem>(hb).is_fetching,
        "remote RemoveSlot must clear FLAG_IS_FETCHING on subscribed slot"
    );

    // Stale pre-removal fetch tickets must be rejected cleanly on completion.
    assert!(!client_a.complete_fetch::<GetItem>(
        ticket_a,
        Err(RpcError::Transport(
            nativeview_rpc::TransportError::network("late")
        )),
    ));
    assert!(!client_b.complete_fetch::<GetItem>(
        ticket_b,
        Err(RpcError::Transport(
            nativeview_rpc::TransportError::network("late")
        )),
    ));

    // Subsequent fetch on A AND remote QuerySettled propagation to B must both succeed!
    clock.advance(5);
    block_on(client_a.fetch_handle::<GetItem>(ha)).unwrap();
    assert_eq!(client_a.read::<GetItem>(ha).data.unwrap().title, "Item 1 v0");
    assert_eq!(client_b.read::<GetItem>(hb).data.unwrap().title, "Item 1 v0");
}

#[test]
fn remote_sync_clock_skew_rejection_clamping_pre_invalidation_and_gc_refresh() {
    let clock_a = Shared::new(ManualClock::new(10_000));
    let clock_b = Shared::new(ManualClock::new(10_000));
    let client_a = make_client(Shared::clone(&clock_a), ScriptedTransport::default());
    let client_b = make_client(Shared::clone(&clock_b), ScriptedTransport::default());

    client_a
        .set_query_data::<GetItem>(
            &1,
            Item {
                id: 1,
                title: "Remote v1".into(),
                closed: false,
            },
        )
        .unwrap();
    let nv0q = client_a.dehydrate_bytes().unwrap();

    // 1. Negative sent_at_ms rejected with ClockSkew.
    let neg_pkt = encode_sync_packet(99, -1, SyncMessageRef::QuerySettled(&nv0q)).unwrap();
    assert!(matches!(
        client_b.apply_remote_sync_packet(&neg_pkt),
        Err(SyncError::ClockSkew { sent_at_ms: -1, .. })
    ));

    // 2. Far-future sent_at_ms (> now + MAX_SYNC_FUTURE_SKEW_MS) rejected with ClockSkew.
    let far_future = 10_000 + MAX_SYNC_FUTURE_SKEW_MS + 1;
    let future_pkt =
        encode_sync_packet(99, far_future, SyncMessageRef::QuerySettled(&nv0q)).unwrap();
    assert!(matches!(
        client_b.apply_remote_sync_packet(&future_pkt),
        Err(SyncError::ClockSkew {
            sent_at_ms,
            now_ms: 10_000,
        }) if sent_at_ms == far_future
    ));

    // 3. Within-tolerance future skew (+2_000ms <= 5_000ms) accepted, AND stored updated_at_ms is
    //    clamped to local now_ms (10_000) so stale_time_ms=3_000 expires at t=13_000 (not 15_000)!
    let mild_skew_pkt =
        encode_sync_packet(99, 12_000, SyncMessageRef::QuerySettled(&nv0q)).unwrap();
    assert!(client_b.apply_remote_sync_packet(&mild_skew_pkt).unwrap());
    let hb = client_b
        .subscribe::<GetItem>(&1, QueryOptions::default().stale_time_ms(3_000))
        .unwrap();
    assert!(!client_b.read::<GetItem>(hb).is_stale);
    clock_b.set(13_000);
    assert!(
        client_b.read::<GetItem>(hb).is_stale,
        "clamped updated_at_ms must expire on local clock without freezing freshness"
    );

    // 4. Pre-invalidation delayed QuerySettled MUST NOT clear a newer local invalidation!
    clock_b.set(15_000);
    let _ = client_b.invalidate_tags(&[Tag64::keyed("item", 1)]);
    assert!(client_b.read::<GetItem>(hb).is_invalidated);

    let pre_inv_pkt = encode_sync_packet(99, 14_000, SyncMessageRef::QuerySettled(&nv0q)).unwrap();
    assert!(
        !client_b.apply_remote_sync_packet(&pre_inv_pkt).unwrap(),
        "pre-invalidation remote QuerySettled (14s < 15s) must be rejected"
    );
    assert!(client_b.read::<GetItem>(hb).is_invalidated);

    let same_ms_pkt = encode_sync_packet(99, 15_000, SyncMessageRef::QuerySettled(&nv0q)).unwrap();
    assert!(
        !client_b.apply_remote_sync_packet(&same_ms_pkt).unwrap(),
        "same-ms remote QuerySettled (15s == 15s) must fail closed against invalidation"
    );
    assert!(client_b.read::<GetItem>(hb).is_invalidated);

    // Post-invalidation packet (15_001 > 15_000) is accepted!
    clock_b.set(15_001);
    let post_inv_pkt =
        encode_sync_packet(99, 15_001, SyncMessageRef::QuerySettled(&nv0q)).unwrap();
    assert!(client_b.apply_remote_sync_packet(&post_inv_pkt).unwrap());
    assert!(!client_b.read::<GetItem>(hb).is_invalidated);

    // Wildcard invalidate_all at t=20_000 also rejects delayed packets for absent slots!
    clock_b.set(20_000);
    let _ = client_b.invalidate_all();
    client_a
        .set_query_data::<GetItem>(
            &77,
            Item {
                id: 77,
                title: "Pre-wildcard".into(),
                closed: false,
            },
        )
        .unwrap();
    let nv0q_77 = client_a.dehydrate_bytes().unwrap();
    let stale_wc_pkt =
        encode_sync_packet(99, 19_000, SyncMessageRef::QuerySettled(&nv0q_77)).unwrap();
    assert!(!client_b.apply_remote_sync_packet(&stale_wc_pkt).unwrap());

    // 5. Refresh `last_inactive_ms` when remote QuerySettled updates an inactive slot.
    let clock_gc = Shared::new(ManualClock::new(10_000));
    let client_gc = make_client(Shared::clone(&clock_gc), ScriptedTransport::default());
    let h_gc = client_gc
        .subscribe::<GetItem>(&1, QueryOptions::default().gc_time_ms(5_000))
        .unwrap();
    client_gc.unsubscribe(h_gc); // inactive since 10_000
    clock_gc.set(14_000);
    let refresh_pkt = encode_sync_packet(99, 14_000, SyncMessageRef::QuerySettled(&nv0q)).unwrap();
    assert!(client_gc.apply_remote_sync_packet(&refresh_pkt).unwrap());
    clock_gc.set(16_000); // 6s since 10_000, but only 2s since remote refresh at 14_000
    assert_eq!(
        client_gc.gc_sweep(64),
        0,
        "remote QuerySettled must refresh last_inactive_ms on inactive slot"
    );
}

#[test]
fn reattach_sync_handle_suppresses_superseded_self_echo_and_chunks_large_tag_batches() {
    let clock = Shared::new(ManualClock::new(10_000));
    let bus = Shared::new(MemoryBroadcastBus::new());
    let client_a = make_client(Shared::clone(&clock), ScriptedTransport::default());
    let client_b = make_client(Shared::clone(&clock), ScriptedTransport::default());

    // Attach h1 then re-attach h2 on the SAME client_a while h1 stays alive.
    let h1 = client_a.attach_sync_with_sender_id(Shared::clone(&bus), 100);
    let h2 = client_a.attach_sync_with_sender_id(Shared::clone(&bus), 200);
    let _hb_sync = client_b.attach_sync_with_sender_id(Shared::clone(&bus), 300);

    let ha = client_a
        .subscribe::<GetItem>(&1, QueryOptions::default().stale_time_ms(60_000))
        .unwrap();
    let hb = client_b
        .subscribe::<GetItem>(&1, QueryOptions::default().stale_time_ms(60_000))
        .unwrap();
    client_a
        .set_query_data::<GetItem>(
            &1,
            Item {
                id: 1,
                title: "Before inv".into(),
                closed: false,
            },
        )
        .unwrap();
    let inv_ver_before = client_a.read::<GetItem>(ha).invalidation_version;
    let _ = client_a.invalidate_tags(&[Tag64::keyed("item", 1)]);
    let inv_ver_after = client_a.read::<GetItem>(ha).invalidation_version;
    // Superseded h1 MUST NOT apply h2's broadcast back onto client_a (single bump, not double!).
    assert_eq!(
        inv_ver_after - inv_ver_before,
        1,
        "superseded QuerySyncHandle must not self-echo double-invalidate"
    );
    assert!(client_b.read::<GetItem>(hb).is_invalidated);

    // Dropping old h1 must NOT detach active h2.
    drop(h1);
    clock.advance(5);
    client_a
        .set_query_data::<GetItem>(
            &1,
            Item {
                id: 1,
                title: "Still synced via h2".into(),
                closed: false,
            },
        )
        .unwrap();
    assert_eq!(
        client_b.read::<GetItem>(hb).data.unwrap().title,
        "Still synced via h2"
    );

    // Chunking > MAX_SYNC_TAGS (1050 tags where the matching tag is at index 1049).
    let mut many_tags: Vec<Tag64> = (0..1049u64).map(|i| Tag64::keyed("filler", i)).collect();
    many_tags.push(Tag64::keyed("item", 1));
    let sent_before = bus.sent_count();
    let _ = client_a.invalidate_tags(&many_tags);
    assert_eq!(
        bus.sent_count() - sent_before,
        2,
        "1050 tags must be chunked into 2 NVQB packets (1024 + 26)"
    );
    assert!(
        client_b.read::<GetItem>(hb).is_invalidated,
        "second chunk containing tag #1050 must invalidate Tab B"
    );

    drop(h2);
}

#[test]
fn nvqb_and_nvqp_boundary_limits_heap_spill_and_distinct_nv0q_errors() {
    // 1. NVQB >256B heap-spill round-trip (40 tags = 22 + 2 + 320 = 344 bytes > SYNC_STACK_BUF_BYTES).
    let forty_tags: Vec<Tag64> = (0..40u64).map(|i| Tag64::keyed("spill", i)).collect();
    let spill_len = with_encoded_sync_packet(
        7,
        5_000,
        SyncMessageRef::InvalidateTags(&forty_tags),
        |pkt| {
            let dec = decode_sync_packet(pkt).unwrap();
            assert_eq!(dec.message, SyncMessage::InvalidateTags(forty_tags.clone()));
            pkt.len()
        },
    )
    .unwrap();
    assert_eq!(spill_len, 22 + 2 + 40 * 8);

    // 2. NVQB TooManyTags & RemoveSlot TooLarge.
    let too_many: Vec<Tag64> = (0..=MAX_SYNC_TAGS as u64).map(Tag64::from_raw).collect();
    assert_eq!(
        encode_sync_packet(1, 0, SyncMessageRef::InvalidateTags(&too_many)),
        Err(SyncError::TooManyTags(MAX_SYNC_TAGS + 1))
    );
    let huge_args = vec![0u8; MAX_SYNC_ARGS_BYTES + 1];
    assert_eq!(
        encode_sync_packet(
            1,
            0,
            SyncMessageRef::RemoveSlot {
                proc_id: GetItem::ID,
                encoded_args: &huge_args,
            }
        ),
        Err(SyncError::TooLarge(MAX_SYNC_ARGS_BYTES + 1))
    );

    // 3. Distinct DehydrateError variants preserved inside NVQB QuerySettled validation.
    assert_eq!(
        encode_sync_packet(1, 0, SyncMessageRef::QuerySettled(b"NV")),
        Err(SyncError::Dehydrate(DehydrateError::Truncated))
    );
    assert_eq!(
        encode_sync_packet(1, 0, SyncMessageRef::QuerySettled(b"BAD!2\0\0\0\0")),
        Err(SyncError::Dehydrate(DehydrateError::InvalidMagic))
    );
    assert_eq!(
        encode_sync_packet(1, 0, SyncMessageRef::QuerySettled(b"NV0Q\x09\0\0\0\0")),
        Err(SyncError::Dehydrate(DehydrateError::UnsupportedVersion(9)))
    );

    // 4. NVQP TooLarge + max_age_ms == 0 + max_age_ms == u64::MAX edge cases.
    let huge_payload = vec![0u8; MAX_PERSIST_PAYLOAD_BYTES + 1];
    assert_eq!(
        encode_persist_envelope("b", 0, 1000, &huge_payload),
        Err(PersistError::TooLarge(MAX_PERSIST_PAYLOAD_BYTES + 1))
    );

    let clock = Shared::new(ManualClock::new(10_000));
    let client = make_client(Shared::clone(&clock), ScriptedTransport::default());
    client
        .set_query_data::<GetItem>(
            &1,
            Item {
                id: 1,
                title: "Boundary".into(),
                closed: false,
            },
        )
        .unwrap();
    let zero_age = client.persist_bytes("b", 0).unwrap();
    let dst_same = make_client(Shared::new(ManualClock::new(10_000)), ScriptedTransport::default());
    assert_eq!(dst_same.restore_persisted_bytes(&zero_age, "b").unwrap(), 1);
    let dst_plus1 =
        make_client(Shared::new(ManualClock::new(10_001)), ScriptedTransport::default());
    assert_eq!(
        dst_plus1.restore_persisted_bytes(&zero_age, "b"),
        Err(PersistError::Expired {
            age_ms: 1,
            max_age_ms: 0,
        })
    );

    let inf_age = client.persist_bytes("b", u64::MAX).unwrap();
    let dst_far = make_client(
        Shared::new(ManualClock::new(10_000_000_000)),
        ScriptedTransport::default(),
    );
    assert_eq!(dst_far.restore_persisted_bytes(&inf_age, "b").unwrap(), 1);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn file_persister_concurrent_writers_and_oversized_load_rejection() {
    use nativeview_query::FilePersister;

    let unique = format!(
        "nv_query_file_conc_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let dir = std::env::temp_dir().join(unique);
    let persister = Shared::new(FilePersister::new(&dir));
    let clock = Shared::new(ManualClock::new(10_000));

    let mut handles = Vec::new();
    for worker in 0..8u64 {
        let p = Shared::clone(&persister);
        let c_clk = Shared::clone(&clock);
        handles.push(std::thread::spawn(move || {
            let client = make_client(c_clk, ScriptedTransport::default());
            client
                .set_query_data::<GetItem>(
                    &worker,
                    Item {
                        id: worker,
                        title: format!("Worker {worker}"),
                        closed: false,
                    },
                )
                .unwrap();
            let cfg = PersistConfig::new("shared.key", "conc-v1", 60_000);
            for _ in 0..4 {
                p.save(
                    &cfg.key,
                    &client.persist_bytes(&cfg.buster, cfg.max_age_ms).unwrap(),
                )
                .unwrap();
            }
        }));
    }
    for h in handles {
        h.join().unwrap();
    }

    // Resulting snapshot must decode cleanly (zero torn reads) and leave zero orphan .tmp files.
    let bytes = persister.load("shared.key").unwrap().unwrap();
    decode_persist_envelope(&bytes).unwrap();
    let tmp_files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(tmp_files.is_empty(), "orphan tmp files: {tmp_files:?}");

    // Oversized file on disk MUST fail with PersistError::TooLarge rather than OOMing.
    let big_path = persister.path_for_key("oversized.key");
    let big_file = std::fs::File::create(&big_path).unwrap();
    big_file
        .set_len((MAX_PERSIST_ENVELOPE_BYTES as u64) + 16)
        .unwrap();
    drop(big_file);
    assert!(matches!(
        persister.load("oversized.key"),
        Err(PersistError::TooLarge(_))
    ));

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn counting_alloc_zero_alloc_hot_paths_and_bounded_codec_allocs() {
    use nativeview_test_support::count_allocs;

    // Positive probe so CountingAlloc is verified active.
    let (_, probe) = count_allocs(|| Vec::<u8>::with_capacity(64));
    assert!(probe >= 1, "CountingAlloc must observe heap allocations");

    let clock = Shared::new(ManualClock::new(10_000));
    let client = make_client(Shared::clone(&clock), ScriptedTransport::default());
    let h = client
        .subscribe::<ListItems>(&1, QueryOptions::default().stale_time_ms(60_000))
        .unwrap();
    client
        .set_query_data::<ListItems>(
            &1,
            vec![Item {
                id: 1,
                title: "A".into(),
                closed: false,
            }],
        )
        .unwrap();
    // Warm up lazy read.
    let _ = client.read::<ListItems>(h);

    // 1. Unattached read path = ZERO allocations.
    let (_, read_allocs) = count_allocs(|| client.read::<ListItems>(h));
    assert_eq!(read_allocs, 0, "unattached read hit must stay 0-alloc");

    // 2. Unattached invalidate_tags_into with pre-sized scratch = ZERO allocations.
    let tags = [Tag64::of("items.list")];
    let mut scratch = Vec::with_capacity(8);
    let (_, inv_allocs) = count_allocs(|| client.invalidate_tags_into(&tags, &mut scratch));
    assert_eq!(
        inv_allocs, 0,
        "unattached invalidate_tags_into must stay 0-alloc"
    );

    // 3. Stack-buffered NVQB encode for InvalidateAll & 4-tag InvalidateTags = ZERO allocations.
    let four_tags = [
        Tag64::of("a"),
        Tag64::of("b"),
        Tag64::of("c"),
        Tag64::of("d"),
    ];
    let (_, enc_all_allocs) = count_allocs(|| {
        with_encoded_sync_packet(1, 10_000, SyncMessageRef::InvalidateAll, |pkt| pkt.len())
            .unwrap()
    });
    assert_eq!(enc_all_allocs, 0, "InvalidateAll stack encode must be 0-alloc");

    let (_, enc_tags_allocs) = count_allocs(|| {
        with_encoded_sync_packet(
            1,
            10_000,
            SyncMessageRef::InvalidateTags(&four_tags),
            |pkt| pkt.len(),
        )
        .unwrap()
    });
    assert_eq!(
        enc_tags_allocs, 0,
        "4-tag InvalidateTags stack encode must be 0-alloc"
    );

    // 4. Applying remote InvalidateTags & InvalidateAll packets WITH matching active slots = ZERO allocations!
    let matching_tags = [Tag64::of("items.list")];
    let pkt_tags_hit =
        encode_sync_packet(999, 10_000, SyncMessageRef::InvalidateTags(&matching_tags)).unwrap();
    let (applied_tags, apply_hit_allocs) =
        count_allocs(|| client.apply_remote_sync_packet(&pkt_tags_hit).unwrap());
    assert!(applied_tags);
    assert_eq!(
        apply_hit_allocs, 0,
        "remote InvalidateTags matching active slot must be 0-alloc"
    );

    let pkt_all = encode_sync_packet(999, 10_000, SyncMessageRef::InvalidateAll).unwrap();
    let (applied_all, apply_all_allocs) =
        count_allocs(|| client.apply_remote_sync_packet(&pkt_all).unwrap());
    assert!(applied_all);
    assert_eq!(
        apply_all_allocs, 0,
        "remote InvalidateAll matching active slot must be 0-alloc"
    );

    let pkt_tags =
        encode_sync_packet(999, 10_000, SyncMessageRef::InvalidateTags(&four_tags)).unwrap();
    let (_, apply_miss_allocs) =
        count_allocs(|| client.apply_remote_sync_packet(&pkt_tags).unwrap());
    assert_eq!(
        apply_miss_allocs, 0,
        "remote InvalidateTags with <=32 tags and no active matches must be 0-alloc"
    );

    // 5. Bounded allocations for persist_bytes & restore_persisted_bytes.
    let (blob, persist_allocs) = count_allocs(|| client.persist_bytes("v1", 60_000).unwrap());
    assert!(
        persist_allocs <= 8,
        "persist_bytes should perform bounded allocations (got {persist_allocs})"
    );
    let dst = make_client(Shared::clone(&clock), ScriptedTransport::default());
    let (applied, restore_allocs) =
        count_allocs(|| dst.restore_persisted_bytes(&blob, "v1").unwrap());
    assert_eq!(applied, 1);
    assert!(
        restore_allocs <= 24,
        "restore_persisted_bytes should perform bounded allocations (got {restore_allocs})"
    );
}
