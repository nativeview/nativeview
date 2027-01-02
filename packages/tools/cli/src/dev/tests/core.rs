use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use nativeview_engine::HotPatchMsg;

use super::*;

#[test]
fn hot_reload_helpers_cover_platform_paths_and_filters() {
    let dylib = dylib_path_for_package_in(Path::new("target"), "nativeview-example-kitchen-sink");
    let s = dylib.to_string_lossy();
    assert!(
        s.contains("nativeview_example_kitchen_sink"),
        "unexpected path: {s}"
    );
    if cfg!(target_os = "macos") {
        assert_eq!(dylib, Path::new("target/debug/libnativeview_example_kitchen_sink.dylib"));
    } else if cfg!(target_os = "windows") {
        assert_eq!(dylib, Path::new("target/debug/nativeview_example_kitchen_sink.dll"));
    } else {
        assert_eq!(dylib, Path::new("target/debug/libnativeview_example_kitchen_sink.so"));
    }

    let custom_dylib =
        dylib_path_for_package_in(Path::new("/var/cache/cargo"), "nativeview-studio-workspace");
    assert!(custom_dylib.starts_with("/var/cache/cargo/debug"));

    assert_eq!(ws_bind_addr("0.0.0.0", 8089), "0.0.0.0:8089");
    assert_eq!(ws_bind_addr("::1", 8089), "[::1]:8089");
    assert!(is_relevant_source_path(Path::new(
        "examples/studio-workspace/src/ui.rs"
    )));
    assert!(!is_relevant_source_path(Path::new(
        "examples/studio-workspace/src/.ui.rs.swp"
    )));

    let msg = make_dylib_reload_msg(3, 2, &dylib, 180, &[1, 2, 3]);
    assert_eq!(
        HotPatchMsg::from_bytes(&msg.to_bytes().unwrap()).unwrap(),
        msg
    );

    use notify::event::{AccessKind, CreateKind, ModifyKind, RemoveKind};
    assert!(should_trigger_rebuild(&notify::EventKind::Create(
        CreateKind::File
    )));
    assert!(should_trigger_rebuild(&notify::EventKind::Modify(
        ModifyKind::Any
    )));
    assert!(!should_trigger_rebuild(&notify::EventKind::Access(
        AccessKind::Any
    )));
    assert!(should_trigger_rebuild(&notify::EventKind::Remove(
        RemoveKind::File
    )));
}

#[test]
fn skia_shell_subprocess_resolution_and_args_reject_missing_override() {
    let err =
        resolve_explicit_skia_shell_bin(OsStr::new("/nonexistent/path/to/nativeview-skia-shell"))
            .expect_err("non-existent NV_SKIA_SHELL_BIN must return explicit error");
    assert!(err.contains("NV_SKIA_SHELL_BIN"), "unexpected err: {err}");
    assert!(resolve_explicit_skia_shell_bin(OsStr::new("")).is_err());

    let parsed =
        cargo_env::parse_cargo_target_dir(br#"{"target_directory":"/tmp/custom target"}"#).unwrap();
    assert_eq!(parsed, PathBuf::from("/tmp/custom target"));
    assert!(cargo_env::parse_cargo_target_dir(br#"{"target_directory":""}"#).is_err());
    assert!(cargo_env::parse_cargo_target_dir(b"{}").is_err());

    let args = skia_shell_args(
        Path::new("target/debug/libapp.dylib"),
        "ws://127.0.0.1:8089",
        &NvManifest::default(),
    );
    assert_eq!(
        args,
        vec![
            std::ffi::OsString::from("--dylib"),
            std::ffi::OsString::from("target/debug/libapp.dylib"),
            std::ffi::OsString::from("--ws"),
            std::ffi::OsString::from("ws://127.0.0.1:8089"),
        ]
    );
}

#[test]
fn child_process_guard_drop_kills_and_reaps_running_child() {
    use std::io::Read as _;
    use std::process::Stdio;

    let mut cmd = if cfg!(windows) {
        let mut c = ProcessCommand::new("ping");
        c.args(["-n", "30", "127.0.0.1"]);
        c
    } else {
        let mut c = ProcessCommand::new("sleep");
        c.arg("30");
        c
    };
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn sleep child");
    let mut stdout = child.stdout.take().expect("piped stdout");
    let guard = ChildProcessGuard(Some(child));

    let t0 = Instant::now();
    drop(guard);

    let mut buf = Vec::new();
    stdout
        .read_to_end(&mut buf)
        .expect("stdout pipe closes on child exit");
    assert!(
        t0.elapsed() < Duration::from_secs(5),
        "ChildProcessGuard drop must terminate child promptly (took {:?})",
        t0.elapsed()
    );
}

#[test]
fn deferred_skia_launch_waits_for_first_successful_rebuild() {
    let (tx, rx) = bounded::<()>(1);
    assert!(wait_for_skia_launch_ready(true, &rx).is_ok());

    let handle = std::thread::spawn(move || wait_for_skia_launch_ready(false, &rx));
    tx.try_send(()).expect("signal first successful rebuild");
    assert!(handle.join().expect("join waiter").is_ok());

    let (tx_drop, rx_drop) = bounded::<()>(1);
    drop(tx_drop);
    assert!(wait_for_skia_launch_ready(false, &rx_drop).is_err());
}

#[test]
fn web_dev_redirect_wires_bare_urls_to_the_daemon_socket_and_respects_explicit_modes() {
    let r = |target, host| web_dev_redirect(target, host, 8089);
    assert_eq!(
        r("/", Some("127.0.0.1:8088")).as_deref(),
        Some("/?ws=ws://127.0.0.1:8089")
    );
    assert_eq!(
        r("/index.html?app=kitchen-sink", Some("192.168.1.20:8088")).as_deref(),
        Some("/index.html?app=kitchen-sink&ws=ws://192.168.1.20:8089"),
        "LAN clients get the host they used; other params survive"
    );
    assert_eq!(
        r("/", Some("[::1]:8088")).as_deref(),
        Some("/?ws=ws://[::1]:8089")
    );
    assert_eq!(
        r("/", Some("devbox")).as_deref(),
        Some("/?ws=ws://devbox:8089")
    );
    assert_eq!(r("/", None).as_deref(), Some("/?ws=ws://127.0.0.1:8089"));
    assert_eq!(
        r("/", Some("")).as_deref(),
        Some("/?ws=ws://127.0.0.1:8089")
    );
    assert_eq!(
        web_dev_redirect("/?app=studio", None, 9001).as_deref(),
        Some("/?app=studio&ws=ws://127.0.0.1:9001")
    );
    for target in [
        "/?ws=off",
        "/?dev",
        "/?dev=1",
        "/?pair=ws://x&token=t",
        "/?bundle=studio",
        "/?app=kitchen-sink&ws=ws://h:1",
    ] {
        assert_eq!(r(target, Some("h:8088")), None, "{target}");
    }
    for target in [
        "/pkg/dev/manifest.json",
        "/pkg/dev/0123456789abcdef/nativeview_web_shell.js",
        "/pkg/dev/0123456789abcdef/nativeview_web_shell_bg.wasm",
        "/e2e/run.mjs",
    ] {
        assert_eq!(r(target, Some("h:8088")), None, "{target}");
    }
    assert_eq!(
        r("/?wsx=1", None).as_deref(),
        Some("/?wsx=1&ws=ws://127.0.0.1:8089")
    );
}

fn synthetic_app(
    package_name: &str,
    lib_name: &str,
    manifest_dir: PathBuf,
    target_dir: PathBuf,
    has_web_feature: bool,
) -> cargo_env::AppContext {
    cargo_env::AppContext {
        manifest_path: manifest_dir.join("Cargo.toml"),
        manifest_dir: manifest_dir.clone(),
        workspace_root: manifest_dir,
        target_directory: target_dir,
        package_id: format!("{package_name}@0.1.0"),
        package_name: package_name.to_owned(),
        package_version: "0.1.0".to_owned(),
        lib_name: lib_name.to_owned(),
        has_rlib: false,
        has_web_feature,
        has_wasm_guest_feature: false,
        dev_features: Vec::new(),
        dev_feature_packages: Vec::new(),
        has_lockfile: false,
        host_modules: Vec::new(),
        module_permissions: Vec::new(),
        path_deps: Vec::new(),
        library_roots: Vec::new(),
    }
}

#[test]
fn dev_web_topology_distinguishes_web_shell_standalone_and_unsupported_apps() {
    let sdk_root_path = cargo_env::find_workspace_root();
    let sdk_root = cargo_env::NvSdkRoot(sdk_root_path.clone());
    let target_dir = sdk_root_path.join("target");
    let default_manifest = NvManifest::default();

    // 1. Workspace hosts/web-shell apps keep the fast `web_shell.rs` path even though they also
    //    declare a `[features] web` feature.
    for (pkg, expected_features) in [
        ("nativeview-studio-workspace", vec!["origins".to_owned()]),
        (
            "nativeview-example-kitchen-sink",
            vec!["origins".to_owned()],
        ),
        (
            "nativeview-example-issues-client",
            vec!["app-issues".to_owned(), "origins".to_owned()],
        ),
    ] {
        let app = synthetic_app(
            pkg,
            &pkg.replace('-', "_"),
            sdk_root_path.join("examples/studio-workspace"),
            target_dir.clone(),
            true,
        );
        let topo = resolve_dev_web_topology(
            &app,
            Some(&sdk_root),
            &default_manifest,
            false,
            false,
            false,
            false,
        )
        .expect("workspace web-shell app resolves");
        assert_eq!(
            topo,
            DevWebTopology::WorkspaceWebShell {
                web_shell_dir: sdk_root_path.join("hosts/web-shell"),
                web_out_dir: sdk_root_path.join("hosts/web-shell/pkg/dev"),
                extra_features: expected_features,
                app_assets_dir: app.manifest_dir.join("assets"),
            }
        );
        // `--no-web` and `--skia` default cleanly disable web builds.
        assert_eq!(
            resolve_dev_web_topology(
                &app,
                Some(&sdk_root),
                &default_manifest,
                true,
                true,
                false,
                false
            )
            .unwrap(),
            DevWebTopology::Disabled
        );
        assert_eq!(
            resolve_dev_web_topology(
                &app,
                Some(&sdk_root),
                &default_manifest,
                false,
                false,
                true,
                false
            )
            .unwrap(),
            DevWebTopology::Disabled
        );
    }

    // Fictional package name must NOT be mapped to `hosts/web-shell`.
    let fictional = synthetic_app(
        "nv-example-fullstack-issues",
        "nv_example_fullstack_issues",
        sdk_root_path.join("examples/fullstack-issues"),
        target_dir.clone(),
        false,
    );
    assert_eq!(
        resolve_dev_web_topology(
            &fictional,
            Some(&sdk_root),
            &default_manifest,
            false,
            false,
            false,
            false
        )
        .unwrap(),
        DevWebTopology::Disabled
    );

    // 2. Standalone `[features] web` app uses `build_web_app` and serves `<out_dir>/pwa/`, even with ZERO NV_SDK_ROOT.
    let mut custom_web_manifest = NvManifest::default();
    custom_web_manifest.web.index = "app.html".to_owned();
    let standalone = synthetic_app(
        "nativeview-example-camera-demo",
        "nativeview_camera_demo",
        sdk_root_path.join("packages/modules/camera/example"),
        target_dir.clone(),
        true,
    );
    let standalone_topo = resolve_dev_web_topology(
        &standalone,
        None,
        &custom_web_manifest,
        true,
        false,
        false,
        false,
    )
    .expect("standalone web app resolves without NV_SDK_ROOT");
    assert_eq!(
        standalone_topo,
        DevWebTopology::StandaloneApp {
            out_dir: target_dir.join("nv-apps/nativeview_camera_demo/web"),
            pwa_dir: target_dir.join("nv-apps/nativeview_camera_demo/web/pwa"),
            web_index: "app.html".to_owned(),
        }
    );

    // 3. Unsupported app (no `web` feature, not in `hosts/web-shell`):
    //    - implicit default skips web cleanly (never silently rebuilds `hosts/web-shell`)
    //    - explicit `--web` returns an actionable error.
    let no_web = synthetic_app(
        "nativeview-example-widgets-demo",
        "nativeview_widgets_demo",
        sdk_root_path.join("packages/modules/widgets/example"),
        target_dir,
        false,
    );
    assert_eq!(
        resolve_dev_web_topology(
            &no_web,
            Some(&sdk_root),
            &default_manifest,
            false,
            false,
            false,
            false
        )
        .unwrap(),
        DevWebTopology::Disabled
    );
    let err = resolve_dev_web_topology(
        &no_web,
        Some(&sdk_root),
        &default_manifest,
        true,
        false,
        false,
        false,
    )
    .expect_err("explicit --web on non-web app must error");
    assert!(
        err.contains("nativeview-example-widgets-demo"),
        "got: {err}"
    );
    assert!(err.contains("web"), "got: {err}");
}

#[test]
fn dev_skia_launch_plan_handles_plain_camera_tcc_and_app_scene_adaptive_manifests() {
    let root = cargo_env::find_workspace_root();
    let target_dir = root.join("target");
    let dylib = target_dir.join("debug/libdemo.dylib");
    let ws_url = "ws://127.0.0.1:8089";

    // 1. Plain app (default manifest): direct launch even on macOS.
    let plain_app = synthetic_app(
        "nativeview-studio-workspace",
        "nativeview_studio_workspace",
        root.join("examples/studio-workspace"),
        target_dir.clone(),
        true,
    );
    let plain_manifest = NvManifest::default();
    assert!(!plain_manifest.requires_macos_app_bundle());
    let plain_plan = plan_skia_dev_launch(&plain_app, &plain_manifest, &dylib, ws_url, true);
    assert_eq!(plain_plan.mode, SkiaLaunchMode::Direct);
    assert_eq!(
        plain_plan.args,
        vec![
            std::ffi::OsString::from("--dylib"),
            dylib.as_os_str().to_os_string(),
            std::ffi::OsString::from("--ws"),
            std::ffi::OsString::from(ws_url),
        ]
    );

    // 2. `packages/modules/camera/example`: TCC bundle (`io.github.nativeview.camera.demo.skia`) on macOS,
    //    explicit `--dylib` + `--ws` + `--width 920 --height 860`.
    let cam_dir = root.join("packages/modules/camera/example");
    let cam_manifest = NvManifest::load_for_dir(&cam_dir).expect("load camera nativeview.toml");
    assert!(cam_manifest.requires_macos_app_bundle());
    let cam_app = synthetic_app(
        "nativeview-example-camera-demo",
        "nativeview_camera_demo",
        cam_dir,
        target_dir.clone(),
        true,
    );
    let cam_macos = plan_skia_dev_launch(&cam_app, &cam_manifest, &dylib, ws_url, true);
    assert_eq!(
        cam_macos.mode,
        SkiaLaunchMode::MacosAppBundle {
            out_dir: target_dir.join("nv-dev/bundles/nativeview_camera_demo"),
            bundle_id: "io.github.nativeview.camera.demo.skia".to_owned(),
        }
    );
    assert_eq!(
        cam_macos.args,
        vec![
            std::ffi::OsString::from("--dylib"),
            dylib.as_os_str().to_os_string(),
            std::ffi::OsString::from("--ws"),
            std::ffi::OsString::from(ws_url),
            std::ffi::OsString::from("--width"),
            std::ffi::OsString::from("920"),
            std::ffi::OsString::from("--height"),
            std::ffi::OsString::from("860"),
        ]
    );
    let cam_linux = plan_skia_dev_launch(&cam_app, &cam_manifest, &dylib, ws_url, false);
    assert_eq!(cam_linux.mode, SkiaLaunchMode::Direct);
    assert_eq!(cam_linux.args, cam_macos.args);

    // 3. `packages/modules/app-scene/example`: adaptive presence -> macOS `.app` bundle + `--presence adaptive`.
    let scene_dir = root.join("packages/modules/app-scene/example");
    let scene_manifest =
        NvManifest::load_for_dir(&scene_dir).expect("load app-scene nativeview.toml");
    assert!(scene_manifest.requires_macos_app_bundle());
    let scene_app = synthetic_app(
        "nativeview-example-app-scene-demo",
        "nativeview_app_scene_demo",
        scene_dir,
        target_dir.clone(),
        true,
    );
    let scene_macos = plan_skia_dev_launch(&scene_app, &scene_manifest, &dylib, ws_url, true);
    assert_eq!(
        scene_macos.mode,
        SkiaLaunchMode::MacosAppBundle {
            out_dir: target_dir.join("nv-dev/bundles/nativeview_app_scene_demo"),
            bundle_id: "io.github.nativeview.appscene.demo.skia".to_owned(),
        }
    );
    assert_eq!(
        scene_macos.args,
        vec![
            std::ffi::OsString::from("--dylib"),
            dylib.as_os_str().to_os_string(),
            std::ffi::OsString::from("--ws"),
            std::ffi::OsString::from(ws_url),
            std::ffi::OsString::from("--presence"),
            std::ffi::OsString::from("adaptive"),
        ]
    );
    let scene_linux = plan_skia_dev_launch(&scene_app, &scene_manifest, &dylib, ws_url, false);
    assert_eq!(scene_linux.mode, SkiaLaunchMode::Direct);
    assert_eq!(scene_linux.args, scene_macos.args);

    // 4. Native macOS shell (`HostShell::Macos`) reuses cached TCC `.app` bundle with non-`.skia` ID
    //    and isolated bundle dir; GTK/Qt/Windows always launch directly with `--dylib` + `--ws`.
    let cam_native_mac = plan_desktop_dev_launch(
        crate::build::host_cache::HostShell::Macos,
        &cam_app,
        &cam_manifest,
        &dylib,
        ws_url,
        true,
    );
    assert_eq!(
        cam_native_mac.mode,
        SkiaLaunchMode::MacosAppBundle {
            out_dir: target_dir.join("nv-dev/bundles/nativeview_camera_demo-macos"),
            bundle_id: "io.github.nativeview.camera.demo".to_owned(),
        }
    );
    assert_eq!(cam_native_mac.args, cam_macos.args);

    for non_mac_shell in [
        crate::build::host_cache::HostShell::Gtk,
        crate::build::host_cache::HostShell::Qt,
        crate::build::host_cache::HostShell::Windows,
    ] {
        let p = plan_desktop_dev_launch(
            non_mac_shell,
            &cam_app,
            &cam_manifest,
            &dylib,
            ws_url,
            false,
        );
        assert_eq!(p.mode, SkiaLaunchMode::Direct);
        assert_eq!(p.args, cam_macos.args);
    }
}

#[test]
fn resolve_watch_roots_and_session_root_cover_standalone_camera_example() {
    let root = cargo_env::find_workspace_root();
    let cam_dir = root.join("packages/modules/camera/example");
    let selector = AppSelector {
        app_path: Some(cam_dir.clone()),
        package: None,
    };
    let (app, sdk_root) = cargo_env::resolve_app_and_sdk(
        &selector,
        Some(&root),
        &root,
        cargo_env::host_target_triple(),
    )
    .expect("resolve standalone camera example");
    assert_eq!(app.package_name, "nativeview-example-camera-demo");
    assert_eq!(app.lib_name, "nativeview_camera_demo");
    assert!(app.has_web_feature);

    let roots = resolve_watch_roots(&[], &app, &[]);
    let canon_cam_src = std::fs::canonicalize(cam_dir.join("src")).unwrap();
    let canon_mod_src = std::fs::canonicalize(root.join("packages/modules/camera/src")).unwrap();
    let canon_ui_src = std::fs::canonicalize(root.join("packages/framework/ui/src")).unwrap();
    assert_eq!(
        roots[0], canon_cam_src,
        "primary watch root must be app's src/"
    );
    assert!(
        roots.contains(&canon_mod_src),
        "watch roots must include direct path dep packages/modules/camera/src: {roots:?}"
    );
    assert!(
        roots.contains(&canon_ui_src),
        "watch roots must include path dep packages/framework/ui/src: {roots:?}"
    );

    // Session root for in-SDK standalone examples matches fast_workspace_and_target_dir_from from
    // BOTH the repo root and inside the example directory.
    let canon_sdk = std::fs::canonicalize(sdk_root.path()).unwrap();
    let session_root = std::fs::canonicalize(app.dev_session_root(Some(&sdk_root))).unwrap();
    assert_eq!(session_root, canon_sdk);
    let (fast_from_example, _) =
        super::super::session::fast_workspace_and_target_dir_from(&cam_dir)
            .expect("fast workspace lookup from standalone example dir");
    assert_eq!(std::fs::canonicalize(fast_from_example).unwrap(), canon_sdk);
}

#[test]
fn tier2_place_remap_tracks_line_and_column_shifts_between_builds() {
    use nativeview_abi::{PlaceRemap, RemappedPlace};
    use nativeview_codec::NvDecode as _;

    let dir = std::env::temp_dir().join(format!(
        "nv-dev-place-remap-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let src = dir.join("app/src");
    std::fs::create_dir_all(&src).unwrap();
    let page_v1 = "fn page() -> impl View {\n    view! {\n        Node(class: \"p-4\") {\n            Text(\"Plans\")\n        }\n    }\n}\n";
    let other_v1 = "fn other() -> &'static str { \"ok\" }\n";
    std::fs::write(src.join("page.rs"), page_v1).unwrap();
    std::fs::write(src.join("other.rs"), other_v1).unwrap();

    let dir = std::fs::canonicalize(&dir).unwrap();
    let src = dir.join("app/src");
    let roots = [src.clone()];
    let snap_v1 = super::super::live::Live::snapshot(&roots, &[], &[], &[]);
    let sources = crate::source::SharedSources::new(&roots);
    let mut live = super::super::live::Live::new(&dir, sources);
    live.adopt_snapshot(snap_v1);

    let header = "// header\n".repeat(12);
    let page_v2 = format!(
        "{header}{}",
        page_v1.replace("            Text(", "                Text(")
    );
    std::fs::write(src.join("page.rs"), &page_v2).unwrap();
    let snap_v2 = super::super::live::Live::snapshot(&roots, &[], &[], &[]);

    let (base_gen, raw) = live.compute_place_remap(&snap_v2);
    assert_eq!(base_gen, 1);
    assert!(!raw.is_empty());
    let remap = PlaceRemap::decode_exact(&raw).expect("valid encoded PlaceRemap");
    // `Node(class: "p-4")` moved from line 3 col 9 -> line 15 col 9.
    assert_eq!(
        remap.map_to_old("app/src/page.rs", 15, 9),
        RemappedPlace::Moved(3, 9)
    );
    // `Text("Plans")` moved from line 4 col 13 -> line 16 col 17.
    assert_eq!(
        remap.map_to_old("app/src/page.rs", 16, 17),
        RemappedPlace::Moved(4, 13)
    );
    // Newly inserted header line 5 col 1 must report Replaced (never collide with old signals).
    assert_eq!(
        remap.map_to_old("app/src/page.rs", 5, 1),
        RemappedPlace::Replaced
    );
    // Unchanged file `other.rs` stays Unchanged.
    assert_eq!(
        remap.map_to_old("app/src/other.rs", 1, 29),
        RemappedPlace::Unchanged
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn native_and_web_build_bases_stay_independent_and_unsure_sets_ambiguous() {
    use nativeview_abi::{PlaceRemap, RemappedPlace};
    use nativeview_codec::NvDecode as _;

    let dir = std::env::temp_dir().join(format!(
        "nv-dev-independent-bases-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let src = dir.join("app/src");
    std::fs::create_dir_all(&src).unwrap();
    let v1 = "fn page() {\n    let s = Signal::new(0);\n}\n";
    std::fs::write(src.join("page.rs"), v1).unwrap();
    let dir = std::fs::canonicalize(&dir).unwrap();
    let src = dir.join("app/src");
    let roots = [src.clone()];

    // Gen 1 succeeds for both native and web (`hash-v1`).
    let snap1 = super::super::live::Live::snapshot(&roots, &[], &[], &[]);
    let sources = crate::source::SharedSources::new(&roots);
    let mut live = super::super::live::Live::new(&dir, sources);
    live.adopt_web_snapshot("hash-v1", &snap1);
    live.adopt_native_snapshot(1, snap1);

    // Gen 2: insert 5 lines. Native build succeeds; web build FAILS (web keeps `hash-v1`!).
    let v2 = format!("{}{v1}", "// g2\n".repeat(5));
    std::fs::write(src.join("page.rs"), &v2).unwrap();
    let snap2 = super::super::live::Live::snapshot(&roots, &[], &[], &[]);
    let (nat_b2, _) = live.compute_place_remap(&snap2);
    let web_remaps2 = live.compute_web_place_remaps(&snap2);
    assert_eq!(nat_b2, 1);
    assert!(web_remaps2.contains_key("hash-v1"));
    live.adopt_native_snapshot(2, snap2);

    // Gen 3: insert 4 more lines (+9 total since Gen 1, +4 since Gen 2).
    // Native remap MUST have base_gen=2 (+4 shift); web `hash-v1` remap MUST have +9 shift!
    let v3 = format!("{}{v2}", "// g3\n".repeat(4));
    std::fs::write(src.join("page.rs"), &v3).unwrap();
    let snap3 = super::super::live::Live::snapshot(&roots, &[], &[], &[]);
    let (nat_b3, nat_raw3) = live.compute_place_remap(&snap3);
    let web_remaps3 = live.compute_web_place_remaps(&snap3);
    assert_eq!(nat_b3, 2, "native base advanced to gen 2");
    let nat_remap3 = PlaceRemap::decode_exact(&nat_raw3).unwrap();
    let web_remap3 = PlaceRemap::decode_exact(web_remaps3.get("hash-v1").unwrap()).unwrap();
    assert_eq!(
        nat_remap3.map_to_old("app/src/page.rs", 11, 13),
        RemappedPlace::Moved(7, 13)
    );
    assert_eq!(
        web_remap3.map_to_old("app/src/page.rs", 11, 13),
        RemappedPlace::Moved(2, 13)
    );

    // Unsure file (saved since the snapshot) sets ambiguous = true even when
    // the file text matches the snapshot (because the running build's compiled text is unknown).
    let snap_unsure = super::super::live::Live::snapshot(&roots, &[], &[], &[]);
    // Saved twice, and the second time as it was: the compiler may have read what was there between.
    let page = std::fs::File::options().append(true).open(src.join("page.rs")).unwrap();
    page.set_modified(std::time::SystemTime::UNIX_EPOCH).unwrap();
    drop(page);
    live.adopt_native_snapshot(3, snap_unsure);
    let snap_same = super::super::live::Live::snapshot(&roots, &[], &[], &[]);
    let (nat_b4, nat_raw4) = live.compute_place_remap(&snap_same);
    assert_eq!(nat_b4, 3);
    let nat_remap4 = PlaceRemap::decode_exact(&nat_raw4).unwrap();
    assert!(
        nat_remap4.files[0].ambiguous,
        "unsure file must set ambiguous=true"
    );
    assert_eq!(
        nat_remap4.map_to_old("app/src/page.rs", 11, 13),
        RemappedPlace::Replaced
    );

    let _ = std::fs::remove_dir_all(&dir);
}
