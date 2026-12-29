//! A paired thin client forwards its rendering host's `SERVICE_WINDOW` state (host environment,
//! safe-area and keyboard insets) to the remote app over `NvWireKind::HostEvents`: the current
//! state when a session starts, again on every change, never an unchanged report, and all of it
//! again after a reconnect.

use nativeview_abi::{
    encode_host_environment, HostServiceId, NvHostEventBatchBuilder, NvHostEventBatchRef,
    NvHostEventKind, NV_EVENT_WINDOW_HOST_ENVIRONMENT, NV_EVENT_WINDOW_KEYBOARD_INSETS,
    NV_EVENT_WINDOW_SAFE_AREA_INSETS, NV_HOST_TOOLKIT_APPKIT, NV_HOST_TOOLKIT_SKIA,
    NV_KEYBOARD_INSET_FLAG_VISIBLE, SERVICE_WINDOW,
};
use nativeview_wire::{NvWireTransportKind, PairConnectConfig};
use nv_runtime::{PairReplicaClient, SurfaceRuntime};

use super::*;

type Records = Vec<(u32, Vec<u8>)>;

fn environment(toolkit: u32, tables: &[&str]) -> Vec<u8> {
    let keys: Vec<u64> = tables.iter().map(|t| nativeview_abi::Key64::of(t).0).collect();
    let mut out = Vec::new();
    encode_host_environment(toolkit, &keys, &mut out);
    out
}

fn safe_area(top: f32) -> Vec<u8> {
    let mut out = vec![0u8; 16];
    out[0..4].copy_from_slice(&top.to_le_bytes());
    out
}

fn keyboard(height: f32) -> Vec<u8> {
    let mut out = vec![0u8; 8];
    out[0..4].copy_from_slice(&height.to_le_bytes());
    out[6..8].copy_from_slice(&(NV_KEYBOARD_INSET_FLAG_VISIBLE as u16).to_le_bytes());
    out
}

fn bind(token: &str, wss: SocketAddr) -> NvWireServer {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let addr = "127.0.0.1:0".parse().expect("loopback socket addr");
        let res = NvWireServer::bind_sync(NvWireServerConfig::new(addr, wss, token));
        if res.is_ok() || Instant::now() >= deadline {
            return res.expect("bind wire server");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The records of the next `HostEvents` frame `server` receives while `pump` drives the client.
/// Asserts the batch holds only `SERVICE_WINDOW` pushes.
fn next_host_events(server: &NvWireServer, timeout: Duration, mut pump: impl FnMut()) -> Option<Records> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        pump();
        while let Some(msg) = server.try_recv_inbound() {
            if msg.frame.kind != NvWireKind::HostEvents {
                continue;
            }
            let batch = NvHostEventBatchRef::parse(&msg.frame.payload).expect("HostEvents carries an NvHostEventBatch");
            return Some(
                batch
                    .iter()
                    .map(|r| {
                        assert_eq!((r.kind, r.service_id), (NvHostEventKind::Push, HostServiceId(SERVICE_WINDOW)));
                        (r.method_or_event_or_channel, r.payload.to_vec())
                    })
                    .collect(),
            );
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    None
}

#[test]
fn surface_runtime_forwards_host_window_state_on_connect_change_and_reconnect() {
    let token = "pair-host-events-runtime";
    let server1 = bind(token, "127.0.0.1:0".parse().unwrap());
    let wss = server1.wss_addr();

    let mut rt = RuntimeBuilder::new().viewport(Viewport { width: 390.0, height: 844.0, scale_factor: 3.0 }).build();
    let push = |rt: &SurfaceRuntime, event: u32, payload: &[u8]| {
        rt.push_host_event(HostServiceId(SERVICE_WINDOW), event, payload).expect("push host event");
    };
    // The host reports before it pairs, as native hosts do when their surface starts.
    let appkit = environment(NV_HOST_TOOLKIT_APPKIT, &["nv.toggle", "nv.select"]);
    push(&rt, NV_EVENT_WINDOW_HOST_ENVIRONMENT, &appkit);
    push(&rt, NV_EVENT_WINDOW_SAFE_AREA_INSETS, &safe_area(59.0));
    rt.pair_connect(&format!("ws://{wss}/nativeview-wire"), token).expect("pair_connect");
    assert!(wait_until(Duration::from_secs(3), || rt.pair_is_connected()));

    let tick = |rt: &mut SurfaceRuntime| {
        let _ = rt.tick(0.016);
    };
    let on_connect = next_host_events(&server1, Duration::from_secs(3), || tick(&mut rt)).expect("state on connect");
    assert_eq!(
        on_connect,
        vec![(NV_EVENT_WINDOW_HOST_ENVIRONMENT, appkit.clone()), (NV_EVENT_WINDOW_SAFE_AREA_INSETS, safe_area(59.0))],
        "the whole latched state goes up when the session starts, environment first"
    );

    // An unchanged report is not resent.
    push(&rt, NV_EVENT_WINDOW_HOST_ENVIRONMENT, &appkit);
    assert!(next_host_events(&server1, Duration::from_millis(150), || tick(&mut rt)).is_none());

    // A change sends only what changed.
    let skia = environment(NV_HOST_TOOLKIT_SKIA, &["nv.toggle"]);
    push(&rt, NV_EVENT_WINDOW_HOST_ENVIRONMENT, &skia);
    let changed = next_host_events(&server1, Duration::from_secs(2), || tick(&mut rt)).expect("changed environment");
    assert_eq!(changed, vec![(NV_EVENT_WINDOW_HOST_ENVIRONMENT, skia.clone())]);

    push(&rt, NV_EVENT_WINDOW_KEYBOARD_INSETS, &keyboard(336.0));
    let kb = next_host_events(&server1, Duration::from_secs(2), || tick(&mut rt)).expect("keyboard insets");
    assert_eq!(kb, vec![(NV_EVENT_WINDOW_KEYBOARD_INSETS, keyboard(336.0))]);

    // A new session (server restarted on the same port) gets the latest state again.
    server1.shutdown();
    drop(server1);
    assert!(wait_until(Duration::from_secs(3), || !rt.pair_is_connected()));
    let server2 = bind(token, wss);
    let replay = next_host_events(&server2, Duration::from_secs(5), || tick(&mut rt)).expect("replay after reconnect");
    assert_eq!(
        replay,
        vec![
            (NV_EVENT_WINDOW_HOST_ENVIRONMENT, skia),
            (NV_EVENT_WINDOW_SAFE_AREA_INSETS, safe_area(59.0)),
            (NV_EVENT_WINDOW_KEYBOARD_INSETS, keyboard(336.0)),
        ]
    );

    rt.pair_disconnect().expect("pair_disconnect");
    server2.shutdown();
}

#[test]
fn replica_client_forwards_reported_host_environment_and_replays_it_on_reconnect() {
    let token = "pair-host-events-replica";
    let server1 = bind(token, "127.0.0.1:0".parse().unwrap());
    let wss = server1.wss_addr();
    let config = PairConnectConfig::new(format!("ws://{wss}/nativeview-wire"), token.to_owned(), NvWireTransportKind::Ws);
    let mut client = PairReplicaClient::connect(config, "host-events-test").expect("connect replica");

    let skia = environment(NV_HOST_TOOLKIT_SKIA, &["nv.toggle"]);
    let mut batch = NvHostEventBatchBuilder::new();
    batch.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_HOST_ENVIRONMENT, &skia).unwrap();
    batch.push_push(0x0042, 7, b"not window state").unwrap();
    assert!(client.report_host_events(batch.as_bytes()), "a new environment goes upstream at once");
    let pump = |client: &mut PairReplicaClient| {
        let _ = client.take_queued_wire_frame();
    };
    let sent = next_host_events(&server1, Duration::from_secs(3), || pump(&mut client)).expect("reported environment");
    assert_eq!(sent, vec![(NV_EVENT_WINDOW_HOST_ENVIRONMENT, skia.clone())], "only window state is forwarded");

    assert!(!client.report_host_events(batch.as_bytes()), "an unchanged report is not resent");

    server1.shutdown();
    drop(server1);
    assert!(wait_until(Duration::from_secs(3), || !client.is_connected()));
    let server2 = bind(token, wss);
    let replay = next_host_events(&server2, Duration::from_secs(5), || pump(&mut client)).expect("replay after reconnect");
    assert_eq!(replay, vec![(NV_EVENT_WINDOW_HOST_ENVIRONMENT, skia)]);

    client.disconnect();
    server2.shutdown();
}
