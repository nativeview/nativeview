//! Build and inspect the published examples independently of the selected engine.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use nativeview_guest_wasm::validate_guest_artifact;
use wasmparser::{Parser, Payload};

const REQUIRED_EXPORTS: &[&str] = &[
    "memory",
    "nv_guest_abi_info",
    "nv_hybrid_alloc",
    "nv_hybrid_free",
    "nv_guest_create",
    "nv_guest_destroy",
    "nv_guest_render",
    "nv_guest_dispatch",
    "nv_guest_drain_captures",
    "nv_guest_tick",
    "nv_guest_collect_overrides",
    "nv_guest_set_props",
    "nv_guest_snapshot",
    "nv_guest_direct_msg",
    "nv_guest_drain_emitted",
];

/// Honor `CARGO_TARGET_DIR` while isolating nested `cargo` / `nv build` runs
/// under `<target_dir>/guest-wasm-m1-e2e` so they never contend on the outer
/// workspace `.cargo-lock` while other builds run concurrently.
fn isolated_target_dir(workspace_root: &Path) -> PathBuf {
    let base = std::env::var_os("CARGO_TARGET_DIR")
        .and_then(|raw| match raw.to_str() {
            Some(s) => {
                let trimmed = s.trim();
                (!trimmed.is_empty()).then(|| PathBuf::from(trimmed))
            }
            None => (!raw.is_empty()).then(|| PathBuf::from(raw)),
        })
        .map_or_else(
            || workspace_root.join("target"),
            |dir| {
                if dir.is_absolute() {
                    dir
                } else {
                    std::env::current_dir()
                        .map_or_else(|_| workspace_root.join(&dir), |cwd| cwd.join(&dir))
                }
            },
        );
    base.join("guest-wasm-m1-e2e")
}

/// Exercise the same release build as the Companion publication job. The raw
/// Cargo output still contains code removed by the CLI's post-link optimizer.
fn guest(example: &str, filename: &str, override_var: &str) -> Vec<u8> {
    let path = if let Some(path) = std::env::var_os(override_var) {
        PathBuf::from(path)
    } else {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(3)
            .expect("workspace root");
        let target = isolated_target_dir(root);
        let out = target.join(example);
        let status = Command::new("cargo")
            .current_dir(root)
            .env("CARGO_TARGET_DIR", &target)
            .args(["run", "--locked", "-p", "nativeview-cli", "--", "build"])
            .arg(format!("examples/{example}/cdylib"))
            .args(["-t", "wasm-guest", "--release", "--out"])
            .arg(&out)
            .status()
            .expect("invoke nv build for the Companion example");
        assert!(status.success(), "failed to publish {example} guest");
        out.join(filename)
    };
    let bytes = std::fs::read(path).expect("read Companion guest");
    audit_guest_wasm_binary(example, &bytes);
    bytes
}

pub(super) fn kitchen_sink() -> Vec<u8> {
    guest("kitchen-sink", "nativeview_example_kitchen_sink.wasm", "NV_M1_KITCHEN_SINK_WASM")
}

pub(super) fn docs_site() -> &'static [u8] {
    static DOCS: OnceLock<Vec<u8>> = OnceLock::new();
    DOCS.get_or_init(|| {
        guest("nativeview-docs-site", "nativeview_docs_site_cdylib.wasm", "NV_M1_DOCS_SITE_WASM")
    })
}

fn audit_guest_wasm_binary(label: &str, wasm_bytes: &[u8]) {
    // Use the publication checks for imports and bounds. The selected engine subsequently
    // validates and instantiates the module in the running surface.
    validate_guest_artifact(wasm_bytes).expect("valid published guest");
    let mut exports = BTreeSet::new();
    for payload in Parser::new(0).parse_all(wasm_bytes) {
        if let Payload::ExportSection(section) = payload.expect("valid guest section") {
            for export in section {
                exports.insert(export.expect("valid guest export").name);
            }
        }
    }
    for &req in REQUIRED_EXPORTS {
        assert!(
            exports.contains(req),
            "{label}: missing required nv_guest v1 export `{req}` (found: {exports:?})"
        );
    }
}
