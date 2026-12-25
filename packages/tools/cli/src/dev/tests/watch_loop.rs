//! Regression tests for `run_watch_loop` trigger ordering, `ForceScan` completion, and
//! independent native/web build base tracking (failed initial web build + Tier-1 web sync).

use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossbeam_channel::{bounded, unbounded};
use nativeview_abi::{PlaceRemap, RemappedPlace};
use nativeview_codec::NvDecode;
use nativeview_engine::HotPatchMsg;
use nativeview_style_live::{class_program, Code, Edit};
use tungstenite::{stream::MaybeTlsStream, Message, WebSocket};

use super::super::control::{ControlRequest, DevCoordinator, WatchTrigger};
use super::super::live::Live;
use super::super::session::DevSessionFiles;
use super::super::settle::WaitForMode;
use super::super::tty::DevLogSink;
use super::super::watch_loop::{run_watch_loop, BuildOutcome, BuildRemap, WatchLoopState};
use super::super::ws::DevWsHub;
use crate::source::Show;

const PAGE: &str = "fn page() -> impl View {\n    view! { Node(class: \"p-4\") }\n}\n";

fn setup_workspace(name: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "nv-watch-loop-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let src = dir.join("app/src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(dir.join("Cargo.toml"), "[workspace]\n").unwrap();
    std::fs::write(dir.join("app/Cargo.toml"), "[package]\nname = \"app\"\n").unwrap();
    std::fs::write(src.join("page.rs"), PAGE).unwrap();
    let dir = std::fs::canonicalize(&dir).unwrap();
    let src = dir.join("app/src");
    (dir, src)
}

fn connect_native(hub: &DevWsHub) -> WebSocket<MaybeTlsStream<TcpStream>> {
    let url = format!("ws://{}", hub.local_addr());
    let (mut ws, _) = tungstenite::connect(&url).unwrap();
    let hello = HotPatchMsg::ClientHello {
        client_kind: "desktop".into(),
        bundle_hash: String::new(),
        reloaded_generation: 0,
    };
    ws.send(Message::Binary(hello.to_bytes().unwrap().into())).unwrap();
    // Drain initial DevStatus greeting.
    let _ = ws.read().unwrap();
    ws
}

fn next_source_edits(ws: &mut WebSocket<MaybeTlsStream<TcpStream>>) -> (u64, Vec<Edit>) {
    loop {
        if let Message::Binary(bytes) = ws.read().unwrap()
            && let Ok(HotPatchMsg::SourceEdits { generation, edits }) = HotPatchMsg::from_bytes(&bytes)
        {
            return (generation, Vec::<Edit>::decode_exact(&edits).unwrap());
        }
    }
}

/// Regression for item 3a: `ForceScan` followed immediately by `ForceRebuild` during a `notify`
/// debounce window must NOT swallow `ForceScan` (so `nv dev wait` never hangs) and must execute
/// the rebuild.
#[test]
fn force_scan_and_force_rebuild_in_same_window_both_complete() {
    let (dir, src) = setup_workspace("scan-rebuild");
    let files = Arc::new(DevSessionFiles::create(&dir.join("target"), &dir, "app").unwrap());
    let (triggers, trigger_rx) = unbounded();
    let coord = DevCoordinator::new("app".into(), vec![src.clone()], files, triggers.clone());
    let (ev_tx, _ev_rx) = unbounded();
    let hub = Arc::new(DevWsHub::bind("127.0.0.1:0", ev_tx).unwrap());
    let state = WatchLoopState {
        workspace_root: dir.clone(),
        watch_roots: vec![src.clone()],
        web_asset_paths: Vec::new(),
        excluded_dirs: vec![dir.join("target")],
        force_tier2_for_web: false,
        sync_standalone_web_on_tier1: false,
        initial_outcome: BuildOutcome::ok(true, true),
        initial_snapshot: Live::snapshot(std::slice::from_ref(&src), &[], &[], &[]),
        ws_hub: Arc::clone(&hub),
        pair_tx_slot: Arc::new(Mutex::new(None)),
        coord: Arc::clone(&coord),
        trigger_rx,
        skia_ready_tx: bounded(1).0,
        dev_log: DevLogSink::console(),
    };
    let (built_tx, built_rx) = unbounded();
    let coord_b = Arc::clone(&coord);
    let handle = std::thread::spawn(move || {
        run_watch_loop(
            state,
            move |generation, files, tier, why, _| {
                let seq = coord_b.begin_cycle(generation, tier, files, why);
                coord_b.record_built(seq, generation, tier, files, 1, None, None, 0, false);
                let _ = built_tx.send((generation, why.unwrap_or_default().to_owned()));
                BuildOutcome::ok(true, true)
            },
            || {},
            || false,
        );
    });

    // Touch a file so `notify_rx` enters its 40ms debounce sleep, then immediately enqueue
    // `ForceScan` (via `Settle` request in background thread) AND `ForceRebuild`!
    std::fs::write(src.join("page.rs"), PAGE.replace("p-4", "p-6")).unwrap();
    let coord_wait = Arc::clone(&coord);
    let waiter = std::thread::spawn(move || {
        coord_wait.handle_request(ControlRequest::Settle {
            paths: Vec::new(),
            timeout_ms: 2_000,
            wait_for: WaitForMode::Build,
            require_host: false,
        })
    });
    triggers
        .send(WatchTrigger::ForceRebuild { why: "forced-after-scan".into() })
        .unwrap();

    let (_, why) = built_rx
        .recv_timeout(Duration::from_secs(3))
        .expect("ForceRebuild must execute");
    assert_eq!(why, "forced-after-scan");
    let wait_resp = waiter.join().expect("waiter finished");
    assert!(wait_resp.ok, "ForceScan must complete without hanging: {wait_resp:?}");

    let _ = triggers.send(WatchTrigger::Shutdown);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Regression for item 3b: `Show::Saved` followed immediately by `Show::Preview` during a `notify`
/// debounce window must apply `Saved` first and `Preview` second (never inverted!).
#[test]
fn saved_followed_by_preview_in_same_window_preserves_order() {
    let (dir, src) = setup_workspace("saved-preview");
    let files = Arc::new(DevSessionFiles::create(&dir.join("target"), &dir, "app").unwrap());
    let (triggers, trigger_rx) = unbounded();
    let coord = DevCoordinator::new("app".into(), vec![src.clone()], files, triggers.clone());
    let (ev_tx, ev_rx) = unbounded();
    let hub = Arc::new(DevWsHub::bind("127.0.0.1:0", ev_tx).unwrap());
    let pump = Arc::clone(&coord);
    std::thread::spawn(move || ev_rx.iter().for_each(|e| pump.on_ws_event(e)));
    let state = WatchLoopState {
        workspace_root: dir.clone(),
        watch_roots: vec![src.clone()],
        web_asset_paths: Vec::new(),
        excluded_dirs: vec![dir.join("target")],
        force_tier2_for_web: false,
        sync_standalone_web_on_tier1: false,
        initial_outcome: BuildOutcome::ok(true, true),
        initial_snapshot: Live::snapshot(std::slice::from_ref(&src), &[], &[], &[]),
        ws_hub: Arc::clone(&hub),
        pair_tx_slot: Arc::new(Mutex::new(None)),
        coord: Arc::clone(&coord),
        trigger_rx,
        skia_ready_tx: bounded(1).0,
        dev_log: DevLogSink::console(),
    };
    let handle = std::thread::spawn(move || {
        run_watch_loop(state, |_, _, _, _, _| BuildOutcome::ok(true, true), || {}, || false);
    });
    let mut host = connect_native(&hub);

    // Save `p-6` on disk (triggering `notify_rx`), then immediately send `Show::Saved` followed by
    // `Show::Preview("p-9")` during the 40ms debounce window.
    let page_path = src.join("page.rs");
    std::fs::write(&page_path, PAGE.replace("p-4", "p-6")).unwrap();
    let (saved_tx, saved_rx) = bounded(1);
    let (prev_tx, prev_rx) = bounded(1);
    triggers
        .send(WatchTrigger::Show(Show::Saved { paths: vec![page_path.clone()], reply: saved_tx }))
        .unwrap();
    triggers
        .send(WatchTrigger::Show(Show::Preview {
            path: page_path,
            text: PAGE.replace("p-4", "p-9"),
            is_too_late: Arc::new(AtomicBool::new(false)),
            reply: prev_tx,
        }))
        .unwrap();

    assert_eq!(saved_rx.recv_timeout(Duration::from_secs(3)).unwrap(), None);
    assert_eq!(prev_rx.recv_timeout(Duration::from_secs(3)).unwrap(), None);

    // Host MUST receive `p-6` first (Saved) and `p-9` second (Preview) — never inverted!
    let (gen1, edits1) = next_source_edits(&mut host);
    let (gen2, edits2) = next_source_edits(&mut host);
    assert!(gen2 > gen1);
    assert_eq!(edits1[0].code, Code::Style(class_program("p-6").unwrap()));
    assert_eq!(edits2[0].code, Code::Style(class_program("p-9").unwrap()));

    let _ = triggers.send(WatchTrigger::Shutdown);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Regression for item 6:
/// 1. When initial native build succeeds (`native_ok=true`) and initial web build fails
///    (`web_ok=false`), the watch loop MUST NOT adopt a web base (`web_base_gen == 0`).
/// 2. When a Tier-1 standalone web sync publishes a new web bundle, the web base advances to that
///    Tier-1 generation so the next Tier-2 rebuild computes web remap from the synced bundle.
#[test]
fn failed_initial_web_build_and_tier1_web_sync_track_web_base_independently() {
    let (dir, src) = setup_workspace("web-base");
    let files = Arc::new(DevSessionFiles::create(&dir.join("target"), &dir, "app").unwrap());
    let (triggers, trigger_rx) = unbounded();
    let coord = DevCoordinator::new("app".into(), vec![src.clone()], files, triggers.clone());
    let (ev_tx, _ev_rx) = unbounded();
    let hub = Arc::new(DevWsHub::bind("127.0.0.1:0", ev_tx).unwrap());
    let state = WatchLoopState {
        workspace_root: dir.clone(),
        watch_roots: vec![src.clone()],
        web_asset_paths: Vec::new(),
        excluded_dirs: vec![dir.join("target")],
        force_tier2_for_web: false,
        sync_standalone_web_on_tier1: true,
        // Initial native succeeded, initial web FAILED.
        initial_outcome: BuildOutcome::ok(true, false),
        initial_snapshot: Live::snapshot(std::slice::from_ref(&src), &[], &[], &[]),
        ws_hub: Arc::clone(&hub),
        pair_tx_slot: Arc::new(Mutex::new(None)),
        coord: Arc::clone(&coord),
        trigger_rx,
        skia_ready_tx: bounded(1).0,
        dev_log: DevLogSink::console(),
    };
    let (build_tx, build_rx) = unbounded::<(u64, u64, Vec<u8>, u64, Vec<u8>)>();
    let (web_sync_tx, web_sync_rx) = unbounded::<()>();
    let handle = std::thread::spawn(move || {
        run_watch_loop(
            state,
            move |generation, _, _, _, remap: &BuildRemap| {
                let _ = build_tx.send((
                    generation,
                    remap.native_base_gen,
                    remap.native_remap.clone(),
                    remap.web_base_gen,
                    remap.web_remap.clone(),
                ));
                // Keep web failing on this Tier-2 check until Tier-1 sync runs.
                BuildOutcome::ok(true, false)
            },
            || {},
            move || {
                let _ = web_sync_tx.send(());
                true
            },
        );
    });

    // Step 1: Tier-2 rebuild (shift lines by +3) while web still has NO successful build base.
    let v2_t2 = format!("fn added() {{}}\n// b\n// c\n{PAGE}");
    std::fs::write(src.join("page.rs"), &v2_t2).unwrap();
    let (reply_tx2, reply_rx2) = bounded(1);
    triggers
        .send(WatchTrigger::Show(Show::Saved { paths: vec![src.join("page.rs")], reply: reply_tx2 }))
        .unwrap();
    assert!(reply_rx2.recv_timeout(Duration::from_secs(3)).unwrap().is_some());

    let (gen_t2, nat_base, nat_raw, web_base, web_raw) =
        build_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    assert_eq!(nat_base, 1, "native base is gen 1");
    assert!(!nat_raw.is_empty());
    assert_eq!(web_base, 0, "failed initial web build must leave web base unset");
    assert!(web_raw.is_empty());

    // Barrier: wait until `adopt_native_snapshot` has finished before saving Step 2.
    let (bar_tx, bar_rx) = bounded(1);
    triggers.send(WatchTrigger::Show(Show::EndPreview { reply: bar_tx })).unwrap();
    bar_rx.recv_timeout(Duration::from_secs(3)).unwrap();

    // Step 2: Tier-1 edit triggers `sync_standalone_web` (returns true) -> adopts web base!
    let v3_t1 = v2_t2.replace("p-4", "p-8");
    std::fs::write(src.join("page.rs"), &v3_t1).unwrap();
    let (reply_tx3, reply_rx3) = bounded(1);
    triggers
        .send(WatchTrigger::Show(Show::Saved { paths: vec![src.join("page.rs")], reply: reply_tx3 }))
        .unwrap();
    assert_eq!(reply_rx3.recv_timeout(Duration::from_secs(3)).unwrap(), None);
    web_sync_rx.recv_timeout(Duration::from_secs(3)).expect("Tier-1 web sync ran");

    // Barrier: wait until `adopt_web_snapshot` has finished before saving Step 3.
    let (bar_tx2, bar_rx2) = bounded(1);
    triggers.send(WatchTrigger::Show(Show::EndPreview { reply: bar_tx2 })).unwrap();
    bar_rx2.recv_timeout(Duration::from_secs(3)).unwrap();

    // Step 3: Next Tier-2 rebuild (+2 more lines) MUST see web_base > gen_t2 and a +2 web remap!
    let v4_t2 = format!("fn more() {{}}\n// x\n{v3_t1}");
    std::fs::write(src.join("page.rs"), &v4_t2).unwrap();
    let (reply_tx4, reply_rx4) = bounded(1);
    triggers
        .send(WatchTrigger::Show(Show::Saved { paths: vec![src.join("page.rs")], reply: reply_tx4 }))
        .unwrap();
    assert!(reply_rx4.recv_timeout(Duration::from_secs(3)).unwrap().is_some());

    let (_, nat_base2, _, web_base2, web_raw2) =
        build_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    assert_eq!(nat_base2, gen_t2);
    assert!(web_base2 > gen_t2, "web base must advance to the Tier-1 sync generation");
    let web_remap = PlaceRemap::decode_exact(&web_raw2).unwrap();
    assert_eq!(web_remap.map_to_old("app/src/page.rs", 7, 1), RemappedPlace::Moved(5, 1));

    let _ = triggers.send(WatchTrigger::Shutdown);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
}
