//! Settlement evaluation and status/timeout response formatting for [`super::control`].

use std::path::PathBuf;
use std::time::Duration;

use nativeview_engine::devtools::{DevToolsRequest, DevToolsResponse};
use serde::{Deserialize, Serialize};

use super::control::CoordinatorState;
use super::session::CompilerDiagnostic;

pub(crate) const WEB_RELOAD_GRACE: Duration = Duration::from_secs(6);

/// Returns `true` for native in-process hot-reload WebSocket hosts (`"skia"`, `"tui"`, desktop
/// native shells) that apply reloads in-process and send `ReloadAck`, as opposed to `"web"`
/// browser tabs that disconnect/reconnect across `location.reload()`.
#[inline]
pub(crate) fn is_native_ws_host_kind(client_kind: &str) -> bool {
    client_kind != "web"
}

/// Wait mode for `nv dev wait`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, clap::ValueEnum)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WaitForMode {
    /// Wait for host acks when at least one host is connected; otherwise return on build completion.
    #[default]
    Auto,
    /// Return as soon as the daemon finishes patching/building (do not wait for host acks).
    Build,
    /// Require host acknowledgement (fails fast if zero hosts are connected).
    Ack,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
#[expect(clippy::large_enum_variant, reason = "single-shot local IPC control request")]
pub(crate) enum ControlRequest {
    Status,
    Settle {
        paths: Vec<PathBuf>,
        timeout_ms: u64,
        wait_for: WaitForMode,
        require_host: bool,
    },
    Debug {
        host_id: Option<String>,
        request: DevToolsRequest,
        timeout_ms: u64,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct HostSummary {
    pub kind: String,
    pub id: String,
    pub last_acked_generation: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_acked_wire_seq: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bundle_hash: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ControlResponse {
    pub ok: bool,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<String>,
    pub seq: u64,
    pub generation: u64,
    pub tier: String,
    pub build_ms: u64,
    pub ack_ms: u64,
    pub connected_hosts: usize,
    pub acked_hosts: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<HostSummary>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub watched_roots: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diagnostics: Vec<CompilerDiagnostic>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub debug_response: Option<DevToolsResponse>,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn make_error_resp(
    status: &str,
    tier: &str,
    seq: u64,
    generation: u64,
    build_ms: u64,
    hosts: Vec<HostSummary>,
    watched_roots: Vec<String>,
    error: String,
    hint: Option<String>,
) -> ControlResponse {
    ControlResponse {
        ok: false,
        status: status.to_owned(),
        pid: None,
        package: None,
        seq,
        generation,
        tier: tier.to_owned(),
        build_ms,
        ack_ms: 0,
        connected_hosts: hosts.len(),
        acked_hosts: 0,
        hosts,
        watched_roots,
        diagnostics: Vec::new(),
        error: Some(error),
        hint,
        debug_response: None,
    }
}

pub(crate) fn collect_hosts(st: &CoordinatorState) -> Vec<HostSummary> {
    let mut out = Vec::with_capacity(st.ws_hosts.len() + st.pair_hosts.len());
    for (&id, h) in &st.ws_hosts {
        out.push(HostSummary {
            kind: h.client_kind.clone(),
            id: format!("ws-{id}"),
            last_acked_generation: h.last_acked_gen,
            last_acked_wire_seq: None,
            bundle_hash: (!h.bundle_hash.is_empty()).then(|| h.bundle_hash.clone()),
        });
    }
    for (&sid, h) in &st.pair_hosts {
        out.push(HostSummary {
            kind: "pair".to_owned(),
            id: format!("pair-{sid}"),
            last_acked_generation: h.last_acked_gen,
            last_acked_wire_seq: Some(h.last_acked_seq),
            bundle_hash: None,
        });
    }
    out
}

pub(crate) fn build_status_response(st: &CoordinatorState) -> ControlResponse {
    let hosts = collect_hosts(st);
    let watched_roots = st.watched_roots.iter().map(|r| r.display().to_string()).collect();
    if let Some(ref c) = st.last_cycle {
        let acked_ws = st
            .ws_hosts
            .values()
            .filter(|h| h.last_acked_gen >= c.generation && h.last_ack_ok)
            .count();
        let acked_pair = match c.pair_target_wire_seq {
            Some(target) => st
                .pair_hosts
                .values()
                .filter(|p| {
                    p.last_acked_seq >= target
                        && p.last_ack_status == nativeview_wire::FRAME_ACK_STATUS_APPLIED
                })
                .count(),
            None if c.pair_done && c.pair_error.is_none() => st.pair_hosts.len(),
            None => 0,
        };
        let acked_hosts = if st.in_flight || !c.ok { 0 } else { acked_ws + acked_pair };
        ControlResponse {
            ok: c.ok && c.pair_error.is_none(),
            status: if st.in_flight {
                "building"
            } else if c.ok {
                "ready"
            } else {
                "build_error"
            }
            .to_owned(),
            pid: Some(st.pid),
            package: Some(st.package.clone()),
            seq: c.seq,
            generation: c.generation,
            tier: c.tier.clone(),
            build_ms: c.build_ms,
            ack_ms: 0,
            connected_hosts: hosts.len(),
            acked_hosts,
            hosts,
            watched_roots,
            diagnostics: c.diagnostics.clone(),
            error: c.error.clone().or_else(|| c.pair_error.clone()),
            hint: None,
            debug_response: None,
        }
    } else {
        ControlResponse {
            ok: true,
            status: "starting".to_owned(),
            pid: Some(st.pid),
            package: Some(st.package.clone()),
            seq: 0,
            generation: 0,
            tier: "initial".to_owned(),
            build_ms: 0,
            ack_ms: 0,
            connected_hosts: hosts.len(),
            acked_hosts: 0,
            hosts,
            watched_roots,
            diagnostics: Vec::new(),
            error: None,
            hint: None,
            debug_response: None,
        }
    }
}

pub(crate) fn evaluate_settled(
    st: &CoordinatorState,
    wait_for: WaitForMode,
    require_host: bool,
) -> Option<ControlResponse> {
    let cycle = st.last_cycle.as_ref()?;
    let hosts = collect_hosts(st);
    let watched_roots: Vec<String> = st.watched_roots.iter().map(|r| r.display().to_string()).collect();

    if !cycle.ok {
        let mut resp = make_error_resp(
            "build_error",
            &cycle.tier,
            cycle.seq,
            cycle.generation,
            cycle.build_ms,
            hosts,
            watched_roots,
            cycle.error.clone().unwrap_or_else(|| "build failed".to_owned()),
            Some("Fix the compiler/build error above and save again.".to_owned()),
        );
        resp.diagnostics = cycle.diagnostics.clone();
        return Some(resp);
    }

    if cycle.tier == "noop" || wait_for == WaitForMode::Build {
        return Some(ControlResponse {
            ok: true,
            status: if cycle.tier == "noop" { "noop" } else { "built" }.to_owned(),
            pid: None,
            package: None,
            seq: cycle.seq,
            generation: cycle.generation,
            tier: cycle.tier.clone(),
            build_ms: cycle.build_ms,
            ack_ms: 0,
            connected_hosts: hosts.len(),
            acked_hosts: 0,
            hosts,
            watched_roots,
            diagnostics: Vec::new(),
            error: None,
            hint: None,
            debug_response: None,
        });
    }

    if !cycle.pair_done {
        return None;
    }
    if let Some(ref pair_err) = cycle.pair_error {
        return Some(make_error_resp(
            "host_error",
            &cycle.tier,
            cycle.seq,
            cycle.generation,
            cycle.build_ms,
            hosts,
            watched_roots,
            pair_err.clone(),
            None,
        ));
    }
    if let Some((err_gen, ref msg)) = st.host_disconnect_err
        && err_gen == cycle.generation
    {
        return Some(make_error_resp(
            "host_disconnected",
            &cycle.tier,
            cycle.seq,
            cycle.generation,
            cycle.build_ms,
            hosts,
            watched_roots,
            msg.clone(),
            Some("The connected host closed before applying the reload.".to_owned()),
        ));
    }

    if let Some(&(cnt, t0)) = st.pending_web_reloads.get(&cycle.generation)
        && cnt > 0
    {
        if t0.elapsed() < WEB_RELOAD_GRACE {
            return None;
        }
        return Some(make_error_resp(
            "host_disconnected",
            &cycle.tier,
            cycle.seq,
            cycle.generation,
            cycle.build_ms,
            hosts,
            watched_roots,
            format!("web host did not reconnect after reloading generation {}", cycle.generation),
            Some("The browser tab closed or threw during reload; check browser console.".to_owned()),
        ));
    }
    let total_hosts = st.ws_hosts.len() + st.pair_hosts.len();
    if total_hosts == 0 {
        if require_host || wait_for == WaitForMode::Ack {
            return Some(make_error_resp(
                "no_hosts_connected",
                &cycle.tier,
                cycle.seq,
                cycle.generation,
                cycle.build_ms,
                hosts,
                watched_roots,
                "build succeeded, but no host is connected to acknowledge it".to_owned(),
                Some("Connect Skia (`--skia`), TUI (`-t tui`), Web (`http://127.0.0.1:<web_port>`), or iOS Simulator (`cargo nv run -t ios-sim --pair-dev`), or pass `--wait-for build`.".to_owned()),
            ));
        }
        return Some(ControlResponse {
            ok: true,
            status: "built".to_owned(),
            pid: None,
            package: None,
            seq: cycle.seq,
            generation: cycle.generation,
            tier: cycle.tier.clone(),
            build_ms: cycle.build_ms,
            ack_ms: 0,
            connected_hosts: 0,
            acked_hosts: 0,
            hosts,
            watched_roots,
            diagnostics: Vec::new(),
            error: None,
            hint: None,
            debug_response: None,
        });
    }
    let mut acked = 0usize;
    let mut max_ack_ms = 0u64;
    for (&id, h) in &st.ws_hosts {
        if h.last_acked_gen < cycle.generation {
            return None;
        }
        if !h.last_ack_ok {
            return Some(make_error_resp(
                "host_error",
                &cycle.tier,
                cycle.seq,
                cycle.generation,
                cycle.build_ms,
                hosts,
                watched_roots,
                h.last_ack_detail.clone().unwrap_or_else(|| {
                    format!("{} host (ws-{id}) failed to apply generation {}", h.client_kind, cycle.generation)
                }),
                None,
            ));
        }
        acked += 1;
        max_ack_ms = max_ack_ms.max(h.last_ack_ms);
    }

    if let Some(target_seq) = cycle.pair_target_wire_seq {
        for (&sid, p) in &st.pair_hosts {
            if p.last_acked_seq < target_seq {
                return None;
            }
            if p.last_ack_status != nativeview_wire::FRAME_ACK_STATUS_APPLIED {
                return Some(make_error_resp(
                    "host_error",
                    &cycle.tier,
                    cycle.seq,
                    cycle.generation,
                    cycle.build_ms,
                    hosts,
                    watched_roots,
                    format!("paired peer-{sid} reported decode error on wire seq {}", p.last_acked_seq),
                    None,
                ));
            }
            acked += 1;
            max_ack_ms = max_ack_ms.max(p.last_ack_ms);
        }
    } else {
        acked += st.pair_hosts.len();
    }

    Some(ControlResponse {
        ok: true,
        status: "applied".to_owned(),
        pid: None,
        package: None,
        seq: cycle.seq,
        generation: cycle.generation,
        tier: cycle.tier.clone(),
        build_ms: cycle.build_ms,
        ack_ms: max_ack_ms,
        connected_hosts: total_hosts,
        acked_hosts: acked,
        hosts,
        watched_roots,
        diagnostics: Vec::new(),
        error: None,
        hint: None,
        debug_response: None,
    })
}

pub(crate) fn build_timeout_response(st: &CoordinatorState) -> ControlResponse {
    let hosts = collect_hosts(st);
    let watched_roots = st.watched_roots.iter().map(|r| r.display().to_string()).collect();
    let (seq, generation, tier, build_ms) = st.last_cycle.as_ref().map_or(
        (0, 0, "initial".to_owned(), 0),
        |c| (c.seq, c.generation, c.tier.clone(), c.build_ms),
    );
    let hint = if st.in_flight {
        "Build is still running; increase `--timeout-ms` for cold Tier-2 compiles."
    } else if !hosts.is_empty() {
        "Build finished, but a connected host did not acknowledge the frame in time (check host console)."
    } else {
        "Daemon did not settle before timeout."
    };
    make_error_resp(
        "timeout",
        &tier,
        seq,
        generation,
        build_ms,
        hosts,
        watched_roots,
        "timed out waiting for `nv dev` to settle".to_owned(),
        Some(hint.to_owned()),
    )
}

#[cfg(test)]
mod tests {
    use std::net::TcpStream;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use crossbeam_channel::unbounded;
    use nativeview_engine::HotPatchMsg;
    use tungstenite::Message;

    use super::{is_native_ws_host_kind, ControlRequest, ControlResponse, WaitForMode};
    use crate::dev::control::{DevCoordinator, WatchTrigger};
    use crate::dev::session::{now_unix_ms, DevSessionFiles, DevSessionInfo};
    use crate::dev::wait::{send_control_request, DevControlServer};
    use crate::dev::ws::DevWsHub;

    fn send_msg(ws: &mut tungstenite::WebSocket<TcpStream>, msg: &HotPatchMsg) {
        ws.send(Message::Binary(msg.to_bytes().unwrap().into())).unwrap();
    }

    fn poll_status_until(
        sess: &DevSessionInfo,
        timeout: Duration,
        pred: impl Fn(&ControlResponse) -> bool,
    ) -> ControlResponse {
        let deadline = Instant::now() + timeout;
        let mut last = send_control_request(sess, &ControlRequest::Status, Duration::from_secs(2))
            .expect("status request");
        while !pred(&last) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
            last = send_control_request(sess, &ControlRequest::Status, Duration::from_secs(2))
                .expect("status request");
        }
        assert!(pred(&last), "status condition not met before timeout; last={last:?}");
        last
    }

    #[test]
    fn tui_ws_client_kind_settles_acknowledges_errors_and_disconnects_like_native_host() {
        assert!(is_native_ws_host_kind("tui"));
        assert!(is_native_ws_host_kind("skia"));
        assert!(!is_native_ws_host_kind("web"));

        let tmp = std::env::temp_dir().join(format!("nv-dev-tui-{}-{}", std::process::id(), now_unix_ms()));
        let (target_dir, src_dir) = (tmp.join("target"), tmp.join("src"));
        std::fs::create_dir_all(&src_dir).unwrap();
        let watched_file = src_dir.join("lib.rs");
        std::fs::write(&watched_file, "fn main() {}").unwrap();

        let files = Arc::new(DevSessionFiles::create(&target_dir, &tmp, "tui-test-app").unwrap());
        assert!(files.tui_log_path().ends_with("tui-dev.log"));
        assert!(files.tui_screenshot_path().ends_with("tui-screenshot.txt"));

        let (trig_tx, trig_rx) = unbounded::<WatchTrigger>();
        let coord = DevCoordinator::new("tui-test-app".into(), vec![src_dir.clone()], Arc::clone(&files), trig_tx);
        let ctrl = DevControlServer::bind(Arc::clone(&coord)).unwrap();
        let (ws_ev_tx, ws_ev_rx) = unbounded();
        let ws_hub = DevWsHub::bind("127.0.0.1:0", ws_ev_tx).unwrap();

        let coord_ws = Arc::clone(&coord);
        std::thread::spawn(move || while let Ok(ev) = ws_ev_rx.recv() { coord_ws.on_ws_event(ev); });
        let coord_trig = Arc::clone(&coord);
        let scan_count = Arc::new(AtomicUsize::new(0));
        let scan_count_bg = Arc::clone(&scan_count);
        std::thread::spawn(move || {
            while let Ok(trig) = trig_rx.recv() {
                if let WatchTrigger::ForceScan { target_scan_epoch, .. } = trig {
                    coord_trig.mark_scan_completed(target_scan_epoch);
                    scan_count_bg.fetch_add(1, Ordering::SeqCst);
                }
            }
        });

        let sess = DevSessionInfo {
            pid: std::process::id(),
            started_ts_ms: now_unix_ms(),
            repo_root: tmp.clone(),
            package: "tui-test-app".into(),
            watched_roots: vec![src_dir],
            ws_url: format!("ws://{}", ws_hub.local_addr()),
            ws_port: ws_hub.local_addr().port(),
            web_url: None, web_port: None, pair_ws_url: None, pair_udp_addr: None,
            pair_token: None, pair_uri: None, pair_lan_uri: None, pair_cert_hash: None,
            control_addr: ctrl.local_addr().to_string(),
            events_path: files.events_path().to_path_buf(),
        };
        let settle = |path: &std::path::PathBuf| {
            send_control_request(
                &sess,
                &ControlRequest::Settle {
                    paths: vec![path.clone()],
                    timeout_ms: 2_500,
                    wait_for: WaitForMode::Ack,
                    require_host: true,
                },
                Duration::from_secs(3),
            )
            .unwrap()
        };

        let seq1 = coord.begin_cycle(1, "initial", &[], None);
        coord.record_built(seq1, 1, "initial", &[], 5, None, None, 0, false);

        let stream = TcpStream::connect(ws_hub.local_addr()).unwrap();
        let (mut client_ws, _) = tungstenite::client(format!("ws://{}", ws_hub.local_addr()), stream).unwrap();
        let _ = client_ws.read();
        send_msg(&mut client_ws, &HotPatchMsg::ClientHello {
            client_kind: "tui".into(), bundle_hash: String::new(), reloaded_generation: 0,
        });
        let status = poll_status_until(&sess, Duration::from_secs(2), |s| {
            s.connected_hosts == 1 && s.acked_hosts == 1 && s.hosts.first().is_some_and(|h| h.kind == "tui")
        });
        assert_eq!((status.connected_hosts, status.acked_hosts, status.hosts[0].kind.as_str()), (1, 1, "tui"));

        // Tier-1 hot-patch gen 2 settles only once TUI sends ReloadAck.
        let seq2 = coord.begin_cycle(2, "tier1", std::slice::from_ref(&watched_file), None);
        coord.record_built(seq2, 2, "tier1", std::slice::from_ref(&watched_file), 3, None, None, 1, false);
        let scans_before = scan_count.load(Ordering::SeqCst);
        let (sess_c, path_c) = (sess.clone(), watched_file.clone());
        let waiter = std::thread::spawn(move || {
            send_control_request(
                &sess_c,
                &ControlRequest::Settle {
                    paths: vec![path_c], timeout_ms: 3_000, wait_for: WaitForMode::Ack, require_host: true,
                },
                Duration::from_secs(4),
            )
            .unwrap()
        });
        let scan_deadline = Instant::now() + Duration::from_secs(2);
        while scan_count.load(Ordering::SeqCst) == scans_before && Instant::now() < scan_deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(scan_count.load(Ordering::SeqCst) > scans_before && !waiter.is_finished());
        send_msg(&mut client_ws, &HotPatchMsg::ReloadAck {
            generation: 2, ok: true, applied: true, applied_ms: 4, detail: String::new(),
        });
        let acked = waiter.join().unwrap();
        assert!(acked.ok && acked.status == "applied" && acked.acked_hosts == 1 && acked.hosts[0].kind == "tui");

        // Failed ReloadAck reports `host_error`.
        let seq3 = coord.begin_cycle(3, "tier2", std::slice::from_ref(&watched_file), None);
        coord.record_built(seq3, 3, "tier2", std::slice::from_ref(&watched_file), 15, None, None, 1, false);
        send_msg(&mut client_ws, &HotPatchMsg::ReloadAck {
            generation: 3, ok: false, applied: false, applied_ms: 2, detail: "dlopen symbol mismatch".into(),
        });
        let _ = poll_status_until(&sess, Duration::from_secs(2), |s| {
            s.hosts.first().is_some_and(|h| h.last_acked_generation == 3)
        });
        let err_resp = settle(&watched_file);
        assert!(!err_resp.ok && err_resp.status == "host_error");
        assert!(err_resp.error.unwrap_or_default().contains("dlopen symbol mismatch"));

        // Mid-wait disconnect of a TUI host fails fast with `host_disconnected`.
        let seq4 = coord.begin_cycle(4, "tier2", std::slice::from_ref(&watched_file), None);
        coord.record_built(seq4, 4, "tier2", std::slice::from_ref(&watched_file), 20, None, None, 1, false);
        drop(client_ws);
        let _ = poll_status_until(&sess, Duration::from_secs(2), |s| s.connected_hosts == 0);
        let dc_resp = settle(&watched_file);
        assert!(!dc_resp.ok && dc_resp.status == "host_disconnected");
        assert!(dc_resp.error.unwrap_or_default().contains("tui host"));

        drop(ctrl);
        drop(ws_hub);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
