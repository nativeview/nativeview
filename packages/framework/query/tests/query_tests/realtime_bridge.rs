//! Comprehensive tests for `RealtimeBridge`, `default_tag_event_decoder`, `MemoryRealtimeSource`,
//! and native loopback `HttpSseRealtimeSource`:
//! - Burst tag coalescing & immediate `coalesce_ms == 0` flushing
//! - `RealtimeRowPatch` racing with active `OptimisticOverlay` (rebasing cleanly without losing SSE
//!   updates on rollback!)
//! - Atomic multi-table `EntitySnapshot` ingestion
//! - `Resync` & `Reconnecting -> Connected` catch-up (wildcard AND narrowed `resync_tags`)
//! - 401 unauthorized propagation respecting `attached_clear_epoch`
//! - `pause()` / `resume()` / `close()` / `Drop` cleanup and `Last-Event-ID` preservation over
//!   real loopback TCP SSE.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use nativeview_http::{HttpClient, SseReconnectConfig, SsrfPolicy};
use nativeview_query::{
    default_tag_decoder, default_tag_event_decoder, erased_query_client_with_clock, EntityId,
    EntityRow, EntityStore, EntityValue, FieldMap, FieldOp, FieldPatch, HttpSseRealtimeSource,
    ManualClock, MemoryRealtimeSource, QueryClient, QueryClientConfig, QueryOptions,
    RealtimeBridge, RealtimeBridgeConfig, RealtimeConnectionState, RealtimeDirective,
    RealtimeError, RealtimeRawEvent, RealtimeRowPatch, Shared, SnapshotStamp, TableSnapshotBatch,
    UnauthorizedEvent, UnauthorizedSource,
};
use nativeview_rpc::{CborCodec, Tag64};

use crate::{block_on, GetItem, ListItems, ScriptedTransport};

fn fields(pairs: &[(&str, EntityValue)]) -> FieldMap {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect()
}

fn patch(pairs: &[(&str, FieldOp)]) -> FieldPatch {
    pairs
        .iter()
        .map(|(k, op)| ((*k).to_owned(), op.clone()))
        .collect()
}

#[test]
fn default_tag_event_decoder_parses_hex_wildcards_resync_and_heartbeats() {
    let t1 = Tag64::of("items.list");
    let t2 = Tag64::keyed("item", 7);

    assert_eq!(
        default_tag_event_decoder(&RealtimeRawEvent::new("ping", "", None)),
        RealtimeDirective::Ignore
    );
    assert_eq!(
        default_tag_event_decoder(&RealtimeRawEvent::new("keepalive", "ok", None)),
        RealtimeDirective::Ignore
    );
    assert_eq!(
        default_tag_event_decoder(&RealtimeRawEvent::new("resync", "", None)),
        RealtimeDirective::Resync
    );
    assert_eq!(
        default_tag_event_decoder(&RealtimeRawEvent::new("invalidate", " * ", None)),
        RealtimeDirective::InvalidateAll
    );
    assert_eq!(
        default_tag_event_decoder(&RealtimeRawEvent::new(
            "invalidate",
            format!("0x{:x}, {:X}, 0X{:x}, bad_hex", t1.raw(), t2.raw(), t1.raw()),
            Some("e1".into()),
        )),
        RealtimeDirective::InvalidateTags(vec![t1, t2])
    );
    assert_eq!(
        default_tag_event_decoder(&RealtimeRawEvent::new(
            "invalidate",
            format!("{:x}, *", t1.raw()),
            None,
        )),
        RealtimeDirective::InvalidateAll
    );
    assert_eq!(
        default_tag_event_decoder(&RealtimeRawEvent::new("unknown", "hello", None)),
        RealtimeDirective::Ignore
    );
}

#[test]
fn realtime_bridge_coalescing_optimistic_rebase_resync_reconnect_and_auth() {
    let clock = Shared::new(ManualClock::new(1_000));
    let client = QueryClient::with_clock(
        ScriptedTransport::default(),
        CborCodec::default(),
        clock.clone(),
        QueryClientConfig::default(),
    );
    let entities = EntityStore::with_clock(clock);

    // Subscribe and settle two queries with distinct tags.
    let h_list = client
        .subscribe::<ListItems>(&1, QueryOptions::default().stale_time_ms(60_000))
        .unwrap();
    let h_item = client
        .subscribe::<GetItem>(&1, QueryOptions::default().stale_time_ms(60_000))
        .unwrap();
    let _ = block_on(client.fetch_handle::<ListItems>(h_list)).unwrap();
    let _ = block_on(client.fetch_handle::<GetItem>(h_item)).unwrap();
    assert!(!client.read::<ListItems>(h_list).is_invalidated);
    assert!(!client.read::<GetItem>(h_item).is_invalidated);

    // Track unauthorized events on client.
    let unauth = Arc::new(Mutex::new(Vec::<UnauthorizedEvent>::new()));
    let u_cb = Arc::clone(&unauth);
    let _utok = client.set_unauthorized_callback(Shared::new(move |ev| {
        u_cb.lock().unwrap().push(ev);
    }));

    // Custom decoder wrapping `default_tag_event_decoder` plus entity patch / snapshot directives.
    let decoder = Shared::new(|raw: &RealtimeRawEvent| match raw.event.as_str() {
        "row_patch" => RealtimeDirective::EntityPatch(RealtimeRowPatch::Patch {
            table: "tasks".into(),
            id: EntityId::new("t1"),
            patch: patch(&[("count", FieldOp::Set(EntityValue::Int(2)))]),
            sequence: 2,
        }),
        "snapshot" => RealtimeDirective::EntitySnapshot {
            batches: vec![TableSnapshotBatch {
                table: "projects".into(),
                rows: vec![EntityRow::new(
                    "p1",
                    fields(&[("name", EntityValue::Text("Synced".into()))]),
                    5,
                )],
                replace_table: true,
            }],
            stamp: SnapshotStamp::new(5, 2_000),
        },
        _ => default_tag_event_decoder(raw),
    });

    let source = Shared::new(MemoryRealtimeSource::new());
    let bridge = RealtimeBridge::attach(
        &client,
        Some(entities.clone()),
        source.clone(),
        decoder,
        RealtimeBridgeConfig::default().with_coalesce_ms(50),
    );
    assert_eq!(bridge.state(), RealtimeConnectionState::Connecting);
    assert_eq!(bridge.coalesce_ms(), 50);

    let state_wakes = Arc::new(AtomicUsize::new(0));
    let sw = Arc::clone(&state_wakes);
    let _sw_tok = bridge.set_state_wake_callback(Shared::new(move || {
        sw.fetch_add(1, Ordering::Relaxed);
    }));

    source.set_state(RealtimeConnectionState::Connected);
    assert_eq!(bridge.state(), RealtimeConnectionState::Connected);
    assert_eq!(bridge.reconnect_count(), 0);

    // 1. Burst coalescing: 3 tag events buffer until ONE `flush_coalesced()` call!
    let t_list = Tag64::of("items.list");
    let t_item = Tag64::keyed("item", 1);
    source.emit_event(RealtimeRawEvent::new(
        "invalidate",
        format!("{:x}", t_list.raw()),
        Some("evt-1".into()),
    ));
    source.emit_event(RealtimeRawEvent::new(
        "invalidate",
        format!("{:x},{:x}", t_list.raw(), t_item.raw()),
        Some("evt-2".into()),
    ));
    assert!(bridge.has_pending_coalesced());
    assert_eq!(bridge.last_event_id().as_deref(), Some("evt-2"));
    assert!(!client.read::<ListItems>(h_list).is_invalidated);
    assert!(!client.read::<GetItem>(h_item).is_invalidated);

    let flushed = bridge.flush_coalesced();
    assert_eq!(flushed, 2, "deduplicated burst must flush 2 tags in one batch");
    assert!(!bridge.has_pending_coalesced());
    assert!(client.read::<ListItems>(h_list).is_invalidated);
    assert!(client.read::<GetItem>(h_item).is_invalidated);

    // 2. RealtimeRowPatch racing with active OptimisticOverlay: SSE update survives rollback!
    assert!(entities.apply_table_snapshot(
        "tasks",
        vec![EntityRow::new(
            "t1",
            fields(&[
                ("title", EntityValue::Text("V1".into())),
                ("count", EntityValue::Int(1)),
            ]),
            1,
        )],
        SnapshotStamp::new(1, 1_000),
        true,
    ));
    let opt = entities.apply_optimistic(|tx| {
        tx.patch_fields(
            "tasks",
            "t1",
            patch(&[("title", FieldOp::Set(EntityValue::Text("Optimistic".into())))]),
        );
    });
    // SSE patch updates `count: 1 -> 2` while optimistic overlay owns `title = "Optimistic"`.
    source.emit_event(RealtimeRawEvent::new("row_patch", "", Some("evt-3".into())));
    let mid = entities.effective_row("tasks", &EntityId::new("t1")).unwrap();
    assert_eq!(mid.fields["title"], EntityValue::Text("Optimistic".into()));
    assert_eq!(mid.fields["count"], EntityValue::Int(2));
    // Rolling back optimistic overlay preserves SSE `count == 2`!
    entities.rollback_optimistic(&opt);
    let after_rb = entities.effective_row("tasks", &EntityId::new("t1")).unwrap();
    assert_eq!(after_rb.fields["title"], EntityValue::Text("V1".into()));
    assert_eq!(
        after_rb.fields["count"],
        EntityValue::Int(2),
        "SSE patch must survive optimistic rollback cleanly"
    );

    // 3. EntitySnapshot applies atomically to EntityStore.
    source.emit_event(RealtimeRawEvent::new("snapshot", "", Some("evt-4".into())));
    assert_eq!(
        entities
            .effective_row("projects", &EntityId::new("p1"))
            .unwrap()
            .fields["name"],
        EntityValue::Text("Synced".into())
    );

    // 4. Reconnecting -> Connected triggers catch-up invalidation and increments reconnect_count!
    let _ = block_on(client.fetch_handle::<ListItems>(h_list)).unwrap();
    assert!(!client.read::<ListItems>(h_list).is_invalidated);
    source.emit_error(RealtimeError::Transport("socket reset".into()));
    assert!(matches!(bridge.last_error(), Some(RealtimeError::Transport(_))));
    source.set_state(RealtimeConnectionState::Reconnecting {
        attempt: 1,
        delay_ms: 250,
    });
    source.set_state(RealtimeConnectionState::Connected);
    assert_eq!(bridge.reconnect_count(), 1);
    assert!(bridge.last_error().is_none(), "reconnecting cleanly clears last_error");
    assert!(client.read::<ListItems>(h_list).is_invalidated);

    // 5. Pause / Resume / 401 propagation / Close & Drop cleanup.
    bridge.pause();
    assert!(source.is_paused());
    assert_eq!(bridge.state(), RealtimeConnectionState::Paused);
    bridge.resume();
    assert!(!source.is_paused());
    assert_eq!(bridge.state(), RealtimeConnectionState::Connecting);

    source.emit_error(RealtimeError::Unauthorized(401));
    assert_eq!(unauth.lock().unwrap().len(), 1);
    assert_eq!(unauth.lock().unwrap()[0].source, UnauthorizedSource::Realtime);

    drop(bridge);
    assert!(source.is_closed(), "dropping last RealtimeBridge handle must close source");
}

#[test]
fn realtime_bridge_resync_tags_and_erased_attach_and_stale_epoch_401_guard() {
    let clock = Shared::new(ManualClock::new(1_000));
    let client = erased_query_client_with_clock(
        ScriptedTransport::default(),
        clock,
        QueryClientConfig::default(),
    );
    let h_list = client
        .subscribe::<ListItems>(&1, QueryOptions::default().stale_time_ms(60_000))
        .unwrap();
    let h_item = client
        .subscribe::<GetItem>(&1, QueryOptions::default().stale_time_ms(60_000))
        .unwrap();
    let _ = block_on(client.fetch_handle::<ListItems>(h_list)).unwrap();
    let _ = block_on(client.fetch_handle::<GetItem>(h_item)).unwrap();

    let unauth_hits = Arc::new(AtomicUsize::new(0));
    let uh = Arc::clone(&unauth_hits);
    let _utok = client.set_unauthorized_callback(Shared::new(move |_| {
        uh.fetch_add(1, Ordering::Relaxed);
    }));

    let source = Shared::new(MemoryRealtimeSource::new());
    let dyn_src: Shared<dyn nativeview_query::RealtimeSource> = source.clone();
    let bridge = RealtimeBridge::attach_erased(
        &client,
        None,
        dyn_src,
        default_tag_decoder(),
        RealtimeBridgeConfig::default()
            .with_coalesce_ms(0)
            .with_resync_tags(vec![Tag64::of("items.list")]),
    );
    source.set_state(RealtimeConnectionState::Connected);

    // Narrowed `resync_tags` invalidates ONLY `ListItems`, leaving `GetItem` fresh!
    source.emit_event(RealtimeRawEvent::new("resync", "", None));
    assert!(client.read::<ListItems>(h_list).is_invalidated);
    assert!(!client.read::<GetItem>(h_item).is_invalidated);

    // Clear client (epoch 0 -> 1); stale 401 from epoch-0 bridge MUST be ignored!
    client.clear();
    source.emit_error(RealtimeError::Unauthorized(401));
    assert_eq!(unauth_hits.load(Ordering::Relaxed), 0);

    bridge.close();
    assert!(source.is_closed());
}

fn read_http_head(stream: &mut std::net::TcpStream) -> String {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 512];
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        match stream.read(&mut tmp) {
            Ok(0) | Err(_) => break,
            Ok(n) => buf.extend_from_slice(&tmp[..n]),
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

#[test]
fn http_sse_realtime_source_loopback_events_pause_resume_last_event_id_and_401() {
    // 1. Loopback SSE server supporting connect -> event -> pause -> resume with Last-Event-ID!
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let seen_headers = Arc::new(Mutex::new(Vec::<String>::new()));
    let headers_srv = Arc::clone(&seen_headers);
    let tag_hex = format!("{:x}", Tag64::of("items.list").raw());
    let tag_hex_srv = tag_hex.clone();

    let server = thread::spawn(move || {
        // Connection 1: send event with id "evt-10" and hold socket open until client pauses.
        if let Ok((mut s1, _)) = listener.accept() {
            let head = read_http_head(&mut s1);
            headers_srv.lock().unwrap().push(head);
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\n\r\nid: evt-10\nevent: invalidate\ndata: {tag_hex_srv}\n\n"
            );
            let _ = s1.write_all(resp.as_bytes());
            let _ = s1.flush();
            // Wait briefly for client to pause & drop socket.
            let mut sink = [0u8; 16];
            let _ = s1.set_read_timeout(Some(Duration::from_secs(2)));
            let _ = s1.read(&mut sink);
        }
        // Connection 2 (after resume): capture Last-Event-ID header and send `resync` + 204 end!
        if let Ok((mut s2, _)) = listener.accept() {
            let head = read_http_head(&mut s2);
            headers_srv.lock().unwrap().push(head);
            let resp = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\nid: evt-11\nevent: resync\ndata: \n\n";
            let _ = s2.write_all(resp.as_bytes());
            let _ = s2.flush();
            let mut sink = [0u8; 16];
            let _ = s2.set_read_timeout(Some(Duration::from_secs(2)));
            let _ = s2.read(&mut sink);
        }
    });

    let clock = Shared::new(ManualClock::new(1_000));
    let client = QueryClient::with_clock(
        ScriptedTransport::default(),
        CborCodec::default(),
        clock,
        QueryClientConfig::default(),
    );
    let h_list = client
        .subscribe::<ListItems>(&1, QueryOptions::default().stale_time_ms(60_000))
        .unwrap();
    let _ = block_on(client.fetch_handle::<ListItems>(h_list)).unwrap();
    assert!(!client.read::<ListItems>(h_list).is_invalidated);

    let http = Arc::new(HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback));
    let source = Arc::new(
        HttpSseRealtimeSource::new(Arc::clone(&http), format!("http://{addr}/events"))
            .with_authorization("Bearer test-token")
            .with_reconnect(
                SseReconnectConfig::default()
                    .with_max_reconnects(2)
                    .with_default_retry_ms(20),
            ),
    );
    let bridge = RealtimeBridge::attach(
        &client,
        None,
        source.clone(),
        default_tag_decoder(),
        RealtimeBridgeConfig::default().with_coalesce_ms(0),
    );

    let deadline = Instant::now() + Duration::from_secs(3);
    while !client.read::<ListItems>(h_list).is_invalidated && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
    assert!(client.read::<ListItems>(h_list).is_invalidated);
    assert_eq!(bridge.last_event_id().as_deref(), Some("evt-10"));

    // Pause -> closes socket while preserving `evt-10`; Resume -> reconnects with Last-Event-ID!
    bridge.pause();
    assert_eq!(bridge.state(), RealtimeConnectionState::Paused);
    let _ = block_on(client.fetch_handle::<ListItems>(h_list)).unwrap();
    assert!(!client.read::<ListItems>(h_list).is_invalidated);

    bridge.resume();
    let deadline2 = Instant::now() + Duration::from_secs(3);
    while bridge.last_event_id().as_deref() != Some("evt-11") && Instant::now() < deadline2 {
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(bridge.last_event_id().as_deref(), Some("evt-11"));
    assert!(client.read::<ListItems>(h_list).is_invalidated);

    bridge.close();
    let _ = server.join();

    let heads = seen_headers.lock().unwrap();
    assert_eq!(heads.len(), 2);
    assert!(heads[0].contains("Authorization: Bearer test-token"));
    assert!(
        heads[1]
            .lines()
            .any(|line| line.eq_ignore_ascii_case("last-event-id: evt-10")),
        "resumed SSE connection must send preserved Last-Event-ID header, got:\n{}",
        heads[1]
    );

    // 2. Loopback 401 triggers centralized `on_unauthorized` callback once and closes cleanly!
    let listener_401 = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr_401 = listener_401.local_addr().unwrap();
    let srv_401 = thread::spawn(move || {
        if let Ok((mut s, _)) = listener_401.accept() {
            let _ = read_http_head(&mut s);
            let _ = s.write_all(
                b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            );
        }
    });
    let unauth_count = Arc::new(AtomicUsize::new(0));
    let uc = Arc::clone(&unauth_count);
    let _utok = client.set_unauthorized_callback(Shared::new(move |ev| {
        assert_eq!(ev.source, UnauthorizedSource::Realtime);
        uc.fetch_add(1, Ordering::Relaxed);
    }));
    let src_401 = Arc::new(
        HttpSseRealtimeSource::new(http, format!("http://{addr_401}/events"))
            .with_reconnect(SseReconnectConfig::default().with_max_reconnects(3)),
    );
    let bridge_401 = RealtimeBridge::attach(
        &client,
        None,
        src_401,
        default_tag_decoder(),
        RealtimeBridgeConfig::default(),
    );
    let deadline3 = Instant::now() + Duration::from_secs(3);
    while unauth_count.load(Ordering::Relaxed) == 0 && Instant::now() < deadline3 {
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(unauth_count.load(Ordering::Relaxed), 1);
    bridge_401.close();
    let _ = srv_401.join();
}

#[test]
fn realtime_directive_batch_applies_entity_patch_and_invalidation_with_bounded_depth() {
    let clock = Shared::new(ManualClock::new(1_000));
    let client = QueryClient::with_clock(
        ScriptedTransport::default(),
        CborCodec::default(),
        clock,
        QueryClientConfig::default(),
    );
    let entities = EntityStore::with_clock(client.clock());
    let h = client
        .subscribe::<crate::GetItem>(&7, QueryOptions::default().stale_time_ms(60_000))
        .unwrap();
    let _ = block_on(client.fetch_handle::<crate::GetItem>(h)).unwrap();
    assert!(!client.read::<crate::GetItem>(h).is_invalidated);

    let src = Arc::new(MemoryRealtimeSource::new());
    let decoder = Shared::new(|raw: &RealtimeRawEvent| {
        if raw.event == "combo" {
            let mut fields = std::collections::BTreeMap::new();
            fields.insert("title".to_owned(), EntityValue::Text("Patched".into()));
            return RealtimeDirective::Batch(vec![
                RealtimeDirective::EntityPatch(RealtimeRowPatch::Upsert {
                    table: "items".into(),
                    id: EntityId::new("7"),
                    fields,
                    sequence: 3,
                }),
                RealtimeDirective::InvalidateTags(vec![Tag64::keyed("item", 7u64)]),
            ]);
        }
        if raw.event == "deep" {
            let mut d = RealtimeDirective::InvalidateAll;
            for _ in 0..32 {
                d = RealtimeDirective::Batch(vec![d]);
            }
            return d;
        }
        RealtimeDirective::Ignore
    });

    let bridge = RealtimeBridge::attach(
        &client,
        Some(entities.clone()),
        Arc::clone(&src),
        decoder,
        RealtimeBridgeConfig::default().with_coalesce_ms(0),
    );

    src.emit_event(RealtimeRawEvent::new("combo", "", Some("b1".into())));
    assert!(client.read::<crate::GetItem>(h).is_invalidated);
    assert_eq!(
        entities
            .effective_row("items", &EntityId::new("7"))
            .unwrap()
            .fields["title"],
        EntityValue::Text("Patched".into())
    );

    let _ = block_on(client.fetch_handle::<crate::GetItem>(h)).unwrap();
    assert!(!client.read::<crate::GetItem>(h).is_invalidated);
    src.emit_event(RealtimeRawEvent::new("deep", "", None));
    assert!(!client.read::<crate::GetItem>(h).is_invalidated);
    bridge.close();
}
