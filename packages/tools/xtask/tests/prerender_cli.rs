//! End-to-end integration tests for generic `nv prerender`:
//! 1. Builds and prerenders an external standalone temp-dir `NvApp` `cdylib` outside the NV
//!    workspace from an unrelated `cwd` (verifying external `.cargo/config.toml` resolution),
//!    via direct `--dylib`, AND with an explicit isolated custom `CARGO_TARGET_DIR` + `--release`.
//! 2. Verifies failure paths against REAL compiled `cdylib`s: missing `nv_get_interface` entry
//!    (`MissingEntry`) and an `NvApp::render()` panic (empty Frame-0 payload rejected).
//! 3. Prerenders workspace example apps (`nativeview-example-kitchen-sink`, `nativeview-studio-workspace`) via
//!    `--package` with zero compile-time dependency from `nativeview-cli` on `examples/*`.
//! 4. Validates every emitted `frame0.nv02` via `Frame0File::read_and_validate_bytes` and a cold
//!    `SkiaBackend` `Frame0File::boot_into_replica` DisplayList round-trip (including both
//!    `PaintOp::DrawText` and `PaintOp::DrawParagraph`).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use nativeview_abi::SurfaceId;
use nativeview_backend_skia::{PaintOp, SkiaBackend};
use nativeview_engine::{Frame0File, Frame0Meta, StoreBackend, StoreWireReplica, Viewport};
use nativeview_tables::tables::{core_realization_order, core_tables_schema_hash, register_core_tables};

fn nv_bin() -> &'static str {
    env!("CARGO_BIN_EXE_nativeview-xtask")
}

fn repo_root() -> PathBuf {
    // Not `canonicalize`: Windows answers with a verbatim path (`\\?\C:\dir`), which Cargo rejects in
    // the manifests these tests write.
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .expect("the crate lives in packages/tools/xtask")
        .to_path_buf()
}

fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nv-prerender-cli-test-{tag}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn dylib_filename(lib_name: &str) -> String {
    let normalized = lib_name.replace('-', "_");
    format!(
        "{}{normalized}{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_SUFFIX
    )
}

fn active_target_dir(root: &Path) -> PathBuf {
    let cwd = std::env::current_dir().unwrap_or_else(|_| root.to_path_buf());
    match std::env::var_os("CARGO_TARGET_DIR") {
        Some(val) if !val.is_empty() => {
            let p = PathBuf::from(val);
            if p.is_absolute() { p } else { cwd.join(p) }
        }
        _ => root.join("target"),
    }
}

fn verify_frame0_boots_into_skia(
    path: &Path,
    width: f32,
    height: f32,
    app_build_id: u64,
    env_hash: u64,
    expected_text: &str,
) {
    register_core_tables();
    let raw = fs::read(path).expect("read prerendered frame0.nv02");
    let (footer, payload) = Frame0File::read_and_validate_bytes(
        &raw,
        core_tables_schema_hash(),
        app_build_id,
        env_hash,
    )
    .expect("Frame0File::read_and_validate_bytes must succeed");
    assert!(
        footer.node_count >= 2,
        "expected >= 2 nodes, got {}",
        footer.node_count
    );
    assert!(!payload.is_empty());

    // Mismatched metadata must be rejected.
    assert!(
        Frame0File::read_and_validate_bytes(
            &raw,
            core_tables_schema_hash(),
            app_build_id.wrapping_add(1),
            env_hash,
        )
        .is_err()
    );

    let meta = Frame0Meta {
        table_schema_hash: core_tables_schema_hash(),
        app_build_id: nativeview_engine::AppBuildId(app_build_id),
        env_hash,
    };
    let mut skia = SkiaBackend::new();
    skia.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width,
            height,
            scale_factor: 1.0,
        },
    );
    let mut replica = StoreWireReplica::new(skia, core_realization_order());
    let (boot_footer, _) =
        Frame0File::boot_into_replica(path, meta, &mut replica).expect("skia boot_into_replica");
    assert_eq!(boot_footer.node_count, footer.node_count);

    let dl = replica.backend_mut().materialize_display_list();
    assert!(!dl.ops.is_empty(), "expected non-empty Skia DisplayList");
    let has_text = dl.ops.iter().any(|op| match op {
        PaintOp::DrawText { text, .. } => text.contains(expected_text),
        PaintOp::DrawParagraph { paragraph, .. } => paragraph.text.contains(expected_text),
        _ => false,
    });
    assert!(
        has_text,
        "expected '{expected_text}' in Skia DisplayList for {}",
        path.display()
    );
}

fn write_external_nv_app_manifest(root: &Path, dir: &Path, pkg_name: &str, lib_name: &str) {
    let abi_path = root.join("packages/core/abi").display().to_string().replace('\\', "/");
    let store_path = root.join("packages/core/store").display().to_string().replace('\\', "/");
    let tables_path = root.join("packages/core/tables").display().to_string().replace('\\', "/");
    let engine_path = root.join("packages/core/engine").display().to_string().replace('\\', "/");

    let manifest = format!(
        r#"[workspace]

[package]
name = "{pkg_name}"
version = "0.1.0"
edition = "2024"

[lib]
name = "{lib_name}"
crate-type = ["cdylib"]

[dependencies]
nativeview-abi = {{ path = "{abi_path}" }}
nativeview-store = {{ path = "{store_path}" }}
nativeview-tables = {{ path = "{tables_path}" }}
nativeview-engine = {{ path = "{engine_path}" }}

[profile.dev]
opt-level = 0
debug = 1

[profile.dev.package."*"]
opt-level = 2
debug = 0

[profile.release]
opt-level = 1
debug = 0
lto = false
codegen-units = 16
"#
    );
    fs::write(dir.join("Cargo.toml"), manifest).expect("write external fixture Cargo.toml");
    let _ = fs::copy(root.join("Cargo.lock"), dir.join("Cargo.lock"));
}

#[test]
fn prerender_external_cdylib_from_outside_cwd_config_toml_isolated_target_release_and_dylib() {
    let root = repo_root();
    let ext_dir = temp_test_dir("external-app");
    let outside_cwd = temp_test_dir("outside-cwd");
    fs::create_dir_all(ext_dir.join("src")).unwrap();
    fs::create_dir_all(ext_dir.join(".cargo")).unwrap();
    write_external_nv_app_manifest(
        &root,
        &ext_dir,
        "ext-nv-prerender-fixture",
        "ext_prerender_fixture_lib",
    );
    // External project `.cargo/config.toml` redirects target-dir to `cfg-target`; invoking from
    // `outside_cwd` proves `nv prerender --manifest-path` sets `.current_dir(manifest_dir)`.
    fs::write(
        ext_dir.join(".cargo/config.toml"),
        "[build]\ntarget-dir = \"cfg-target\"\n",
    )
    .unwrap();

    let lib_rs = r#"use nativeview_abi::{FrameId, LayoutEvent, SurfaceId, ValidatedEvents, ROOT_NODE_ID};
use nativeview_engine::NvApp;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{register_core_tables, Layout, TextContent, Visual};

pub struct ExternalFixtureApp {
    viewport_w: u32,
    viewport_h: u32,
    frame_buf: Vec<u8>,
}

impl NvApp for ExternalFixtureApp {
    fn create(_surface_id: SurfaceId) -> Self {
        register_core_tables();
        Self {
            viewport_w: 0,
            viewport_h: 0,
            frame_buf: Vec::new(),
        }
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        let mut changed = false;
        for ev in events.iter() {
            if ev.layout_event() == Some(LayoutEvent::Layout)
                && ev.node() == ROOT_NODE_ID
                && ev.width() > 0.0
                && ev.height() > 0.0
            {
                self.viewport_w = ev.width().round() as u32;
                self.viewport_h = ev.height().round() as u32;
                changed = true;
            }
        }
        changed
    }

    fn render(&mut self, _frame_id: FrameId) -> &[u8] {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let label_id = NodeId::new(ROOT_NODE_ID.raw() + 1, 0);
        {
            let mut tx = store.tx();
            let _ = tx.create_at(NodeId::ROOT);
            tx.set(NodeId::ROOT, Layout::WIDTH, Length::percent(100.0));
            tx.set(NodeId::ROOT, Layout::HEIGHT, Length::percent(100.0));
            tx.set(NodeId::ROOT, Visual::BACKGROUND, Rgba::rgb(15, 23, 42));

            let _ = tx.create_at(label_id);
            tx.set(label_id, Layout::WIDTH, Length::points(320.0));
            tx.set(label_id, Layout::HEIGHT, Length::points(40.0));
            tx.set_str(
                label_id,
                TextContent::TEXT,
                &format!("External App Frame 0 ({}x{})", self.viewport_w, self.viewport_h),
            );
            tx.set_children(NodeId::ROOT, &[label_id]);
            tx.commit_into(&mut changes);
        }
        self.frame_buf.clear();
        WireEncoder::default().encode(&store, &changes, &mut self.frame_buf);
        &self.frame_buf
    }
}

nativeview_engine::export_nv_app!(ExternalFixtureApp);
"#;
    fs::write(ext_dir.join("src/lib.rs"), lib_rs).unwrap();

    let manifest_path = ext_dir.join("Cargo.toml");
    let out_config = outside_cwd.join("frame0-outside-cwd.nv02");

    // 1. Invoke `--manifest-path` from `outside_cwd` (outside the external project!) with
    //    `CARGO_TARGET_DIR` unset so `<ext_dir>/.cargo/config.toml` (`cfg-target`) must apply.
    let output = Command::new(nv_bin())
        .current_dir(&outside_cwd)
        .env_remove("CARGO_TARGET_DIR")
        .args(["prerender", "--manifest-path"])
        .arg(&manifest_path)
        .args([
            "--out",
            out_config.to_str().expect("utf8 out path"),
            "--width",
            "640",
            "--height",
            "480",
            "--scale",
            "2",
            "--app-build-id",
            "77",
            "--env-hash",
            "99",
        ])
        .output()
        .expect("run nv prerender --manifest-path from outside cwd");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "nv prerender --manifest-path from outside cwd failed:\nstdout: {stdout}\nstderr: {stderr}"
    );
    let cfg_dylib = ext_dir
        .join("cfg-target")
        .join("debug")
        .join(dylib_filename("ext_prerender_fixture_lib"));
    assert!(
        cfg_dylib.is_file(),
        "expected external .cargo/config.toml target-dir artifact at {}",
        cfg_dylib.display()
    );
    verify_frame0_boots_into_skia(
        &out_config,
        640.0,
        480.0,
        77,
        99,
        "External App Frame 0 (640x480)",
    );

    // 2. Direct `--dylib` against the built external cdylib (zero Cargo build).
    let out_direct = outside_cwd.join("frame0-direct.nv02");
    let output2 = Command::new(nv_bin())
        .current_dir(&outside_cwd)
        .args(["prerender", "--dylib"])
        .arg(&cfg_dylib)
        .args([
            "--out",
            out_direct.to_str().expect("utf8 out path"),
            "--width",
            "393",
            "--height",
            "852",
        ])
        .output()
        .expect("run nv prerender --dylib");
    assert!(
        output2.status.success(),
        "nv prerender --dylib failed:\nstderr: {}",
        String::from_utf8_lossy(&output2.stderr)
    );
    verify_frame0_boots_into_skia(
        &out_direct,
        393.0,
        852.0,
        0,
        0,
        "External App Frame 0 (393x852)",
    );

    // 3. Explicit isolated custom `CARGO_TARGET_DIR` (distinct from workspace target dir) + `--release`.
    let isolated_target = outside_cwd.join("isolated-release-target");
    let out_release = outside_cwd.join("frame0-release.nv02");
    let output3 = Command::new(nv_bin())
        .current_dir(&outside_cwd)
        .env("CARGO_TARGET_DIR", &isolated_target)
        .args(["prerender", "--manifest-path"])
        .arg(&manifest_path)
        .args([
            "--release",
            "--out",
            out_release.to_str().expect("utf8 out path"),
            "--width",
            "800",
            "--height",
            "600",
            "--app-build-id",
            "42",
            "--env-hash",
            "84",
        ])
        .output()
        .expect("run nv prerender --release with isolated CARGO_TARGET_DIR");
    let stdout3 = String::from_utf8_lossy(&output3.stdout);
    let stderr3 = String::from_utf8_lossy(&output3.stderr);
    assert!(
        output3.status.success(),
        "nv prerender --release with isolated CARGO_TARGET_DIR failed:\nstdout: {stdout3}\nstderr: {stderr3}"
    );
    let release_dylib = isolated_target
        .join("release")
        .join(dylib_filename("ext_prerender_fixture_lib"));
    assert!(
        release_dylib.is_file(),
        "expected release cdylib in isolated target dir at {}",
        release_dylib.display()
    );
    verify_frame0_boots_into_skia(
        &out_release,
        800.0,
        600.0,
        42,
        84,
        "External App Frame 0 (800x600)",
    );

    let _ = fs::remove_dir_all(&ext_dir);
    let _ = fs::remove_dir_all(&outside_cwd);
}

#[test]
fn prerender_rejects_cdylib_missing_entry_and_panicking_render_cleanly() {
    let root = repo_root();
    let shared_target = active_target_dir(&root);

    // (c) Real cdylib missing `nv_get_interface` (`MissingEntry`).
    let no_entry_dir = temp_test_dir("missing-entry");
    fs::create_dir_all(no_entry_dir.join("src")).unwrap();
    fs::write(
        no_entry_dir.join("Cargo.toml"),
        r#"[workspace]

[package]
name = "ext-missing-entry"
version = "0.1.0"
edition = "2024"

[lib]
name = "ext_missing_entry"
crate-type = ["cdylib"]
"#,
    )
    .unwrap();
    fs::write(
        no_entry_dir.join("src/lib.rs"),
        "#[unsafe(no_mangle)]\npub extern \"C\" fn unrelated_symbol() -> u32 { 42 }\n",
    )
    .unwrap();

    let out_missing = no_entry_dir.join("should-not-exist.nv02");
    let missing_out = Command::new(nv_bin())
        .current_dir(&no_entry_dir)
        .env("CARGO_TARGET_DIR", &shared_target)
        .args(["prerender", "--manifest-path"])
        .arg(no_entry_dir.join("Cargo.toml"))
        .args(["--out", out_missing.to_str().expect("utf8 out path")])
        .output()
        .expect("run prerender on missing-entry cdylib");
    let missing_stderr = String::from_utf8_lossy(&missing_out.stderr);
    assert!(
        !missing_out.status.success(),
        "cdylib without nv_get_interface must fail"
    );
    assert!(
        missing_stderr.contains("failed to load cdylib")
            && missing_stderr.contains("nv_get_interface"),
        "expected MissingEntry / nv_get_interface diagnostic, got:\n{missing_stderr}"
    );
    assert!(!out_missing.exists(), "failed prerender must not write output");

    // (d) Real cdylib that panics inside `NvApp::render()` (caught at FFI -> empty payload -> Err).
    let panic_dir = temp_test_dir("panic-render");
    fs::create_dir_all(panic_dir.join("src")).unwrap();
    write_external_nv_app_manifest(
        &root,
        &panic_dir,
        "ext-panic-render",
        "ext_panic_render",
    );
    fs::write(
        panic_dir.join("src/lib.rs"),
        r#"use nativeview_abi::{FrameId, SurfaceId, ValidatedEvents};
use nativeview_engine::NvApp;

pub struct PanickingApp;

impl NvApp for PanickingApp {
    fn create(_surface_id: SurfaceId) -> Self {
        Self
    }

    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
        false
    }

    fn render(&mut self, _frame_id: FrameId) -> &[u8] {
        panic!("intentional render panic for prerender error-path test");
    }
}

nativeview_engine::export_nv_app!(PanickingApp);
"#,
    )
    .unwrap();

    let out_panic = panic_dir.join("panic-out.nv02");
    let panic_out = Command::new(nv_bin())
        .current_dir(&panic_dir)
        .env("CARGO_TARGET_DIR", &shared_target)
        .args(["prerender", "--manifest-path"])
        .arg(panic_dir.join("Cargo.toml"))
        .args(["--out", out_panic.to_str().expect("utf8 out path")])
        .output()
        .expect("run prerender on panicking cdylib");
    let panic_stderr = String::from_utf8_lossy(&panic_out.stderr);
    assert!(
        !panic_out.status.success(),
        "cdylib panicking in render() must fail prerender"
    );
    assert!(
        panic_stderr.contains("empty Frame-0 payload"),
        "expected empty Frame-0 payload diagnostic after FFI catch_unwind, got:\n{panic_stderr}"
    );
    assert!(!out_panic.exists(), "panicking render must not write output");

    let _ = fs::remove_dir_all(&no_entry_dir);
    let _ = fs::remove_dir_all(&panic_dir);
}

#[test]
fn prerender_workspace_example_packages_dynamically_via_package_flag() {
    let root = repo_root();
    let out_dir = temp_test_dir("workspace-examples");

    for (pkg, expected_text) in [
        ("nativeview-example-kitchen-sink", "NV Kitchen Sink"),
        ("nativeview-studio-workspace", "AETHER"),
    ] {
        let out_file = out_dir.join(format!("{pkg}.nv02"));
        let output = Command::new(nv_bin())
            .current_dir(&root)
            .args([
                "prerender",
                "--package",
                pkg,
                "--out",
                out_file.to_str().expect("utf8 out path"),
                "--width",
                "1280",
                "--height",
                "800",
            ])
            .output()
            .expect("run nv prerender --package");
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success(),
            "nv prerender --package {pkg} failed:\nstdout: {stdout}\nstderr: {stderr}"
        );
        verify_frame0_boots_into_skia(&out_file, 1280.0, 800.0, 0, 0, expected_text);
    }

    let _ = fs::remove_dir_all(&out_dir);
}
