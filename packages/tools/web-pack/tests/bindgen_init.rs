//! `wasm-bindgen --target web` glue through the packer:
//! - `bindgen_web` on a real `wasm32` crate, packed by `pack_web_bundle`: a bare `init()` loads
//!   the hashed `.wasm` and the export runs in Node.
//! - The 0.2.130 default-init shape through `bundle_esm_entry`: a bare `init()` still fetches the
//!   rewritten hashed `.wasm` URL after flattening, split-loader wrapping, and minification.
//! - `pack_web_bundle` refuses glue generated without that URL.
#![cfg(test)]

use std::collections::BTreeMap;
use std::fs;
use std::process::Command;

use std::path::{Path, PathBuf};

use nativeview_web_pack::bindgen::{BindgenOptions, bindgen_web};
use nativeview_web_pack::js_bundle::{JsBundleOptions, WasmUrlRewrite, bundle_esm_entry};
use nativeview_web_pack::{BundleInput, PackOptions, pack_web_bundle};

/// The loader `wasm-bindgen-cli-support` 0.2.130 emits for `OutputMode::Web` (memory views and
/// imports trimmed to what the loader touches).
const BINDGEN_WEB_ENTRY: &str = r#"
let wasmModule, wasmInstance, wasm;
function __wbg_get_imports() { return { env: {} }; }
function __wbg_finalize_init(instance, module) {
    wasmInstance = instance;
    wasm = instance.exports;
    wasmModule = module;
    return wasm;
}

async function __wbg_load(module, imports) {
    if (typeof Response === 'function' && module instanceof Response) {
        const bytes = await module.arrayBuffer();
        return await WebAssembly.instantiate(bytes, imports);
    } else {
        const instance = await WebAssembly.instantiate(module, imports);
        if (instance instanceof WebAssembly.Instance) {
            return { instance, module };
        } else {
            return instance;
        }
    }
}

function initSync(module) {
    if (wasm !== undefined) return wasm;
    if (module !== undefined) {
        if (Object.getPrototypeOf(module) === Object.prototype) {
            ({module} = module)
        } else {
            console.warn('using deprecated parameters for `initSync()`; pass a single object instead')
        }
    }
    const imports = __wbg_get_imports();
    if (!(module instanceof WebAssembly.Module)) {
        module = new WebAssembly.Module(module);
    }
    const instance = new WebAssembly.Instance(module, imports);
    return __wbg_finalize_init(instance, module);
}

let __wbg_init_promise;
async function __wbg_init(module_or_path) {
    if (wasm !== undefined) return wasm;
    if (__wbg_init_promise === undefined) {
        __wbg_init_promise = __wbg_init_once(module_or_path);
        __wbg_init_promise.catch(() => { __wbg_init_promise = undefined; });
    }
    return __wbg_init_promise;
}

async function __wbg_init_once(module_or_path) {
    if (module_or_path !== undefined) {
        if (Object.getPrototypeOf(module_or_path) === Object.prototype) {
            ({module_or_path} = module_or_path)
        } else {
            console.warn('using deprecated parameters for the initialization function; pass a single object instead')
        }
    }

    if (module_or_path === undefined) {
        module_or_path = new URL('app_bg.wasm', import.meta.url);
    }
    const imports = __wbg_get_imports();

    if (typeof module_or_path === 'string' || (typeof Request === 'function' && module_or_path instanceof Request) || (typeof URL === 'function' && module_or_path instanceof URL)) {
        module_or_path = fetch(module_or_path);
    }

    const { instance, module } = await __wbg_load(await module_or_path, imports);

    return __wbg_finalize_init(instance, module);
}

export { initSync, __wbg_init as default };
"#;

/// Bundles the bindgen entry and returns the file name a bare `init()` fetches (`None` without
/// Node on `PATH`).
fn fetched_by_bare_init(minify: bool, split: bool) -> Option<String> {
    let tmp = tempfile::tempdir().expect("tempdir");
    let entry_js = tmp.path().join("app.js");
    fs::write(&entry_js, BINDGEN_WEB_ENTRY).expect("write entry");
    let mut wasm_split_chunks = BTreeMap::new();
    if split {
        wasm_split_chunks.insert("projects".to_owned(), "chunk_projects.0123456789ab.wasm".to_owned());
    }
    let bundled = bundle_esm_entry(
        &entry_js,
        &JsBundleOptions {
            minify,
            wasm_rewrite: Some(WasmUrlRewrite {
                from_filename: "app_bg.wasm".into(),
                to_url: "app.1234567890ab.wasm".into(),
            }),
            wasm_split_chunks,
            wasm_split_chunk_sri: BTreeMap::new(),
            ..JsBundleOptions::default()
        },
    )
    .expect("bundle");
    assert_eq!(bundled.wasm_urls_rewritten, 1, "minify={minify} split={split}");
    let out = tmp.path().join("out.mjs");
    fs::write(&out, &bundled.code).expect("write out.mjs");
    let script = format!(
        r#"globalThis.fetch = (u) => Promise.reject(new Error("FETCH " + String(u).split("/").pop()));
const {{ default: init }} = await import({url:?});
try {{ await init(); console.log("NO FETCH"); }} catch (e) {{ console.log(e.message); }}
"#,
        url = format!("file://{}", out.display()),
    );
    let output = match Command::new("node").args(["--input-type=module", "-e", &script]).output() {
        Ok(out) => out,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return None,
        Err(err) => panic!("failed to spawn node: {err}"),
    };
    assert!(output.status.success(), "node failed: {}", String::from_utf8_lossy(&output.stderr));
    Some(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

#[test]
fn bare_init_fetches_the_hashed_wasm() {
    for minify in [false, true] {
        for split in [false, true] {
            if let Some(got) = fetched_by_bare_init(minify, split) {
                assert_eq!(got, "FETCH app.1234567890ab.wasm", "minify={minify} split={split}");
            }
        }
    }
}

#[test]
fn packing_glue_without_a_default_wasm_url_fails() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let wasm = tmp.path().join("app_bg.wasm");
    fs::write(&wasm, [0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00]).expect("write wasm");
    // `Bindgen::new()` defaults to `omit_default_module_path(true)`: no default URL block.
    let omitted = BINDGEN_WEB_ENTRY.replace(
        "module_or_path = new URL('app_bg.wasm', import.meta.url);",
        "",
    );
    for (name, js, ok) in [("with.js", BINDGEN_WEB_ENTRY.to_owned(), true), ("without.js", omitted, false)] {
        let entry = tmp.path().join(name);
        fs::write(&entry, js).expect("write entry");
        let out = tmp.path().join(format!("out-{name}"));
        let res = pack_web_bundle(&BundleInput::single_wasm_bindgen(entry, wasm.clone()), &PackOptions::dev(out));
        match (ok, res) {
            (true, r) => {
                r.expect("glue with the default URL packs");
            }
            (false, Ok(_)) => panic!("glue without a default WASM URL must not pack"),
            (false, Err(e)) => assert!(e.to_string().contains("omit_default_module_path(false)"), "{e}"),
        }
    }
}

/// Builds a one-function `wasm-bindgen` crate for `wasm32-unknown-unknown` (`None` when the
/// target or the offline registry copy of `wasm-bindgen` is missing).
fn build_fixture_wasm() -> Option<PathBuf> {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("bindgen-fixture");
    fs::create_dir_all(root.join("src")).expect("fixture dir");
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"app\"\nversion = \"0.0.0\"\nedition = \"2024\"\n\n[lib]\ncrate-type = [\"cdylib\"]\n\n[dependencies]\nwasm-bindgen = \"=0.2.130\"\n\n[workspace]\n",
    )
    .expect("fixture manifest");
    fs::write(
        root.join("src/lib.rs"),
        "use wasm_bindgen::prelude::*;\n#[wasm_bindgen]\npub fn add(a: u32, b: u32) -> u32 { a + b }\n",
    )
    .expect("fixture lib");
    // The workspace target dir (parent of `CARGO_TARGET_TMPDIR`) already holds `wasm-bindgen`
    // and its proc-macro hosts for the dev profile, so the fixture compiles only itself.
    let target_dir = Path::new(env!("CARGO_TARGET_TMPDIR")).parent().expect("target dir").to_path_buf();
    let status = Command::new(env!("CARGO"))
        .current_dir(&root)
        .args(["build", "--offline", "--target", "wasm32-unknown-unknown"])
        .env("CARGO_TARGET_DIR", &target_dir)
        .status()
        .expect("spawn cargo");
    if !status.success() {
        nativeview_test_support::skip(
            "wasm32",
            "wasm32 fixture build failed (target or offline registry missing)",
        );
        return None;
    }
    Some(target_dir.join("wasm32-unknown-unknown/debug/app.wasm"))
}

#[test]
fn bindgen_web_glue_packs_and_runs_from_a_bare_init() {
    let Some(wasm) = build_fixture_wasm() else { return };
    let tmp = tempfile::tempdir().expect("tempdir");
    let bindings = bindgen_web(&wasm, &tmp.path().join("glue"), &BindgenOptions::default()).expect("bindgen");
    let glue = fs::read_to_string(&bindings.entry_js).expect("glue");
    assert!(glue.contains("new URL('app_bg.wasm', import.meta.url)"), "default WASM URL kept");
    for (name, opts) in [("dev", PackOptions::dev(tmp.path().join("dev"))), ("release", {
        let mut o = PackOptions::release(tmp.path().join("release"));
        o.wasm_opt.run_wasm_opt = false;
        o.wasm_opt.sort_funcs = false;
        o
    })] {
        let out = opts.out_dir.clone();
        let packed = pack_web_bundle(&bindings.bundle_input(), &opts).expect("pack");
        let entry = out.join(&packed.manifest.entry.path);
        let script = format!(
            r#"import {{ readFile }} from "node:fs/promises";
globalThis.fetch = async (u) => new Response(await readFile(new URL(u)), {{ headers: {{ "content-type": "application/wasm" }} }});
const m = await import({url:?});
await m.default();
console.log(m.add(2, 3));
"#,
            url = format!("file://{}", entry.display()),
        );
        let output = match Command::new("node").args(["--input-type=module", "-e", &script]).output() {
            Ok(out) => out,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return,
            Err(err) => panic!("failed to spawn node: {err}"),
        };
        assert!(output.status.success(), "{name}: node failed: {}", String::from_utf8_lossy(&output.stderr));
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "5", "{name}");
    }
}
