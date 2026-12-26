//! Strict `tsc --checkJs` over every browser host module (`packages/modules/<cap>/web/js/host.js`,
//! ADR-018) against its module's freshly generated TypeScript (`Hybrid<Pascal>Host`,
//! `Hybrid<Pascal>Events`, `Create<Pascal>Host`) and `@nativeview/host`: a host file is plain JS
//! that `wasm-bindgen` ships as is, so this is where its types are checked. Each module's
//! `web/js/*.test.mjs` (`node:test`, browser APIs stubbed) runs here too.

mod common;

use std::path::Path;

use nativeview_codegen::{HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec_file};

const TSCONFIG: &str = r#"{
  "compilerOptions": {
    "target": "ES2022",
    "module": "NodeNext",
    "moduleResolution": "NodeNext",
    "customConditions": ["@nativeview/source"],
    "lib": ["ES2024", "DOM"],
    "types": [],
    "strict": true,
    "noEmit": true,
    "allowJs": true,
    "checkJs": true,
    "allowImportingTsExtensions": true,
    "noUncheckedIndexedAccess": true,
    "exactOptionalPropertyTypes": true,
    "noUnusedLocals": true,
    "noUnusedParameters": true,
    "skipLibCheck": false
  },
  "include": ["./*/js/*.js", "./*/ts/*.ts"]
}"#;

#[test]
fn every_web_host_module_type_checks_against_its_generated_interface() {
    let root = common::workspace_root();
    let dir = std::env::temp_dir().join(format!("nv_web_host_js_tsc_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create tsc dir");
    common::ts::prepare_offline_host_ts_pkg(&dir);

    let mut hosts = 0;
    for module in std::fs::read_dir(root.join("packages/modules")).expect("read modules").flatten() {
        let js_dir = module.path().join("web/js");
        if !js_dir.join("host.js").is_file() {
            continue;
        }
        hosts += 1;
        let cap = module.file_name().to_string_lossy().into_owned();
        // Absent for a host that only JavaScript apps use (`updater`).
        let leaf = std::fs::read_to_string(module.path().join("web/src/lib.rs")).unwrap_or_default();
        // `host.js` plus the extra host modules it imports (`files = [..]`).
        let mut files = Vec::new();
        for entry in std::fs::read_dir(&js_dir).expect("read web/js").flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.ends_with(".js") {
                continue;
            }
            let src = std::fs::read_to_string(entry.path()).expect("read host js");
            assert!(src.starts_with("// @ts-check"), "{cap}/web/js/{name} must start with `// @ts-check`");
            // A module listed in `files = [..]` without the marker makes the whole wasm bundle fail
            // to instantiate (`LinkError`) in the browser.
            assert!(
                name == "host.js"
                    || !leaf.contains(&format!("\"/js/{name}\""))
                    || src.contains("export function nvHostModule()"),
                "{cap}/web/js/{name} must export the `nvHostModule` marker"
            );
            files.push((name, src));
        }
        stage_module(&dir, &cap, &module.path(), &files);
    }
    assert!(hosts >= 1, "expected at least the clipboard web host");
    std::fs::write(dir.join("tsconfig.json"), TSCONFIG).expect("write tsconfig");
    common::ts::run_tsc_no_emit(&dir.join("tsconfig.json"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Runs every `packages/modules/<cap>/web/js/*.test.mjs` with `node --test`.
#[test]
fn every_web_host_module_passes_its_node_tests() {
    if !common::require_tool("node") {
        return;
    }
    let root = common::workspace_root();
    let mut files = Vec::new();
    for module in std::fs::read_dir(root.join("packages/modules")).expect("read modules").flatten() {
        let Ok(entries) = std::fs::read_dir(module.path().join("web/js")) else { continue };
        files.extend(
            entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.to_string_lossy().ends_with(".test.mjs")),
        );
    }
    if files.is_empty() {
        return;
    }
    let out = std::process::Command::new("node").arg("--test").args(&files).output().expect("run node --test");
    assert!(
        out.status.success(),
        "node --test {files:?} failed:\n{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// `<dir>/<cap>/js/*.js` beside `<dir>/<cap>/ts/<stem>_hybrid.generated.ts`, mirroring the
/// module's `web/js` + `web/ts` layout the host's imports and JSDoc imports resolve against.
fn stage_module(dir: &Path, cap: &str, module: &Path, files: &[(String, String)]) {
    let spec_path = module.join("src/spec.rs");
    assert!(spec_path.is_file(), "{cap}: web host without src/spec.rs");
    let spec = parse_hybrid_rust_spec_file(&spec_path);
    assert!(spec.is_ok(), "{cap}: parse spec: {:?}", spec.err());
    let spec = spec.expect("checked above");
    let ts = generate_hybrid_target(&spec, HybridTarget::TypeScript).expect("generate TS");
    for file in &ts.files {
        // Regression: surface-only signatures once rendered as `capabilities(surface: bigint, )`.
        assert!(!file.content.contains(", )"), "{cap}: dangling comma in generated TS signature");
    }
    let out = dir.join(cap);
    std::fs::create_dir_all(out.join("js")).expect("create js dir");
    ts.write_to_dir(&out.join("ts")).expect("write generated TS");
    for (name, src) in files {
        std::fs::write(out.join("js").join(name), src).expect("write host js");
    }
}
