//! Hardening watch-loop regression tests for H1 (editor save during build), H2 (live Tier-1
//! edits preserved across rollback), M5 (pre-existing web build failure), and LOW (queued
//! trigger web-only failure).

use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossbeam_channel::{bounded, unbounded};
use nativeview_codec::NvDecode;
use nativeview_engine::HotPatchMsg;
use nativeview_engine::devtools::{
    DevToolsResponse, SourceChange, SourceEdit, SourcePlace, SourceRequest,
};
use nativeview_style_live::{Code, Edit, class_program};
use tungstenite::stream::MaybeTlsStream;

use super::super::super::control::{DevCoordinator, WatchTrigger};
use super::super::super::live::Live;
use super::super::super::session::DevSessionFiles;
use super::super::super::tty::DevLogSink;
use super::super::super::watch_loop::{BuildOutcome, BuildRemap, WatchLoopState, run_watch_loop};
use super::super::super::ws::DevWsHub;
use crate::source::Show;

fn wait_watch_ready(triggers: &crossbeam_channel::Sender<WatchTrigger>) {
    let (bar_tx, bar_rx) = bounded(1);
    triggers
        .send(WatchTrigger::Show(Show::EndPreview { reply: bar_tx }))
        .unwrap();
    let _ = bar_rx
        .recv_timeout(Duration::from_secs(3))
        .unwrap()
        .unwrap();
}

fn setup_workspace(tag: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "nv-watch-harden-{tag}-{}-{}",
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
    let dir = std::fs::canonicalize(&dir).unwrap();
    let src = dir.join("app/src");
    (dir, src)
}

const CARD_SRC: &str = r#"use nativeview_style::StyleSpec;
use nativeview_view::{component, view, View};

#[component]
pub fn Card(title: &'static str) -> impl View {
    view! { Node(class: "p-4 bg-card") { Text(title, class: "text-sm") } }
}

const NOTE: &str = "before";
"#;

const PAGE_SRC: &str = r#"use crate::card::Card;

fn page() -> impl View {
    view! { Card(title: "Overview") }
}
"#;

#[test]
fn h1_editor_save_during_build_is_preserved_while_variant_rolls_back() {
    let (dir, src) = setup_workspace("h1-editor-save");
    std::fs::write(src.join("card.rs"), CARD_SRC).unwrap();
    std::fs::write(src.join("page.rs"), PAGE_SRC).unwrap();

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

    let (in_build_tx, in_build_rx) = bounded::<()>(1);
    let (release_tx, release_rx) = bounded::<()>(1);
    let builds = Arc::new(AtomicUsize::new(0));
    let builds_cb = Arc::clone(&builds);
    let handle = std::thread::spawn(move || {
        run_watch_loop(
            state,
            move |_gen, _files, _tier, _why, _remap: &BuildRemap| {
                let n = builds_cb.fetch_add(1, Ordering::SeqCst);
                if n == 0 {
                    let _ = in_build_tx.send(());
                    let _ = release_rx.recv_timeout(Duration::from_secs(5));
                    BuildOutcome::failed("error[E0425]: variant failed")
                } else {
                    BuildOutcome::ok(true, None)
                }
            },
            || {},
            || None,
        );
    });

    wait_watch_ready(&triggers);

    let sources = coord.sources();
    let trig_clone = triggers.clone();
    let variant_thread = std::thread::spawn(move || {
        sources.serve(
            SourceRequest::edit(SourceEdit {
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
                component: Some(SourcePlace {
                    file: "app/src/card.rs".into(),
                    line: 0,
                    col: 0,
                    now: Some((5, 8)),
                    ..SourcePlace::default()
                }),
            }),
            &trig_clone,
        )
    });

    // Wait until the variant build is running, then simulate an external editor saving a
    // non-overlapping edit to `card.rs` (`"before"` -> `"from_editor"`).
    in_build_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("build started");
    let during_card = std::fs::read_to_string(src.join("card.rs")).unwrap();
    assert!(during_card.contains("CardRecipe"));
    std::fs::write(
        src.join("card.rs"),
        during_card.replace(
            "const NOTE: &str = \"before\";",
            "const NOTE: &str = \"from_editor\";",
        ),
    )
    .unwrap();
    release_tx.send(()).unwrap();

    let resp = variant_thread.join().unwrap();
    match resp {
        DevToolsResponse::Error { code, message } => {
            assert_eq!(code, 422);
            assert!(message.contains("rolled back"), "{message}");
        }
        other => panic!("expected 422 rollback response, got {other:?}"),
    }

    let _ = triggers.send(WatchTrigger::Shutdown);
    handle.join().unwrap();

    // Both `card.rs` AND `page.rs` must have the broken variant cleanly reverted, while `card.rs`
    // MUST preserve the external editor's `"from_editor"` save!
    let final_card = std::fs::read_to_string(src.join("card.rs")).unwrap();
    let final_page = std::fs::read_to_string(src.join("page.rs")).unwrap();
    assert_eq!(final_page, PAGE_SRC);
    assert_eq!(
        final_card,
        CARD_SRC.replace(
            "const NOTE: &str = \"before\";",
            "const NOTE: &str = \"from_editor\";"
        )
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn h2_rollback_preserves_live_tier1_edits_in_same_file() {
    let (dir, src) = setup_workspace("h2-tier1-preserved");
    std::fs::write(src.join("card.rs"), CARD_SRC).unwrap();
    std::fs::write(src.join("page.rs"), PAGE_SRC).unwrap();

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

    let handle = std::thread::spawn(move || {
        run_watch_loop(
            state,
            |_gen, _files, _tier, _why, _remap: &BuildRemap| {
                BuildOutcome::failed("error[E0425]: variant failed")
            },
            || {},
            || None,
        );
    });

    wait_watch_ready(&triggers);

    // 1. Apply a live Tier-1 class edit in `card.rs` (`p-4 bg-card` -> `p-6 bg-card`).
    let tier1_resp = coord.sources().serve(
        SourceRequest::edit(SourceEdit {
            place: SourcePlace {
                file: "app/src/card.rs".into(),
                line: 6,
                col: 25,
                ..SourcePlace::default()
            },
            change: SourceChange::Text("p-6 bg-card".into()),
            component: None,
        }),
        &triggers,
    );
    assert!(
        matches!(tier1_resp, DevToolsResponse::Source(ref a) if a.needs_build.is_none()),
        "{tier1_resp:?}"
    );

    // 2. Attempt an `AddVariant` on `Card` in `card.rs` whose Tier-2 build fails and rolls back.
    let rb_resp = coord.sources().serve(
        SourceRequest::edit(SourceEdit {
            place: SourcePlace {
                file: "app/src/card.rs".into(),
                line: 0,
                col: 0,
                now: Some((5, 8)),
                ..SourcePlace::default()
            },
            change: SourceChange::AddVariant {
                name: "Compact".into(),
            },
            component: None,
        }),
        &triggers,
    );
    assert!(
        matches!(rb_resp, DevToolsResponse::Error { code: 422, .. }),
        "{rb_resp:?}"
    );

    // 3. Trigger a Preview + EndPreview so the watch loop calls `show_saved` and broadcasts
    //    `live.message(gen)` to a connected host; `card.rs`'s live Tier-1 edit (`p-6 bg-card`)
    //    must STILL be present (never snapped back to `p-4 bg-card`)!
    let stream = MaybeTlsStream::Plain(TcpStream::connect(hub.local_addr()).unwrap());
    let (mut sock, _) = tungstenite::client(format!("ws://{}", hub.local_addr()), stream).unwrap();
    if let MaybeTlsStream::Plain(s) = sock.get_mut() {
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    }
    let _ = sock.read().unwrap(); // initial DevStatus
    let hello = HotPatchMsg::ClientHello {
        client_kind: "skia".into(),
        bundle_hash: String::new(),
        reloaded_generation: 0,
    };
    sock.send(tungstenite::Message::Binary(
        hello.to_bytes().unwrap().into(),
    ))
    .unwrap();

    // Trigger Preview -> EndPreview to force a fresh `SourceEdits` broadcast of `live.saved`.
    let _ = coord.sources().serve(
        SourceRequest::preview(SourceEdit {
            place: SourcePlace {
                file: "app/src/card.rs".into(),
                line: 6,
                col: 25,
                ..SourcePlace::default()
            },
            change: SourceChange::Text("p-9 bg-card".into()),
            component: None,
        }),
        &triggers,
    );
    let _ = coord.sources().serve(SourceRequest::EndPreview, &triggers);

    let mut last_edits: Vec<Edit> = Vec::new();
    let expected_code = Code::Style(class_program("p-6 bg-card").unwrap());
    for _ in 0..8 {
        let msg = HotPatchMsg::from_bytes(&sock.read().unwrap().into_data()).unwrap();
        if let HotPatchMsg::SourceEdits { edits, .. } = msg {
            last_edits = NvDecode::decode_exact(&edits).unwrap();
            if last_edits.iter().any(|e| e.code == expected_code) {
                break;
            }
        }
    }
    assert!(
        last_edits
            .iter()
            .any(|e| e.file == "app/src/card.rs" && e.code == expected_code),
        "expected `p-6 bg-card` Tier-1 edit to survive rollback, got {last_edits:?}"
    );

    let _ = triggers.send(WatchTrigger::Shutdown);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn m5_preexisting_web_failure_does_not_block_desktop_variant() {
    let (dir, src) = setup_workspace("m5-preexisting-web");
    std::fs::write(src.join("card.rs"), CARD_SRC).unwrap();
    std::fs::write(src.join("page.rs"), PAGE_SRC).unwrap();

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
        // Web was ALREADY broken before the variant step!
        initial_outcome: BuildOutcome::with_web_error(
            true,
            None,
            Some("pre-existing wasm32 error".to_owned()),
        ),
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
            |_gen, _files, _tier, _why, _remap: &BuildRemap| {
                BuildOutcome::with_web_error(
                    true,
                    None,
                    Some("pre-existing wasm32 error".to_owned()),
                )
            },
            || {},
            || None,
        );
    });

    wait_watch_ready(&triggers);

    let resp = coord.sources().serve(
        SourceRequest::edit(SourceEdit {
            place: SourcePlace {
                file: "app/src/card.rs".into(),
                line: 0,
                col: 0,
                now: Some((5, 8)),
                ..SourcePlace::default()
            },
            change: SourceChange::AddVariant {
                name: "Compact".into(),
            },
            component: None,
        }),
        &triggers,
    );
    assert!(
        matches!(resp, DevToolsResponse::Source(ref a) if !a.saved.is_empty()),
        "pre-existing web failure must not block desktop variant, got {resp:?}"
    );
    assert!(
        std::fs::read_to_string(src.join("card.rs"))
            .unwrap()
            .contains("CardRecipe")
    );

    let _ = triggers.send(WatchTrigger::Shutdown);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn low_queued_force_rebuild_with_web_failure_still_rolls_back_variant() {
    let (dir, src) = setup_workspace("low-queued-web-fail");
    std::fs::write(src.join("card.rs"), CARD_SRC).unwrap();
    std::fs::write(src.join("page.rs"), PAGE_SRC).unwrap();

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
        initial_outcome: BuildOutcome::ok(true, Some("web-v1".into())),
        initial_snapshot: Live::snapshot(std::slice::from_ref(&src), &[], &[], &[]),
        ws_hub: Arc::clone(&hub),
        pair_tx_slot: Arc::new(Mutex::new(None)),
        coord: Arc::clone(&coord),
        trigger_rx,
        skia_ready_tx: bounded(1).0,
        dev_log: DevLogSink::console(),
    }
    .prepare();

    let (built0_tx, built0_rx) = bounded::<()>(1);
    let src_cb = src.clone();
    let handle = std::thread::spawn(move || {
        run_watch_loop(
            state,
            move |_gen, _files, _tier, _why, _remap: &BuildRemap| {
                let has_variant = std::fs::read_to_string(src_cb.join("card.rs"))
                    .is_ok_and(|s| s.contains("Compact"));
                if has_variant {
                    let _ = built0_tx.try_send(());
                    BuildOutcome::with_web_error(
                        true,
                        None,
                        Some("wasm32-unknown-unknown build failed".to_owned()),
                    )
                } else {
                    BuildOutcome::ok(true, Some("web-v2".into()))
                }
            },
            || {},
            || None,
        );
    });

    wait_watch_ready(&triggers);

    // 1. `AddVariant` writes `card.rs` to disk and queues `Show::Saved` into `held_rx`.
    let (held_tx, held_rx) = unbounded();
    let started = coord.sources().start(
        SourceRequest::edit(SourceEdit {
            place: SourcePlace {
                file: "app/src/card.rs".into(),
                line: 0,
                col: 0,
                now: Some((5, 8)),
                ..SourcePlace::default()
            },
            change: SourceChange::AddVariant {
                name: "Compact".into(),
            },
            component: None,
        }),
        &held_tx,
    );
    let saved_trigger = held_rx.recv().unwrap();

    // 2. An earlier `ForceRebuild` (or OS FSEvents notification) runs FIRST and builds the
    //    already-written `card.rs` with native OK + web FAILED.
    triggers
        .send(WatchTrigger::ForceRebuild {
            why: "earlier trigger".into(),
        })
        .unwrap();
    built0_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("ForceRebuild ran");

    // 3. Now `Show::Saved` arrives: `live.is_new(card.rs)` is false, so the fallback path MUST
    //    inspect `last_build_outcome` (seeing the web failure!) and roll back the variant.
    triggers.send(saved_trigger).unwrap();

    let resp = started.finish();
    match resp {
        DevToolsResponse::Error { code, message } => {
            assert_eq!(code, 422);
            assert!(
                message.contains("rolled back") && message.contains("wasm32"),
                "{message}"
            );
        }
        other => panic!("expected 422 rollback on queued web failure, got {other:?}"),
    }
    assert_eq!(
        std::fs::read_to_string(src.join("card.rs")).unwrap(),
        CARD_SRC
    );

    let _ = triggers.send(WatchTrigger::Shutdown);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn h1_h2_class_edit_saved_during_failing_variant_build_is_broadcast() {
    const CARD_WITH_SIBLING: &str = r#"use nativeview_style::StyleSpec;
use nativeview_view::{component, view, View};

#[component]
pub fn Card(title: &'static str) -> impl View {
    view! { Node(class: "p-4 bg-card") { Text(title, class: "text-sm") } }
}

fn footer() -> impl View {
    view! { Text("note", class: "text-xs") }
}
"#;

    let (dir, src) = setup_workspace("h1-h2-class-broadcast");
    std::fs::write(src.join("card.rs"), CARD_WITH_SIBLING).unwrap();
    std::fs::write(src.join("page.rs"), PAGE_SRC).unwrap();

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

    let (in_build_tx, in_build_rx) = bounded::<()>(1);
    let (release_tx, release_rx) = bounded::<()>(1);
    let handle = std::thread::spawn(move || {
        run_watch_loop(
            state,
            move |_gen, _files, _tier, _why, _remap: &BuildRemap| {
                let _ = in_build_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(5));
                BuildOutcome::failed("error[E0425]: variant failed")
            },
            || {},
            || None,
        );
    });

    wait_watch_ready(&triggers);

    let stream = MaybeTlsStream::Plain(TcpStream::connect(hub.local_addr()).unwrap());
    let (mut sock, _) = tungstenite::client(format!("ws://{}", hub.local_addr()), stream).unwrap();
    if let MaybeTlsStream::Plain(s) = sock.get_mut() {
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    }
    let _ = sock.read().unwrap(); // initial DevStatus
    let hello = HotPatchMsg::ClientHello {
        client_kind: "skia".into(),
        bundle_hash: String::new(),
        reloaded_generation: 0,
    };
    sock.send(tungstenite::Message::Binary(
        hello.to_bytes().unwrap().into(),
    ))
    .unwrap();

    let sources = coord.sources();
    let trig_clone = triggers.clone();
    let variant_thread = std::thread::spawn(move || {
        sources.serve(
            SourceRequest::edit(SourceEdit {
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
                component: Some(SourcePlace {
                    file: "app/src/card.rs".into(),
                    line: 0,
                    col: 0,
                    now: Some((5, 8)),
                    ..SourcePlace::default()
                }),
            }),
            &trig_clone,
        )
    });

    // While the variant build is in flight, save a Tier-1 class edit (`text-xs` -> `text-lg`)
    // elsewhere in `card.rs`, then let the native build fail and roll back.
    in_build_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("build started");
    let during_card = std::fs::read_to_string(src.join("card.rs")).unwrap();
    assert!(during_card.contains("CardRecipe"));
    std::fs::write(
        src.join("card.rs"),
        during_card.replace("class: \"text-xs\"", "class: \"text-lg\""),
    )
    .unwrap();
    release_tx.send(()).unwrap();

    let resp = variant_thread.join().unwrap();
    assert!(
        matches!(resp, DevToolsResponse::Error { code: 422, .. }),
        "{resp:?}"
    );

    // The follow-up scan after rollback MUST broadcast `SourceEdits` with `text-lg`!
    let expected_code = Code::Style(class_program("text-lg").unwrap());
    let mut saw_broadcast = false;
    for _ in 0..10 {
        let Ok(frame) = sock.read() else { break };
        if let Ok(HotPatchMsg::SourceEdits { edits, .. }) =
            HotPatchMsg::from_bytes(&frame.into_data())
        {
            let decoded: Vec<Edit> = NvDecode::decode_exact(&edits).unwrap();
            if decoded
                .iter()
                .any(|e| e.file == "app/src/card.rs" && e.code == expected_code)
            {
                saw_broadcast = true;
                break;
            }
        }
    }
    assert!(
        saw_broadcast,
        "expected class edit saved during failing variant build to be broadcast via SourceEdits"
    );

    let _ = triggers.send(WatchTrigger::Shutdown);
    handle.join().unwrap();
    assert_eq!(
        std::fs::read_to_string(src.join("card.rs")).unwrap(),
        CARD_WITH_SIBLING.replace("class: \"text-xs\"", "class: \"text-lg\"")
    );
    let _ = std::fs::remove_dir_all(&dir);
}
