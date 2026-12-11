//! Live subprocess end-to-end integration test for `NvWireKind::DispatchOutcome` close-request
//! routing over `nv://pair` (`[INV:close-request-single-path]`):
//! - Spawns real `nv pair` hosting `nativeview-example-kitchen-sink`.
//! - Connects a real `nv_runtime::SurfaceRuntime` thin client over `nv://pair?...` plus an
//!   observer `NvWireClient` (used both to locate button `NodeId`s in the synced tree and to
//!   verify `DispatchOutcome` is never broadcast to other peers).
//! - Verifies `Escape` and `GoBack` close Kitchen Sink's escapable `Clipped Dialog` cleanly,
//!   while non-escapable `Sticky Dialog` (`close_on_escape: false`) blocks `Escape`.

use std::io::{BufRead, BufReader};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, OnceLock};
use std::time::{Duration, Instant};

use nativeview_abi::{
    EventBatchBuf, EventFlags, KeyEventInput, NodeId, SurfaceId, TimestampUs, CLOSE_KEY_ESCAPE,
    CLOSE_KEY_GO_BACK,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{StoreBackend, StoreWireReplica, Viewport};
use nativeview_store::NodeStore;
use nativeview_tables::tables::{
    core_realization_order, register_core_tables, Interaction, TextContent,
};
use nativeview_wire::{
    parse_cert_hash_hex, parse_wire_uri, NvWireClient, NvWireClientConfig, NvWireKind,
};
use nv_runtime::{RuntimeBuilder, SurfaceRuntime};

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct ReadyInfo {
    token: String,
    udp_addr: SocketAddr,
    tcp_addr: SocketAddr,
    cert_hash_hex: String,
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("tools dir")
        .parent()
        .expect("packages dir")
        .parent()
        .expect("workspace root")
        .to_path_buf()
}

fn target_dir(root: &Path) -> PathBuf {
    match std::env::var_os("CARGO_TARGET_DIR") {
        Some(val) => {
            let p = PathBuf::from(val);
            if p.is_absolute() { p } else { root.join(p) }
        }
        None => root.join("target"),
    }
}

fn kitchen_sink_cdylib_path() -> PathBuf {
    static DYLIB: OnceLock<PathBuf> = OnceLock::new();
    DYLIB
        .get_or_init(|| {
            let root = workspace_root();
            let ext = if cfg!(target_os = "macos") {
                "dylib"
            } else if cfg!(target_os = "windows") {
                "dll"
            } else {
                "so"
            };
            let prefix = if cfg!(target_os = "windows") { "" } else { "lib" };
            let path = target_dir(&root)
                .join("debug")
                .join(format!("{prefix}nativeview_example_kitchen_sink.{ext}"));
            let status = Command::new("cargo")
                .args(["build", "--locked", "-p", "nativeview-example-kitchen-sink"])
                .current_dir(&root)
                .status()
                .expect("build kitchen-sink");
            assert!(status.success(), "kitchen-sink build failed: {status}");
            path
        })
        .clone()
}

fn parse_ready_line(line: &str) -> Option<ReadyInfo> {
    let rest = line.trim().strip_prefix("NV_PAIR_READY ")?;
    let (mut token, mut udp_addr, mut tcp_addr, mut cert_hash_hex) = (None, None, None, None);
    for part in rest.split_whitespace() {
        if let Some(v) = part.strip_prefix("token=") {
            token = Some(v.to_owned());
        } else if let Some(v) = part.strip_prefix("udp=") {
            udp_addr = v.parse::<SocketAddr>().ok();
        } else if let Some(v) = part.strip_prefix("tcp=") {
            tcp_addr = v.parse::<SocketAddr>().ok();
        } else if let Some(v) = part.strip_prefix("cert_hash=") {
            cert_hash_hex = Some(v.to_owned());
        }
    }
    Some(ReadyInfo {
        token: token?,
        udp_addr: udp_addr?,
        tcp_addr: tcp_addr?,
        cert_hash_hex: cert_hash_hex?,
    })
}

fn spawn_pair_ready() -> (ChildGuard, ReadyInfo) {
    let dylib = kitchen_sink_cdylib_path();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_nv"));
    cmd.arg("pair")
        .arg("--dylib")
        .arg(&dylib)
        .args(["--host", "127.0.0.1", "--udp-port", "0", "--ws-port", "0"])
        .current_dir(workspace_root())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd.spawn().expect("spawn nv pair");
    let stdout = child.stdout.take().expect("piped stdout");
    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });

    let guard = ChildGuard(child);
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut ready = None;
    while Instant::now() < deadline {
        let rem = deadline.saturating_duration_since(Instant::now());
        if let Ok(line) = rx.recv_timeout(rem.min(Duration::from_millis(200)))
            && let Some(info) = parse_ready_line(&line)
        {
            ready = Some(info);
            break;
        }
    }
    (guard, ready.expect("nv pair did not emit NV_PAIR_READY within timeout"))
}

fn find_pressable_with_label(store: &NodeStore, label: &str) -> Option<NodeId> {
    fn walk(
        store: &NodeStore,
        id: NodeId,
        nearest_pressable: Option<NodeId>,
        label: &str,
    ) -> Option<NodeId> {
        if !store.is_live(id) {
            return None;
        }
        let active_pressable = if store
            .try_row::<Interaction>(id)
            .is_some_and(|i| !i.listeners().is_empty())
        {
            Some(id)
        } else {
            nearest_pressable
        };
        if store
            .try_row::<TextContent>(id)
            .is_some_and(|t| t.text().trim() == label)
        {
            return active_pressable;
        }
        for &child in store.children(id) {
            if let Some(found) = walk(store, child, active_pressable, label) {
                return Some(found);
            }
        }
        None
    }
    walk(store, NodeId::ROOT, None, label)
}

fn pump_observer_and_runtime(
    timeout: Duration,
    observer: &NvWireClient,
    replica: &mut StoreWireReplica<HeadlessBackend>,
    rt: &mut SurfaceRuntime,
    mut pred: impl FnMut(&StoreWireReplica<HeadlessBackend>, &mut SurfaceRuntime) -> bool,
) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        while let Some(frame) = observer.try_recv_frame() {
            assert_ne!(
                frame.kind,
                NvWireKind::DispatchOutcome,
                "observer peer must never receive another peer's DispatchOutcome"
            );
            if matches!(frame.kind, NvWireKind::SceneKeyframe | NvWireKind::CommandDelta)
                && !frame.payload.is_empty()
            {
                let _ = replica.submit_nv02_frame(&frame.payload);
            }
        }
        let _ = rt.tick(0.016);
        if pred(replica, rt) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    pred(replica, rt)
}

fn send_press(rt: &mut SurfaceRuntime, node: NodeId, ts: u64) {
    let mut batch = EventBatchBuf::with_capacity(1, 0);
    batch.push_press(SurfaceId::ROOT, node, TimestampUs(ts), 20.0, 12.0);
    rt.dispatch_events(batch.as_validated()).expect("dispatch press");
}

fn send_close_key(rt: &mut SurfaceRuntime, key: &str, ts: u64) {
    let mut batch = EventBatchBuf::with_capacity(1, 16);
    batch.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: NodeId::ROOT,
        timestamp: TimestampUs(ts),
        key,
        code: key,
        flags: EventFlags::EMPTY,
        key_code: 0,
    });
    rt.dispatch_events(batch.as_validated()).expect("dispatch key");
}

#[test]
fn nv_pair_live_escape_and_goback_close_escapable_dialog_and_respect_sticky_modal() {
    register_core_tables();
    let (_child, ready) = spawn_pair_ready();
    let cert_hash = parse_cert_hash_hex(&ready.cert_hash_hex).expect("cert hash");

    let pair_uri = format!(
        "nv://pair?host=127.0.0.1&quic={}&wss={}&token={}&cert_hash={}",
        ready.udp_addr.port(),
        ready.tcp_addr.port(),
        ready.token,
        ready.cert_hash_hex
    );

    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 1280.0,
            height: 800.0,
            scale_factor: 1.0,
        })
        .build();
    rt.pair_connect(&pair_uri, "").expect("pair_connect");

    let obs_cfg =
        NvWireClientConfig::new(ready.token.clone(), "observer-peer").with_cert_sha256(cert_hash);
    let obs_uri = parse_wire_uri(&format!("wss://{}/nativeview-wire", ready.tcp_addr))
        .expect("observer uri");
    let observer = NvWireClient::connect_uri_sync(&obs_uri, &obs_cfg).expect("observer connect");

    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 1280.0,
            height: 800.0,
            scale_factor: 1.0,
        },
    );
    let mut replica = StoreWireReplica::new(headless, core_realization_order());

    // Wait for initial Kitchen Sink tree on both observer and paired SurfaceRuntime.
    assert!(
        pump_observer_and_runtime(Duration::from_secs(5), &observer, &mut replica, &mut rt, |rep, rt| {
            find_pressable_with_label(rep.store(), "Overlays").is_some()
                && rt.pair_is_connected()
                && rt.acquire_scene().is_ok_and(|g| g.view().node_capacity > 2)
        }),
        "Kitchen Sink initial scene must sync"
    );

    // Navigate to Overlays section.
    let overlays_nav = find_pressable_with_label(replica.store(), "Overlays").expect("Overlays nav");
    send_press(&mut rt, overlays_nav, 1_000);
    assert!(
        pump_observer_and_runtime(Duration::from_secs(5), &observer, &mut replica, &mut rt, |rep, _| {
            find_pressable_with_label(rep.store(), "Clipped Dialog").is_some()
                && find_pressable_with_label(rep.store(), "Sticky Dialog").is_some()
        }),
        "Overlays section with Clipped Dialog & Sticky Dialog triggers must render"
    );
    assert_eq!(rt.acquire_scene().expect("scene").view().overlay_count, 0);

    // 1. Open escapable Clipped Dialog -> Escape closes it over nv://pair.
    let clipped_btn =
        find_pressable_with_label(replica.store(), "Clipped Dialog").expect("Clipped Dialog btn");
    send_press(&mut rt, clipped_btn, 2_000);
    assert!(
        pump_observer_and_runtime(Duration::from_secs(4), &observer, &mut replica, &mut rt, |_, rt| {
            rt.acquire_scene().is_ok_and(|g| g.view().overlay_count == 1)
        }),
        "Clipped Dialog must open"
    );

    send_close_key(&mut rt, CLOSE_KEY_ESCAPE, 2_100);
    assert!(
        pump_observer_and_runtime(Duration::from_secs(4), &observer, &mut replica, &mut rt, |_, rt| {
            rt.acquire_scene().is_ok_and(|g| g.view().overlay_count == 0)
        }),
        "Escape over nv://pair must close escapable Clipped Dialog"
    );

    // 2. Re-open Clipped Dialog -> GoBack (Android Back) closes it too.
    let clipped_btn2 =
        find_pressable_with_label(replica.store(), "Clipped Dialog").expect("Clipped Dialog btn 2");
    send_press(&mut rt, clipped_btn2, 3_000);
    assert!(
        pump_observer_and_runtime(Duration::from_secs(4), &observer, &mut replica, &mut rt, |_, rt| {
            rt.acquire_scene().is_ok_and(|g| g.view().overlay_count == 1)
        }),
        "Clipped Dialog must re-open"
    );

    send_close_key(&mut rt, CLOSE_KEY_GO_BACK, 3_100);
    assert!(
        pump_observer_and_runtime(Duration::from_secs(4), &observer, &mut replica, &mut rt, |_, rt| {
            rt.acquire_scene().is_ok_and(|g| g.view().overlay_count == 0)
        }),
        "GoBack over nv://pair must close escapable Clipped Dialog"
    );

    // 3. Open non-escapable Sticky Dialog (`close_on_escape: false`) -> Escape must be blocked!
    let sticky_btn =
        find_pressable_with_label(replica.store(), "Sticky Dialog").expect("Sticky Dialog btn");
    send_press(&mut rt, sticky_btn, 4_000);
    assert!(
        pump_observer_and_runtime(Duration::from_secs(4), &observer, &mut replica, &mut rt, |_, rt| {
            rt.acquire_scene().is_ok_and(|g| g.view().overlay_count == 1)
        }),
        "Sticky Dialog must open"
    );

    send_close_key(&mut rt, CLOSE_KEY_ESCAPE, 4_100);
    let closed_unexpectedly =
        pump_observer_and_runtime(Duration::from_millis(350), &observer, &mut replica, &mut rt, |_, rt| {
            rt.acquire_scene().is_ok_and(|g| g.view().overlay_count == 0)
        });
    assert!(
        !closed_unexpectedly,
        "non-escapable Sticky Dialog must block Escape over nv://pair"
    );
    assert_eq!(rt.acquire_scene().expect("scene").view().overlay_count, 1);

    observer.close();
    rt.pair_disconnect().expect("disconnect");
}
