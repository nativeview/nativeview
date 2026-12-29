//! Focused regression tests for Slice 4 review fixes: watch-loop exclusions, standalone Tier-1
//! PWA sync, atomic web publish, non-`.rs` web asset ForceScan hashing (`web.root = "."`),
//! standalone URL formatting, and cached dev macOS `.app` bundle stamps.

use std::fs;
use std::path::PathBuf;

use nativeview_cli::manifest::NvManifest;

use super::super::live::Live;
use super::super::session::now_unix_ms;
use super::*;
use crate::build::apple::macos_bundle::compute_dev_bundle_stamp;
use crate::build::web_bundle::{StagedStandaloneWeb, publish_staged_web_app};

fn make_temp(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nv-dev-review-{label}-{}-{}",
        std::process::id(),
        now_unix_ms()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn watch_filter_rejects_ignored_dirs_and_excluded_outputs_while_allowing_dot_worktree_ancestors() {
    let watch_root = PathBuf::from("/Users/user_placeholder/.t3/worktrees/nv/wt1/packages/app");
    let target_dir = PathBuf::from("/Users/user_placeholder/.t3/worktrees/nv/wt1/target");
    let web_out =
        PathBuf::from("/Users/user_placeholder/.t3/worktrees/nv/wt1/hosts/web-shell/pkg/dev");
    let roots = vec![watch_root.clone()];
    let excluded = vec![target_dir.clone(), web_out.clone()];

    // Normal source file under a dot-prefixed worktree ancestor (`.t3`) MUST be accepted.
    assert!(is_relevant_source_path_in(
        &watch_root.join("src/ui.rs"),
        &roots,
        &excluded,
    ));

    // Ignored subdirectories inside the watch root MUST be rejected.
    for rel in [
        "target/debug/libapp.dylib",
        ".git/COMMIT_EDITMSG",
        "dist/index.html",
        "node_modules/pkg/index.js",
        "pkg/dev/manifest.json",
        ".cache/state.json",
        "src/.hidden.rs",
        "src/ui.rs.swp",
        "src/ui.rs~",
    ] {
        assert!(
            !is_relevant_source_path_in(&watch_root.join(rel), &roots, &excluded),
            "expected '{rel}' to be rejected"
        );
    }

    // Paths under explicit `excluded_dirs` (target_dir / web_out_dir) MUST be rejected.
    assert!(!is_relevant_source_path_in(
        &target_dir.join("nv-apps/app/web/pwa/index.html"),
        &roots,
        &excluded,
    ));
    assert!(!is_relevant_source_path_in(
        &web_out.join("manifest.json"),
        &roots,
        &excluded,
    ));
}

#[test]
fn standalone_web_tier2_promotion_and_url_formatting_match_flags() {
    let standalone = DevWebTopology::StandaloneApp {
        out_dir: PathBuf::from("/t/web"),
        pwa_dir: PathBuf::from("/t/web/pwa"),
        web_index: "index.html".to_owned(),
    };
    let web_shell = DevWebTopology::WorkspaceWebShell {
        web_shell_dir: PathBuf::from("/repo/hosts/web-shell"),
        web_out_dir: PathBuf::from("/repo/hosts/web-shell/pkg/dev"),
        extra_features: Vec::new(),
        app_assets_dir: PathBuf::from("/repo/examples/kitchen-sink/assets"),
    };

    // Pure standalone web dev forces Tier-2 so `<out_dir>/pwa` always rebuilds on `view!` edits.
    assert!(should_force_tier2_for_web(&standalone, false, false));
    // Hybrid `--web --skia` / `--web --pair` preserves Tier-1 for native hosts + syncs PWA.
    assert!(!should_force_tier2_for_web(&standalone, true, false));
    assert!(!should_force_tier2_for_web(&standalone, false, true));
    // `hosts/web-shell` connects to `DevWsHub` directly, so Tier-1 works without forcing Tier-2.
    assert!(!should_force_tier2_for_web(&web_shell, false, false));
    assert!(!should_force_tier2_for_web(
        &DevWebTopology::Disabled,
        false,
        false
    ));

    assert_eq!(
        format_standalone_web_url("0.0.0.0", 8088),
        "http://localhost:8088/"
    );
    assert_eq!(
        format_standalone_web_url("127.0.0.1", 8088),
        "http://localhost:8088/"
    );
    assert_eq!(
        format_standalone_web_url("::1", 8088),
        "http://localhost:8088/"
    );
    assert_eq!(
        format_standalone_web_url("192.168.1.42", 8088),
        "http://192.168.1.42:8088/"
    );
    assert_eq!(
        format_standalone_web_url("fe80::1", 8088),
        "http://[fe80::1]:8088/"
    );
}

#[test]
fn standalone_web_atomic_publish_swaps_and_unpublished_drop_preserves_live_pwa() {
    let tmp = make_temp("web-publish");
    let out_dir = tmp.join("out");
    let live_pwa = out_dir.join("pwa");
    fs::create_dir_all(&live_pwa).unwrap();
    fs::write(live_pwa.join("index.html"), "<h1>v1</h1>").unwrap();

    // Dropping an unpublished staged bundle cleans staging without touching live `pwa/`.
    let abandoned_stage = out_dir.join(".pwa.staging-abandoned");
    fs::create_dir_all(&abandoned_stage).unwrap();
    fs::write(abandoned_stage.join("index.html"), "<h1>broken</h1>").unwrap();
    let abandoned =
        StagedStandaloneWeb::from_existing_stage(abandoned_stage.clone(), None).unwrap();
    drop(abandoned);
    assert!(
        !abandoned_stage.exists(),
        "dropped staging dir must be removed"
    );
    assert_eq!(
        fs::read_to_string(live_pwa.join("index.html")).unwrap(),
        "<h1>v1</h1>"
    );

    // Publishing atomically swaps v2 into `pwa/` and removes staging/backup dirs.
    let v2_stage = out_dir.join(".pwa.staging-v2");
    fs::create_dir_all(&v2_stage).unwrap();
    fs::write(
        v2_stage.join("index.html"),
        "<html><head></head><body><h1>v2</h1></body></html>",
    )
    .unwrap();
    let staged = StagedStandaloneWeb::from_existing_stage(v2_stage.clone(), None).unwrap();
    let expected_hash = staged.hash().to_owned();
    staged.inject_dev_bundle_hash("index.html").unwrap();
    staged.inject_dev_bundle_hash("index.html").unwrap();
    let built = publish_staged_web_app(staged, &out_dir).unwrap();
    assert_eq!(built.pwa_dir, live_pwa);
    assert!(!v2_stage.exists());
    let published = fs::read_to_string(live_pwa.join("index.html")).unwrap();
    assert!(published.contains("<h1>v2</h1>"), "{published}");
    let script =
        format!("<script data-nv-bundle-hash>window.__nvBundleHash=\"{expected_hash}\";</script>");
    assert_eq!(
        published.matches(&script).count(),
        1,
        "expected idempotent bundle hash script: {published}"
    );

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn non_rs_web_assets_and_dot_web_root_are_hashed_and_deduped_across_force_scans() {
    let tmp = make_temp("web-assets");
    let app_dir = tmp.join("app");
    let src_dir = app_dir.join("src");
    fs::create_dir_all(&src_dir).unwrap();
    fs::write(src_dir.join("lib.rs"), "pub fn demo() {}\n").unwrap();
    let index_html = app_dir.join("app.html");
    let popup_html = app_dir.join("popup.html");
    let bg_js = app_dir.join("background.js");
    fs::write(&index_html, "<html/>").unwrap();
    fs::write(&popup_html, "<popup/>").unwrap();
    fs::write(&bg_js, "console.log(1);").unwrap();
    let assets_dir = app_dir.join("assets");
    fs::create_dir_all(assets_dir.join("icons")).unwrap();
    fs::write(assets_dir.join("icons/logo.png"), "png").unwrap();

    let manifest = NvManifest::parse_toml(
        r#"
[web]
root = "."
index = "app.html"

[web.extension]
popup = "popup.html"
service_worker = "background.js"
"#,
    )
    .unwrap();
    let app = cargo_env::AppContext {
        manifest_path: app_dir.join("Cargo.toml"),
        manifest_dir: app_dir.clone(),
        workspace_root: app_dir.clone(),
        target_directory: app_dir.join("target"),
        package_id: "demo@0.1.0".into(),
        package_name: "demo".into(),
        package_version: "0.1.0".into(),
        lib_name: "demo".into(),
        has_rlib: false,
        has_web_feature: true,
        has_wasm_guest_feature: false,
        dev_features: Vec::new(),
        dev_feature_packages: Vec::new(),
        has_lockfile: false,
        host_modules: Vec::new(),
        module_permissions: Vec::new(),
        path_deps: Vec::new(),
        library_roots: Vec::new(),
    };
    let topo = DevWebTopology::StandaloneApp {
        out_dir: app_dir.join("target/nv-apps/demo/web"),
        pwa_dir: app_dir.join("target/nv-apps/demo/web/pwa"),
        web_index: "app.html".into(),
    };

    let assets = web_asset_watch_paths(&topo, &app, &manifest);
    // The app's `asset://` directory is staged into the PWA, so it is watched as well.
    assert_eq!(
        assets,
        vec![
            assets_dir.clone(),
            index_html.clone(),
            popup_html.clone(),
            bg_js.clone()
        ]
    );
    assert!(
        !assets.contains(&app_dir),
        "web.root = '.' must watch declared assets, not crate root"
    );

    let watch_roots = resolve_watch_roots(&[], &app, &assets);
    let excluded = vec![nativeview_cargo::canonicalize_preserving_missing(
        &app.target_directory,
    )];
    let snap = Live::snapshot(&watch_roots, &assets, &excluded, &[]);
    let mut cache = Live::default();
    cache.adopt_snapshot(snap);

    // Repeated ForceScans on unchanged web asset (both explicit filter & empty filter) return empty!
    assert!(
        cache
            .disk_changed_paths(
                &watch_roots,
                &assets,
                &excluded,
                std::slice::from_ref(&index_html),
            )
            .is_empty()
    );
    assert!(
        cache
            .disk_changed_paths(&watch_roots, &assets, &excluded, &[])
            .is_empty()
    );

    // Editing `app.html` IS detected even on an empty-filter ForceScan.
    fs::write(&index_html, "<html>v2</html>").unwrap();
    let changed = cache.disk_changed_paths(&watch_roots, &assets, &excluded, &[]);
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0], fs::canonicalize(&index_html).unwrap());

    // Adopting the new snapshot clears it cleanly again.
    let snap2 = Live::snapshot(&watch_roots, &assets, &excluded, &[]);
    cache.adopt_snapshot(snap2);
    assert!(
        cache
            .disk_changed_paths(
                &watch_roots,
                &assets,
                &excluded,
                std::slice::from_ref(&index_html),
            )
            .is_empty()
    );

    // Launch artwork can live outside either web root. Shared image paths should
    // be watched once, and an inherited manifest resolves from the parent app.
    let icon = app_dir.join("icon.svg");
    let dark = app_dir.join("dark.png");
    fs::write(&icon, "<svg/>").unwrap();
    fs::write(&dark, b"png").unwrap();
    let source = "[app]\nicon = 'icon.svg'\n[app.splash]\nbackground = '#112233'\nimage = 'icon.svg'\ndark_image = 'dark.png'";
    fs::write(app_dir.join("nativeview.toml"), source).unwrap();
    let leaf = app_dir.join("cdylib");
    fs::create_dir_all(leaf.join("web")).unwrap();
    for root in [".", "web"] {
        let config = NvManifest::parse_toml(&format!("{source}\n[web]\nroot = '{root}'")).unwrap();
        let mut nested = app.clone();
        nested.manifest_dir = leaf.clone();
        let paths = web_asset_watch_paths(&topo, &nested, &config);
        assert_eq!(paths.iter().filter(|p| **p == icon).count(), 1);
        assert!(paths.contains(&dark));
        assert!(!paths.contains(&app_dir) && !paths.contains(&leaf));
        let roots = resolve_watch_roots(&[], &nested, &paths);
        let mut cache = Live::default();
        cache.adopt_snapshot(Live::snapshot(&roots, &paths, &excluded, &[]));
        fs::write(&icon, format!("<svg>{root}</svg>")).unwrap();
        assert_eq!(
            cache.disk_changed_paths(&roots, &paths, &excluded, &[]),
            vec![fs::canonicalize(&icon).unwrap()]
        );
    }

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn dev_bundle_cache_stamp_tracks_binary_plist_and_entitlements() {
    let tmp = make_temp("bundle-stamp");
    let bin = tmp.join("nativeview-skia-shell");
    fs::write(&bin, b"macho-v1").unwrap();

    let s1 = compute_dev_bundle_stamp(
        "Demo",
        "io.github.nativeview.demo.skia",
        &bin,
        "<plist>1</plist>",
        None,
        None,
    )
    .unwrap();
    let s2 = compute_dev_bundle_stamp(
        "Demo",
        "io.github.nativeview.demo.skia",
        &bin,
        "<plist>1</plist>",
        None,
        None,
    )
    .unwrap();
    assert_eq!(
        s1, s2,
        "identical inputs must produce identical bundle stamp"
    );

    let s_plist = compute_dev_bundle_stamp(
        "Demo",
        "io.github.nativeview.demo.skia",
        &bin,
        "<plist>2</plist>",
        None,
        None,
    )
    .unwrap();
    assert_ne!(s1, s_plist, "plist change must invalidate bundle stamp");

    let s_ent = compute_dev_bundle_stamp(
        "Demo",
        "io.github.nativeview.demo.skia",
        &bin,
        "<plist>1</plist>",
        Some("<ent/>"),
        None,
    )
    .unwrap();
    assert_ne!(
        s1, s_ent,
        "entitlements change must invalidate bundle stamp"
    );

    let s_sig = compute_dev_bundle_stamp(
        "Demo",
        "io.github.nativeview.demo.skia",
        &bin,
        "<plist>1</plist>",
        None,
        Some(b"cert-id-v1"),
    )
    .unwrap();
    assert_ne!(
        s1, s_sig,
        "signing identity/profile change must invalidate bundle stamp"
    );

    fs::write(&bin, b"macho-v2-longer").unwrap();
    let s_bin = compute_dev_bundle_stamp(
        "Demo",
        "io.github.nativeview.demo.skia",
        &bin,
        "<plist>1</plist>",
        None,
        None,
    )
    .unwrap();
    assert_ne!(
        s1, s_bin,
        "shell binary change must invalidate bundle stamp"
    );

    let _ = fs::remove_dir_all(&tmp);
}

fn default_dev_opts() -> super::super::DevOptions {
    super::super::DevOptions {
        app_path: None,
        package: None,
        sdk_root: None,
        watch: Vec::new(),
        host: "0.0.0.0".to_owned(),
        port: 8089,
        web: false,
        web_port: 8088,
        no_web: false,
        skia: false,
        shell: None,
        pair: false,
        no_pair: false,
        pair_udp_port: 8091,
        pair_ws_port: 8092,
        pair_token: None,
        auto_ports: false,
        target: None,
        device: None,
        team: None,
        headless: false,
        companion: false,
        companion_target: None,
        no_mdns: false,
    }
}

#[test]
fn dev_subcommand_flag_validation_and_external_workspace_resolution() {
    let wait_act = crate::DevAction::Wait {
        paths: vec![PathBuf::from("src/lib.rs")],
        package: None,
        timeout_ms: 30_000,
        wait_for: super::super::control::WaitForMode::Auto,
        require_host: false,
        json: true,
    };
    let status_act = crate::DevAction::Status {
        package: None,
        json: true,
    };

    assert!(
        super::super::wait::validate_dev_subcommand_flags(&wait_act, &default_dev_opts()).is_ok()
    );

    let mut bad_status_opts = default_dev_opts();
    bad_status_opts.sdk_root = Some(PathBuf::from("/opt/nv"));
    bad_status_opts.port = 9001;
    bad_status_opts.skia = true;
    bad_status_opts.shell = Some("macos".to_owned());
    bad_status_opts.auto_ports = true;
    bad_status_opts.target = Some("ios".to_owned());
    bad_status_opts.companion = true;
    bad_status_opts.companion_target = Some("macos".to_owned());
    bad_status_opts.no_mdns = true;
    let err = super::super::wait::validate_dev_subcommand_flags(&status_act, &bad_status_opts)
        .expect_err("daemon-only flags must be rejected on `nv dev status`");
    for flag in [
        "--sdk-root",
        "--port",
        "--skia",
        "--shell",
        "--auto-ports",
        "--target",
        "--companion",
        "--companion-target",
        "--no-mdns",
        "nv dev status",
    ] {
        assert!(err.contains(flag), "expected '{flag}' in: {err}");
    }

    let mut wait_shell_opts = default_dev_opts();
    wait_shell_opts.shell = Some("gtk".to_owned());
    let wait_shell_err =
        super::super::wait::validate_dev_subcommand_flags(&wait_act, &wait_shell_opts)
            .expect_err("--shell must be rejected on `nv dev wait`");
    assert!(wait_shell_err.contains("--shell"), "got: {wait_shell_err}");
    assert!(
        wait_shell_err.contains("nv dev wait"),
        "got: {wait_shell_err}"
    );

    let tmp = make_temp("dev-client-ws");
    let ext_app = tmp.join("ext-app");
    let ext_src = ext_app.join("src");
    let other_cwd = tmp.join("other-cwd");
    fs::create_dir_all(&ext_src).unwrap();
    fs::create_dir_all(&other_cwd).unwrap();
    fs::write(
        ext_app.join("Cargo.toml"),
        "[workspace]\n[package]\nname=\"ext\"\n",
    )
    .unwrap();
    let edited = ext_src.join("lib.rs");
    fs::write(&edited, "fn main() {}\n").unwrap();

    let (ws_from_wait, target_from_wait) =
        super::super::wait::resolve_dev_client_workspace_dirs_from(
            None,
            std::slice::from_ref(&edited),
            &other_cwd,
        )
        .expect("must resolve external app workspace from first wait path");
    assert_eq!(ws_from_wait, ext_app);
    assert_eq!(target_from_wait, ext_app.join("target"));

    let (ws_from_app, _) =
        super::super::wait::resolve_dev_client_workspace_dirs_from(Some(&ext_app), &[], &other_cwd)
            .expect("must resolve external app workspace from app_path");
    assert_eq!(ws_from_app, ext_app);

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn parses_dev_launch_targets_and_resolves_os_native_desktop_defaults() {
    use super::super::launch::{DevLaunchTarget, resolve_dev_mode_for_os};
    use crate::build::host_cache::HostShell;
    use nativeview_cli::manifest::AndroidShell;

    assert_eq!(DevLaunchTarget::parse("ios").unwrap(), DevLaunchTarget::Ios);
    assert_eq!(
        DevLaunchTarget::parse("iphone").unwrap(),
        DevLaunchTarget::Ios
    );
    assert_eq!(
        DevLaunchTarget::parse("ios-sim").unwrap(),
        DevLaunchTarget::IosSim
    );
    assert_eq!(
        DevLaunchTarget::parse("simulator").unwrap(),
        DevLaunchTarget::IosSim
    );
    assert_eq!(
        DevLaunchTarget::parse("android").unwrap(),
        DevLaunchTarget::Android
    );
    assert_eq!(
        DevLaunchTarget::parse("apk").unwrap(),
        DevLaunchTarget::Android
    );
    assert!(DevLaunchTarget::Android.uses_pairing());
    assert_eq!(
        DevLaunchTarget::parse("android-sim").unwrap(),
        DevLaunchTarget::AndroidSim
    );
    assert_eq!(
        DevLaunchTarget::parse("apksim").unwrap(),
        DevLaunchTarget::AndroidSim
    );
    assert!(DevLaunchTarget::AndroidSim.uses_pairing());
    assert_eq!(
        DevLaunchTarget::parse("desktop").unwrap(),
        DevLaunchTarget::Desktop
    );
    assert_eq!(
        DevLaunchTarget::parse("macos").unwrap(),
        DevLaunchTarget::Macos
    );
    assert_eq!(
        DevLaunchTarget::parse("windows").unwrap(),
        DevLaunchTarget::Windows
    );
    assert_eq!(DevLaunchTarget::parse("gtk").unwrap(), DevLaunchTarget::Gtk);
    assert_eq!(DevLaunchTarget::parse("qt").unwrap(), DevLaunchTarget::Qt);
    assert_eq!(
        DevLaunchTarget::parse("skia").unwrap(),
        DevLaunchTarget::Skia
    );
    assert_eq!(DevLaunchTarget::parse("tui").unwrap(), DevLaunchTarget::Tui);
    assert_eq!(
        DevLaunchTarget::parse(" TUI ").unwrap(),
        DevLaunchTarget::Tui
    );
    assert_eq!(DevLaunchTarget::Tui.label(), "Terminal (tui)");
    assert!(DevLaunchTarget::Tui.is_desktop());
    assert!(!DevLaunchTarget::Tui.uses_pairing());
    assert_eq!(
        DevLaunchTarget::Tui.explicit_desktop_shell(),
        Some(HostShell::Tui)
    );
    assert_eq!(DevLaunchTarget::parse("web").unwrap(), DevLaunchTarget::Web);
    assert!(DevLaunchTarget::parse("bogus").is_err());

    let def = NvManifest::default();
    assert_eq!(
        DevLaunchTarget::Desktop.resolve_desktop_shell_for_os("macos", &def, || HostShell::Gtk),
        Some(HostShell::Macos)
    );
    assert_eq!(
        DevLaunchTarget::Desktop.resolve_desktop_shell_for_os("windows", &def, || HostShell::Gtk),
        Some(HostShell::Windows)
    );
    assert_eq!(
        DevLaunchTarget::Desktop.resolve_desktop_shell_for_os("linux", &def, || HostShell::Qt),
        Some(HostShell::Qt)
    );

    // Bare `nv dev` launches host OS native shell when SDK root is available.
    let mac_default = resolve_dev_mode_for_os(
        false,
        None,
        None,
        false,
        false,
        false,
        false,
        false,
        &def,
        true,
        "macos",
        || HostShell::Skia,
    )
    .unwrap();
    assert_eq!(mac_default.desktop_shell, Some(HostShell::Macos));

    let linux_qt = resolve_dev_mode_for_os(
        false,
        None,
        None,
        false,
        false,
        false,
        false,
        false,
        &def,
        true,
        "linux",
        || HostShell::Qt,
    )
    .unwrap();
    assert_eq!(linux_qt.desktop_shell, Some(HostShell::Qt));

    // `--companion` suppresses compiling a desktop host shell and conflicts with `--no-pair`.
    let companion_mode = resolve_dev_mode_for_os(
        false,
        None,
        None,
        false,
        false,
        false,
        false,
        true,
        &def,
        true,
        "macos",
        || HostShell::Gtk,
    )
    .unwrap();
    assert_eq!(companion_mode.desktop_shell, None);
    assert!(
        resolve_dev_mode_for_os(
            false,
            None,
            None,
            false,
            false,
            false,
            true,
            true,
            &def,
            true,
            "macos",
            || HostShell::Gtk,
        )
        .is_err()
    );

    // `--headless` suppresses desktop preview without failing (`--headless --no-web --auto-ports`).
    let headless = resolve_dev_mode_for_os(
        false,
        None,
        None,
        true,
        false,
        false,
        false,
        false,
        &def,
        true,
        "macos",
        || HostShell::Gtk,
    )
    .unwrap();
    assert_eq!(headless.desktop_shell, None);

    // `--skia` overrides to Skia on every OS.
    let skia = resolve_dev_mode_for_os(
        true,
        None,
        None,
        false,
        false,
        false,
        false,
        false,
        &def,
        true,
        "macos",
        || HostShell::Gtk,
    )
    .unwrap();
    assert_eq!(skia.desktop_shell, Some(HostShell::Skia));

    // Explicit `--shell macos` / `-t desktop` / `-t macos` launch native macOS shell.
    let shell_mac = resolve_dev_mode_for_os(
        false,
        Some("macos"),
        None,
        false,
        false,
        false,
        false,
        false,
        &def,
        true,
        "macos",
        || HostShell::Gtk,
    )
    .unwrap();
    assert_eq!(shell_mac.desktop_shell, Some(HostShell::Macos));

    // Conflicting `--skia --shell macos`, `--headless --skia`, and `--no-pair -t android` fail.
    assert!(
        resolve_dev_mode_for_os(
            true,
            Some("macos"),
            None,
            false,
            false,
            false,
            false,
            false,
            &def,
            true,
            "macos",
            || HostShell::Gtk,
        )
        .is_err()
    );
    assert!(
        resolve_dev_mode_for_os(
            true,
            None,
            None,
            true,
            false,
            false,
            false,
            false,
            &def,
            true,
            "macos",
            || HostShell::Gtk,
        )
        .is_err()
    );
    assert!(
        resolve_dev_mode_for_os(
            false,
            None,
            Some(DevLaunchTarget::Android),
            false,
            false,
            false,
            true,
            false,
            &def,
            true,
            "macos",
            || HostShell::Gtk,
        )
        .is_err()
    );

    // `-t android --shell compose` resolves `android_shell = Some(Compose)` and no desktop preview.
    let android_compose = resolve_dev_mode_for_os(
        false,
        Some("compose"),
        Some(DevLaunchTarget::Android),
        false,
        false,
        false,
        false,
        false,
        &def,
        true,
        "macos",
        || HostShell::Gtk,
    )
    .unwrap();
    assert_eq!(android_compose.desktop_shell, None);
    assert_eq!(android_compose.android_shell, Some(AndroidShell::Compose));

    // `-t tui`, `--shell tui`, and `-t tui --headless` resolve to `HostShell::Tui` on all OSes.
    for os in ["macos", "linux", "windows"] {
        let tui_target = resolve_dev_mode_for_os(
            false,
            None,
            Some(DevLaunchTarget::Tui),
            false,
            false,
            false,
            false,
            false,
            &def,
            true,
            os,
            || HostShell::Gtk,
        )
        .unwrap();
        assert_eq!(tui_target.desktop_shell, Some(HostShell::Tui));
        assert!(tui_target.explicit_desktop);

        let tui_shell = resolve_dev_mode_for_os(
            false,
            Some("tui"),
            None,
            false,
            false,
            false,
            false,
            false,
            &def,
            true,
            os,
            || HostShell::Gtk,
        )
        .unwrap();
        assert_eq!(tui_shell.desktop_shell, Some(HostShell::Tui));

        let tui_headless = resolve_dev_mode_for_os(
            false,
            None,
            Some(DevLaunchTarget::Tui),
            true,
            false,
            false,
            false,
            false,
            &def,
            true,
            os,
            || HostShell::Gtk,
        )
        .unwrap();
        assert_eq!(tui_headless.desktop_shell, Some(HostShell::Tui));
    }

    // Conflicting `--skia -t tui` and `--shell macos -t tui` fail.
    assert!(
        resolve_dev_mode_for_os(
            true,
            None,
            Some(DevLaunchTarget::Tui),
            false,
            false,
            false,
            false,
            false,
            &def,
            true,
            "macos",
            || HostShell::Gtk,
        )
        .is_err()
    );
    assert!(
        resolve_dev_mode_for_os(
            false,
            Some("macos"),
            Some(DevLaunchTarget::Tui),
            false,
            false,
            false,
            false,
            false,
            &def,
            true,
            "macos",
            || HostShell::Gtk,
        )
        .is_err()
    );
}
