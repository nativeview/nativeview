//! Integration and unit tests for TUI dev session handoff, token-stacked `DevLogSink`,
//! panic-safe RAII guards, `DevShutdownCoordinator`, headless snapshot rebuild refresh, and
//! stub-script `NV_TUI_SHELL_BIN` execution.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
#[cfg(unix)]
use std::sync::Mutex;
#[cfg(unix)]
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[cfg(unix)]
use crossbeam_channel::bounded;
use crossbeam_channel::unbounded;

#[cfg(unix)]
use super::super::control::DevCoordinator;
use super::super::control::WatchTrigger;
#[cfg(unix)]
use super::super::live::Live;
use super::super::session::{DevSessionFiles, now_unix_ms};
use super::super::shutdown::DevShutdownCoordinator;
#[cfg(unix)]
use super::super::shutdown::SavedCookedStty;
use super::super::tty::{
    DevLogSink, DevShortcut, TuiHandoffMode, TuiShortcutSuspendGuard, format_shortcut_legend,
    parse_dev_shortcut, plan_tui_handoff,
};
use super::super::tui::{TuiSessionConfig, run_tui_interactive_with_bin};
#[cfg(unix)]
use super::super::tui::{prepare_tui_dev_runtime, render_headless_tui_snapshot};
#[cfg(unix)]
use super::super::watch_loop::{BuildOutcome, BuildRemap, WatchLoopState, run_watch_loop};
#[cfg(unix)]
use super::super::ws::DevWsHub;
#[cfg(unix)]
use crate::build::host_cache::HostShell;
#[cfg(unix)]
use crate::cargo_env::NvSdkRoot;
use crate::dev::launch::DevLaunchTarget;

#[cfg(unix)]
static ENV_MUTEX: Mutex<()> = Mutex::new(());

fn make_temp(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nv-dev-tui-test-{label}-{}-{}",
        std::process::id(),
        now_unix_ms()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[cfg(unix)]
fn write_executable_stub(dir: &Path, name: &str, script: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    fs::write(&path, script).expect("write stub script");
    let mut perms = fs::metadata(&path).expect("stat stub").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&path, perms).expect("chmod stub");
    path
}

#[cfg(unix)]
struct EnvVarGuard {
    key: &'static str,
    prev: Option<std::ffi::OsString>,
}

#[cfg(unix)]
impl EnvVarGuard {
    fn set(key: &'static str, val: &Path) -> Self {
        let prev = std::env::var_os(key);
        // SAFETY: serialized under `ENV_MUTEX` in unit tests.
        unsafe { std::env::set_var(key, val) };
        Self { key, prev }
    }
}

#[cfg(unix)]
impl Drop for EnvVarGuard {
    fn drop(&mut self) {
        // SAFETY: serialized under `ENV_MUTEX` in unit tests.
        unsafe {
            match &self.prev {
                Some(v) => std::env::set_var(self.key, v),
                None => std::env::remove_var(self.key),
            }
        }
    }
}

#[test]
fn maps_expo_style_tty_shortcuts() {
    assert_eq!(parse_dev_shortcut(b'c'), Some(DevShortcut::LaunchCompanion));
    assert_eq!(parse_dev_shortcut(b'C'), Some(DevShortcut::LaunchCompanion));
    assert_eq!(
        parse_dev_shortcut(b'p'),
        Some(DevShortcut::Launch(DevLaunchTarget::Ios))
    );
    assert_eq!(
        parse_dev_shortcut(b'I'),
        Some(DevShortcut::Launch(DevLaunchTarget::IosSim))
    );
    assert_eq!(
        parse_dev_shortcut(b'a'),
        Some(DevShortcut::Launch(DevLaunchTarget::Android))
    );
    assert_eq!(
        parse_dev_shortcut(b'd'),
        Some(DevShortcut::Launch(DevLaunchTarget::Desktop))
    );
    assert_eq!(
        parse_dev_shortcut(b's'),
        Some(DevShortcut::Launch(DevLaunchTarget::Skia))
    );
    assert_eq!(
        parse_dev_shortcut(b't'),
        Some(DevShortcut::Launch(DevLaunchTarget::Tui))
    );
    assert_eq!(
        parse_dev_shortcut(b'T'),
        Some(DevShortcut::Launch(DevLaunchTarget::Tui))
    );
    assert_eq!(
        parse_dev_shortcut(b'w'),
        Some(DevShortcut::Launch(DevLaunchTarget::Web))
    );
    assert_eq!(parse_dev_shortcut(b'r'), Some(DevShortcut::ForceRebuild));
    assert_eq!(parse_dev_shortcut(b'q'), Some(DevShortcut::Quit));
    assert_eq!(parse_dev_shortcut(b'?'), Some(DevShortcut::Help));
    assert_eq!(parse_dev_shortcut(b'x'), None);
    assert!(format_shortcut_legend(true).contains("[c] Companion"));
    assert!(format_shortcut_legend(false).contains("[c] Companion"));
    assert!(format_shortcut_legend(true).contains("[a] Android"));
    assert!(format_shortcut_legend(true).contains("[t] TUI"));
    assert!(format_shortcut_legend(false).contains("[t] TUI"));
    assert!(format_shortcut_legend(true).contains("[w] open Web"));
    assert!(!format_shortcut_legend(false).contains("[w] open Web"));
}

#[test]
fn tui_handoff_policy_redirects_logs_only_on_interactive_tty() {
    let interactive = plan_tui_handoff(true, true, false);
    assert_eq!(interactive, TuiHandoffMode::InteractiveTty);
    assert!(interactive.redirects_dev_logs());

    for (stdin_tty, stdout_tty, headless) in [
        (false, true, false),
        (true, false, false),
        (false, false, false),
        (true, true, true),
        (false, false, true),
    ] {
        let mode = plan_tui_handoff(stdin_tty, stdout_tty, headless);
        assert_eq!(mode, TuiHandoffMode::HeadlessSnapshot);
        assert!(!mode.redirects_dev_logs());
    }
}

#[test]
fn dev_log_sink_overlapping_tokens_panic_unwind_and_concurrent_writers() {
    let dir = make_temp("log-sink");
    let log_a = dir.join("a.log");
    let log_b = dir.join("b.log");
    let sink = DevLogSink::console();
    assert!(!sink.is_redirected());

    // Overlapping guards: dropping earlier guard A must NOT reset while guard B is active.
    let guard_a = sink.redirect_to_file(&log_a).expect("guard A");
    let guard_b = sink.redirect_to_file(&log_b).expect("guard B");
    assert_eq!(sink.active_log_path().as_deref(), Some(log_b.as_path()));
    drop(guard_a);
    assert!(sink.is_redirected(), "guard B must keep sink redirected");
    assert_eq!(sink.active_log_path().as_deref(), Some(log_b.as_path()));
    sink.info("line-for-b");
    drop(guard_b);
    assert!(!sink.is_redirected());
    assert_eq!(sink.active_log_path(), None);
    assert!(fs::read_to_string(&log_b).unwrap().contains("line-for-b"));

    // Panic unwind of TuiLogRedirectGuard restores console cleanly.
    let panic_log = dir.join("panic.log");
    let sink_for_panic = Arc::clone(&sink);
    let panic_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let _guard = sink_for_panic
            .redirect_to_file(&panic_log)
            .expect("panic guard");
        assert!(sink_for_panic.is_redirected());
        sink_for_panic.error("before-panic");
        panic!("simulated TUI launch panic");
    }));
    assert!(panic_res.is_err());
    assert!(
        !sink.is_redirected(),
        "panic unwind must restore console target"
    );

    // Concurrent multi-thread writers during redirect + teardown must not lose lines or deadlock.
    let conc_log = dir.join("concurrent.log");
    let conc_guard = sink.redirect_to_file(&conc_log).expect("concurrent guard");
    let handles: Vec<_> = (0..6)
        .map(|tid| {
            let s = Arc::clone(&sink);
            std::thread::spawn(move || {
                for i in 0..25 {
                    s.info(&format!("worker-{tid}-msg-{i}"));
                }
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }
    drop(conc_guard);
    assert!(!sink.is_redirected());
    let conc_text = fs::read_to_string(&conc_log).unwrap();
    for tid in 0..6 {
        assert!(conc_text.contains(&format!("worker-{tid}-msg-0")));
        assert!(conc_text.contains(&format!("worker-{tid}-msg-24")));
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn tui_shortcut_suspend_guard_clears_busy_and_notifies_on_panic_unwind() {
    let dir = make_temp("suspend-guard");
    let session_files = Arc::new(
        DevSessionFiles::create(&dir.join("target"), &dir, "demo-pkg").expect("session files"),
    );
    let (tx, _rx) = unbounded::<WatchTrigger>();
    let shutdown = DevShutdownCoordinator::new(Arc::clone(&session_files), tx);
    let busy = Arc::new(AtomicBool::new(true));

    let busy_c = Arc::clone(&busy);
    let shutdown_c = Arc::clone(&shutdown);
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let _guard = TuiShortcutSuspendGuard::enter(
            busy_c,
            shutdown_c,
            #[cfg(unix)]
            SavedCookedStty::empty_for_test(),
        );
        panic!("simulated panic during [t] TUI launch");
    }));
    assert!(res.is_err());
    assert!(
        !busy.load(Ordering::SeqCst),
        "busy flag must be cleared on unwind"
    );
    // Must return immediately (not hang) because `tui_shortcut_active` was reset on Drop.
    shutdown.wait_for_tui_shortcut_exit();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn shutdown_coordinator_first_signal_requests_graceful_teardown_and_second_forces_exit() {
    let dir = make_temp("shutdown-coord");
    let session_files = Arc::new(
        DevSessionFiles::create(&dir.join("target"), &dir, "demo-pkg").expect("session files"),
    );
    let (tx, rx) = unbounded::<WatchTrigger>();
    let shutdown = DevShutdownCoordinator::new(Arc::clone(&session_files), tx);

    assert!(!shutdown.is_shutdown_requested());
    assert_eq!(shutdown.signal_exit_code(), 0);
    // 1st SIGINT requests graceful shutdown without calling exit.
    assert_eq!(shutdown.handle_signal(130, false), None);
    assert!(shutdown.is_shutdown_requested());
    assert_eq!(shutdown.signal_exit_code(), 130);
    assert!(matches!(
        rx.recv_timeout(Duration::from_secs(1)),
        Ok(WatchTrigger::Shutdown)
    ));
    // 2nd SIGTERM forces exit with the signal code and cleans up session file.
    assert_eq!(shutdown.handle_signal(143, true), Some(143));
    assert!(!session_files.session_path().exists());
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn tui_stub_interactive_handoff_redirects_logs_stops_watch_before_restore_and_handles_nonzero_exit()
{
    let _env_lock = ENV_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
    let dir = make_temp("stub-interactive");
    let args_out = dir.join("invoked-args.txt");
    let stub = write_executable_stub(
        &dir,
        "fake-tui-shell.sh",
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"{}\"\nsleep 0.08\nexit \"${{NV_TEST_TUI_EXIT:-0}}\"\n",
            args_out.display()
        ),
    );
    let _env_guard = EnvVarGuard::set("NV_TUI_SHELL_BIN", &stub);

    let dev_log = DevLogSink::console();
    let sdk = NvSdkRoot(dir.clone());
    let prepared = prepare_tui_dev_runtime(
        Some(HostShell::Tui),
        Some(&sdk),
        &dir.join("target"),
        &dir.join("tui-screenshot.txt"),
        &dev_log,
        false,
    )
    .expect("prepare runtime with NV_TUI_SHELL_BIN");
    assert_eq!(prepared.shell_bin.as_deref(), Some(stub.as_path()));

    let dylib = dir.join("libdemo.dylib");
    let log_path = dir.join("tui-dev.log");
    let (trigger_tx, trigger_rx) = unbounded::<WatchTrigger>();
    let session_files = Arc::new(
        DevSessionFiles::create(&dir.join("target"), &dir, "demo-pkg").expect("session files"),
    );
    let shutdown = DevShutdownCoordinator::new(Arc::clone(&session_files), trigger_tx.clone());
    let watch_saw_shutdown = Arc::new(AtomicBool::new(false));
    let logged_while_redirected = Arc::new(AtomicBool::new(false));
    let mut watch_handle = None;

    let screenshot_path = dir.join("tui-screenshot.txt");
    let session = TuiSessionConfig {
        dylib_path: &dylib,
        ws_url: "ws://127.0.0.1:8089",
        log_path: &log_path,
        screenshot_path: &screenshot_path,
        dev_log: &dev_log,
        shutdown: Some(&shutdown),
    };
    let res = run_tui_interactive_with_bin(
        &stub,
        &session,
        Some((&trigger_tx, &mut watch_handle)),
        |slot| {
            let log_c = Arc::clone(&dev_log);
            let saw_c = Arc::clone(&watch_saw_shutdown);
            let redir_c = Arc::clone(&logged_while_redirected);
            let rx_c = trigger_rx.clone();
            *slot = Some(std::thread::spawn(move || {
                log_c.info("[watch-bg] running during interactive TUI");
                if matches!(
                    rx_c.recv_timeout(Duration::from_secs(2)),
                    Ok(WatchTrigger::Shutdown)
                ) {
                    saw_c.store(true, Ordering::SeqCst);
                    // Watch thread must still see redirected log sink while shutting down!
                    redir_c.store(log_c.is_redirected(), Ordering::SeqCst);
                    log_c.info("[watch-bg] shutting down cleanly");
                }
            }));
        },
    );
    assert!(res.is_ok(), "expected clean exit, got: {res:?}");
    assert!(
        shutdown.has_registered_stty(),
        "interactive TUI launch must capture & register cooked stty with DevShutdownCoordinator"
    );
    assert!(
        watch_handle.is_none(),
        "watch handle must be joined and cleared"
    );
    assert!(watch_saw_shutdown.load(Ordering::SeqCst));
    assert!(
        logged_while_redirected.load(Ordering::SeqCst),
        "watch thread must stop before _log_guard drops"
    );
    assert!(
        !dev_log.is_redirected(),
        "console logging must be restored on exit"
    );

    let args_text = fs::read_to_string(&args_out).unwrap();
    assert!(args_text.contains("--dylib"));
    assert!(args_text.contains("--ws"));
    assert!(args_text.contains("ws://127.0.0.1:8089"));
    let log_text = fs::read_to_string(&log_path).unwrap();
    assert!(log_text.contains("[watch-bg] running during interactive TUI"));
    assert!(log_text.contains("[watch-bg] shutting down cleanly"));

    // Non-zero exit path must still stop watch thread and restore console logging.
    let failing_stub = write_executable_stub(&dir, "failing-tui-shell.sh", "#!/bin/sh\nexit 42\n");
    let (tx2, rx2) = unbounded::<WatchTrigger>();
    let watch2_stopped = Arc::new(AtomicBool::new(false));
    let mut handle2 = None;
    let err = run_tui_interactive_with_bin(
        &failing_stub,
        &session,
        Some((&tx2, &mut handle2)),
        |slot| {
            let stop_c = Arc::clone(&watch2_stopped);
            *slot = Some(std::thread::spawn(move || {
                if matches!(
                    rx2.recv_timeout(Duration::from_secs(2)),
                    Ok(WatchTrigger::Shutdown)
                ) {
                    stop_c.store(true, Ordering::SeqCst);
                }
            }));
        },
    )
    .expect_err("non-zero child exit must propagate error");
    assert!(
        err.contains("42") || err.contains("exited with status"),
        "got: {err}"
    );
    assert!(watch2_stopped.load(Ordering::SeqCst));
    assert!(!dev_log.is_redirected());

    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn headless_tui_snapshot_writes_after_initial_failure_and_refreshes_on_rebuild() {
    let _env_lock = ENV_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
    let dir = make_temp("headless-refresh");
    let src_dir = dir.join("src");
    fs::create_dir_all(&src_dir).unwrap();
    fs::write(src_dir.join("lib.rs"), "pub fn v() -> u32 { 1 }\n").unwrap();

    // Stub script parses `--dylib <path>` and `--screenshot <out>`, writing the dylib filename
    // and an incrementing render stamp into the screenshot file.
    let counter_file = dir.join("render-count.txt");
    let stub = write_executable_stub(
        &dir,
        "headless-tui-stub.sh",
        &format!(
            "#!/bin/sh\n\
             DYLIB=\"\"\n\
             SHOT=\"\"\n\
             while [ $# -gt 0 ]; do\n\
               case \"$1\" in\n\
                 --dylib) DYLIB=\"$2\"; shift 2 ;;\n\
                 --screenshot) SHOT=\"$2\"; shift 2 ;;\n\
                 *) shift ;;\n\
               esac\n\
             done\n\
             N=0\n\
             if [ -f \"{counter}\" ]; then N=$(cat \"{counter}\"); fi\n\
             N=$((N + 1))\n\
             printf '%s' \"$N\" > \"{counter}\"\n\
             printf 'render=%s dylib=%s\\n' \"$N\" \"$DYLIB\" > \"$SHOT\"\n",
            counter = counter_file.display()
        ),
    );
    let _env_guard = EnvVarGuard::set("NV_TUI_SHELL_BIN", &stub);

    let dev_log = DevLogSink::console();
    let shot_path = dir.join("tui-screenshot.txt");
    let sdk = NvSdkRoot(dir.clone());
    let prepared = prepare_tui_dev_runtime(
        Some(HostShell::Tui),
        Some(&sdk),
        &dir.join("target"),
        &shot_path,
        &dev_log,
        true,
    )
    .expect("prepare headless runtime");
    assert_eq!(prepared.handoff, TuiHandoffMode::HeadlessSnapshot);
    let refresh_hook = prepared
        .headless_snapshot
        .expect("headless snapshot hook must be present");

    let session_files = Arc::new(
        DevSessionFiles::create(&dir.join("target"), &dir, "demo-pkg").expect("session files"),
    );
    let (trigger_tx, trigger_rx) = unbounded::<WatchTrigger>();
    let coord = DevCoordinator::new(
        "demo-pkg".to_owned(),
        vec![src_dir.clone()],
        Arc::clone(&session_files),
        trigger_tx.clone(),
    );
    let (ws_ev_tx, _ws_ev_rx) = unbounded();
    let ws_hub = Arc::new(DevWsHub::bind("127.0.0.1:0", ws_ev_tx).unwrap());
    let (skia_ready_tx, skia_ready_rx) = bounded::<()>(1);
    let initial_snapshot = Live::snapshot(std::slice::from_ref(&src_dir), &[], &[], &[]);

    let watch_state = WatchLoopState {
        workspace_root: dir.clone(),
        watch_roots: vec![src_dir.clone()],
        web_asset_paths: Vec::new(),
        excluded_dirs: vec![dir.join("target")],
        force_tier2_for_web: false,
        sync_standalone_web_on_tier1: false,
        // Simulate initial build FAILED (so no screenshot exists yet).
        initial_outcome: BuildOutcome::ok(false, None),
        initial_snapshot,
        ws_hub,
        pair_tx_slot: Arc::new(Mutex::new(None)),
        coord,
        trigger_rx,
        skia_ready_tx,
        dev_log: Arc::clone(&dev_log),
    }
    .prepare();

    assert!(
        !shot_path.exists(),
        "failed initial build must not write snapshot"
    );

    let build_count = Arc::new(AtomicUsize::new(0));
    let build_count_c = Arc::clone(&build_count);
    let dir_c = dir.clone();
    let watch_thread = std::thread::spawn(move || {
        run_watch_loop(
            watch_state,
            move |generation, _files, _tier, _reason, _remap: &BuildRemap| {
                build_count_c.fetch_add(1, Ordering::SeqCst);
                let built_dylib = dir_c.join(format!("libdemo-gen{generation}.dylib"));
                refresh_hook(&built_dylib);
                BuildOutcome::ok(true, None)
            },
            || {},
            || None,
        );
    });

    // 1st successful build after initial failure (via ForceRebuild): writes tui-screenshot.txt.
    trigger_tx
        .send(WatchTrigger::ForceRebuild {
            why: "test".to_owned(),
        })
        .unwrap();
    skia_ready_rx
        .recv_timeout(Duration::from_secs(3))
        .expect("first rebuild after failure signals ready");
    let first_shot = fs::read_to_string(&shot_path).expect("snapshot created on first success");
    assert!(first_shot.contains("render=1"), "got: {first_shot}");
    assert!(
        first_shot.contains("libdemo-gen2.dylib"),
        "got: {first_shot}"
    );

    // 2nd rebuild in the watch loop: refreshes tui-screenshot.txt with new generation.
    trigger_tx
        .send(WatchTrigger::ForceRebuild {
            why: "test".to_owned(),
        })
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    let mut second_shot = String::new();
    while std::time::Instant::now() < deadline {
        if let Ok(text) = fs::read_to_string(&shot_path)
            && text.contains("render=2")
        {
            second_shot = text;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        second_shot.contains("render=2") && second_shot.contains("libdemo-gen3.dylib"),
        "expected refreshed snapshot for gen3, got: {second_shot:?}"
    );
    assert_eq!(build_count.load(Ordering::SeqCst), 2);

    // Also verify direct render helper updates snapshot cleanly.
    render_headless_tui_snapshot(
        &stub,
        &dir.join("libdemo-direct.dylib"),
        &shot_path,
        &dev_log,
    )
    .expect("direct headless snapshot");
    let third_shot = fs::read_to_string(&shot_path).unwrap();
    assert!(third_shot.contains("render=3") && third_shot.contains("libdemo-direct.dylib"));

    trigger_tx.send(WatchTrigger::Shutdown).unwrap();
    watch_thread.join().expect("watch loop joins cleanly");
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn logged_subprocess_routes_stdout_and_stderr_to_redirected_dev_log_sink() {
    let dir = make_temp("logged-subproc");
    let log_path = dir.join("tui-dev.log");
    let stub = write_executable_stub(
        &dir,
        "noisy-tool.sh",
        "#!/bin/sh\necho 'tool-stdout-line'\necho 'tool-stderr-line' >&2\n",
    );
    let dev_log = DevLogSink::console();
    let sink = dev_log.line_sink();
    let _guard = dev_log.redirect_to_file(&log_path).expect("redirect");
    let mut cmd = std::process::Command::new(&stub);
    crate::cargo_env::run_command_output_logged(&mut cmd, "noisy-tool", Some(&sink))
        .expect("logged command succeeds");
    drop(_guard);

    let text = fs::read_to_string(&log_path).expect("read tui log");
    assert!(text.contains("tool-stdout-line"), "got: {text}");
    assert!(text.contains("[stderr] tool-stderr-line"), "got: {text}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn tui_interactive_skips_spawn_when_shutdown_already_requested_and_stops_watch_on_log_error() {
    let dir = make_temp("shutdown-and-log-err");
    let session_files = Arc::new(
        DevSessionFiles::create(&dir.join("target"), &dir, "demo-pkg").expect("session files"),
    );
    let (tx1, rx1) = unbounded::<WatchTrigger>();
    let shutdown = DevShutdownCoordinator::new(Arc::clone(&session_files), tx1.clone());
    assert_eq!(shutdown.handle_signal(130, false), None);
    let _ = rx1.recv_timeout(Duration::from_secs(1));

    // When shutdown is already requested, `spawn_and_wait_shell_with_shutdown` must not spawn.
    super::super::skia::spawn_and_wait_shell_with_shutdown(
        Path::new("/nonexistent/should-not-spawn"),
        &[],
        Some(&shutdown),
        true,
    )
    .expect("pre-shutdown spawn must skip cleanly");

    // When `redirect_to_file` fails (e.g. path is an existing directory), a pre-spawned watch
    // thread must still be signaled and joined rather than leaked.
    let (tx2, rx2) = unbounded::<WatchTrigger>();
    let stopped = Arc::new(AtomicBool::new(false));
    let stopped_c = Arc::clone(&stopped);
    let mut handle = Some(std::thread::spawn(move || {
        if matches!(
            rx2.recv_timeout(Duration::from_secs(2)),
            Ok(WatchTrigger::Shutdown)
        ) {
            stopped_c.store(true, Ordering::SeqCst);
        }
    }));
    let dev_log = DevLogSink::console();
    let dylib_path = dir.join("libdemo.dylib");
    let shot_path = dir.join("tui-screenshot.txt");
    let err_session = TuiSessionConfig {
        dylib_path: &dylib_path,
        ws_url: "ws://127.0.0.1:8089",
        log_path: &dir, // directory path forces OpenOptions::open error
        screenshot_path: &shot_path,
        dev_log: &dev_log,
        shutdown: None,
    };
    let err = run_tui_interactive_with_bin(
        Path::new("/nonexistent/tui-shell"),
        &err_session,
        Some((&tx2, &mut handle)),
        |_| {},
    )
    .expect_err("directory path must fail log open");
    assert!(err.contains("failed to open TUI dev log"), "got: {err}");
    assert!(
        handle.is_none(),
        "pre-spawned watch handle must be joined on log error"
    );
    assert!(
        stopped.load(Ordering::SeqCst),
        "watch thread must receive Shutdown"
    );
    let _ = fs::remove_dir_all(&dir);
}
