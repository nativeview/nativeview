use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_cli::manifest::NvManifest;

use crate::cargo_env::AppContext;
use crate::dev::control::WatchTrigger;
use crate::dev::launch::{DevLaunchContext, can_reuse_running_daemon_for_target};
use crate::dev::session::{DevSessionFiles, DevSessionInfo, now_unix_ms};
use crate::dev::shutdown::DevShutdownCoordinator;
use crate::dev::tty::{BusyResetGuard, DevLogSink};
use crate::dev::{
    DEFAULT_DEV_HOST, DEFAULT_DEV_PORT, DEFAULT_DEV_WEB_PORT, DEFAULT_PAIR_UDP_PORT,
    DEFAULT_PAIR_WS_PORT, DevOptions,
};

use super::{
    CompanionLaunchCommand, CompanionTarget, build_companion_launch_command,
    can_reuse_running_daemon_for_companion, check_android_am_start_output,
    launch_companion_for_session, redact_pair_uri_secrets, resolve_active_companion_target,
    validate_companion_pair_uri, validate_device_selector,
};

const VALID_CERT_HEX: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn sample_pair_uri() -> String {
    format!(
        "nv://pair?host=127.0.0.1&quic=8091&wss=8092&token=secret_tok-123&w=393&h=852&cert_hash={VALID_CERT_HEX}"
    )
}

fn default_companion_opts() -> DevOptions {
    DevOptions {
        app_path: None,
        package: None,
        sdk_root: None,
        watch: Vec::new(),
        host: DEFAULT_DEV_HOST.to_owned(),
        port: DEFAULT_DEV_PORT,
        web: false,
        web_port: DEFAULT_DEV_WEB_PORT,
        no_web: false,
        skia: false,
        shell: None,
        pair: false,
        no_pair: false,
        pair_udp_port: DEFAULT_PAIR_UDP_PORT,
        pair_ws_port: DEFAULT_PAIR_WS_PORT,
        pair_token: None,
        auto_ports: false,
        target: None,
        device: None,
        team: None,
        headless: false,
        companion: true,
        companion_target: None,
        no_mdns: false,
    }
}

#[test]
fn companion_target_parses_defaults_and_validates_host_os() {
    assert_eq!(
        CompanionTarget::parse("macos").unwrap(),
        CompanionTarget::Macos
    );
    assert_eq!(
        CompanionTarget::parse("mac").unwrap(),
        CompanionTarget::Macos
    );
    assert_eq!(
        CompanionTarget::parse("ios-sim").unwrap(),
        CompanionTarget::IosSim
    );
    assert_eq!(
        CompanionTarget::parse("simulator").unwrap(),
        CompanionTarget::IosSim
    );
    assert_eq!(
        CompanionTarget::parse("android").unwrap(),
        CompanionTarget::Android
    );
    assert_eq!(
        CompanionTarget::parse("windows").unwrap(),
        CompanionTarget::Windows
    );
    assert_eq!(
        CompanionTarget::parse("linux").unwrap(),
        CompanionTarget::Linux
    );
    assert!(CompanionTarget::parse("web").is_err());
    assert!(CompanionTarget::parse("bogus").is_err());

    assert_eq!(
        CompanionTarget::default_for_os("macos").unwrap(),
        CompanionTarget::Macos
    );
    assert_eq!(
        CompanionTarget::default_for_os("windows").unwrap(),
        CompanionTarget::Windows
    );
    assert_eq!(
        CompanionTarget::default_for_os("linux").unwrap(),
        CompanionTarget::Linux
    );
    assert!(CompanionTarget::default_for_os("freebsd").is_err());

    assert!(CompanionTarget::Macos.validate_for_host_os("macos").is_ok());
    assert!(
        CompanionTarget::IosSim
            .validate_for_host_os("macos")
            .is_ok()
    );
    assert!(
        CompanionTarget::Macos
            .validate_for_host_os("linux")
            .is_err()
    );
    assert!(
        CompanionTarget::IosSim
            .validate_for_host_os("windows")
            .is_err()
    );
    assert!(
        CompanionTarget::Windows
            .validate_for_host_os("windows")
            .is_ok()
    );
    assert!(
        CompanionTarget::Windows
            .validate_for_host_os("macos")
            .is_err()
    );
    assert!(CompanionTarget::Linux.validate_for_host_os("linux").is_ok());
    assert!(
        CompanionTarget::Linux
            .validate_for_host_os("macos")
            .is_err()
    );

    for os in ["macos", "windows", "linux"] {
        assert!(CompanionTarget::Android.validate_for_host_os(os).is_ok());
        assert_eq!(
            resolve_active_companion_target(Some(CompanionTarget::Android), os).unwrap(),
            CompanionTarget::Android
        );
    }
    assert_eq!(
        resolve_active_companion_target(None, "macos").unwrap(),
        CompanionTarget::Macos
    );
}

#[test]
fn companion_pair_uri_validation_accepts_valid_and_rejects_malicious_inputs() {
    let uri = sample_pair_uri();
    let parsed = validate_companion_pair_uri(&uri).expect("canonical nv://pair URI must pass");
    assert_eq!(parsed.host, "127.0.0.1");
    assert_eq!(parsed.quic_port, Some(8091));
    assert_eq!(parsed.wss_port, Some(8092));
    assert_eq!(parsed.token, "secret_tok-123");
    assert!(parsed.cert_sha256.is_some());

    assert!(
        validate_companion_pair_uri("nv://pair?host=[::1]&quic=8091&wss=8092&token=tok").is_ok()
    );
    assert!(
        validate_companion_pair_uri("nv://pair?host=workstation.local&wss=8092&token=tok").is_ok()
    );

    let rejected = [
        "",
        "http://127.0.0.1:8088",
        "https://nativeview.org/docs",
        "file:///etc/passwd",
        "nv://open?url=https%3A%2F%2Fnativeview.org",
        "nv://home",
        "nv://pair",
        "nv://pair?quic=8091&wss=8092",
        "nv://pair?host=127.0.0.1",
        "nv://pair?host=127.0.0.1&quic=8091&cert_hash=nothex",
        "nv://pair?host=127.0.0.1&quic=8091\nrm -rf /",
        "nv://pair?host=127.0.0.1&quic=8091\r\n",
        "nv://pair?host=127.0.0.1&quic=8091\0",
        "nv://pair?host=127.0.0.1&quic=8091\x1b[31m",
        "nv://pair?host=127.0.0.1&quic=8091;echo+pwn",
        "nv://pair?host=127.0.0.1&quic=8091|id",
        "nv://pair?host=127.0.0.1&quic=8091$(id)",
        "nv://pair?host=127.0.0.1&quic=8091`id`",
        "nv://pair?host=127.0.0.1&quic=8091'&token=a",
        "nv://pair?host=127.0.0.1&quic=8091\"&token=a",
        "nv://pair?host=127.0.0.1&quic=8091 &token=a",
        // All percent-encoded control bytes (0x00..=0x1F, 0x7F) and Windows `%VAR%` forms.
        "nv://pair?host=127.0.0.1&quic=8091&token=%00",
        "nv://pair?host=127.0.0.1&quic=8091&token=%09",
        "nv://pair?host=127.0.0.1&quic=8091&token=%0a",
        "nv://pair?host=127.0.0.1&quic=8091&token=%0D",
        "nv://pair?host=127.0.0.1&quic=8091&token=%1b",
        "nv://pair?host=127.0.0.1&quic=8091&token=%1F",
        "nv://pair?host=127.0.0.1&quic=8091&token=%7f",
        "nv://pair?host=127.0.0.1&quic=8091&token=%7F",
        "nv://pair?host=127.0.0.1&quic=8091&token=%CD%",
        "nv://pair?host=127.0.0.1&quic=8091&token=%CD%&w=393",
        "nv://pair?host=127.0.0.1&quic=8091&token=%TEMP%",
        "nv://pair?host=127.0.0.1&quic=8091&token=%ZZ",
        " nv://pair?host=127.0.0.1&quic=8091",
    ];
    for bad in rejected {
        assert!(
            validate_companion_pair_uri(bad).is_err(),
            "expected URI to be rejected: {bad:?}"
        );
    }

    let too_long = format!(
        "nv://pair?host=127.0.0.1&quic=8091&token={}",
        "a".repeat(2100)
    );
    assert!(validate_companion_pair_uri(&too_long).is_err());
}

#[test]
fn device_selector_allows_ios_sim_spaces_and_rejects_leading_dash_and_injection() {
    assert_eq!(
        validate_device_selector("iPhone 16 Pro").unwrap(),
        "iPhone 16 Pro"
    );
    assert_eq!(
        validate_device_selector("11111111-2222-3333-4444-555555555555").unwrap(),
        "11111111-2222-3333-4444-555555555555"
    );
    assert_eq!(
        validate_device_selector("emulator-5554").unwrap(),
        "emulator-5554"
    );
    assert_eq!(
        validate_device_selector("192.168.1.10:5555").unwrap(),
        "192.168.1.10:5555"
    );

    for bad in [
        "",
        "   ",
        "-booted",
        "--help",
        " -f",
        "iPhone'16",
        "iPhone\"16",
        "iPhone\t16",
        "iPhone\n16",
        "iPhone\x1b16",
        "emulator-5554;rm -rf /",
    ] {
        assert!(
            validate_device_selector(bad).is_err(),
            "expected device selector to be rejected: {bad:?}"
        );
    }
}

#[test]
fn companion_launch_command_specs_cover_all_five_platforms_including_windows_rundll32() {
    let uri = sample_pair_uri();

    // 1. macOS: `open <uri>`
    assert_eq!(
        build_companion_launch_command(CompanionTarget::Macos, &uri, None).unwrap(),
        CompanionLaunchCommand {
            program: "open".to_owned(),
            args: vec![uri.clone()],
        }
    );

    // 2. iOS Simulator: `xcrun simctl openurl booted <uri>` (or named simulator / UDID)
    assert_eq!(
        build_companion_launch_command(CompanionTarget::IosSim, &uri, None).unwrap(),
        CompanionLaunchCommand {
            program: "xcrun".to_owned(),
            args: vec![
                "simctl".to_owned(),
                "openurl".to_owned(),
                "booted".to_owned(),
                uri.clone(),
            ],
        }
    );
    assert_eq!(
        build_companion_launch_command(CompanionTarget::IosSim, &uri, Some("iPhone 16 Pro"))
            .unwrap(),
        CompanionLaunchCommand {
            program: "xcrun".to_owned(),
            args: vec![
                "simctl".to_owned(),
                "openurl".to_owned(),
                "iPhone 16 Pro".to_owned(),
                uri.clone(),
            ],
        }
    );

    // 3. Android: `adb [-s <serial>] shell am start -a android.intent.action.VIEW -d '<uri>'`
    assert_eq!(
        build_companion_launch_command(CompanionTarget::Android, &uri, Some("emulator-5554"))
            .unwrap(),
        CompanionLaunchCommand {
            program: "adb".to_owned(),
            args: vec![
                "-s".to_owned(),
                "emulator-5554".to_owned(),
                "shell".to_owned(),
                "am".to_owned(),
                "start".to_owned(),
                "-a".to_owned(),
                "android.intent.action.VIEW".to_owned(),
                "-d".to_owned(),
                format!("'{uri}'"),
            ],
        }
    );

    // 4. Windows: `rundll32.exe url.dll,FileProtocolHandler <uri>` (zero `cmd.exe` / `%VAR%`).
    assert_eq!(
        build_companion_launch_command(CompanionTarget::Windows, &uri, None).unwrap(),
        CompanionLaunchCommand {
            program: "rundll32.exe".to_owned(),
            args: vec!["url.dll,FileProtocolHandler".to_owned(), uri.clone()],
        }
    );

    // 5. Linux: `xdg-open <uri>`
    assert_eq!(
        build_companion_launch_command(CompanionTarget::Linux, &uri, None).unwrap(),
        CompanionLaunchCommand {
            program: "xdg-open".to_owned(),
            args: vec![uri.clone()],
        }
    );

    // Invalid URI and leading-`-` device selectors must be rejected before producing any command.
    assert!(
        build_companion_launch_command(CompanionTarget::Macos, "https://evil.example/foo", None)
            .is_err()
    );
    assert!(
        build_companion_launch_command(CompanionTarget::IosSim, &uri, Some("-booted")).is_err()
    );
    assert!(
        build_companion_launch_command(CompanionTarget::Android, &uri, Some("--version")).is_err()
    );
}

#[test]
fn android_am_start_check_ignores_starting_line_and_redacts_secrets_in_errors() {
    // Non-false-positive: `Starting:` line echoes `token=Error:foo` and `Exception` in URI.
    let ok_stdout = "Starting: Intent { act=android.intent.action.VIEW dat=nv://pair?host=127.0.0.1&quic=8091&token=Error:foo&x=Exception }\n";
    assert!(check_android_am_start_output(ok_stdout, "").is_ok());

    // Real Activity Manager error must fail AND redact the secret pairing token.
    let err_stdout = "Starting: Intent { act=android.intent.action.VIEW dat=nv://pair?host=127.0.0.1&token=topsecret999 }\n\
        Error: Activity not started, unable to resolve Intent { dat=nv://pair?host=127.0.0.1&token=topsecret999 }\n";
    let err = check_android_am_start_output(err_stdout, "").expect_err("Error: line must fail");
    assert!(err.contains("Error: Activity not started"), "got: {err}");
    assert!(err.contains("token=<redacted>"), "got: {err}");
    assert!(
        !err.contains("topsecret999"),
        "secret token leaked in error: {err}"
    );

    let exc = check_android_am_start_output(
        ok_stdout,
        "Exception occurred while executing 'start': nv://pair?host=127.0.0.1&token=mysecret42",
    )
    .expect_err("Exception line must fail");
    assert!(exc.contains("Exception occurred"), "got: {exc}");
    assert!(
        !exc.contains("mysecret42"),
        "secret token leaked in exception: {exc}"
    );

    assert_eq!(
        redact_pair_uri_secrets("nv://pair?host=1.2.3.4&token=abc123&wss=8092"),
        "nv://pair?host=1.2.3.4&token=<redacted>&wss=8092"
    );
}

#[test]
fn launch_companion_for_session_fails_cleanly_when_pairing_is_inactive() {
    let dir = std::env::temp_dir().join(format!(
        "nv-companion-inactive-{}-{}",
        std::process::id(),
        now_unix_ms()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let files = Arc::new(
        DevSessionFiles::create(&dir.join("target"), &dir, "companion-pkg").expect("session files"),
    );
    let (tx, _rx) = crossbeam_channel::unbounded::<WatchTrigger>();
    let shutdown = DevShutdownCoordinator::new(files, tx);
    let session_info = Arc::new(Mutex::new(DevSessionInfo::initial(
        dir.clone(),
        "companion-pkg".to_owned(),
        vec![dir.clone()],
        "ws://127.0.0.1:8089".to_owned(),
        8089,
        None,
        None,
        "127.0.0.1:0".to_owned(),
        dir.join("events.jsonl"),
    )));
    let ctx = DevLaunchContext {
        app: AppContext {
            manifest_path: dir.join("Cargo.toml"),
            manifest_dir: dir.clone(),
            workspace_root: dir.clone(),
            target_directory: dir.join("target"),
            package_id: "companion-pkg@0.1.0".to_owned(),
            package_name: "companion-pkg".to_owned(),
            package_version: "0.1.0".to_owned(),
            lib_name: "companion_pkg".to_owned(),
            has_rlib: false,
            has_web_feature: false,
            has_wasm_guest_feature: false,
            dev_features: Vec::new(),
            dev_feature_packages: Vec::new(),
            has_lockfile: false,
            host_modules: Vec::new(),
            module_permissions: Vec::new(),
            path_deps: Vec::new(),
            library_roots: Vec::new(),
        },
        sdk_root: None,
        manifest: NvManifest::default(),
        device: None,
        team: None,
        headless: false,
        companion_target: Some(CompanionTarget::Android),
        android_shell: None,
        client_ws_url: "ws://127.0.0.1:8089".to_owned(),
        web_url: None,
        dylib_path: Arc::new(Mutex::new(dir.join("libcompanion_pkg.dylib"))),
        session_info,
        dev_log: DevLogSink::console(),
        shutdown,
        tui_log_path: dir.join("tui.log"),
        tui_screenshot_path: dir.join("tui.txt"),
    };

    let err = launch_companion_for_session(&ctx)
        .expect_err("launch_companion_for_session must fail when pairing server is inactive");
    assert!(
        err.contains("pairing server is not running"),
        "unexpected error: {err}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn companion_daemon_reuse_only_runs_without_conflicting_startup_flags() {
    let base = default_companion_opts();
    assert!(can_reuse_running_daemon_for_companion(&base));

    let mut with_device_and_target = default_companion_opts();
    with_device_and_target.companion_target = Some("ios-sim".to_owned());
    with_device_and_target.device = Some("iPhone 16 Pro".to_owned());
    assert!(can_reuse_running_daemon_for_companion(
        &with_device_and_target
    ));

    type Conflict = (&'static str, Box<dyn Fn(&mut DevOptions)>);
    let conflicts: Vec<Conflict> = vec![
        ("--skia", Box::new(|o| o.skia = true)),
        ("--shell", Box::new(|o| o.shell = Some("macos".to_owned()))),
        ("--web", Box::new(|o| o.web = true)),
        ("--no-web", Box::new(|o| o.no_web = true)),
        (
            "--pair-token",
            Box::new(|o| o.pair_token = Some("tok".to_owned())),
        ),
        ("--auto-ports", Box::new(|o| o.auto_ports = true)),
        ("--host", Box::new(|o| o.host = "127.0.0.1".to_owned())),
        ("--port", Box::new(|o| o.port = 9001)),
        ("--web-port", Box::new(|o| o.web_port = 9002)),
        ("--pair-udp-port", Box::new(|o| o.pair_udp_port = 9091)),
        ("--pair-ws-port", Box::new(|o| o.pair_ws_port = 9092)),
        ("--watch", Box::new(|o| o.watch.push(PathBuf::from("src")))),
        ("--no-mdns", Box::new(|o| o.no_mdns = true)),
        (
            "--target",
            Box::new(|o| o.target = Some("ios-sim".to_owned())),
        ),
    ];
    for (flag, mutate) in conflicts {
        let mut opts = default_companion_opts();
        mutate(&mut opts);
        assert!(
            !can_reuse_running_daemon_for_companion(&opts),
            "expected `{flag}` to disable live-daemon reuse for `--companion`"
        );
    }

    // Target reuse must also refuse when `--companion` or `--companion-target` is present.
    let mut target_opts = default_companion_opts();
    target_opts.companion = false;
    target_opts.target = Some("ios-sim".to_owned());
    assert!(can_reuse_running_daemon_for_target(&target_opts));
    target_opts.companion = true;
    assert!(!can_reuse_running_daemon_for_target(&target_opts));
}

#[test]
fn busy_reset_guard_clears_flag_on_normal_drop_and_panic_unwind() {
    let busy = Arc::new(AtomicBool::new(true));
    {
        let _guard = BusyResetGuard::new(Arc::clone(&busy));
        assert!(busy.load(Ordering::SeqCst));
    }
    assert!(!busy.load(Ordering::SeqCst));

    busy.store(true, Ordering::SeqCst);
    let busy_panic = Arc::clone(&busy);
    let res = std::panic::catch_unwind(move || {
        let _guard = BusyResetGuard::new(busy_panic);
        panic!("simulated shortcut panic");
    });
    assert!(res.is_err());
    assert!(
        !busy.load(Ordering::SeqCst),
        "BusyResetGuard must reset busy on panic unwind"
    );
}
