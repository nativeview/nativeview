//! `wasm-bindgen --target web` (0.2.130) default-init shape through `bundle_esm_entry`: a bare
//! `init()` must still fetch the rewritten hashed `.wasm` URL after flattening, split-loader
//! wrapping, and minification, and `pack_web_bundle` refuses glue generated without that URL.

use std::collections::BTreeMap;
use std::fs;
use std::process::Command;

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
