//! Watch-loop regression tests for targeted `StepId` rollback (C1), pre-variant save
//! preservation (H1), and web-build-failure rollback (H8).

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossbeam_channel::{bounded, unbounded};
use nativeview_engine::devtools::{
    DevToolsResponse, SourceChange, SourceEdit, SourcePlace, SourceRequest,
};

use super::super::super::control::{DevCoordinator, WatchTrigger};
use super::super::super::live::Live;
use super::super::super::session::DevSessionFiles;
use super::super::super::tty::DevLogSink;
use super::super::super::watch_loop::{BuildOutcome, BuildRemap, WatchLoopState, run_watch_loop};
use super::super::super::ws::DevWsHub;
use crate::source::{Show, VerifyMode};

fn setup_workspace(tag: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "nv-watch-rb-{tag}-{}-{}",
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
"#;

const PAGE_SRC: &str = r#"use crate::card::Card;

fn page() -> impl View {
    view! { Card(title: "Overview") }
}
"#;

const OTHER_SRC: &str = r#"fn helper() -> &'static str {
    "v1"
}
"#;

#[test]
fn c1_new_edit_during_build_keeps_newer_edit_when_variant_rolls_back() {
    let (dir, src) = setup_workspace("c1-new-edit");
    std::fs::write(src.join("card.rs"), CARD_SRC).unwrap();
    std::fs::write(src.join("page.rs"), PAGE_SRC).unwrap();
    std::fs::write(src.join("other.rs"), OTHER_SRC).unwrap();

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
                    BuildOutcome::failed("E0412: broken variant")
                } else {
                    BuildOutcome::ok(true, None)
                }
            },
            || {},
            || None,
        );
    });

    let (bar_tx, bar_rx) = bounded(1);
    triggers
        .send(WatchTrigger::Show(Show::EndPreview { reply: bar_tx }))
        .unwrap();
    let _ = bar_rx
        .recv_timeout(Duration::from_secs(3))
        .unwrap()
        .unwrap();

    // Start `AddVariant` on background thread so it blocks in the build.
    let coord_v = Arc::clone(&coord);
    let trig_v = triggers.clone();
    let variant_handle = std::thread::spawn(move || {
        coord_v.sources().serve(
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
                component: None,
            }),
            &trig_v,
        )
    });

    in_build_rx
        .recv_timeout(Duration::from_secs(3))
        .expect("variant build started");

    // While the variant build is running, another unrelated edit lands on `other.rs` through `Sources`!
    let other_p = src.join("other.rs").canonicalize().unwrap();
    let patch = nativeview_edit::Patch::between(
        OTHER_SRC,
        "fn helper() -> &'static str {\n    \"v2\"\n}\n",
    );
    coord
        .sources()
        .lock()
        .apply_step(vec![nativeview_edit::StepOp::Edited {
            path: other_p.clone(),
            patch,
        }])
        .unwrap();

    let _ = release_tx.send(());
    let resp = variant_handle.join().unwrap();
    assert!(
        matches!(resp, DevToolsResponse::Error { code: 422, .. }),
        "{resp:?}"
    );

    // Variant files rolled back, while the newer unrelated edit in `other.rs` SURVIVED!
    assert_eq!(
        std::fs::read_to_string(src.join("card.rs")).unwrap(),
        CARD_SRC
    );
    assert_eq!(
        std::fs::read_to_string(src.join("page.rs")).unwrap(),
        PAGE_SRC
    );
    assert_eq!(
        std::fs::read_to_string(&other_p).unwrap(),
        "fn helper() -> &'static str {\n    \"v2\"\n}\n"
    );
    // And the newer edit is STILL undoable!
    assert!(coord.sources().lock().answer(&[], None).can_undo);

    let _ = triggers.send(WatchTrigger::Shutdown);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn c1_user_undo_during_build_does_not_undo_earlier_unrelated_step() {
    let (dir, src) = setup_workspace("c1-undo-race");
    std::fs::write(src.join("card.rs"), CARD_SRC).unwrap();
    std::fs::write(src.join("page.rs"), PAGE_SRC).unwrap();
    std::fs::write(src.join("other.rs"), OTHER_SRC).unwrap();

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
            move |_gen, files, _tier, _why, _remap: &BuildRemap| {
                // The system can report the earlier edit first. That build is not about the variant.
                if !files.iter().any(|file| file.ends_with("card.rs")) {
                    return BuildOutcome::ok(true, None);
                }
                let _ = in_build_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(5));
                BuildOutcome::failed("E0412: broken variant")
            },
            || {},
            || None,
        );
    });

    let (bar_tx, bar_rx) = bounded(1);
    triggers
        .send(WatchTrigger::Show(Show::EndPreview { reply: bar_tx }))
        .unwrap();
    let _ = bar_rx
        .recv_timeout(Duration::from_secs(3))
        .unwrap()
        .unwrap();

    // Apply an earlier valid edit to `other.rs` BEFORE the variant step, and flush its build
    // before `AddVariant` writes `card.rs` so the OS watcher event for `other.rs` cannot run
    // concurrently and adopt `card.rs` into `Live`'s snapshot.
    let other_p = src.join("other.rs").canonicalize().unwrap();
    let other_v2 = "fn helper() -> &'static str {\n    \"v2\"\n}\n";
    let patch = nativeview_edit::Patch::between(OTHER_SRC, other_v2);
    coord
        .sources()
        .lock()
        .apply_step(vec![nativeview_edit::StepOp::Edited {
            path: other_p.clone(),
            patch,
        }])
        .unwrap();
    let (settle_tx, settle_rx) = bounded(1);
    triggers
        .send(WatchTrigger::Show(Show::Saved {
            paths: vec![other_p.clone()],
            reply: settle_tx,
            verify: VerifyMode::None,
        }))
        .unwrap();
    let _ = settle_rx
        .recv_timeout(Duration::from_secs(3))
        .expect("other.rs settled")
        .unwrap();

    // Start `AddVariant` (pushes step 2 on top of step 1).
    let coord_v = Arc::clone(&coord);
    let trig_v = triggers.clone();
    let variant_handle = std::thread::spawn(move || {
        coord_v.sources().serve(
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
                component: None,
            }),
            &trig_v,
        )
    });

    in_build_rx
        .recv_timeout(Duration::from_secs(3))
        .expect("variant build started");

    // User undoes the variant step while the build is still running!
    coord.sources().lock().step_back(false).unwrap();
    assert_eq!(
        std::fs::read_to_string(src.join("card.rs")).unwrap(),
        CARD_SRC
    );

    // Build fails and tries to roll back `variant_step_id`: must be a no-op and MUST NOT touch
    // step 1 (`other.rs` must stay `"v2"` and stay on the undo stack!).
    let _ = release_tx.send(());
    let resp = variant_handle.join().unwrap();
    assert!(
        matches!(resp, DevToolsResponse::Error { code: 422, .. }),
        "{resp:?}"
    );
    assert_eq!(std::fs::read_to_string(&other_p).unwrap(), other_v2);
    assert!(coord.sources().lock().answer(&[], None).can_undo);

    let _ = triggers.send(WatchTrigger::Shutdown);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn c1_two_coalesced_variants_in_one_failed_build_both_roll_back() {
    let (dir, src) = setup_workspace("c1-coalesced");
    std::fs::write(src.join("card.rs"), CARD_SRC).unwrap();
    std::fs::write(src.join("page.rs"), PAGE_SRC).unwrap();
    std::fs::write(src.join("other.rs"), OTHER_SRC).unwrap();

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

    let (in_b0_tx, in_b0_rx) = bounded::<()>(1);
    let (release_b0_tx, release_b0_rx) = bounded::<()>(1);
    let builds = Arc::new(AtomicUsize::new(0));
    let builds_cb = Arc::clone(&builds);
    let handle = std::thread::spawn(move || {
        run_watch_loop(
            state,
            move |_gen, _files, _tier, _why, _remap: &BuildRemap| {
                let n = builds_cb.fetch_add(1, Ordering::SeqCst);
                if n == 0 {
                    let _ = in_b0_tx.send(());
                    let _ = release_b0_rx.recv_timeout(Duration::from_secs(5));
                    BuildOutcome::ok(true, None)
                } else {
                    BuildOutcome::failed("E0412: both variants failed")
                }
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

    // Pause watch loop inside build #0 (triggered by a structural edit to `other.rs`).
    std::fs::write(
        src.join("other.rs"),
        "pub fn warmup() {}\nfn helper() -> &'static str {\n    \"v1\"\n}\n",
    )
    .unwrap();
    let (w_tx, _w_rx) = bounded(1);
    triggers
        .send(WatchTrigger::Show(Show::Saved {
            paths: vec![src.join("other.rs")],
            reply: w_tx,
            verify: VerifyMode::None,
        }))
        .unwrap();
    in_b0_rx
        .recv_timeout(Duration::from_secs(3))
        .expect("build #0 paused");

    // Queue TWO consecutive `AddVariant` steps while build #0 is running so both sit in
    // `trigger_rx` and coalesce into ONE failed build #1!
    let s1 = coord.sources().start(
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
            component: None,
        }),
        &triggers,
    );
    let s2 = coord.sources().start(
        SourceRequest::edit(SourceEdit {
            place: SourcePlace {
                file: "app/src/card.rs".into(),
                line: 5,
                col: 8,
                ..SourcePlace::default()
            },
            change: SourceChange::AddVariant {
                name: "Dense".into(),
            },
            component: Some(SourcePlace {
                file: "app/src/card.rs".into(),
                line: 5,
                col: 8,
                ..SourcePlace::default()
            }),
        }),
        &triggers,
    );

    // Release build #0; build #1 runs once for both variants and fails.
    let _ = release_b0_tx.send(());
    let h1 = std::thread::spawn(move || s1.finish());
    let h2 = std::thread::spawn(move || s2.finish());
    let r1 = h1.join().unwrap();
    let r2 = h2.join().unwrap();
    assert!(
        matches!(r1, DevToolsResponse::Error { code: 422, .. }),
        "{r1:?}"
    );
    assert!(
        matches!(r2, DevToolsResponse::Error { code: 422, .. }),
        "{r2:?}"
    );
    assert_eq!(
        builds.load(Ordering::SeqCst),
        2,
        "both variants must coalesce into 1 failed build"
    );

    // BOTH variant steps must be rolled back completely!
    assert_eq!(
        std::fs::read_to_string(src.join("card.rs")).unwrap(),
        CARD_SRC
    );
    assert_eq!(
        std::fs::read_to_string(src.join("page.rs")).unwrap(),
        PAGE_SRC
    );
    let ans = coord.sources().lock().answer(&[], None);
    assert!(!ans.can_undo && !ans.can_redo);

    let _ = triggers.send(WatchTrigger::Shutdown);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn h1_valid_save_before_failed_variant_still_triggers_follow_up_build() {
    let (dir, src) = setup_workspace("h1-pre-save");
    std::fs::write(src.join("card.rs"), CARD_SRC).unwrap();
    std::fs::write(src.join("page.rs"), PAGE_SRC).unwrap();
    std::fs::write(src.join("other.rs"), OTHER_SRC).unwrap();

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

    let (build_tx, build_rx) = unbounded::<(usize, String)>();
    let builds = Arc::new(AtomicUsize::new(0));
    let builds_cb = Arc::clone(&builds);
    let src_cb = src.clone();
    let handle = std::thread::spawn(move || {
        run_watch_loop(
            state,
            move |_gen, _files, _tier, _why, _remap: &BuildRemap| {
                let n = builds_cb.fetch_add(1, Ordering::SeqCst) + 1;
                let other_now = std::fs::read_to_string(src_cb.join("other.rs")).unwrap();
                let _ = build_tx.send((n, other_now));
                if n == 1 {
                    BuildOutcome::failed("E0412: broken variant")
                } else {
                    BuildOutcome::ok(true, None)
                }
            },
            || {},
            || None,
        );
    });

    // Wait for watch loop to be ready.
    let (bar_tx, bar_rx) = bounded(1);
    triggers
        .send(WatchTrigger::Show(Show::EndPreview { reply: bar_tx }))
        .unwrap();
    let _ = bar_rx
        .recv_timeout(Duration::from_secs(3))
        .unwrap()
        .unwrap();

    // Write a valid structural change to `other.rs` RIGHT BEFORE `AddVariant` so it coalesces
    // into Build 1's snapshot (before the notify watcher's 40ms debounce finishes).
    let valid_other =
        "pub fn added_helper() -> u32 { 42 }\nfn helper() -> &'static str {\n    \"v2\"\n}\n";
    std::fs::write(src.join("other.rs"), valid_other).unwrap();

    let resp = coord.sources().serve(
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
            component: None,
        }),
        &triggers,
    );
    assert!(
        matches!(resp, DevToolsResponse::Error { code: 422, .. }),
        "{resp:?}"
    );

    // Build 1 ran (failed variant) AND Build 2 MUST run automatically for `other.rs`!
    let (b1, _) = build_rx
        .recv_timeout(Duration::from_secs(3))
        .expect("build 1 ran");
    let (b2, other_in_b2) = build_rx
        .recv_timeout(Duration::from_secs(3))
        .expect("follow-up build 2 MUST run for valid pre-variant save");
    assert_eq!(b1, 1);
    assert_eq!(b2, 2);
    assert_eq!(other_in_b2, valid_other);
    assert_eq!(
        std::fs::read_to_string(src.join("card.rs")).unwrap(),
        CARD_SRC
    );

    let _ = triggers.send(WatchTrigger::Shutdown);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn h8_web_build_failure_rolls_back_variant_even_when_native_succeeds() {
    let (dir, src) = setup_workspace("h8-web-rollback");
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

    let builds = Arc::new(AtomicUsize::new(0));
    let builds_cb = Arc::clone(&builds);
    let handle = std::thread::spawn(move || {
        run_watch_loop(
            state,
            move |_gen, _files, _tier, _why, _remap: &BuildRemap| {
                let n = builds_cb.fetch_add(1, Ordering::SeqCst) + 1;
                if n == 1 {
                    // Native succeeded, web WASM failed!
                    BuildOutcome::with_web_error(
                        true,
                        None,
                        Some("wasm32-unknown-unknown compile error".into()),
                    )
                } else {
                    BuildOutcome::ok(true, Some("web-v2".into()))
                }
            },
            || {},
            || None,
        );
    });

    let (bar_tx, bar_rx) = bounded(1);
    triggers
        .send(WatchTrigger::Show(Show::EndPreview { reply: bar_tx }))
        .unwrap();
    let _ = bar_rx
        .recv_timeout(Duration::from_secs(3))
        .unwrap()
        .unwrap();

    let resp = coord.sources().serve(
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
            component: None,
        }),
        &triggers,
    );
    match resp {
        DevToolsResponse::Error { code, message } => {
            assert_eq!(code, 422);
            assert!(
                message.contains("rolled back new variant `Compact`"),
                "{message}"
            );
            assert!(
                message.contains("wasm32-unknown-unknown compile error"),
                "{message}"
            );
        }
        other => panic!("expected web-failure rollback error, got {other:?}"),
    }

    assert_eq!(
        std::fs::read_to_string(src.join("card.rs")).unwrap(),
        CARD_SRC
    );
    assert_eq!(
        std::fs::read_to_string(src.join("page.rs")).unwrap(),
        PAGE_SRC
    );

    // Follow-up resync build runs so native host is brought back in sync with rolled-back files.
    let deadline = Instant::now() + Duration::from_secs(3);
    while builds.load(Ordering::SeqCst) < 2 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        builds.load(Ordering::SeqCst),
        2,
        "resync rebuild must run after web-only rollback"
    );

    let _ = triggers.send(WatchTrigger::Shutdown);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
}
