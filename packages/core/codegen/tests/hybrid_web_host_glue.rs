//! End-to-end test of generated `export_<snake>_web_host!` bindings (ADR-018): a `wasm32` cdylib
//! (`fixtures/web_host_glue/lib.rs`) binds the real clipboard spec to the shipped
//! `packages/modules/clipboard/web/js/host.js` and the system-env spec (structs, enums,
//! events) to a mock host, runs through `wasm-bindgen --target web`, and is driven on Node with a
//! mocked `navigator.clipboard` / `window` (`fixtures/web_host_glue/driver.mjs`): sync calls, thrown
//! `{ code }` errors, NUL rejection, the DOM paste listener, async settle / reject / cancel through
//! the shared token table, struct + enum marshaling in both directions with range validation, and
//! events into a recording `NvDirectEventSink`; plus the `glue_fixture` spec (`fixtures/web_host_glue/
//! spec.rs`): bytes a host keeps are a copy, surface-scoped events, `f32`, wrong-typed returns are
//! `Codec`, a throwing factory is a status, and a `#[batchable]` host executes per op; plus app-scene
//! (`fixtures/web_host_glue/app_scene.{rs,mjs}`): `WebAppScene` over the shipped
//! `packages/modules/app-scene/web/js/host.js` on a fake DOM (popovers, `window.open`, Document PiP,
//! badges, displays, browser-side closes, a second wasm instance in an extension popup), the
//! `initial_props` a host keeps are a copy, and the per-call cost against the replaced glue.

mod common;

use std::path::Path;
use std::process::Command;

const LIB_RS: &str = include_str!("fixtures/web_host_glue/lib.rs");
const SYSTEM_ENV_HOST_JS: &str = include_str!("fixtures/web_host_glue/system_env_host.js");
const DRIVER_MJS: &str = include_str!("fixtures/web_host_glue/driver.mjs");
const FIXTURE_SPEC_RS: &str = include_str!("fixtures/web_host_glue/spec.rs");
const FIXTURE_HOST_JS: &str = include_str!("fixtures/web_host_glue/fixture_host.js");
const FIXTURE_EXTRA_JS: &str = include_str!("fixtures/web_host_glue/fixture_extra.js");
const APP_SCENE_RS: &str = include_str!("fixtures/web_host_glue/app_scene.rs");
const APP_SCENE_MJS: &str = include_str!("fixtures/web_host_glue/app_scene.mjs");
const APP_SCENE_KEEP_HOST_JS: &str = include_str!("fixtures/web_host_glue/app_scene_keep_host.js");

fn run(cmd: &mut Command, what: &str) {
    let out = cmd.output().unwrap_or_else(|e| panic!("run {what}: {e}"));
    assert!(
        out.status.success(),
        "{what} failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn generated_web_host_glue_runs_clipboard_and_system_env_on_node() {
    if !common::require_tool("node") || !common::require_tool("wasm-bindgen") {
        return;
    }
    let root = common::workspace_root();
    let dir = std::env::temp_dir().join(format!("nv_web_host_glue_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).expect("create crate dir");
    let path = |rel: &str| root.join(rel).display().to_string();
    std::fs::write(
        dir.join("Cargo.toml"),
        format!(
            "[package]\nname = \"nv-glue-e2e\"\nversion = \"0.0.0\"\nedition = \"2024\"\npublish = false\n\n\
             [lib]\ncrate-type = [\"cdylib\"]\n\n[dependencies]\n\
             nativeview-abi = {{ path = \"{}\" }}\n\
             nativeview-app-scene = {{ path = \"{}\" }}\n\
             nativeview-app-scene-web = {{ path = \"{}\" }}\n\
             nativeview-clipboard = {{ path = \"{}\", default-features = false }}\n\
             nativeview-system-env = {{ path = \"{}\", default-features = false }}\n\
             nativeview-hybrid-web = {{ path = \"{}\" }}\n\
             glue-fixture = {{ path = \"fixture\" }}\n\
             wasm-bindgen = \"=0.2.130\"\n\n[workspace]\nmembers = [\"fixture\"]\n",
            path("packages/core/abi"),
            path("packages/modules/app-scene"),
            path("packages/modules/app-scene/web"),
            path("packages/modules/clipboard"),
            path("packages/modules/system-env"),
            path("packages/framework/hybrid-web"),
        ),
    )
    .expect("write Cargo.toml");
    std::fs::copy(root.join("Cargo.lock"), dir.join("Cargo.lock")).expect("copy Cargo.lock");
    std::fs::write(dir.join("src/lib.rs"), LIB_RS).expect("write lib.rs");
    std::fs::write(dir.join("src/app_scene.rs"), APP_SCENE_RS).expect("write app_scene.rs");
    std::fs::write(dir.join("app_scene.mjs"), APP_SCENE_MJS).expect("write app_scene.mjs");
    std::fs::write(dir.join("app_scene_keep_host.js"), APP_SCENE_KEEP_HOST_JS).expect("write app_scene_keep_host.js");
    std::fs::create_dir_all(dir.join("fixture/src")).expect("create fixture crate");
    std::fs::write(
        dir.join("fixture/Cargo.toml"),
        format!(
            "[package]\nname = \"glue-fixture\"\nversion = \"0.0.0\"\nedition = \"2024\"\npublish = false\n\n[dependencies]\n\
             nativeview-abi = {{ path = \"{}\" }}\nnativeview-hybrid-macros = {{ path = \"{}\" }}\n",
            path("packages/core/abi"),
            path("packages/core/hybrid-macros"),
        ),
    )
    .expect("write fixture Cargo.toml");
    std::fs::write(dir.join("fixture/src/lib.rs"), FIXTURE_SPEC_RS).expect("write fixture spec");
    std::fs::write(dir.join("fixture_host.js"), FIXTURE_HOST_JS).expect("write fixture host");
    std::fs::write(dir.join("fixture_extra.js"), FIXTURE_EXTRA_JS).expect("write fixture extra module");
    std::fs::copy(
        root.join("packages/modules/clipboard/web/js/host.js"),
        dir.join("clipboard_host.js"),
    )
    .expect("copy clipboard_host.js");
    std::fs::write(dir.join("system_env_host.js"), SYSTEM_ENV_HOST_JS).expect("write system_env_host.js");
    std::fs::write(dir.join("driver.mjs"), DRIVER_MJS).expect("write driver.mjs");

    // One target dir per checkout: parallel worktrees must never bind each other's wasm.
    let key = nativeview_hash::xxh64(root.to_string_lossy().as_bytes(), 0);
    let target = std::env::temp_dir().join(format!("nv_web_host_glue_target_{key:016x}"));
    run(
        Command::new("cargo")
            .current_dir(&dir)
            .args(["build", "--offline", "--release", "--target", "wasm32-unknown-unknown", "--target-dir"])
            .arg(&target),
        "cargo build (wasm32 glue crate)",
    );
    let wasm = target.join("wasm32-unknown-unknown/release/nv_glue_e2e.wasm");
    run(
        Command::new("wasm-bindgen")
            .args(["--target", "web", "--no-typescript", "--out-dir"])
            .arg(dir.join("pkg"))
            .arg(&wasm),
        "wasm-bindgen",
    );
    assert_snippet(&dir.join("pkg/snippets"), "clipboard_host.js");
    assert_snippet(&dir.join("pkg/snippets"), "fixture_extra.js");

    let out = Command::new("node").arg(dir.join("driver.mjs")).output().expect("run node");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && stdout.contains("E2E_OK"),
        "web host glue driver failed:\nstdout:\n{stdout}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    for line in stdout.lines().filter(|l| l.starts_with("BENCH ")) {
        println!("{line}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// `wasm-bindgen` ships every `module = "/…"` host file under `pkg/snippets/<crate>-<hash>/`, which
/// `nv build` / `nv dev` copy with the rest of `pkg/`.
fn assert_snippet(snippets: &Path, file: &str) {
    let found = std::fs::read_dir(snippets)
        .expect("pkg/snippets exists")
        .flatten()
        .any(|d| d.path().join(file).is_file());
    assert!(found, "{file} shipped under {}", snippets.display());
}
