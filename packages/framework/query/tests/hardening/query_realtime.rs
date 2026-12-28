//! Query GC, hydration/lazy-decode optimistic invariants, `RealtimeBridge` `last_event_id` wake,
//! and loopback `HttpSseRealtimeSource` rapid pause/resume concurrency regression tests.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use nativeview_http::{HttpClient, SseReconnectConfig, SsrfPolicy};
use nativeview_query::{
    default_tag_decoder, HttpSseRealtimeSource, ManualClock, MemoryRealtimeSource, QueryClient,
    QueryClientConfig, QueryOptions, RealtimeBridge, RealtimeBridgeConfig,
    RealtimeConnectionState, RealtimeRawEvent, Shared,
};
use nativeview_rpc::{
    procedures, BoxFuture, CborCodec, DomainStatus, RawCall, RawReply, Tag64, Transport,
    TransportError,
};

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct Item {
    #[n(0)]
    id: u64,
    #[n(1)]
    title: String,
    #[n(2)]
    closed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
enum DemoErr {
    #[n(0)]
    Rejected,
}

impl DomainStatus for DemoErr {}

procedures! {
    query GetItem = "hardening.v1.Items/Get" (u64) -> Item, DemoErr,
        tags |id, sink| {
            sink.push(Tag64::keyed("item", *id));
        };
}

#[derive(Clone, Default)]
struct DummyTransport;

impl Transport for DummyTransport {
    fn call_raw<'a>(&'a self, _req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
        Box::pin(async { Err(TransportError::config("unused in offline test")) })
    }
}

#[test]
fn gc_sweep_preserves_unsubscribed_slots_with_active_optimistic_seeds() {
    let clock = Shared::new(ManualClock::new(1_000));
    let client = QueryClient::with_clock(
        DummyTransport,
        CborCodec::default(),
        clock.clone(),
        QueryClientConfig {
            max_entries: 1,
            default_options: QueryOptions::default().gc_time_ms(0),
            ..QueryClientConfig::default()
        },
    );

    let handle = client.apply_optimistic(|tx| {
        tx.seed_query::<GetItem>(
            &1,
            Item {
                id: 1,
                title: "Seed1".into(),
                closed: false,
            },
        )
        .unwrap()
        .seed_query::<GetItem>(
            &2,
            Item {
                id: 2,
                title: "Seed2".into(),
                closed: true,
            },
        )
        .unwrap();
    });
    assert_eq!(handle.touched_count(), 2);

    clock.advance(10_000);
    assert_eq!(client.gc_sweep(16), 0);

    let h1 = client
        .subscribe::<GetItem>(&1, QueryOptions::default().gc_time_ms(0))
        .unwrap();
    let h2 = client
        .subscribe::<GetItem>(&2, QueryOptions::default().gc_time_ms(0))
        .unwrap();
    assert_eq!(client.read::<GetItem>(h1).data.unwrap().title, "Seed1");
    assert_eq!(client.read::<GetItem>(h2).data.unwrap().title, "Seed2");

    client.rollback_optimistic(&handle);
    client.unsubscribe(h1);
    client.unsubscribe(h2);
    clock.advance(10_000);
    assert!(client.gc_sweep(16) >= 2);
}

#[test]
fn hydration_blocked_by_optimistic_seed_and_upsert_query_defers_lazy_hydrated() {
    let clock = Shared::new(ManualClock::new(1_000));
    let ssr = QueryClient::with_clock(
        DummyTransport,
        CborCodec::default(),
        clock.clone(),
        QueryClientConfig::default(),
    );
    ssr.set_query_data::<GetItem>(
        &10,
        Item {
            id: 10,
            title: "Hydrated10".into(),
            closed: false,
        },
    )
    .unwrap();
    ssr.set_query_data::<GetItem>(
        &20,
        Item {
            id: 20,
            title: "Hydrated20".into(),
            closed: false,
        },
    )
    .unwrap();
    let blob = ssr.dehydrate_bytes().unwrap();

    // Part A: Slot 10 already carries an optimistic seed -> hydration skips it and keeps seed.
    let client = QueryClient::with_clock(
        DummyTransport,
        CborCodec::default(),
        clock,
        QueryClientConfig::default(),
    );
    let _seed = client.apply_optimistic(|tx| {
        tx.seed_query::<GetItem>(
            &10,
            Item {
                id: 10,
                title: "LocalSeed10".into(),
                closed: true,
            },
        )
        .unwrap();
    });
    assert_eq!(client.hydrate_bytes(&blob).unwrap(), 1);
    let h10 = client
        .subscribe::<GetItem>(&10, QueryOptions::default())
        .unwrap();
    assert_eq!(client.read::<GetItem>(h10).data.unwrap().title, "LocalSeed10");

    // Part B: Slot 20 is hydrated (`raw_response = Some`, `committed = None`, unread!).
    // `upsert_query` MUST defer folding until lazy `read()` decodes `raw_response`.
    let observed_inputs: Arc<Mutex<Vec<Option<String>>>> = Arc::new(Mutex::new(Vec::new()));
    let obs_cb = Arc::clone(&observed_inputs);
    let _up = client.apply_optimistic(|tx| {
        tx.upsert_query::<GetItem>(&20, move |cur| {
            obs_cb.lock().unwrap().push(cur.map(|i| i.title.clone()));
            match cur {
                Some(existing) => Item {
                    title: format!("{}+opt", existing.title),
                    closed: true,
                    ..existing.clone()
                },
                None => Item {
                    id: 20,
                    title: "BOGUS_NONE".into(),
                    closed: false,
                },
            }
        })
        .unwrap();
    });
    assert!(
        observed_inputs.lock().unwrap().is_empty(),
        "upsert_query must not fold over bogus None before lazy hydration decodes raw_response"
    );

    let h20 = client
        .subscribe::<GetItem>(&20, QueryOptions::default())
        .unwrap();
    let snap20 = client.read::<GetItem>(h20);
    assert_eq!(
        observed_inputs.lock().unwrap().as_slice(),
        &[Some("Hydrated20".to_owned())]
    );
    assert_eq!(snap20.data.as_ref().unwrap().title, "Hydrated20+opt");
    assert!(snap20.data.as_ref().unwrap().closed);
    assert!(snap20.is_optimistic());
}

#[test]
fn realtime_bridge_wakes_state_cb_only_when_last_event_id_changes() {
    let clock = Shared::new(ManualClock::new(1_000));
    let client = QueryClient::with_clock(
        DummyTransport,
        CborCodec::default(),
        clock,
        QueryClientConfig::default(),
    );
    let src = Arc::new(MemoryRealtimeSource::new());
    let bridge = RealtimeBridge::attach(
        &client,
        None,
        Arc::clone(&src),
        default_tag_decoder(),
        RealtimeBridgeConfig::default().with_coalesce_ms(0),
    );
    src.set_state(RealtimeConnectionState::Connected);

    let wakes = Arc::new(AtomicUsize::new(0));
    let w_cb = Arc::clone(&wakes);
    let _tok = bridge.set_state_wake_callback(Shared::new(move || {
        w_cb.fetch_add(1, Ordering::Relaxed);
    }));

    src.emit_event(RealtimeRawEvent::new("ping", "", None));
    src.emit_event(RealtimeRawEvent::new("ping", "", Some(String::new())));
    assert_eq!(wakes.load(Ordering::Relaxed), 0);

    src.emit_event(RealtimeRawEvent::new("ping", "", Some("evt-1".into())));
    assert_eq!(wakes.load(Ordering::Relaxed), 1);
    src.emit_event(RealtimeRawEvent::new("ping", "", Some("evt-1".into())));
    assert_eq!(wakes.load(Ordering::Relaxed), 1);
    src.emit_event(RealtimeRawEvent::new("ping", "", Some("evt-2".into())));
    assert_eq!(wakes.load(Ordering::Relaxed), 2);
    assert_eq!(bridge.last_event_id().as_deref(), Some("evt-2"));
    bridge.close();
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
fn http_sse_rapid_pause_resume_never_overwrites_connected_with_stale_paused() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let stop_srv = Arc::new(AtomicBool::new(false));
    let stop_flag = Arc::clone(&stop_srv);
    let conn_seq = Arc::new(AtomicUsize::new(0));
    let conn_seq_srv = Arc::clone(&conn_seq);

    let server = thread::spawn(move || {
        let mut active = Vec::new();
        while !stop_flag.load(Ordering::Acquire) {
            match listener.accept() {
                Ok((mut s, _)) => {
                    let _ = s.set_nonblocking(false);
                    let _ = read_http_head(&mut s);
                    let id = conn_seq_srv.fetch_add(1, Ordering::Relaxed) + 1;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\n\r\nid: burst-{id}\nevent: ping\ndata: ok\n\n"
                    );
                    let _ = s.write_all(resp.as_bytes());
                    let _ = s.flush();
                    active.push(s);
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(2));
                }
                Err(_) => break,
            }
        }
        drop(active);
    });

    let clock = Shared::new(ManualClock::new(1_000));
    let client = QueryClient::with_clock(
        DummyTransport,
        CborCodec::default(),
        clock,
        QueryClientConfig::default(),
    );
    let http = Arc::new(HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback));
    let source = Arc::new(
        HttpSseRealtimeSource::new(http, format!("http://{addr}/events")).with_reconnect(
            SseReconnectConfig::default()
                .with_max_reconnects(2)
                .with_default_retry_ms(10),
        ),
    );
    let bridge = RealtimeBridge::attach(
        &client,
        None,
        source,
        default_tag_decoder(),
        RealtimeBridgeConfig::default().with_coalesce_ms(0),
    );

    let init_deadline = Instant::now() + Duration::from_secs(3);
    while bridge.state() != RealtimeConnectionState::Connected && Instant::now() < init_deadline {
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(bridge.state(), RealtimeConnectionState::Connected);

    let b1 = bridge.clone();
    let b2 = bridge.clone();
    let t1 = thread::spawn(move || {
        for _ in 0..20 {
            b1.pause();
            thread::yield_now();
            b1.resume();
        }
    });
    let t2 = thread::spawn(move || {
        for _ in 0..20 {
            b2.pause();
            thread::sleep(Duration::from_millis(1));
            b2.resume();
        }
    });
    t1.join().unwrap();
    t2.join().unwrap();
    bridge.resume();

    let settle_deadline = Instant::now() + Duration::from_secs(4);
    while bridge.state() != RealtimeConnectionState::Connected && Instant::now() < settle_deadline {
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        bridge.state(),
        RealtimeConnectionState::Connected,
        "rapid pause/resume must never leave stale Paused overwriting Connected"
    );
    thread::sleep(Duration::from_millis(30));
    assert_eq!(bridge.state(), RealtimeConnectionState::Connected);

    bridge.close();
    assert_eq!(bridge.state(), RealtimeConnectionState::Closed);
    stop_srv.store(true, Ordering::Release);
    let _ = server.join();
}
