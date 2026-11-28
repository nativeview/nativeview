//! End-to-end integration tests for generic `nve prerender`:
//! 1. Builds and prerenders an external standalone temp-dir `NveApp` `cdylib` outside the NVE
//!    workspace via BOTH `--manifest-path` and `--dylib`.
//! 2. Prerenders workspace example apps (`nve-example-kitchen-sink`, `nve-studio-workspace`) via
//!    `--package` with zero compile-time dependency from `nve-cli` on `examples/*`.
//! 3. Validates every emitted `frame0.nve2` via `Frame0File::read_and_validate_bytes` and a cold
//!    `SkiaBackend` `Frame0File::boot_into_replica` DisplayList round-trip.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use nve_abi::SurfaceId;
use nve_backend_skia::{PaintOp, SkiaBackend};
use nve_engine::{Frame0File, Frame0Meta, StoreBackend, StoreWireReplica, Viewport};
use nve_tables::tables::{core_realization_order, core_tables_schema_hash, register_core_tables};

fn nve_bin() -> &'static str {
    env!("CARGO_BIN_EXE_nve")
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..")
        .canonicalize()
        .expect("canonicalize repo root")
}

fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nve-prerender-cli-test-{tag}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn dylib_filename(lib_name: &str) -> String {
    if cfg!(target_os = "macos") {
        format!("lib{lib_name}.dylib")
    } else if cfg!(target_os = "windows") {
        format!("{lib_name}.dll")
    } else {
        format!("lib{lib_name}.so")
    }
}

fn active_target_dir(root: &Path) -> PathBuf {
    match std::env::var_os("CARGO_TARGET_DIR") {
        Some(val) if !val.is_empty() => {
            let p = PathBuf::from(val);
            if p.is_absolute() {
                p
            } else {
                root.join(p)
            }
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
    let raw = fs::read(path).expect("read prerendered frame0.nve2");
    let (footer, payload) = Frame0File::read_and_validate_bytes(
        &raw,
        core_tables_schema_hash(),
        app_build_id,
        env_hash,
    )
    .expect("Frame0File::read_and_validate_bytes must succeed");
    assert!(footer.node_count >= 2, "expected >= 2 nodes, got {}", footer.node_count);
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
        app_build_id,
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

#[test]
fn prerender_external_temp_dir_cdylib_via_manifest_path_and_direct_dylib() {
    let root = repo_root();
    let ext_dir = temp_test_dir("external-app");
    fs::create_dir_all(ext_dir.join("src")).unwrap();

    // Standalone external Cargo project outside the workspace (own `[workspace]` table) using
    // path dependencies to core NVE crates and exporting `nve_get_interface` via `export_nve_app!`.
    let abi_path = root.join("packages/core/abi").display().to_string().replace('\\', "/");
    let store_path = root.join("packages/core/store").display().to_string().replace('\\', "/");
    let tables_path = root.join("packages/core/tables").display().to_string().replace('\\', "/");
    let engine_path = root.join("packages/core/engine").display().to_string().replace('\\', "/");

    let manifest = format!(
        r#"[workspace]

[package]
name = "ext-nve-prerender-fixture"
version = "0.1.0"
edition = "2024"

[lib]
name = "ext_prerender_fixture_lib"
crate-type = ["cdylib"]

[dependencies]
nve-abi = {{ path = "{abi_path}" }}
nve-store = {{ path = "{store_path}" }}
nve-tables = {{ path = "{tables_path}" }}
nve-engine = {{ path = "{engine_path}" }}

[profile.dev]
opt-level = 0
debug = 1

[profile.dev.package."*"]
opt-level = 2
debug = 0
"#
    );
    fs::write(ext_dir.join("Cargo.toml"), manifest).unwrap();
    // Share the workspace's lockfile and target dir so Cargo reuses already-compiled core crates.
    let _ = fs::copy(root.join("Cargo.lock"), ext_dir.join("Cargo.lock"));

    let lib_rs = r#"use nve_abi::{FrameId, LayoutEvent, SurfaceId, ValidatedEvents, ROOT_NODE_ID};
use nve_engine::NveApp;
use nve_store::wire::WireEncoder;
use nve_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nve_tables::tables::{register_core_tables, Layout, TextContent, Visual};

pub struct ExternalFixtureApp {
    viewport_w: u32,
    viewport_h: u32,
    frame_buf: Vec<u8>,
}

impl NveApp for ExternalFixtureApp {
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

nve_engine::export_nve_app!(ExternalFixtureApp);
"#;
    fs::write(ext_dir.join("src/lib.rs"), lib_rs).unwrap();

    let shared_target = active_target_dir(&root);
    let out_manifest = ext_dir.join("frame0-manifest.nve2");
    let manifest_path = ext_dir.join("Cargo.toml");

    // 1. Prerender external app via `--manifest-path` (custom `[lib] name` differs from package name!).
    let output = Command::new(nve_bin())
        .current_dir(&ext_dir)
        .env("CARGO_TARGET_DIR", &shared_target)
        .args(["prerender", "--manifest-path"])
        .arg(&manifest_path)
        .args([
            "--out",
            out_manifest.to_str().expect("utf8 out path"),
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
        .expect("run nve prerender --manifest-path");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "nve prerender --manifest-path failed:\nstdout: {stdout}\nstderr: {stderr}"
    );
    verify_frame0_boots_into_skia(
        &out_manifest,
        640.0,
        480.0,
        77,
        99,
        "External App Frame 0 (640x480)",
    );

    // 2. Prerender the exact same compiled external `cdylib` directly via `--dylib` (zero Cargo build).
    let built_dylib = shared_target
        .join("debug")
        .join(dylib_filename("ext_prerender_fixture_lib"));
    assert!(
        built_dylib.is_file(),
        "expected built external cdylib at {}",
        built_dylib.display()
    );
    let out_direct = ext_dir.join("frame0-direct.nve2");
    let output2 = Command::new(nve_bin())
        .current_dir(&ext_dir)
        .args(["prerender", "--dylib"])
        .arg(&built_dylib)
        .args([
            "--out",
            out_direct.to_str().expect("utf8 out path"),
            "--width",
            "393",
            "--height",
            "852",
        ])
        .output()
        .expect("run nve prerender --dylib");
    let stdout2 = String::from_utf8_lossy(&output2.stdout);
    let stderr2 = String::from_utf8_lossy(&output2.stderr);
    assert!(
        output2.status.success(),
        "nve prerender --dylib failed:\nstdout: {stdout2}\nstderr: {stderr2}"
    );
    verify_frame0_boots_into_skia(
        &out_direct,
        393.0,
        852.0,
        0,
        0,
        "External App Frame 0 (393x852)",
    );

    let _ = fs::remove_dir_all(&ext_dir);
}

#[test]
fn prerender_workspace_example_packages_dynamically_via_package_flag() {
    let root = repo_root();
    let out_dir = temp_test_dir("workspace-examples");

    for (pkg, expected_text) in [
        ("nve-example-kitchen-sink", "NVE Kitchen Sink"),
        ("nve-studio-workspace", "AETHER"),
    ] {
        let out_file = out_dir.join(format!("{pkg}.nve2"));
        let output = Command::new(nve_bin())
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
            .expect("run nve prerender --package");
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success(),
            "nve prerender --package {pkg} failed:\nstdout: {stdout}\nstderr: {stderr}"
        );
        verify_frame0_boots_into_skia(&out_file, 1280.0, 800.0, 0, 0, expected_text);
    }

    let _ = fs::remove_dir_all(&out_dir);
}
