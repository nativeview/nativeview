//! Regression tests for `run_watch_loop` trigger ordering, `ForceScan` completion, and
//! independent native/web build base tracking (failed initial web build + Tier-1 web sync).

use std::collections::HashMap;
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossbeam_channel::{bounded, unbounded};
use nativeview_abi::{PlaceRemap, RemappedPlace};
use nativeview_codec::NvDecode;
use nativeview_engine::HotPatchMsg;
use nativeview_style_live::{Code, Edit, class_program};
use tungstenite::{Message, WebSocket, stream::MaybeTlsStream};

use super::super::super::control::{ControlRequest, DevCoordinator, WatchTrigger};
use super::super::super::live::Live;
use super::super::super::session::DevSessionFiles;
use super::super::super::settle::WaitForMode;
use super::super::super::tty::DevLogSink;
use super::super::super::watch_loop::{BuildOutcome, BuildRemap, WatchLoopState, run_watch_loop};
use super::super::super::ws::{DevWsHub, WebDylibReload};
use crate::source::{Show, VerifyMode};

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
    ws.send(Message::Binary(hello.to_bytes().unwrap().into()))
        .unwrap();
    // Drain initial DevStatus greeting.
    let _ = ws.read().unwrap();
    ws
}

fn connect_web(
    hub: &DevWsHub,
    bundle_hash: &str,
    reloaded_generation: u64,
) -> WebSocket<MaybeTlsStream<TcpStream>> {
    let url = format!("ws://{}", hub.local_addr());
    let (mut ws, _) = tungstenite::connect(&url).unwrap();
    let hello = HotPatchMsg::ClientHello {
        client_kind: "web".into(),
        bundle_hash: bundle_hash.into(),
        reloaded_generation,
    };
    ws.send(Message::Binary(hello.to_bytes().unwrap().into()))
        .unwrap();
    // Drain initial DevStatus greeting.
    let _ = ws.read().unwrap();
    ws
}

fn next_dylib_reload(ws: &mut WebSocket<MaybeTlsStream<TcpStream>>) -> (u64, u64, Vec<u8>) {
    loop {
        if let Message::Binary(bytes) = ws.read().unwrap()
            && let Ok(HotPatchMsg::DylibReload {
                generation,
                base_generation,
                place_remap,
                ..
            }) = HotPatchMsg::from_bytes(&bytes)
        {
            return (generation, base_generation, place_remap);
        }
    }
}

fn next_source_edits(ws: &mut WebSocket<MaybeTlsStream<TcpStream>>) -> (u64, Vec<Edit>) {
    loop {
        if let Message::Binary(bytes) = ws.read().unwrap()
            && let Ok(HotPatchMsg::SourceEdits { generation, edits }) =
                HotPatchMsg::from_bytes(&bytes)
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
        initial_outcome: BuildOutcome::ok(true, None),
        initial_snapshot: Live::snapshot(std::slice::from_ref(&src), &[], &[], &[]),
        ws_hub: Arc::clone(&hub),
        pair_tx_slot: Arc::new(Mutex::new(None)),
        coord: Arc::clone(&coord),
        trigger_rx,
        skia_ready_tx: bounded(1).0,
        dev_log: DevLogSink::console(),
    }
    .prepare();
    let (built_tx, built_rx) = unbounded();
    let coord_b = Arc::clone(&coord);
    let handle = std::thread::spawn(move || {
        run_watch_loop(
            state,
            move |generation, files, tier, why, _| {
                let seq = coord_b.begin_cycle(generation, tier, files, why);
                coord_b.record_built(seq, generation, tier, files, 1, None, None, 0, false);
                let _ = built_tx.send((generation, why.unwrap_or_default().to_owned()));
                BuildOutcome::ok(true, None)
            },
            || {},
            || None,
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
        .send(WatchTrigger::ForceRebuild {
            why: "forced-after-scan".into(),
        })
        .unwrap();

    let (_, why) = built_rx
        .recv_timeout(Duration::from_secs(3))
        .expect("ForceRebuild must execute");
    assert_eq!(why, "forced-after-scan");
    let wait_resp = waiter.join().expect("waiter finished");
    assert!(
        wait_resp.ok,
        "ForceScan must complete without hanging: {wait_resp:?}"
    );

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
        initial_outcome: BuildOutcome::ok(true, None),
        initial_snapshot: Live::snapshot(std::slice::from_ref(&src), &[], &[], &[]),
        ws_hub: Arc::clone(&hub),
        pair_tx_slot: Arc::new(Mutex::new(None)),
        coord: Arc::clone(&coord),
        trigger_rx,
        skia_ready_tx: bounded(1).0,
        dev_log: DevLogSink::console(),
    }
    .prepare();
    let handle = std::thread::spawn(move || {
        run_watch_loop(
            state,
            |_, _, _, _, _| BuildOutcome::ok(true, None),
            || {},
            || None,
        );
    });
    let mut host = connect_native(&hub);

    // Save `p-6` on disk (triggering `notify_rx`), then immediately send `Show::Saved` followed by
    // `Show::Preview("p-9")` during the 40ms debounce window.
    let page_path = src.join("page.rs");
    std::fs::write(&page_path, PAGE.replace("p-4", "p-6")).unwrap();
    let (saved_tx, saved_rx) = bounded(1);
    let (prev_tx, prev_rx) = bounded(1);
    triggers
        .send(WatchTrigger::Show(Show::Saved {
            paths: vec![page_path.clone()],
            reply: saved_tx,
            verify: VerifyMode::None,
        }))
        .unwrap();
    triggers
        .send(WatchTrigger::Show(Show::Preview {
            path: page_path,
            text: PAGE.replace("p-4", "p-9"),
            precomputed_edits: None,
            is_too_late: Arc::new(AtomicBool::new(false)),
            reply: prev_tx,
        }))
        .unwrap();

    assert_eq!(
        saved_rx.recv_timeout(Duration::from_secs(3)).unwrap(),
        Ok(None)
    );
    assert_eq!(
        prev_rx.recv_timeout(Duration::from_secs(3)).unwrap(),
        Ok(None)
    );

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
        initial_outcome: BuildOutcome::ok(true, None),
        initial_snapshot: Live::snapshot(std::slice::from_ref(&src), &[], &[], &[]),
        ws_hub: Arc::clone(&hub),
        pair_tx_slot: Arc::new(Mutex::new(None)),
        coord: Arc::clone(&coord),
        trigger_rx,
        skia_ready_tx: bounded(1).0,
        dev_log: DevLogSink::console(),
    }
    .prepare();
    let (build_tx, build_rx) = unbounded::<(u64, u64, Vec<u8>, HashMap<String, Vec<u8>>)>();
    let (web_sync_tx, web_sync_rx) = unbounded::<()>();
    let handle = std::thread::spawn(move || {
        run_watch_loop(
            state,
            move |generation, _, _, _, remap: &BuildRemap| {
                let _ = build_tx.send((
                    generation,
                    remap.native_base_gen,
                    remap.native_remap.clone(),
                    remap.web_remaps.clone(),
                ));
                // Keep web failing on this Tier-2 check until Tier-1 sync runs.
                BuildOutcome::ok(true, None)
            },
            || {},
            move || {
                let _ = web_sync_tx.send(());
                Some("sync-hash-v2".to_owned())
            },
        );
    });

    // Step 1: Tier-2 rebuild (shift lines by +3) while web still has NO successful build base.
    let v2_t2 = format!("fn added() {{}}\n// b\n// c\n{PAGE}");
    std::fs::write(src.join("page.rs"), &v2_t2).unwrap();
    let (reply_tx2, reply_rx2) = bounded(1);
    triggers
        .send(WatchTrigger::Show(Show::Saved {
            paths: vec![src.join("page.rs")],
            reply: reply_tx2,
            verify: VerifyMode::None,
        }))
        .unwrap();
    assert!(
        reply_rx2
            .recv_timeout(Duration::from_secs(3))
            .unwrap()
            .unwrap()
            .is_some()
    );

    let (gen_t2, nat_base, nat_raw, web_remaps) =
        build_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    assert_eq!(nat_base, 1, "native base is gen 1");
    assert!(!nat_raw.is_empty());
    assert!(
        web_remaps.is_empty(),
        "failed initial web build must leave web bases empty"
    );

    // Barrier: wait until `adopt_native_snapshot` has finished before saving Step 2.
    let (bar_tx, bar_rx) = bounded(1);
    triggers
        .send(WatchTrigger::Show(Show::EndPreview { reply: bar_tx }))
        .unwrap();
    let _ = bar_rx
        .recv_timeout(Duration::from_secs(3))
        .unwrap()
        .unwrap();

    // Step 2: Tier-1 edit triggers `sync_standalone_web` -> adopts `"sync-hash-v2"`!
    let v3_t1 = v2_t2.replace("p-4", "p-8");
    std::fs::write(src.join("page.rs"), &v3_t1).unwrap();
    let (reply_tx3, reply_rx3) = bounded(1);
    triggers
        .send(WatchTrigger::Show(Show::Saved {
            paths: vec![src.join("page.rs")],
            reply: reply_tx3,
            verify: VerifyMode::None,
        }))
        .unwrap();
    assert_eq!(
        reply_rx3.recv_timeout(Duration::from_secs(3)).unwrap(),
        Ok(None)
    );
    web_sync_rx
        .recv_timeout(Duration::from_secs(3))
        .expect("Tier-1 web sync ran");

    // Barrier: wait until `adopt_web_snapshot` has finished before saving Step 3.
    let (bar_tx2, bar_rx2) = bounded(1);
    triggers
        .send(WatchTrigger::Show(Show::EndPreview { reply: bar_tx2 }))
        .unwrap();
    let _ = bar_rx2
        .recv_timeout(Duration::from_secs(3))
        .unwrap()
        .unwrap();

    // Step 3: Next Tier-2 rebuild (+2 more lines) MUST include a +2 remap for `"sync-hash-v2"`!
    let v4_t2 = format!("fn more() {{}}\n// x\n{v3_t1}");
    std::fs::write(src.join("page.rs"), &v4_t2).unwrap();
    let (reply_tx4, reply_rx4) = bounded(1);
    triggers
        .send(WatchTrigger::Show(Show::Saved {
            paths: vec![src.join("page.rs")],
            reply: reply_tx4,
            verify: VerifyMode::None,
        }))
        .unwrap();
    assert!(
        reply_rx4
            .recv_timeout(Duration::from_secs(3))
            .unwrap()
            .unwrap()
            .is_some()
    );

    let (_, nat_base2, _, web_remaps2) = build_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    assert_eq!(nat_base2, gen_t2);
    let web_remap = PlaceRemap::decode_exact(web_remaps2.get("sync-hash-v2").unwrap()).unwrap();
    assert_eq!(
        web_remap.map_to_old("app/src/page.rs", 7, 1),
        RemappedPlace::Moved(5, 1)
    );

    let _ = triggers.send(WatchTrigger::Shutdown);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
}

/// End-to-end test for per-`bundle_hash` web remapping:
/// Both an OPEN tab (kept `hash-v1` across Tier-1 sync) and a REFRESHED tab (booted `hash-v2` at
/// gen 1 after Tier-1 sync) receive and accept the exact right remap on a line-shifting Tier-2
/// rebuild, while an unknown-hash tab fails safe (`base_generation == 0`, empty remap).
#[test]
fn open_and_refreshed_web_tabs_both_receive_and_accept_exact_remap_across_tier1_sync_and_tier2_rebuild()
 {
    let (dir, src) = setup_workspace("open-refreshed-tabs");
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
        sync_standalone_web_on_tier1: true,
        initial_outcome: BuildOutcome::ok(true, Some("hash-v1".to_owned())),
        initial_snapshot: Live::snapshot(std::slice::from_ref(&src), &[], &[], &[]),
        ws_hub: Arc::clone(&hub),
        pair_tx_slot: Arc::new(Mutex::new(None)),
        coord: Arc::clone(&coord),
        trigger_rx,
        skia_ready_tx: bounded(1).0,
        dev_log: DevLogSink::console(),
    }
    .prepare();
    let hub_build = Arc::clone(&hub);
    let (web_sync_tx, web_sync_rx) = unbounded::<()>();
    let handle = std::thread::spawn(move || {
        run_watch_loop(
            state,
            move |generation, _, _, _, remap: &BuildRemap| {
                let native_msg = HotPatchMsg::DylibReload {
                    generation,
                    base_generation: remap.native_base_gen,
                    dylib_path: "app.dylib".into(),
                    build_ms: 5,
                    place_remap: remap.native_remap.clone(),
                };
                hub_build.broadcast_dylib_reload(
                    &native_msg,
                    Some(WebDylibReload {
                        generation,
                        dylib_path: "app.dylib".into(),
                        build_ms: 5,
                        remaps_by_hash: remap.web_remaps.clone(),
                    }),
                );
                BuildOutcome::ok(true, Some("hash-v3".to_owned()))
            },
            || {},
            move || {
                let _ = web_sync_tx.send(());
                Some("hash-v2".to_owned())
            },
        );
    });

    // 1. Open tab A boots initial bundle `hash-v1` (running_gen = 1).
    let mut open_tab = connect_web(&hub, "hash-v1", 0);

    // 2. Tier-1 multiline class edit shifts line 3 (`}`) -> line 5; standalone sync publishes `hash-v2`.
    //    Open tab A gets `SourceEdits` (does NOT reload WASM -> stays on `hash-v1`, gen 1).
    let v2_t1 = PAGE.replace("p-4", "p-4\n\np-8");
    std::fs::write(src.join("page.rs"), &v2_t1).unwrap();
    let (r1_tx, r1_rx) = bounded(1);
    triggers
        .send(WatchTrigger::Show(Show::Saved {
            paths: vec![src.join("page.rs")],
            reply: r1_tx,
            verify: VerifyMode::None,
        }))
        .unwrap();
    assert_eq!(
        r1_rx.recv_timeout(Duration::from_secs(3)).unwrap(),
        Ok(None)
    );
    let _ = next_source_edits(&mut open_tab);
    web_sync_rx
        .recv_timeout(Duration::from_secs(3))
        .expect("Tier-1 web sync published hash-v2");
    let (bar_tx, bar_rx) = bounded(1);
    triggers
        .send(WatchTrigger::Show(Show::EndPreview { reply: bar_tx }))
        .unwrap();
    let _ = bar_rx
        .recv_timeout(Duration::from_secs(3))
        .unwrap()
        .unwrap();

    // 3. Refreshed tab B boots `hash-v2` at gen 1; unknown tab C reports an unrecognized hash.
    let mut refreshed_tab = connect_web(&hub, "hash-v2", 0);
    let mut unknown_tab = connect_web(&hub, "unknown-old-hash", 0);
    // Allow peer reader threads to process `ClientHello` before broadcasting Tier-2.
    std::thread::sleep(Duration::from_millis(50));

    // 4. Tier-2 edit prepends 3 lines -> line 3 of `hash-v1` (line 5 of `hash-v2`) is now line 8!
    let v3_t2 = format!("fn added() {{}}\n// b\n// c\n{v2_t1}");
    std::fs::write(src.join("page.rs"), &v3_t2).unwrap();
    let (r2_tx, r2_rx) = bounded(1);
    triggers
        .send(WatchTrigger::Show(Show::Saved {
            paths: vec![src.join("page.rs")],
            reply: r2_tx,
            verify: VerifyMode::None,
        }))
        .unwrap();
    assert!(
        r2_rx
            .recv_timeout(Duration::from_secs(3))
            .unwrap()
            .unwrap()
            .is_some()
    );

    // Open tab A (running_gen=1, hash-v1) accepts base_generation=1 and maps line 8 -> line 3!
    let (gen_a, base_a, raw_a) = next_dylib_reload(&mut open_tab);
    assert_eq!(
        base_a, 1,
        "open tab must receive matching base_generation=1"
    );
    let remap_a = PlaceRemap::decode_exact(&raw_a).unwrap();
    assert_eq!(
        remap_a.map_to_old("app/src/page.rs", 8, 1),
        RemappedPlace::Moved(3, 1)
    );

    // Refreshed tab B (running_gen=1, hash-v2) accepts base_generation=1 and maps line 8 -> line 5!
    let (gen_b, base_b, raw_b) = next_dylib_reload(&mut refreshed_tab);
    assert_eq!(gen_b, gen_a);
    assert_eq!(
        base_b, 1,
        "refreshed tab must receive matching base_generation=1"
    );
    let remap_b = PlaceRemap::decode_exact(&raw_b).unwrap();
    assert_eq!(
        remap_b.map_to_old("app/src/page.rs", 8, 1),
        RemappedPlace::Moved(5, 1)
    );

    // Unknown tab C fails safe with base_generation=0 and empty remap!
    let (gen_c, base_c, raw_c) = next_dylib_reload(&mut unknown_tab);
    assert_eq!(gen_c, gen_a);
    assert_eq!((base_c, raw_c), (0, Vec::new()));

    let _ = triggers.send(WatchTrigger::Shutdown);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
}

/// End-to-end test for automatic multi-file rollback on Tier-2 build failure after `AddVariant`:
/// when the compiler rejects the generated variant edit, `watch_loop` automatically rolls back
/// EVERY modified file on disk, returns a `DevToolsResponse::Error` explaining the compiler
/// failure, leaves `can_undo`/`can_redo` clean, and does not trigger a spurious follow-up rebuild.
#[test]
fn add_variant_automatically_rolls_back_all_files_when_tier2_build_fails() {
    use nativeview_engine::devtools::{
        DevToolsResponse, SourceChange, SourceEdit, SourcePlace, SourceRequest,
    };

    let (dir, src) = setup_workspace("variant-rollback");
    let card_src = r#"use nativeview_style::StyleSpec;
use nativeview_view::{component, view, View};

#[component]
pub fn Card(title: &'static str) -> impl View {
    view! { Node(class: "p-4 bg-card") { Text(title, class: "text-sm") } }
}
"#;
    let use_src = r#"use crate::card::Card;

fn page() -> impl View {
    view! { Card(title: "Overview") }
}
"#;
    std::fs::write(src.join("card.rs"), card_src).unwrap();
    std::fs::write(src.join("page.rs"), use_src).unwrap();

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
        initial_outcome: BuildOutcome::ok(true, None),
        initial_snapshot: Live::snapshot(std::slice::from_ref(&src), &[], &[], &[]),
        ws_hub: Arc::clone(&hub),
        pair_tx_slot: Arc::new(Mutex::new(None)),
        coord: Arc::clone(&coord),
        trigger_rx,
        skia_ready_tx: bounded(1).0,
        dev_log: DevLogSink::console(),
    }
    .prepare();
    let build_count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let build_count_cb = Arc::clone(&build_count);
    let handle = std::thread::spawn(move || {
        run_watch_loop(
            state,
            move |_generation, _files, _tier, _why, remap: &BuildRemap| {
                build_count_cb.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                // Verify PlaceRemap was computed for the shifted lines before the build failed.
                assert!(
                    !remap.native_remap.is_empty(),
                    "Tier-2 build must receive PlaceRemap"
                );
                BuildOutcome::failed("E0412: cannot find type `MissingThing` in this scope")
            },
            || {},
            || None,
        );
    });

    // Wait for watch loop to adopt initial snapshot.
    let (bar_tx, bar_rx) = bounded(1);
    triggers
        .send(WatchTrigger::Show(Show::EndPreview { reply: bar_tx }))
        .unwrap();
    let _ = bar_rx
        .recv_timeout(Duration::from_secs(3))
        .unwrap()
        .unwrap();

    // Send `AddVariant` across `card.rs` + `page.rs` through `SharedSources::serve`.
    let edit = SourceEdit {
        place: SourcePlace {
            file: "app/src/page.rs".into(),
            line: 0,
            col: 0,
            now: Some((4, 13)),
            ..SourcePlace::default()
        },
        change: SourceChange::AddVariant {
            name: "Compact".into(),
        },
        component: None,
    };
    let resp = coord.sources().serve(SourceRequest::edit(edit), &triggers);
    match resp {
        DevToolsResponse::Error { code, message } => {
            assert_eq!(code, 422);
            assert!(
                message.contains("rolled back new variant `Compact`"),
                "{message}"
            );
            assert!(
                message.contains("E0412: cannot find type `MissingThing`"),
                "{message}"
            );
        }
        other => panic!("expected rolled-back error response, got {other:?}"),
    }

    // Both files on disk MUST be restored byte-for-byte!
    assert_eq!(
        std::fs::read_to_string(src.join("card.rs")).unwrap(),
        card_src
    );
    assert_eq!(
        std::fs::read_to_string(src.join("page.rs")).unwrap(),
        use_src
    );
    // Undo/redo stack must not retain the failed rolled-back step.
    let ans = coord.sources().lock().answer(&[], None);
    assert!(!ans.can_undo && !ans.can_redo);
    // Allow notify events from rollback to settle and confirm no spurious second build ran.
    std::thread::sleep(Duration::from_millis(120));
    assert_eq!(build_count.load(std::sync::atomic::Ordering::SeqCst), 1);

    let _ = triggers.send(WatchTrigger::Shutdown);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
}
