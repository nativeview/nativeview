//! End-to-end contract & race-matrix tests for the agentic `nv dev` loop:
//! - structured Cargo JSON compiler diagnostics + stderr fallback
//! - transitive workspace path-dep watch roots
//! - `Live::disk_changed_paths`
//! - worktree-scoped `session.json` / `events.jsonl` + concurrent `:0` isolation
//! - `DevWsHub` + `DevCoordinator` + `DevControlServer` + `nv dev wait` race matrix

use std::fs;
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossbeam_channel::unbounded;
use nativeview_engine::HotPatchMsg;
use nativeview_wire::{FRAME_ACK_STATUS_APPLIED, FRAME_ACK_STATUS_DECODE_ERROR};
use tungstenite::Message;

use super::super::control::{ControlRequest, DevCoordinator, WaitForMode, WatchTrigger};
use super::super::diag::{parse_compiler_diagnostics_from_json, summarize_stderr_error};
use super::super::live::Live;
use super::super::session::{DevSessionFiles, DevSessionInfo, discover_live_session, now_unix_ms};
use super::super::wait::{DevControlServer, run_dev_status, run_dev_wait, send_control_request};
use super::super::ws::{DevWsHub, WsHubEvent};
use crate::cargo_env::{app_context::collect_transitive_path_deps, parse_cargo_metadata};
use crate::pair::PairDaemonEvent;

fn make_temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nv-dev-agent-test-{label}-{}-{}",
        std::process::id(),
        now_unix_ms()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn parses_structured_cargo_json_diagnostics_and_skips_aborting_note() {
    let sample = concat!(
        r#"{"reason":"compiler-message","message":{"level":"error","code":{"code":"E0425"},"message":"cannot find value `foo` in this scope","spans":[{"file_name":"examples/studio/src/app.rs","line_start":42,"column_start":9,"is_primary":true}],"rendered":"error[E0425]: cannot find value `foo`\n"}}"#,
        "\n",
        r#"{"reason":"compiler-message","message":{"level":"error","message":"aborting due to 1 previous error","spans":[]}}"#,
        "\n",
        r#"{"reason":"build-finished","success":false}"#,
        "\n"
    );
    let diags = parse_compiler_diagnostics_from_json(sample.as_bytes());
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].file, "examples/studio/src/app.rs");
    assert_eq!(diags[0].line, 42);
    assert_eq!(diags[0].column, 9);
    assert_eq!(diags[0].code.as_deref(), Some("E0425"));
    assert_eq!(diags[0].level, "error");
    assert!(diags[0].message.contains("cannot find value `foo`"));
}

#[test]
fn workspace_dep_watch_roots_walks_transitive_path_dependencies() {
    let tmp = make_temp_dir("watch-roots");
    let app_src = tmp.join("app/src");
    let ui_src = tmp.join("ui/src");
    let core_src = tmp.join("core/src");
    let unrelated_src = tmp.join("unrelated/src");
    for d in [&app_src, &ui_src, &core_src, &unrelated_src] {
        fs::create_dir_all(d).unwrap();
    }
    let meta = serde_json::json!({
        "target_directory": tmp.join("target"),
        "workspace_root": tmp,
        "packages": [
            {
                "name": "my-app",
                "manifest_path": tmp.join("app/Cargo.toml"),
                "dependencies": [
                    { "name": "my-ui", "path": tmp.join("ui") },
                    { "name": "unrelated", "path": tmp.join("unrelated"), "kind": "dev" }
                ]
            },
            {
                "name": "my-ui",
                "manifest_path": tmp.join("ui/Cargo.toml"),
                "dependencies": [{ "name": "my-core", "path": tmp.join("core") }]
            },
            {
                "name": "my-core",
                "manifest_path": tmp.join("core/Cargo.toml"),
                "dependencies": []
            },
            {
                "name": "unrelated",
                "manifest_path": tmp.join("unrelated/Cargo.toml"),
                "dependencies": []
            }
        ]
    });
    let parsed = parse_cargo_metadata(&serde_json::to_vec(&meta).unwrap()).unwrap();
    let deps = collect_transitive_path_deps(&parsed, &tmp.join("app"));
    let expected: Vec<PathBuf> = [tmp.join("ui"), tmp.join("core")]
        .iter()
        .map(|p| fs::canonicalize(p).unwrap())
        .collect();
    assert_eq!(deps, expected);
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn watch_cache_disk_changed_paths_detects_edits_and_new_files() {
    let tmp = make_temp_dir("disk-scan");
    let src = tmp.join("src");
    fs::create_dir_all(&src).unwrap();
    let f1 = src.join("a.rs");
    let f2 = src.join("b.rs");
    fs::write(&f1, "fn a() {}\n").unwrap();
    fs::write(&f2, "fn b() {}\n").unwrap();

    let cache = Live::built_from(&src);
    assert!(
        cache
            .disk_changed_paths(std::slice::from_ref(&src), &[], &[], &[])
            .is_empty()
    );

    fs::write(&f1, "fn a() { let _ = 1; }\n").unwrap();
    let f3 = src.join("c.rs");
    fs::write(&f3, "fn c() {}\n").unwrap();

    let changed = cache.disk_changed_paths(std::slice::from_ref(&src), &[], &[], &[]);
    assert_eq!(changed.len(), 2);
    let filtered = cache.disk_changed_paths(
        std::slice::from_ref(&src),
        &[],
        &[],
        std::slice::from_ref(&f2),
    );
    assert!(filtered.is_empty());
    let filtered_hit = cache.disk_changed_paths(
        std::slice::from_ref(&src),
        &[],
        &[],
        std::slice::from_ref(&f1),
    );
    assert_eq!(filtered_hit.len(), 1);
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn settle_race_matrix_covers_outside_roots_noop_errors_ws_web_reload_pair_and_dual_worktrees() {
    let tmp = make_temp_dir("race-matrix");
    let target_dir = tmp.join("target");
    let repo_a = tmp.join("wt-a");
    let repo_b = tmp.join("wt-b");
    let src_a = repo_a.join("src");
    let src_b = repo_b.join("src");
    fs::create_dir_all(&src_a).unwrap();
    fs::create_dir_all(&src_b).unwrap();
    let watched_file = src_a.join("ui.rs");
    let outside_file = repo_a.join("host_main.mm");
    fs::write(&watched_file, "fn ui() {}\n").unwrap();
    fs::write(&outside_file, "// host\n").unwrap();

    let files_a = Arc::new(DevSessionFiles::create(&target_dir, &repo_a, "app-a").unwrap());
    let (trig_tx_a, trig_rx_a) = unbounded::<WatchTrigger>();
    let coord_a = DevCoordinator::new(
        "app-a".to_owned(),
        vec![src_a.clone()],
        Arc::clone(&files_a),
        trig_tx_a,
    );
    let ctrl_a = DevControlServer::bind(Arc::clone(&coord_a)).unwrap();

    let (ws_tx_a, ws_rx_a) = unbounded::<WsHubEvent>();
    let ws_hub_a = DevWsHub::bind("127.0.0.1:0", ws_tx_a).unwrap();
    let coord_ws = Arc::clone(&coord_a);
    let _ws_pump = std::thread::spawn(move || {
        while let Ok(ev) = ws_rx_a.recv() {
            coord_ws.on_ws_event(ev);
        }
    });

    // Background responder for ForceScan triggers.
    let coord_scan = Arc::clone(&coord_a);
    let _scan_pump = std::thread::spawn(move || {
        while let Ok(WatchTrigger::ForceScan {
            target_scan_epoch, ..
        }) = trig_rx_a.recv()
        {
            coord_scan.mark_scan_completed(target_scan_epoch);
        }
    });

    let sess_a = DevSessionInfo {
        pid: std::process::id(),
        started_ts_ms: now_unix_ms(),
        repo_root: repo_a.clone(),
        package: "app-a".to_owned(),
        watched_roots: vec![src_a.clone()],
        ws_url: format!("ws://127.0.0.1:{}", ws_hub_a.local_addr().port()),
        ws_port: ws_hub_a.local_addr().port(),
        web_url: None,
        web_port: None,
        pair_ws_url: None,
        pair_udp_addr: None,
        pair_token: None,
        pair_uri: None,
        pair_lan_uri: None,
        pair_cert_hash: None,
        control_addr: ctrl_a.local_addr().to_string(),
        events_path: files_a.events_path().to_path_buf(),
    };
    files_a.write_session_info(&sess_a).unwrap();

    // Dual concurrent worktree with `:0` ephemeral ports — zero collision.
    let files_b = Arc::new(DevSessionFiles::create(&target_dir, &repo_b, "app-a").unwrap());
    let (trig_tx_b, _trig_rx_b) = unbounded::<WatchTrigger>();
    let coord_b = DevCoordinator::new(
        "app-a".to_owned(),
        vec![src_b.clone()],
        Arc::clone(&files_b),
        trig_tx_b,
    );
    let ctrl_b = DevControlServer::bind(Arc::clone(&coord_b)).unwrap();
    assert_ne!(ctrl_a.local_addr(), ctrl_b.local_addr());
    let mut sess_b = sess_a.clone();
    sess_b.repo_root = repo_b.clone();
    sess_b.control_addr = ctrl_b.local_addr().to_string();
    files_b.write_session_info(&sess_b).unwrap();

    let found_a = discover_live_session(&target_dir, &repo_a, None).unwrap();
    let found_b = discover_live_session(&target_dir, &repo_b, None).unwrap();
    assert_eq!(found_a.control_addr, ctrl_a.local_addr().to_string());
    assert_eq!(found_b.control_addr, ctrl_b.local_addr().to_string());

    // 1. Out-of-watch path fails fast (< 200 ms) with outside_watch_roots.
    let t0 = Instant::now();
    let resp = send_control_request(
        &sess_a,
        &ControlRequest::Settle {
            paths: vec![outside_file.clone()],
            timeout_ms: 5_000,
            wait_for: WaitForMode::Auto,
            require_host: false,
        },
        Duration::from_secs(2),
    )
    .unwrap();
    assert!(!resp.ok);
    assert_eq!(resp.status, "outside_watch_roots");
    assert!(t0.elapsed() < Duration::from_millis(500));

    // 2. Zero hosts: Auto -> built, require_host -> no_hosts_connected.
    let seq1 = coord_a.begin_cycle(1, "initial", &[], None);
    coord_a.record_built(seq1, 1, "initial", &[], 120, None, None, 0, false);
    let auto_resp = send_control_request(
        &sess_a,
        &ControlRequest::Settle {
            paths: vec![watched_file.clone()],
            timeout_ms: 2_000,
            wait_for: WaitForMode::Auto,
            require_host: false,
        },
        Duration::from_secs(2),
    )
    .unwrap();
    assert!(auto_resp.ok);
    assert_eq!(auto_resp.status, "built");
    assert_eq!(auto_resp.connected_hosts, 0);

    let req_host_resp = send_control_request(
        &sess_a,
        &ControlRequest::Settle {
            paths: vec![watched_file.clone()],
            timeout_ms: 2_000,
            wait_for: WaitForMode::Auto,
            require_host: true,
        },
        Duration::from_secs(2),
    )
    .unwrap();
    assert!(!req_host_resp.ok);
    assert_eq!(req_host_resp.status, "no_hosts_connected");

    // 3. No-op edit settles immediately with status == "noop".
    coord_a.record_noop(1, std::slice::from_ref(&watched_file));
    let noop_resp = send_control_request(
        &sess_a,
        &ControlRequest::Settle {
            paths: vec![watched_file.clone()],
            timeout_ms: 2_000,
            wait_for: WaitForMode::Auto,
            require_host: false,
        },
        Duration::from_secs(2),
    )
    .unwrap();
    assert!(noop_resp.ok);
    assert_eq!(noop_resp.status, "noop");

    // 4. Build error returns structured diagnostics immediately.
    let seq_err = coord_a.begin_cycle(
        2,
        "tier2",
        std::slice::from_ref(&watched_file),
        Some("syntax"),
    );
    coord_a.record_error(
        seq_err,
        2,
        "tier2",
        std::slice::from_ref(&watched_file),
        85,
        "ui.rs:10:5: mismatched types".into(),
        vec![super::super::session::CompilerDiagnostic {
            file: "ui.rs".into(),
            line: 10,
            column: 5,
            level: "error".into(),
            code: Some("E0308".into()),
            message: "mismatched types".into(),
            rendered: None,
        }],
    );
    let err_resp = send_control_request(
        &sess_a,
        &ControlRequest::Settle {
            paths: vec![watched_file.clone()],
            timeout_ms: 2_000,
            wait_for: WaitForMode::Auto,
            require_host: false,
        },
        Duration::from_secs(2),
    )
    .unwrap();
    assert!(!err_resp.ok);
    assert_eq!(err_resp.status, "build_error");
    assert_eq!(err_resp.diagnostics.len(), 1);
    assert_eq!(err_resp.diagnostics[0].line, 10);

    // 5. Mock WS Skia host: Tier-1 patch waits until ReloadAck arrives (even when applied == false).
    let ws_stream = TcpStream::connect(ws_hub_a.local_addr()).unwrap();
    let (mut client_ws, _) =
        tungstenite::client(format!("ws://{}", ws_hub_a.local_addr()), ws_stream).unwrap();
    let _ = client_ws.read(); // initial DevStatus banner
    client_ws
        .send(Message::Binary(
            HotPatchMsg::ClientHello {
                client_kind: "skia".into(),
                bundle_hash: String::new(),
                reloaded_generation: 0,
            }
            .to_bytes()
            .unwrap()
            .into(),
        ))
        .unwrap();
    std::thread::sleep(Duration::from_millis(30));

    let seq_t1 = coord_a.begin_cycle(3, "tier1", std::slice::from_ref(&watched_file), None);
    coord_a.record_built(
        seq_t1,
        3,
        "tier1",
        std::slice::from_ref(&watched_file),
        2,
        None,
        None,
        1,
        false,
    );
    let sess_clone = sess_a.clone();
    let path_clone = watched_file.clone();
    let waiter = std::thread::spawn(move || {
        send_control_request(
            &sess_clone,
            &ControlRequest::Settle {
                paths: vec![path_clone],
                timeout_ms: 3_000,
                wait_for: WaitForMode::Ack,
                require_host: true,
            },
            Duration::from_secs(4),
        )
        .unwrap()
    });
    std::thread::sleep(Duration::from_millis(40));
    client_ws
        .send(Message::Binary(
            HotPatchMsg::ReloadAck {
                generation: 3,
                ok: true,
                applied: false,
                applied_ms: 5,
                detail: String::new(),
            }
            .to_bytes()
            .unwrap()
            .into(),
        ))
        .unwrap();
    let ack_resp = waiter.join().unwrap();
    assert!(ack_resp.ok);
    assert_eq!(ack_resp.status, "applied");
    assert_eq!(ack_resp.generation, 3);
    assert_eq!(ack_resp.acked_hosts, 1);

    // 6. Mid-wait Skia disconnect fails fast with host_disconnected.
    let seq_dc = coord_a.begin_cycle(4, "tier2", std::slice::from_ref(&watched_file), None);
    coord_a.record_built(
        seq_dc,
        4,
        "tier2",
        std::slice::from_ref(&watched_file),
        100,
        None,
        None,
        1,
        false,
    );
    drop(client_ws);
    std::thread::sleep(Duration::from_millis(40));
    let dc_resp = send_control_request(
        &sess_a,
        &ControlRequest::Settle {
            paths: vec![watched_file.clone()],
            timeout_ms: 2_000,
            wait_for: WaitForMode::Ack,
            require_host: true,
        },
        Duration::from_secs(3),
    )
    .unwrap();
    assert!(!dc_resp.ok);
    assert_eq!(dc_resp.status, "host_disconnected");

    // 7. Web Tier-2 location.reload() grace window: disconnect + fresh ClientHello{bundle_hash} acks!
    let ws_web1_stream = TcpStream::connect(ws_hub_a.local_addr()).unwrap();
    let (mut ws_web1, _) =
        tungstenite::client(format!("ws://{}", ws_hub_a.local_addr()), ws_web1_stream).unwrap();
    let _ = ws_web1.read();
    ws_web1
        .send(Message::Binary(
            HotPatchMsg::ClientHello {
                client_kind: "web".into(),
                bundle_hash: "oldhash000000000".into(),
                reloaded_generation: 0,
            }
            .to_bytes()
            .unwrap()
            .into(),
        ))
        .unwrap();
    std::thread::sleep(Duration::from_millis(30));

    let seq_web = coord_a.begin_cycle(5, "tier2", std::slice::from_ref(&watched_file), None);
    coord_a.record_built(
        seq_web,
        5,
        "tier2",
        std::slice::from_ref(&watched_file),
        210,
        None,
        Some("newhash123456789".into()),
        1,
        false,
    );
    let sess_web = sess_a.clone();
    let path_web = watched_file.clone();
    let web_waiter = std::thread::spawn(move || {
        send_control_request(
            &sess_web,
            &ControlRequest::Settle {
                paths: vec![path_web],
                timeout_ms: 3_000,
                wait_for: WaitForMode::Ack,
                require_host: true,
            },
            Duration::from_secs(4),
        )
        .unwrap()
    });
    // Old tab drops for `location.reload()`...
    drop(ws_web1);
    std::thread::sleep(Duration::from_millis(60));
    // ...and reloaded tab connects with the new bundle hash!
    let ws_web2_stream = TcpStream::connect(ws_hub_a.local_addr()).unwrap();
    let (mut ws_web2, _) =
        tungstenite::client(format!("ws://{}", ws_hub_a.local_addr()), ws_web2_stream).unwrap();
    let _ = ws_web2.read();
    ws_web2
        .send(Message::Binary(
            HotPatchMsg::ClientHello {
                client_kind: "web".into(),
                bundle_hash: "newhash123456789".into(),
                reloaded_generation: 0,
            }
            .to_bytes()
            .unwrap()
            .into(),
        ))
        .unwrap();
    let web_resp = web_waiter.join().unwrap();
    assert!(
        web_resp.ok,
        "web Tier-2 reload must settle via bundle_hash ClientHello: {web_resp:?}"
    );
    assert_eq!(web_resp.status, "applied");
    assert_eq!(web_resp.generation, 5);
    drop(ws_web2);
    std::thread::sleep(Duration::from_millis(30));

    // 8. Paired host: resync jump (`acked_seq = 9 >= target = 7`) settles cleanly; decode error fails fast.
    coord_a.on_pair_event(PairDaemonEvent::PeerConnected { session_id: 77 });
    let seq_pair = coord_a.begin_cycle(6, "tier2", std::slice::from_ref(&watched_file), None);
    coord_a.record_built(
        seq_pair,
        6,
        "tier2",
        std::slice::from_ref(&watched_file),
        150,
        None,
        None,
        0,
        true,
    );
    coord_a.on_pair_event(PairDaemonEvent::ReloadApplied {
        generation: 6,
        wire_seq: Some(7),
    });
    coord_a.on_pair_event(PairDaemonEvent::PeerFrameAck {
        session_id: 77,
        acked_seq: 9,
        status: FRAME_ACK_STATUS_APPLIED,
    });
    let pair_resp = send_control_request(
        &sess_a,
        &ControlRequest::Settle {
            paths: vec![watched_file.clone()],
            timeout_ms: 2_000,
            wait_for: WaitForMode::Ack,
            require_host: true,
        },
        Duration::from_secs(2),
    )
    .unwrap();
    assert!(pair_resp.ok);
    assert_eq!(pair_resp.status, "applied");

    coord_a.on_pair_event(PairDaemonEvent::PeerFrameAck {
        session_id: 77,
        acked_seq: 10,
        status: FRAME_ACK_STATUS_DECODE_ERROR,
    });
    let pair_err_resp = send_control_request(
        &sess_a,
        &ControlRequest::Settle {
            paths: vec![watched_file.clone()],
            timeout_ms: 2_000,
            wait_for: WaitForMode::Ack,
            require_host: true,
        },
        Duration::from_secs(2),
    )
    .unwrap();
    assert!(!pair_err_resp.ok);
    assert_eq!(pair_err_resp.status, "host_error");

    // 9. Post-ack paired disconnect does NOT poison host_disconnect_err; WaitForMode::Build & ReloadFailed work.
    let seq_ok = coord_a.begin_cycle(7, "tier2", std::slice::from_ref(&watched_file), None);
    coord_a.record_built(
        seq_ok,
        7,
        "tier2",
        std::slice::from_ref(&watched_file),
        50,
        None,
        None,
        0,
        true,
    );
    coord_a.on_pair_event(PairDaemonEvent::ReloadApplied {
        generation: 7,
        wire_seq: Some(12),
    });
    coord_a.on_pair_event(PairDaemonEvent::PeerFrameAck {
        session_id: 77,
        acked_seq: 12,
        status: FRAME_ACK_STATUS_APPLIED,
    });
    coord_a.on_pair_event(PairDaemonEvent::PeerDisconnected { session_id: 77 });
    let after_ack_dc = send_control_request(
        &sess_a,
        &ControlRequest::Settle {
            paths: vec![watched_file.clone()],
            timeout_ms: 2_000,
            wait_for: WaitForMode::Auto,
            require_host: false,
        },
        Duration::from_secs(2),
    )
    .unwrap();
    assert!(
        after_ack_dc.ok,
        "post-ack peer disconnect must not poison settle: {after_ack_dc:?}"
    );

    // WaitForMode::Build returns immediately even when ReloadApplied has not arrived yet.
    let seq_build_only = coord_a.begin_cycle(8, "tier2", std::slice::from_ref(&watched_file), None);
    coord_a.record_built(
        seq_build_only,
        8,
        "tier2",
        std::slice::from_ref(&watched_file),
        40,
        None,
        None,
        0,
        true,
    );
    let build_only = send_control_request(
        &sess_a,
        &ControlRequest::Settle {
            paths: vec![watched_file.clone()],
            timeout_ms: 2_000,
            wait_for: WaitForMode::Build,
            require_host: false,
        },
        Duration::from_secs(2),
    )
    .unwrap();
    assert!(build_only.ok && build_only.status == "built");

    // ReloadFailed fails fast with host_error.
    coord_a.on_pair_event(PairDaemonEvent::ReloadFailed {
        generation: 8,
        error: "dlopen symbol missing".into(),
    });
    let reload_fail = send_control_request(
        &sess_a,
        &ControlRequest::Settle {
            paths: vec![watched_file.clone()],
            timeout_ms: 2_000,
            wait_for: WaitForMode::Auto,
            require_host: false,
        },
        Duration::from_secs(2),
    )
    .unwrap();
    assert!(!reload_fail.ok && reload_fail.status == "host_error");

    // 10. run_dev_status / run_dev_wait CLI exit codes (0/1/2).
    assert_eq!(run_dev_status(&target_dir, &repo_a, Some("app-a"), true), 0);
    assert_eq!(
        run_dev_wait(
            &target_dir,
            &repo_a,
            Some("app-a"),
            vec![outside_file],
            1_000,
            WaitForMode::Auto,
            false,
            true
        ),
        2
    );
    assert_eq!(
        run_dev_wait(
            &target_dir,
            &repo_a,
            Some("app-a"),
            vec![watched_file],
            1_000,
            WaitForMode::Auto,
            false,
            true
        ),
        1
    );

    // Verify events.jsonl was written with valid JSON lines.
    let log_text = fs::read_to_string(files_a.events_path()).unwrap();
    let line_count = log_text.lines().count();
    assert!(
        line_count >= 5,
        "expected structured events in events.jsonl, got {line_count}"
    );
    for line in log_text.lines() {
        let val: serde_json::Value = serde_json::from_str(line).expect("valid JSONL line");
        assert!(val.get("event").is_some());
    }

    drop(ws_hub_a);
    drop(ctrl_a);
    drop(ctrl_b);
    drop(coord_a);
    drop(coord_b);
    drop(files_a);
    drop(files_b);
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn pre_build_snapshot_preserves_mid_build_edits_and_failed_build_dedups_disk_scans() {
    let tmp = make_temp_dir("snapshot-dedup");
    let src = tmp.join("src");
    fs::create_dir_all(&src).unwrap();
    let a = src.join("a.rs");
    let b = src.join("b.rs");
    fs::write(&a, "fn a() {}\n").unwrap();
    fs::write(&b, "fn b() {}\n").unwrap();

    // Pre-build snapshot taken BEFORE cargo build.
    let snap = Live::snapshot(std::slice::from_ref(&src), &[], &[], &[]);
    // Mid-build edit to `b.rs` while Cargo is linking old `b.rs`.
    fs::write(&b, "fn b() { let _ = 42; }\n").unwrap();

    let mut cache = Live::default();
    cache.adopt_snapshot(snap);
    // `b.rs` MUST still be reported as changed so it isn't swallowed as NoOp!
    let changed = cache.disk_changed_paths(std::slice::from_ref(&src), &[], &[], &[]);
    assert_eq!(changed.len(), 1);
    assert!(changed[0].ends_with("b.rs"));

    // Failed Tier-2 attempt records attempted hashes without clobbering good baseline:
    // repeated ForceScan on unchanged broken `b.rs` returns empty (zero redundant rebuilds).
    cache.record_failed(Live::snapshot(std::slice::from_ref(&src), &[], &[], &[]));
    assert!(
        cache
            .disk_changed_paths(std::slice::from_ref(&src), &[], &[], &[])
            .is_empty()
    );

    // Deleting `a.rs` is detected even via directory filter.
    fs::remove_file(&a).unwrap();
    let del_changed = cache.disk_changed_paths(
        std::slice::from_ref(&src),
        &[],
        &[],
        std::slice::from_ref(&src),
    );
    assert_eq!(del_changed.len(), 1);
    assert!(del_changed[0].ends_with("a.rs"));

    // Stderr fallback prefers actionable `error:` / `Caused by:` lines over trailing caret/notes.
    let stderr = "error: failed to parse manifest at Cargo.toml\nCaused by:\n  invalid table\n  |\n  | ^\nnote: run with RUST_BACKTRACE=1\n";
    assert_eq!(
        summarize_stderr_error(stderr),
        "error: failed to parse manifest at Cargo.toml"
    );

    let _ = fs::remove_dir_all(&tmp);
}
