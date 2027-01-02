//! Deterministic unit & watch-loop integration tests for debounced background verification,
//! automatic `StepId` rollback, stale-check superseding, `HostNeedsBuild` / `ForceRebuild`
//! fallback rollback, disk-sync staleness protection, active-preview clearing, standalone web
//! sync, `wasm32` target planning, interruptible process cancellation, `Undo -> Redo`, and
//! non-structural follow-up blame.

use std::net::TcpStream;
use std::path::PathBuf;
use std::process::Command as ProcessCommand;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossbeam_channel::{bounded, unbounded};
use nativeview_codec::NvDecode;
use nativeview_edit::StepId;
use nativeview_engine::HotPatchMsg;
use nativeview_engine::devtools::{
    DevToolsResponse, SourceChange, SourceEdit, SourcePlace, SourcePlacement, SourceRequest,
};
use nativeview_style_live::Edit;
use tungstenite::{Message, WebSocket, connect, stream::MaybeTlsStream};

use super::{
    BgVerifier, VerifyContext, VerifyOutcome, VerifyRunResult, build_verify_specs,
    run_interruptible_command,
};
use crate::cargo_env::{AppContext, NvSdkRoot};
use crate::dev::control::{DevCoordinator, WatchTrigger};
use crate::dev::live::Live;
use crate::dev::session::DevSessionFiles;
use crate::dev::tier1::Tier1;
use crate::dev::tty::DevLogSink;
use crate::dev::watch_loop::{
    BuildOutcome, BuildRemap, WatchLoopState, run_watch_loop_with_verifier,
};
use crate::dev::web::DevWebTopology;
use crate::dev::ws::DevWsHub;
use crate::source::Show;

const APP_SRC: &str = r#"use nativeview_view::{component, view, View};

#[component]
pub fn Demo() -> impl View {
    view! {
        Node(class: "p-4") {
            Text("Alpha")
            Text("Beta")
        }
    }
}
"#;

fn setup_workspace(tag: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "nv-bg-verify-{tag}-{}-{}",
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
    std::fs::write(src.join("app.rs"), APP_SRC).unwrap();
    let dir = std::fs::canonicalize(&dir).unwrap();
    let src = dir.join("app/src");
    (dir, src)
}

fn connect_ws(hub: &DevWsHub) -> WebSocket<MaybeTlsStream<TcpStream>> {
    let url = format!("ws://{}", hub.local_addr());
    let (mut sock, _) = connect(&url).expect("connect ws");
    if let MaybeTlsStream::Plain(ref s) = *sock.get_ref() {
        let _ = s.set_read_timeout(Some(Duration::from_millis(50)));
    }
    let _ = sock.read();
    sock
}

fn collect_messages_until(
    sock: &mut WebSocket<MaybeTlsStream<TcpStream>>,
    timeout: Duration,
    mut stop: impl FnMut(&HotPatchMsg) -> bool,
) -> Vec<HotPatchMsg> {
    let deadline = Instant::now() + timeout;
    let mut out = Vec::new();
    while Instant::now() < deadline {
        match sock.read() {
            Ok(Message::Binary(bytes)) => {
                if let Ok(msg) = HotPatchMsg::from_bytes(&bytes) {
                    let done = stop(&msg);
                    out.push(msg);
                    if done {
                        break;
                    }
                }
            }
            Ok(_) => {}
            Err(_) => std::thread::sleep(Duration::from_millis(5)),
        }
    }
    out
}

fn wait_watch_ready(triggers: &crossbeam_channel::Sender<WatchTrigger>) {
    let (tx, rx) = bounded(1);
    triggers
        .send(WatchTrigger::Show(Show::EndPreview { reply: tx }))
        .unwrap();
    let _ = rx.recv_timeout(Duration::from_secs(3)).unwrap().unwrap();
}

fn place_of_needle(needle: &str) -> SourcePlace {
    let line = APP_SRC.lines().position(|l| l.contains(needle)).unwrap() as u32 + 1;
    let col = APP_SRC
        .lines()
        .nth(line as usize - 1)
        .unwrap()
        .find(needle)
        .unwrap() as u32
        + 1;
    SourcePlace {
        file: "app/src/app.rs".into(),
        line: 0,
        col: 0,
        now: Some((line, col)),
        ..SourcePlace::default()
    }
}

fn place_of_alpha() -> SourcePlace {
    place_of_needle("Text(\"Alpha\")")
}

struct WatchHarness {
    dir: PathBuf,
    src: PathBuf,
    triggers: crossbeam_channel::Sender<WatchTrigger>,
    coord: Arc<DevCoordinator>,
    sock: WebSocket<MaybeTlsStream<TcpStream>>,
    state: WatchLoopState,
}

impl WatchHarness {
    fn new(tag: &str, sync_standalone_web_on_tier1: bool) -> Self {
        let (dir, src) = setup_workspace(tag);
        let files = Arc::new(DevSessionFiles::create(&dir.join("target"), &dir, "app").unwrap());
        let (triggers, trigger_rx) = unbounded();
        let coord = DevCoordinator::new("app".into(), vec![src.clone()], files, triggers.clone());
        let (ev_tx, _ev_rx) = unbounded();
        let hub = Arc::new(DevWsHub::bind("127.0.0.1:0", ev_tx).unwrap());
        let sock = connect_ws(&hub);
        let state = WatchLoopState {
            workspace_root: dir.clone(),
            watch_roots: vec![src.clone()],
            web_asset_paths: Vec::new(),
            excluded_dirs: vec![dir.join("target")],
            force_tier2_for_web: false,
            sync_standalone_web_on_tier1,
            initial_outcome: BuildOutcome::ok(
                true,
                sync_standalone_web_on_tier1.then(|| "web-v1".into()),
            ),
            initial_snapshot: Live::snapshot(std::slice::from_ref(&src), &[], &[], &[]),
            ws_hub: Arc::clone(&hub),
            pair_tx_slot: Arc::new(Mutex::new(None)),
            coord: Arc::clone(&coord),
            trigger_rx,
            skia_ready_tx: bounded(1).0,
            dev_log: DevLogSink::console(),
        };
        Self {
            dir,
            src,
            triggers,
            coord,
            sock,
            state,
        }
    }
}

/// 1. Tier-1 structural edit replies fast, background verify passes -> parked state stays intact,
///    zero Tier-2 rebuild / zero spurious dylib swap!
#[test]
fn tier1_structural_edit_replies_fast_and_bg_verify_pass_avoids_swap() {
    let mut h = WatchHarness::new("pass", false);
    let tier2_builds = Arc::new(AtomicUsize::new(0));
    let tier2_cb = Arc::clone(&tier2_builds);
    let verify_calls = Arc::new(AtomicUsize::new(0));
    let verify_cb = Arc::clone(&verify_calls);
    let (verified_tx, verified_rx) = bounded::<VerifyContext>(1);

    let start_hub = Arc::clone(&h.state.ws_hub);
    let verifier = BgVerifier::with_fn(Duration::from_millis(25), move |ctx| {
        verify_cb.fetch_add(1, Ordering::SeqCst);
        let _ = verified_tx.send(ctx);
        Ok(())
    })
    .with_on_start(move || {
        let _ = start_hub.broadcast(&HotPatchMsg::DevStatus {
            message: "Verifying\u{2026}".to_owned(),
            latency_ms: 0,
        });
    });

    let state = h.state.prepare();
    let handle = std::thread::spawn(move || {
        run_watch_loop_with_verifier(
            state,
            move |_, _, _, _, _: &BuildRemap| {
                tier2_cb.fetch_add(1, Ordering::SeqCst);
                BuildOutcome::ok(true, None)
            },
            || {},
            || None,
            verifier,
        );
    });
    wait_watch_ready(&h.triggers);

    let t0 = Instant::now();
    let resp = h.coord.sources().serve(
        SourceRequest::edit(SourceEdit {
            place: place_of_alpha(),
            change: SourceChange::Insert {
                placement: SourcePlacement::After,
                tag: "Text".into(),
                props: vec![],
                text: Some("Gamma".into()),
            },
            component: None,
        }),
        &h.triggers,
    );
    let reply_ms = t0.elapsed();
    let DevToolsResponse::Source(ans) = resp else {
        panic!("expected SourceAnswer, got {resp:?}");
    };
    assert!(ans.needs_build.is_none());
    assert!(ans.can_undo);
    assert!(ans.focus_place.is_some());
    assert!(
        reply_ms < Duration::from_millis(250),
        "Tier-1 structural reply should return immediately without waiting for bg verify ({reply_ms:?})"
    );

    verified_rx
        .recv_timeout(Duration::from_secs(3))
        .expect("background verify ran");
    let msgs = collect_messages_until(
        &mut h.sock,
        Duration::from_secs(2),
        |m| matches!(m, HotPatchMsg::DevStatus { message, .. } if message.contains("Background check passed")),
    );
    assert!(
        msgs.iter().any(
            |m| matches!(m, HotPatchMsg::DevStatus { message, .. } if message.contains("Verifying"))
        ),
        "expected Verifying DevStatus broadcast before check completes: {msgs:?}"
    );
    assert!(
        msgs.iter()
            .any(|m| matches!(m, HotPatchMsg::SourceEdits { .. })),
        "expected Tier-1 SourceEdits broadcast: {msgs:?}"
    );
    assert!(
        !msgs
            .iter()
            .any(|m| matches!(m, HotPatchMsg::DylibReload { .. })),
        "zero eager dylib swap allowed (Opus F9): {msgs:?}"
    );
    assert_eq!(tier2_builds.load(Ordering::SeqCst), 0);
    assert_eq!(verify_calls.load(Ordering::SeqCst), 1);
    assert!(
        std::fs::read_to_string(h.src.join("app.rs"))
            .unwrap()
            .contains("Gamma")
    );

    let _ = h.triggers.send(WatchTrigger::Shutdown);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&h.dir);
}

/// 2. Tier-1 structural edit replies fast, background verify fails -> `rollback_steps` reverts
///    disk, immediately re-broadcasts clean `SourceEdits`, and emits rollback `DevStatus`!
#[test]
fn tier1_structural_edit_bg_verify_failure_rolls_back_and_rebroadcasts() {
    let mut h = WatchHarness::new("fail-rb", false);
    let verifier = BgVerifier::with_fn(Duration::from_millis(25), |_ctx| {
        Err("app/src/app.rs:8:13: E0425: cannot find value `Ghost`".to_owned())
    });

    let state = h.state.prepare();
    let handle = std::thread::spawn(move || {
        run_watch_loop_with_verifier(
            state,
            |_, _, _, _, _| BuildOutcome::ok(true, None),
            || {},
            || None,
            verifier,
        );
    });
    wait_watch_ready(&h.triggers);

    let resp = h.coord.sources().serve(
        SourceRequest::edit(SourceEdit {
            place: place_of_alpha(),
            change: SourceChange::Insert {
                placement: SourcePlacement::After,
                tag: "Text".into(),
                props: vec![],
                text: Some("Broken".into()),
            },
            component: None,
        }),
        &h.triggers,
    );
    assert!(matches!(resp, DevToolsResponse::Source(ref a) if a.needs_build.is_none()));

    let msgs = collect_messages_until(
        &mut h.sock,
        Duration::from_secs(3),
        |m| matches!(m, HotPatchMsg::DevStatus { message, .. } if message.contains("Rolled back") && message.contains("E0425")),
    );
    assert!(
        msgs.iter().any(|m| matches!(m, HotPatchMsg::DevStatus { message, .. } if message.contains("Rolled back") && message.contains("insert `Text`"))),
        "expected rollback diagnostic broadcast, got: {msgs:?}"
    );
    let source_edits_count = msgs
        .iter()
        .filter(|m| matches!(m, HotPatchMsg::SourceEdits { .. }))
        .count();
    assert!(
        source_edits_count >= 2,
        "expected initial Tier-1 broadcast + rollback restoration SourceEdits, got {source_edits_count} ({msgs:?})"
    );
    assert_eq!(
        std::fs::read_to_string(h.src.join("app.rs")).unwrap(),
        APP_SRC
    );
    assert!(!h.coord.sources().lock().answer(&[], None).can_undo);

    let _ = h.triggers.send(WatchTrigger::Shutdown);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&h.dir);
}

/// 3. Rapid edit #1 (broken) + edit #2 (valid fix) while check #1 is in flight -> stale check #1
///    result is ignored, check #2 passes, ZERO false rollback!
#[test]
fn stale_inflight_verify_failure_is_ignored_when_newer_fix_lands() {
    let mut h = WatchHarness::new("stale-race", false);
    let (check1_started_tx, check1_started_rx) = bounded::<()>(1);
    let (release_check1_tx, release_check1_rx) = bounded::<()>(1);
    let (check2_done_tx, check2_done_rx) = bounded::<()>(1);
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_cb = Arc::clone(&calls);

    let verifier = BgVerifier::with_fn(Duration::from_millis(20), move |_ctx| {
        let n = calls_cb.fetch_add(1, Ordering::SeqCst);
        if n == 0 {
            let _ = check1_started_tx.send(());
            let _ = release_check1_rx.recv_timeout(Duration::from_secs(5));
            Err("E0425: broken edit #1".to_owned())
        } else {
            let _ = check2_done_tx.send(());
            Ok(())
        }
    });

    let state = h.state.prepare();
    let handle = std::thread::spawn(move || {
        run_watch_loop_with_verifier(
            state,
            |_, _, _, _, _| BuildOutcome::ok(true, None),
            || {},
            || None,
            verifier,
        );
    });
    wait_watch_ready(&h.triggers);

    let DevToolsResponse::Source(ans1) = h.coord.sources().serve(
        SourceRequest::edit(SourceEdit {
            place: place_of_alpha(),
            change: SourceChange::Insert {
                placement: SourcePlacement::After,
                tag: "Text".into(),
                props: vec![],
                text: Some("Draft".into()),
            },
            component: None,
        }),
        &h.triggers,
    ) else {
        panic!("edit 1 failed");
    };
    let focus1 = ans1.focus_place.expect("focus_place for edit 1");

    check1_started_rx
        .recv_timeout(Duration::from_secs(3))
        .expect("check #1 entered");

    let resp2 = h.coord.sources().serve(
        SourceRequest::edit(SourceEdit {
            place: focus1,
            change: SourceChange::Text("Fixed".into()),
            component: None,
        }),
        &h.triggers,
    );
    assert!(matches!(resp2, DevToolsResponse::Source(ref a) if a.needs_build.is_none()));

    let _ = release_check1_tx.send(());
    check2_done_rx
        .recv_timeout(Duration::from_secs(3))
        .expect("check #2 ran after fix");

    let msgs = collect_messages_until(
        &mut h.sock,
        Duration::from_secs(2),
        |m| matches!(m, HotPatchMsg::DevStatus { message, .. } if message.contains("Background check passed")),
    );
    assert!(
        !msgs.iter().any(|m| matches!(m, HotPatchMsg::DevStatus { message, .. } if message.contains("Rolled back"))),
        "stale check #1 MUST NOT roll back valid fix #2: {msgs:?}"
    );
    let final_src = std::fs::read_to_string(h.src.join("app.rs")).unwrap();
    assert!(
        final_src.contains("Fixed"),
        "fix #2 must survive: {final_src}"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 2);

    let _ = h.triggers.send(WatchTrigger::Shutdown);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&h.dir);
}

/// 4. Host refuses `LiveTemplate` (`HostNeedsBuild`) -> fallback Tier-2 build fails -> unverified
///    `StepId` from background verifier auto-rolls back and restores disk + hosts!
#[test]
fn host_needs_build_fallback_tier2_failure_rolls_back_pending_step() {
    let mut h = WatchHarness::new("host-refuse", false);
    let verifier = BgVerifier::with_fn(Duration::from_secs(60), |_ctx| Ok(()));
    let (fallback_ran_tx, fallback_ran_rx) = bounded::<()>(1);

    let state = h.state.prepare();
    let handle = std::thread::spawn(move || {
        run_watch_loop_with_verifier(
            state,
            move |_, _, _, _, _: &BuildRemap| {
                let _ = fallback_ran_tx.send(());
                BuildOutcome::failed("E0412: fallback Tier-2 rejected structural edit")
            },
            || {},
            || None,
            verifier,
        );
    });
    wait_watch_ready(&h.triggers);

    let resp = h.coord.sources().serve(
        SourceRequest::edit(SourceEdit {
            place: place_of_alpha(),
            change: SourceChange::Insert {
                placement: SourcePlacement::After,
                tag: "Text".into(),
                props: vec![],
                text: Some("RefusedByHost".into()),
            },
            component: None,
        }),
        &h.triggers,
    );
    assert!(matches!(resp, DevToolsResponse::Source(ref a) if a.needs_build.is_none()));

    h.triggers
        .send(WatchTrigger::HostNeedsBuild {
            refused: 2,
            why: "host refused live template".into(),
        })
        .unwrap();

    fallback_ran_rx
        .recv_timeout(Duration::from_secs(3))
        .expect("fallback Tier-2 build ran");

    let msgs = collect_messages_until(
        &mut h.sock,
        Duration::from_secs(3),
        |m| matches!(m, HotPatchMsg::DevStatus { message, .. } if message.contains("rolled back") && message.contains("E0412")),
    );
    assert!(
        msgs.iter().any(|m| matches!(m, HotPatchMsg::DevStatus { message, .. } if message.contains("rolled back"))),
        "expected rollback status broadcast on HostNeedsBuild failure: {msgs:?}"
    );

    let deadline = Instant::now() + Duration::from_secs(2);
    while std::fs::read_to_string(h.src.join("app.rs")).unwrap() != APP_SRC
        && Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        std::fs::read_to_string(h.src.join("app.rs")).unwrap(),
        APP_SRC
    );
    assert!(!h.coord.sources().lock().answer(&[], None).can_undo);

    let _ = h.triggers.send(WatchTrigger::Shutdown);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&h.dir);
}

/// CRITICAL #1: A `Tier1Bg` structural edit whose `live.save` falls back to Tier-2 (`NeedsBuild`)
/// replies immediately BEFORE `rebuild(...)` with the true `needs_build` reason (never timing out
/// at 400ms), AND still rolls back its `StepId` + broadcasts `DevStatus` if the Tier-2 build fails.
#[test]
fn tier1_bg_fallback_to_tier2_replies_immediately_and_rolls_back_on_build_failure() {
    let mut h = WatchHarness::new("crit1-tier2-fallback", false);
    let (build_started_tx, build_started_rx) = bounded::<()>(1);
    let (release_build_tx, release_build_rx) = bounded::<()>(1);
    let verifier = BgVerifier::with_fn(Duration::from_secs(60), |_| Ok(()));

    let state = h.state.prepare();
    let handle = std::thread::spawn(move || {
        run_watch_loop_with_verifier(
            state,
            move |_, _, _, _, _: &BuildRemap| {
                let _ = build_started_tx.try_send(());
                let _ = release_build_rx.recv_timeout(Duration::from_secs(5));
                BuildOutcome::failed("E0425: cannot find value `dyn_class`")
            },
            || {},
            || None,
            verifier,
        );
    });
    wait_watch_ready(&h.triggers);

    let t0 = Instant::now();
    let resp = h.coord.sources().serve(
        SourceRequest::edit(SourceEdit {
            place: place_of_alpha(),
            change: SourceChange::Insert {
                placement: SourcePlacement::After,
                tag: "Node".into(),
                props: vec![("class".into(), "dyn_class".into())],
                text: None,
            },
            component: None,
        }),
        &h.triggers,
    );
    let reply_elapsed = t0.elapsed();
    let DevToolsResponse::Source(ans) = resp else {
        panic!("expected immediate SourceAnswer, got {resp:?}");
    };
    let why = ans
        .needs_build
        .expect("Tier-2 fallback must report true needs_build reason");
    assert_ne!(
        why, "a build is running",
        "must not time out at SHOW_WITHIN; got {why}"
    );
    assert!(
        reply_elapsed < Duration::from_millis(300),
        "must reply immediately before Tier-2 build finishes ({reply_elapsed:?})"
    );

    build_started_rx
        .recv_timeout(Duration::from_secs(3))
        .expect("Tier-2 build started");
    let _ = release_build_tx.send(());

    let msgs = collect_messages_until(
        &mut h.sock,
        Duration::from_secs(3),
        |m| matches!(m, HotPatchMsg::DevStatus { message, .. } if message.contains("rolled back") && message.contains("E0425")),
    );
    assert!(
        msgs.iter().any(|m| matches!(m, HotPatchMsg::DevStatus { message, .. } if message.contains("rolled back") && message.contains("insert `Node`"))),
        "expected rollback DevStatus broadcast on detached Tier-2 failure: {msgs:?}"
    );

    let deadline = Instant::now() + Duration::from_secs(2);
    while std::fs::read_to_string(h.src.join("app.rs")).unwrap() != APP_SRC
        && Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        std::fs::read_to_string(h.src.join("app.rs")).unwrap(),
        APP_SRC
    );
    assert!(!h.coord.sources().lock().answer(&[], None).can_undo);

    let _ = h.triggers.send(WatchTrigger::Shutdown);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&h.dir);
}

/// CRITICAL #2a: `ForceRebuild` drains pending unverified `BgVerifier` steps so a failing Tier-2
/// rebuild rolls them back instead of leaving them orphaned on disk.
#[test]
fn force_rebuild_drains_pending_bg_steps_and_rolls_back_on_failure() {
    let mut h = WatchHarness::new("crit2a-force-rebuild", false);
    let verifier = BgVerifier::with_fn(Duration::from_secs(60), |_| Ok(()));

    let state = h.state.prepare();
    let handle = std::thread::spawn(move || {
        run_watch_loop_with_verifier(
            state,
            |_, _, _, _, _| BuildOutcome::failed("E0425: broken structural edit"),
            || {},
            || None,
            verifier,
        );
    });
    wait_watch_ready(&h.triggers);

    let resp = h.coord.sources().serve(
        SourceRequest::edit(SourceEdit {
            place: place_of_alpha(),
            change: SourceChange::Insert {
                placement: SourcePlacement::After,
                tag: "Text".into(),
                props: vec![],
                text: Some("OrphanCandidate".into()),
            },
            component: None,
        }),
        &h.triggers,
    );
    assert!(matches!(resp, DevToolsResponse::Source(ref a) if a.needs_build.is_none()));

    h.triggers
        .send(WatchTrigger::ForceRebuild {
            why: "manual force rebuild".into(),
        })
        .unwrap();

    let msgs = collect_messages_until(
        &mut h.sock,
        Duration::from_secs(3),
        |m| matches!(m, HotPatchMsg::DevStatus { message, .. } if message.contains("rolled back") && message.contains("E0425")),
    );
    assert!(
        msgs.iter().any(|m| matches!(m, HotPatchMsg::DevStatus { message, .. } if message.contains("rolled back"))),
        "ForceRebuild failure must roll back drained pending bg steps: {msgs:?}"
    );
    assert_eq!(
        std::fs::read_to_string(h.src.join("app.rs")).unwrap(),
        APP_SRC
    );

    let _ = h.triggers.send(WatchTrigger::Shutdown);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&h.dir);
}

/// CRITICAL #2b: When an external disk edit triggers a failing Tier-2 build while unverified
/// Studio steps are pending, `BgVerifier` re-arms instead of leaving `pending_steps` orphaned.
#[test]
fn failed_external_tier2_rebuild_rearms_pending_bg_steps() {
    let mut h = WatchHarness::new("crit2b-ext-rearm", false);
    let other_rs = h.src.join("other.rs");
    std::fs::write(&other_rs, "pub fn helper() -> i32 { 1 }\n").unwrap();
    h.state.initial_snapshot = Live::snapshot(std::slice::from_ref(&h.src), &[], &[], &[]);

    let (ext_build_tx, ext_build_rx) = bounded::<()>(1);
    let verify_ran = Arc::new(AtomicUsize::new(0));
    let verify_ran_cb = Arc::clone(&verify_ran);
    let verifier = BgVerifier::with_fn(Duration::from_millis(120), move |_ctx| {
        verify_ran_cb.fetch_add(1, Ordering::SeqCst);
        Err("E0425: rearmed bg check caught broken edit".to_owned())
    });

    let state = h.state.prepare();
    let handle = std::thread::spawn(move || {
        run_watch_loop_with_verifier(
            state,
            move |_, _, _, _, _| {
                let _ = ext_build_tx.try_send(());
                BuildOutcome::failed("E0308: external edit in other.rs failed")
            },
            || {},
            || None,
            verifier,
        );
    });
    wait_watch_ready(&h.triggers);

    let resp = h.coord.sources().serve(
        SourceRequest::edit(SourceEdit {
            place: place_of_alpha(),
            change: SourceChange::Insert {
                placement: SourcePlacement::After,
                tag: "Text".into(),
                props: vec![],
                text: Some("PendingAcrossExtFail".into()),
            },
            component: None,
        }),
        &h.triggers,
    );
    assert!(matches!(resp, DevToolsResponse::Source(ref a) if a.needs_build.is_none()));

    let broken_other = "pub fn helper() -> i32 { \"bad\" }\n";
    std::fs::write(&other_rs, broken_other).unwrap();
    h.triggers
        .send(WatchTrigger::ForceScan {
            paths: vec![other_rs.clone()],
            target_scan_epoch: 1,
        })
        .unwrap();
    ext_build_rx
        .recv_timeout(Duration::from_secs(3))
        .expect("external Tier-2 build ran");

    let msgs = collect_messages_until(
        &mut h.sock,
        Duration::from_secs(3),
        |m| matches!(m, HotPatchMsg::DevStatus { message, .. } if message.contains("Rolled back") && message.contains("rearmed bg check")),
    );
    assert!(
        msgs.iter().any(|m| matches!(m, HotPatchMsg::DevStatus { message, .. } if message.contains("Rolled back"))),
        "expected re-armed bg verify rollback after external Tier-2 failure: {msgs:?}"
    );
    assert!(verify_ran.load(Ordering::SeqCst) >= 1);
    assert_eq!(
        std::fs::read_to_string(h.src.join("app.rs")).unwrap(),
        APP_SRC
    );
    assert_eq!(std::fs::read_to_string(&other_rs).unwrap(), broken_other);

    let _ = h.triggers.send(WatchTrigger::Shutdown);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&h.dir);
}

/// CRITICAL #3a: If the developer fixes the file externally on disk before FSEvents fires,
/// `BgVerifier::handle_outcome` syncs from disk, rejects the stale `Err` (no false rollback!),
/// and re-schedules verification on the fresh disk fingerprint.
#[test]
fn external_disk_fix_before_handle_outcome_prevents_stale_rollback_and_reschedules() {
    let (dir, src) = setup_workspace("crit3a-disk-sync");
    let app_rs = src.join("app.rs");
    let files = Arc::new(DevSessionFiles::create(&dir.join("target"), &dir, "app").unwrap());
    let (triggers, _trigger_rx) = unbounded();
    let coord = DevCoordinator::new("app".into(), vec![src.clone()], files, triggers);
    let (ev_tx, _ev_rx) = unbounded();
    let hub = Arc::new(DevWsHub::bind("127.0.0.1:0", ev_tx).unwrap());
    let dev_log = DevLogSink::console();

    let mut live = Live::new(&dir, coord.sources());
    let snap = Live::snapshot(std::slice::from_ref(&src), &[], &[], &[]);
    live.adopt_native_snapshot(1, snap);
    let tier1 = Tier1 {
        ws_hub: Arc::clone(&hub),
        pair_tx_slot: Arc::new(Mutex::new(None)),
        coord: Arc::clone(&coord),
        dev_log: Arc::clone(&dev_log),
    };

    let (step_id, stale_hash) = {
        let shared = coord.sources();
        let mut s = shared.lock();
        let res = s
            .structural_edit(&SourceEdit {
                place: place_of_alpha(),
                change: SourceChange::Insert {
                    placement: SourcePlacement::After,
                    tag: "Text".into(),
                    props: vec![],
                    text: Some("StudioNode".into()),
                },
                component: None,
            })
            .unwrap();
        (res.step_id.unwrap(), s.content_fingerprint())
    };
    let _ = live.save(std::slice::from_ref(&app_rs)).unwrap();

    let (resched_tx, resched_rx) = bounded::<VerifyContext>(2);
    let mut verifier = BgVerifier::with_fn(Duration::from_millis(20), move |ctx| {
        let _ = resched_tx.try_send(ctx);
        Ok(())
    });
    verifier.enqueue_steps([(step_id, "insert `Text`".to_owned())], stale_hash);
    let first_ctx = resched_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("initial verify ran");
    let _ = verifier.outcome_rx().recv_timeout(Duration::from_secs(2));

    let externally_fixed = format!(
        "{}\n// external developer fix\n",
        std::fs::read_to_string(&app_rs).unwrap()
    );
    std::fs::write(&app_rs, &externally_fixed).unwrap();

    let mut generation = 2u64;
    let follow_up = verifier.handle_outcome(
        VerifyOutcome {
            epoch: first_ctx.epoch,
            snapshot_hash: stale_hash,
            result: Err("E0425: stale error on pre-fix snapshot".to_owned()),
            elapsed_ms: 10,
        },
        &coord,
        &mut live,
        &tier1,
        &dev_log,
        &mut generation,
        |_, _| {},
    );
    assert!(follow_up.is_empty());
    assert_eq!(std::fs::read_to_string(&app_rs).unwrap(), externally_fixed);
    assert!(verifier.has_pending());

    let fresh_ctx = resched_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("verifier must reschedule on fresh disk fingerprint");
    assert_ne!(fresh_ctx.snapshot_hash, stale_hash);
    assert_eq!(
        fresh_ctx.snapshot_hash,
        coord.sources().lock().content_fingerprint()
    );

    drop(verifier);
    let _ = std::fs::remove_dir_all(&dir);
}

/// CRITICAL #3b: Rollback clears any active `live.preview` before broadcasting restored
/// `SourceEdits` AND triggers standalone web PWA sync when `sync_standalone_web_on_tier1 == true`.
#[test]
fn rollback_clears_active_preview_and_syncs_standalone_web() {
    let mut h = WatchHarness::new("crit3b-preview-websync", true);
    let (verify_entered_tx, verify_entered_rx) = bounded::<()>(1);
    let (release_verify_tx, release_verify_rx) = bounded::<()>(1);
    let web_sync_calls = Arc::new(AtomicUsize::new(0));
    let web_sync_cb = Arc::clone(&web_sync_calls);

    let verifier = BgVerifier::with_fn(Duration::from_millis(15), move |_ctx| {
        let _ = verify_entered_tx.try_send(());
        let _ = release_verify_rx.recv_timeout(Duration::from_secs(5));
        Err("E0425: broken insert".to_owned())
    });

    let state = h.state.prepare();
    let handle = std::thread::spawn(move || {
        run_watch_loop_with_verifier(
            state,
            |_, _, _, _, _| BuildOutcome::ok(true, Some("web-v2".into())),
            || {},
            move || {
                let n = web_sync_cb.fetch_add(1, Ordering::SeqCst) + 1;
                Some(format!("web-sync-{n}"))
            },
            verifier,
        );
    });
    wait_watch_ready(&h.triggers);

    let resp = h.coord.sources().serve(
        SourceRequest::edit(SourceEdit {
            place: place_of_alpha(),
            change: SourceChange::Insert {
                placement: SourcePlacement::After,
                tag: "Text".into(),
                props: vec![],
                text: Some("WillRollBack".into()),
            },
            component: None,
        }),
        &h.triggers,
    );
    assert!(matches!(resp, DevToolsResponse::Source(ref a) if a.needs_build.is_none()));
    verify_entered_rx
        .recv_timeout(Duration::from_secs(3))
        .expect("bg verify entered");

    let prev_resp = h.coord.sources().serve(
        SourceRequest::preview(SourceEdit {
            place: place_of_needle("\"p-4\""),
            change: SourceChange::Classes {
                remove: vec!["p-4".into()],
                add: vec!["p-9".into()],
            },
            component: None,
        }),
        &h.triggers,
    );
    assert!(matches!(prev_resp, DevToolsResponse::Source(ref a) if a.needs_build.is_none()));

    let _ = release_verify_tx.send(());
    let msgs = collect_messages_until(
        &mut h.sock,
        Duration::from_secs(3),
        |m| matches!(m, HotPatchMsg::DevStatus { message, .. } if message.contains("Rolled back")),
    );
    let last_edits_bytes = msgs
        .iter()
        .rev()
        .find_map(|m| match m {
            HotPatchMsg::SourceEdits { edits, .. } => Some(edits.as_slice()),
            _ => None,
        })
        .expect("expected rollback SourceEdits broadcast");
    let decoded: Vec<Edit> = Vec::<Edit>::decode_exact(last_edits_bytes).unwrap();
    assert!(
        decoded.is_empty(),
        "rollback broadcast must clear active preview and restore built state (empty edits), got: {decoded:?}"
    );
    assert_eq!(
        web_sync_calls.load(Ordering::SeqCst),
        2,
        "standalone web PWA must sync on both initial Tier-1 save and rollback"
    );

    let _ = h.triggers.send(WatchTrigger::Shutdown);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&h.dir);
}

/// CRITICAL #4a: `build_verify_specs` includes `wasm32-unknown-unknown` verify commands when
/// `web_topology` is `StandaloneApp` or `WorkspaceWebShell`.
#[test]
fn build_verify_specs_includes_wasm32_for_web_topologies() {
    let dir = std::env::temp_dir().join(format!("nv-verify-specs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("hosts/web-shell")).unwrap();
    std::fs::write(dir.join("Cargo.lock"), "").unwrap();

    let app = AppContext {
        manifest_path: dir.join("app/Cargo.toml"),
        manifest_dir: dir.join("app"),
        workspace_root: dir.clone(),
        target_directory: dir.join("target"),
        package_id: "demo-app 0.1.0".into(),
        package_name: "demo-app".into(),
        package_version: "0.1.0".into(),
        lib_name: "demo_app".into(),
        has_rlib: true,
        has_web_feature: true,
        has_wasm_guest_feature: false,
        dev_features: vec!["origins".into()],
        dev_feature_packages: Vec::new(),
        has_lockfile: true,
        host_modules: Vec::new(),
        module_permissions: Vec::new(),
        path_deps: Vec::new(),
        library_roots: Vec::new(),
    };
    let sdk = NvSdkRoot(dir.clone());

    let disabled = build_verify_specs(&app, Some(&sdk), &DevWebTopology::Disabled);
    assert_eq!(disabled.len(), 1);
    assert_eq!(disabled[0].args[0], "check");
    assert!(
        !disabled[0]
            .args
            .iter()
            .any(|a| a == "wasm32-unknown-unknown")
    );

    let standalone = build_verify_specs(
        &app,
        Some(&sdk),
        &DevWebTopology::StandaloneApp {
            out_dir: dir.join("target/web"),
            pwa_dir: dir.join("target/web/pwa"),
            web_index: "index.html".into(),
        },
    );
    assert_eq!(standalone.len(), 2);
    assert_eq!(standalone[1].args[0], "check");
    assert!(
        standalone[1]
            .args
            .windows(2)
            .any(|w| w == ["--target", "wasm32-unknown-unknown"]),
        "{:?}",
        standalone[1].args
    );
    assert!(
        standalone[1]
            .args
            .iter()
            .any(|a| a == "--no-default-features"),
        "{:?}",
        standalone[1].args
    );

    let shell = build_verify_specs(
        &app,
        Some(&sdk),
        &DevWebTopology::WorkspaceWebShell {
            web_shell_dir: dir.join("hosts/web-shell"),
            web_out_dir: dir.join("hosts/web-shell/pkg/dev"),
            extra_features: vec!["app-issues".into(), "origins".into()],
            app_assets_dir: dir.join("app/assets"),
        },
    );
    assert_eq!(shell.len(), 2);
    assert_eq!(shell[1].args[0], "check");
    assert!(
        shell[1]
            .args
            .windows(2)
            .any(|w| w == ["-p", "nativeview-web-shell"]),
        "{:?}",
        shell[1].args
    );
    assert!(
        shell[1]
            .args
            .windows(2)
            .any(|w| w == ["--target", "wasm32-unknown-unknown"]),
        "{:?}",
        shell[1].args
    );
    assert!(
        shell[1]
            .args
            .windows(2)
            .any(|w| w == ["--features", "app-issues,origins"]),
        "{:?}",
        shell[1].args
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// CRITICAL #4b: Cancelling or dropping `BgVerifier` while an interruptible subprocess is running
/// kills and reaps the child immediately without hanging shutdown.
#[test]
fn interruptible_verify_command_terminates_promptly_on_cancel_and_drop() {
    let (started_tx, started_rx) = bounded::<()>(2);
    let was_cancelled = Arc::new(AtomicBool::new(false));
    let was_cancelled_cb = Arc::clone(&was_cancelled);

    let mut verifier = BgVerifier::with_interruptible_fn(Duration::from_millis(5), move |ctx| {
        let _ = started_tx.try_send(());
        let mut cmd = ProcessCommand::new("sleep");
        cmd.arg("60");
        let res = run_interruptible_command(&mut cmd, "sleep 60", &ctx.cancel);
        if res == VerifyRunResult::Cancelled {
            was_cancelled_cb.store(true, Ordering::Release);
        }
        res
    });

    verifier.enqueue_steps([(StepId(1), "test".into())], 1);
    started_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("child #1 spawned");
    std::thread::sleep(Duration::from_millis(40));
    let t_cancel = Instant::now();
    verifier.cancel();

    verifier.enqueue_steps([(StepId(2), "test".into())], 2);
    started_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("child #2 spawned");
    std::thread::sleep(Duration::from_millis(40));
    let t_drop = Instant::now();
    drop(verifier);

    assert!(
        t_drop.elapsed() < Duration::from_secs(2),
        "dropping BgVerifier with active child must not hang ({:?})",
        t_drop.elapsed()
    );
    assert!(
        t_cancel.elapsed() < Duration::from_secs(3),
        "cancel + drop took too long"
    );
    assert!(
        was_cancelled.load(Ordering::Acquire),
        "interruptible command must report Cancelled"
    );
}

/// MEDIUM #6.1: Undoing and then Redoing a broken structural edit within the debounce window
/// re-enqueues background verification and automatically rolls back the redone edit.
#[test]
fn undo_then_redo_of_structural_edit_re_verifies_and_rolls_back() {
    let mut h = WatchHarness::new("med61-undo-redo", false);
    let verifier = BgVerifier::with_fn(Duration::from_millis(80), |_ctx| {
        Err("E0425: redone broken structural edit".to_owned())
    });

    let state = h.state.prepare();
    let handle = std::thread::spawn(move || {
        run_watch_loop_with_verifier(
            state,
            |_, _, _, _, _| BuildOutcome::ok(true, None),
            || {},
            || None,
            verifier,
        );
    });
    wait_watch_ready(&h.triggers);

    let ins = h.coord.sources().serve(
        SourceRequest::edit(SourceEdit {
            place: place_of_alpha(),
            change: SourceChange::Insert {
                placement: SourcePlacement::After,
                tag: "Text".into(),
                props: vec![],
                text: Some("RedoMe".into()),
            },
            component: None,
        }),
        &h.triggers,
    );
    assert!(matches!(ins, DevToolsResponse::Source(ref a) if a.needs_build.is_none()));
    let undo = h.coord.sources().serve(SourceRequest::Undo, &h.triggers);
    assert!(matches!(undo, DevToolsResponse::Source(ref a) if a.can_redo));
    let redo = h.coord.sources().serve(SourceRequest::Redo, &h.triggers);
    assert!(matches!(redo, DevToolsResponse::Source(ref a) if a.can_undo));
    assert!(
        std::fs::read_to_string(h.src.join("app.rs"))
            .unwrap()
            .contains("RedoMe")
    );

    let msgs = collect_messages_until(
        &mut h.sock,
        Duration::from_secs(3),
        |m| matches!(m, HotPatchMsg::DevStatus { message, .. } if message.contains("Rolled back") && message.contains("redone broken")),
    );
    assert!(
        msgs.iter().any(|m| matches!(m, HotPatchMsg::DevStatus { message, .. } if message.contains("Rolled back"))),
        "redone structural edit must be verified and rolled back: {msgs:?}"
    );
    assert_eq!(
        std::fs::read_to_string(h.src.join("app.rs")).unwrap(),
        APP_SRC
    );

    let _ = h.triggers.send(WatchTrigger::Shutdown);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&h.dir);
}

/// MEDIUM #6.2: A non-structural Tier-1 edit arriving while a structural edit is pending joins
/// the pending verification batch so a failing check rolls back BOTH steps atomically (never
/// leaving a broken non-structural follow-up edit stranded on disk).
#[test]
fn non_structural_followup_edit_joins_pending_batch_for_atomic_rollback() {
    let mut h = WatchHarness::new("med62-followup-blame", false);
    let verifier = BgVerifier::with_fn(Duration::from_millis(80), |_ctx| {
        Err("E0425: follow-up broke build".to_owned())
    });

    let state = h.state.prepare();
    let handle = std::thread::spawn(move || {
        run_watch_loop_with_verifier(
            state,
            |_, _, _, _, _| BuildOutcome::ok(true, None),
            || {},
            || None,
            verifier,
        );
    });
    wait_watch_ready(&h.triggers);

    let r1 = h.coord.sources().serve(
        SourceRequest::edit(SourceEdit {
            place: place_of_alpha(),
            change: SourceChange::Insert {
                placement: SourcePlacement::After,
                tag: "Text".into(),
                props: vec![],
                text: Some("GoodSibling".into()),
            },
            component: None,
        }),
        &h.triggers,
    );
    assert!(matches!(r1, DevToolsResponse::Source(ref a) if a.needs_build.is_none()));

    let r2 = h.coord.sources().serve(
        SourceRequest::edit(SourceEdit {
            place: place_of_needle("\"p-4\""),
            change: SourceChange::Classes {
                remove: vec!["p-4".into()],
                add: vec!["p-8".into()],
            },
            component: None,
        }),
        &h.triggers,
    );
    assert!(matches!(r2, DevToolsResponse::Source(ref a) if a.needs_build.is_none()));

    let msgs = collect_messages_until(
        &mut h.sock,
        Duration::from_secs(3),
        |m| matches!(m, HotPatchMsg::DevStatus { message, .. } if message.contains("Rolled back") && message.contains("follow-up")),
    );
    assert!(
        msgs.iter().any(|m| matches!(m, HotPatchMsg::DevStatus { message, .. } if message.contains("Rolled back"))),
        "expected atomic rollback of both structural + follow-up steps: {msgs:?}"
    );
    assert_eq!(
        std::fs::read_to_string(h.src.join("app.rs")).unwrap(),
        APP_SRC
    );
    assert!(!h.coord.sources().lock().answer(&[], None).can_undo);

    let _ = h.triggers.send(WatchTrigger::Shutdown);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&h.dir);
}

/// Sign-off CRITICAL #1: After a failed Tier-2 `ExtractComponent` rolls back cleanly (leaving
/// `last_build_outcome` failed), a later valid `Insert` applied by OS FSEvents BEFORE
/// `Show::Saved` arrives enters `handle_already_seen_saved` and MUST pass via `BgVerifier`
/// without false rollback.
#[test]
fn stale_tier2_failure_does_not_falsely_roll_back_later_fsevents_tier1_edit() {
    let mut h = WatchHarness::new("signoff-crit1-stale-t2", false);
    let (bg_ok_tx, bg_ok_rx) = bounded::<()>(1);
    let verifier = BgVerifier::with_fn(Duration::from_millis(20), move |_ctx| {
        let _ = bg_ok_tx.try_send(());
        Ok(())
    });

    let state = h.state.prepare();
    let handle = std::thread::spawn(move || {
        run_watch_loop_with_verifier(
            state,
            |_, _, _, _, _| BuildOutcome::failed("E0425: extract failed"),
            || {},
            || None,
            verifier,
        );
    });
    wait_watch_ready(&h.triggers);

    // 1. Failing `ExtractComponent` (`Tier2Sync`) rolls back cleanly, leaving `last_build_outcome`
    //    failed while clearing `last_tier2_fingerprint`.
    let extract_resp = h.coord.sources().serve(
        SourceRequest::edit(SourceEdit {
            place: place_of_alpha(),
            change: SourceChange::ExtractComponent {
                name: "BadExtract".into(),
            },
            component: None,
        }),
        &h.triggers,
    );
    assert!(
        matches!(extract_resp, DevToolsResponse::Error { code: 422, .. }),
        "expected 422 rollback for ExtractComponent, got {extract_resp:?}"
    );
    assert_eq!(
        std::fs::read_to_string(h.src.join("app.rs")).unwrap(),
        APP_SRC
    );

    // 2. Start a valid `Insert` (`Tier1Bg`) holding its `Show::Saved` trigger back while FSEvents
    //    (`ForceScan`) applies the file at Tier-1 first.
    let (held_tx, held_rx) = unbounded();
    let started = h.coord.sources().start(
        SourceRequest::edit(SourceEdit {
            place: place_of_alpha(),
            change: SourceChange::Insert {
                placement: SourcePlacement::After,
                tag: "Text".into(),
                props: vec![],
                text: Some("ValidAfterExtract".into()),
            },
            component: None,
        }),
        &held_tx,
    );
    let saved_trigger = held_rx.recv().unwrap();

    // Force watch loop to apply the file via Tier-1 before `Show::Saved` arrives.
    h.triggers
        .send(WatchTrigger::ForceScan {
            paths: vec![h.src.join("app.rs")],
            target_scan_epoch: 1,
        })
        .unwrap();
    let _ = collect_messages_until(&mut h.sock, Duration::from_secs(2), |m| {
        matches!(m, HotPatchMsg::SourceEdits { .. })
    });

    // 3. Deliver `Show::Saved` -> enters `handle_already_seen_saved` -> MUST NOT falsely roll back!
    h.triggers.send(saved_trigger).unwrap();
    let resp = started.finish();
    assert!(
        matches!(resp, DevToolsResponse::Source(ref a) if a.needs_build.is_none()),
        "valid Tier-1 Insert must succeed without stale Tier-2 false rollback, got {resp:?}"
    );

    bg_ok_rx
        .recv_timeout(Duration::from_secs(3))
        .expect("BgVerifier must verify the valid Insert");
    let msgs = collect_messages_until(
        &mut h.sock,
        Duration::from_secs(2),
        |m| matches!(m, HotPatchMsg::DevStatus { message, .. } if message.contains("Background check passed")),
    );
    assert!(
        !msgs.iter().any(|m| matches!(
            m,
            HotPatchMsg::DevStatus { message, .. }
                if message
                    .as_bytes()
                    .windows(b"rolled back".len())
                    .any(|w| w.eq_ignore_ascii_case(b"rolled back"))
        )),
        "stale Tier-2 failure must never roll back valid Tier-1 edit: {msgs:?}"
    );
    assert!(
        std::fs::read_to_string(h.src.join("app.rs"))
            .unwrap()
            .contains("ValidAfterExtract")
    );

    let _ = h.triggers.send(WatchTrigger::Shutdown);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&h.dir);
}

/// Sign-off HIGH #2: Cancelling or dropping `BgVerifier` kills the entire subprocess tree
/// (including grandchildren holding stdout/stderr pipe write ends open) in `< 500ms`.
#[cfg(unix)]
#[test]
fn interruptible_verify_command_kills_grandchild_process_tree() {
    let dir = std::env::temp_dir().join(format!("nv-bg-pgid-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pid1 = dir.join("gc1.pid");
    let pid2 = dir.join("gc2.pid");

    let run_idx = Arc::new(AtomicUsize::new(0));
    let run_idx_cb = Arc::clone(&run_idx);
    let pid1_cb = pid1.clone();
    let pid2_cb = pid2.clone();
    let cancelled_count = Arc::new(AtomicUsize::new(0));
    let cancelled_cb = Arc::clone(&cancelled_count);

    let mut verifier = BgVerifier::with_interruptible_fn(Duration::from_millis(5), move |ctx| {
        let n = run_idx_cb.fetch_add(1, Ordering::SeqCst);
        let pidfile = if n == 0 { &pid1_cb } else { &pid2_cb };
        let script = format!("sleep 60 & echo $! > '{}' ; wait", pidfile.display());
        let mut cmd = ProcessCommand::new("sh");
        cmd.args(["-c", &script]);
        let res = run_interruptible_command(&mut cmd, "sh grandchild", &ctx.cancel);
        if res == VerifyRunResult::Cancelled {
            cancelled_cb.fetch_add(1, Ordering::SeqCst);
        }
        res
    });

    let wait_pidfile = |path: &std::path::Path| -> u32 {
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if let Ok(raw) = std::fs::read_to_string(path)
                && let Ok(pid) = raw.trim().parse::<u32>()
            {
                return pid;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("grandchild pidfile {} never appeared", path.display());
    };
    let is_alive = |pid: u32| -> bool {
        ProcessCommand::new("kill")
            .args(["-0", &pid.to_string()])
            .status()
            .is_ok_and(|s| s.success())
    };

    // 1. Cancel while grandchild `sleep 60` holds inherited stdout/stderr pipes open.
    verifier.enqueue_steps([(StepId(1), "tree1".into())], 1);
    let gc1 = wait_pidfile(&pid1);
    assert!(is_alive(gc1));
    let t_cancel = Instant::now();
    verifier.cancel();

    // 2. Schedule second tree (forces worker to have finished cancelling #1 before spawning #2),
    //    then drop `BgVerifier` and verify both prompt join and dead grandchildren.
    verifier.enqueue_steps([(StepId(2), "tree2".into())], 2);
    let gc2 = wait_pidfile(&pid2);
    assert!(
        t_cancel.elapsed() < Duration::from_millis(500),
        "cancel of grandchild tree took too long ({:?})",
        t_cancel.elapsed()
    );
    assert!(!is_alive(gc1), "grandchild #1 (pid {gc1}) must be killed");

    let t_drop = Instant::now();
    drop(verifier);
    assert!(
        t_drop.elapsed() < Duration::from_millis(500),
        "drop of BgVerifier with grandchild tree must return < 500ms ({:?})",
        t_drop.elapsed()
    );
    assert!(!is_alive(gc2), "grandchild #2 (pid {gc2}) must be killed");
    assert_eq!(cancelled_count.load(Ordering::SeqCst), 2);

    let _ = std::fs::remove_dir_all(&dir);
}

/// Sign-off MEDIUM #3: A standalone non-structural edit (`AttachIfPending`) that falls back to a
/// failing Tier-2 build when NO structural batch is pending is NOT auto-rolled back.
#[test]
fn standalone_non_structural_tier2_fallback_is_not_rolled_back() {
    let h = WatchHarness::new("signoff-med3-nonstruct", false);
    let (build_ran_tx, build_ran_rx) = bounded::<()>(1);
    let verifier = BgVerifier::with_fn(Duration::from_secs(60), |_| Ok(()));

    let state = h.state.prepare();
    let handle = std::thread::spawn(move || {
        run_watch_loop_with_verifier(
            state,
            move |_, _, _, _, _| {
                let _ = build_ran_tx.try_send(());
                BuildOutcome::failed("E0425: unknown expr")
            },
            || {},
            || None,
            verifier,
        );
    });
    wait_watch_ready(&h.triggers);

    // Edit `class` on `Node(class: "p-4")` to a non-literal expression `dyn_expr` -> `AttachIfPending`
    // with NO pending structural batch -> Tier-2 build fails, user's edit stays on disk!
    let resp = h.coord.sources().serve(
        SourceRequest::edit(SourceEdit {
            place: place_of_needle("Node("),
            change: SourceChange::Input {
                name: "class".into(),
                value: "dyn_expr".into(),
            },
            component: None,
        }),
        &h.triggers,
    );
    assert!(matches!(resp, DevToolsResponse::Source(ref a) if a.needs_build.is_some()));
    build_ran_rx
        .recv_timeout(Duration::from_secs(3))
        .expect("Tier-2 build ran");
    wait_watch_ready(&h.triggers);
    assert!(
        std::fs::read_to_string(h.src.join("app.rs"))
            .unwrap()
            .contains("dyn_expr"),
        "standalone non-structural edit must NOT be auto-rolled back when no structural batch is pending"
    );

    let _ = h.triggers.send(WatchTrigger::Shutdown);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&h.dir);
}
