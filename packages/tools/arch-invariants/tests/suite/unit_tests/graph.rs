//! `guppy` DAG checks: native builds, core → backends, proc-macro and `wasm32` chains.

use super::*;

#[test]
fn unit_native_source_reason_flags_cxx_sources_and_cc_build_scripts_only() {
    let flagged = |rel: &str, src: Option<&str>| native_build::native_source_reason(rel, src).is_some();
    assert!(flagged("packages/core/x/c_api/shim.cpp", None));
    assert!(flagged("packages/core/x/c_api/SHIM.CPP", None));
    assert!(flagged("packages/core/x/src/a.cc", None));
    assert!(flagged("packages/core/x/src/a.mm", None));
    assert!(flagged("packages/core/x/src/trampoline.S", None));
    assert!(flagged("packages/core/x/build.rs", Some("fn main() { cc::Build::new(); }")));
    assert!(flagged("packages/core/x/scripts/gen.rs", Some("fn main() { cmake::build(\"x\"); }")));
    assert!(flagged("packages/core/x/build.rs", Some("fn main() { cxx_build::bridge(\"src/lib.rs\"); }")));
    assert!(flagged("packages/core/x/build.rs", Some("fn main() { bindgen::Builder::default(); }")));
    assert!(flagged("packages/core/x/build.rs", Some("fn main() { autocxx_build::Builder::new(\"src/lib.rs\", &[]); }")));
    assert!(flagged("packages/core/x/build.rs", Some("fn main() { std::process::Command::new(\"clang\"); }")));
    assert!(flagged("packages/core/x/build.rs", Some("fn main() { std::process::Command::new(\"cmake\"); }")));
    assert!(!flagged("packages/core/x/build.rs", Some("fn main() { println!(\"cargo::rerun-if-changed=x\"); }")));
    assert!(!flagged("packages/core/x/src/lib.rs", None));
    assert!(!flagged("packages/core/x/include/api.h", None));
    assert!(!flagged("packages/core/x/README.md", None));
    assert!(!flagged("packages/core/x/tests/fixtures/driver.cpp", None));
    assert!(flagged("packages/core/x/tests/driver.cpp", None));
    assert!(flagged("packages/core/x/src/tests/fixtures.cpp", None));
}

#[test]
fn unit_native_build_graph_and_core_to_backends_dag_checks() {
    let json = format!(
        r#"{{
        "version": 1, "workspace_root": "/repo", "target_directory": "/repo/target",
        "workspace_members": [
            "path+file:///repo/packages/core/bad-core#0.1.0",
            "path+file:///repo/packages/tools/cxx-helper#0.1.0",
            "path+file:///repo/packages/backends/headless#0.1.0"
        ],
        "packages": [
            {{
                "id": "path+file:///repo/packages/core/bad-core#0.1.0", "name": "nv-bad-core", "version": "0.1.0",
                "manifest_path": "/repo/packages/core/bad-core/Cargo.toml", "targets": {t_core}, "features": {{}},
                "links": "badnative",
                "dependencies": [
                    {{"name": "nv-cxx-helper", "req": "*", "kind": "build", "optional": false, "uses_default_features": true, "features": [], "target": null, "path": "/repo/packages/tools/cxx-helper"}},
                    {{"name": "nativeview-backend-headless", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null, "path": "/repo/packages/backends/headless"}},
                    {{"name": "foo-sys", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null}}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/tools/cxx-helper#0.1.0", "name": "nv-cxx-helper", "version": "0.1.0",
                "manifest_path": "/repo/packages/tools/cxx-helper/Cargo.toml", "targets": {t_helper}, "features": {{}},
                "dependencies": [
                    {{"name": "cmake", "req": "^0.1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null}}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/backends/headless#0.1.0", "name": "nativeview-backend-headless", "version": "0.1.0",
                "manifest_path": "/repo/packages/backends/headless/Cargo.toml", "targets": {t_bk}, "features": {{}},
                "dependencies": []
            }},
            {{"id": "registry+https://github.com/rust-lang/crates.io-index#cmake@0.1.50", "name": "cmake", "version": "0.1.50", "manifest_path": "/cargo/cmake/Cargo.toml", "targets": {t_cmake}, "features": {{}}, "dependencies": []}},
            {{"id": "registry+https://github.com/rust-lang/crates.io-index#foo-sys@1.0.0", "name": "foo-sys", "version": "1.0.0", "manifest_path": "/cargo/foo-sys/Cargo.toml", "targets": {t_foosys}, "features": {{}}, "links": "foo", "dependencies": []}}
        ],
        "resolve": {{
            "nodes": [
                {{
                    "id": "path+file:///repo/packages/core/bad-core#0.1.0",
                    "dependencies": [
                        "path+file:///repo/packages/tools/cxx-helper#0.1.0",
                        "path+file:///repo/packages/backends/headless#0.1.0",
                        "registry+https://github.com/rust-lang/crates.io-index#foo-sys@1.0.0"
                    ],
                    "deps": [
                        {{"name": "nv_cxx_helper", "pkg": "path+file:///repo/packages/tools/cxx-helper#0.1.0", "dep_kinds": [{{"kind": "build", "target": null}}]}},
                        {{"name": "nativeview_backend_headless", "pkg": "path+file:///repo/packages/backends/headless#0.1.0", "dep_kinds": [{{"kind": null, "target": null}}]}},
                        {{"name": "foo_sys", "pkg": "registry+https://github.com/rust-lang/crates.io-index#foo-sys@1.0.0", "dep_kinds": [{{"kind": null, "target": null}}]}}
                    ]
                }},
                {{
                    "id": "path+file:///repo/packages/tools/cxx-helper#0.1.0",
                    "dependencies": ["registry+https://github.com/rust-lang/crates.io-index#cmake@0.1.50"],
                    "deps": [{{"name": "cmake", "pkg": "registry+https://github.com/rust-lang/crates.io-index#cmake@0.1.50", "dep_kinds": [{{"kind": null, "target": null}}]}}]
                }},
                {{"id": "path+file:///repo/packages/backends/headless#0.1.0", "dependencies": [], "deps": []}},
                {{"id": "registry+https://github.com/rust-lang/crates.io-index#cmake@0.1.50", "dependencies": [], "deps": []}},
                {{"id": "registry+https://github.com/rust-lang/crates.io-index#foo-sys@1.0.0", "dependencies": [], "deps": []}}
            ]
        }}
    }}"#,
        t_core = lib_target("nv_bad_core", "/repo/packages/core/bad-core"),
        t_helper = lib_target("nv_cxx_helper", "/repo/packages/tools/cxx-helper"),
        t_bk = lib_target("nativeview_backend_headless", "/repo/packages/backends/headless"),
        t_cmake = lib_target("cmake", "/cargo/cmake"),
        t_foosys = lib_target("foo_sys", "/cargo/foo-sys"),
    );
    let graph = PackageGraph::from_json(&json).expect("valid synthetic native_build graph");

    let v_native = native_build::check_core_zero_native_cxx_graph(&graph);
    assert!(
        v_native.iter().any(|v| v.snippet.contains("links = \"badnative\"")),
        "expected `links` violation: {v_native:?}"
    );
    assert!(
        v_native
            .iter()
            .any(|v| v.snippet == "nv-bad-core -> nv-cxx-helper -> cmake"),
        "expected transitive workspace native-build violation: {v_native:?}"
    );
    assert!(
        v_native
            .iter()
            .any(|v| v.snippet == "nv-bad-core -> foo-sys (links=foo)"),
        "expected direct external `*-sys` (`links`) violation: {v_native:?}"
    );

    let v_dag = dag::check_core_backend_module_deps(&graph);
    assert!(
        v_dag
            .iter()
            .any(|v| v.snippet == "nv-bad-core -> nativeview-backend-headless"
                && v.reason.contains("packages/backends/*")),
        "expected core -> backends violation: {v_dag:?}"
    );
}

#[test]
fn unit_guppy_dag_and_wasm32_target_spec_evaluation() {
    let synthetic = format!(
        r#"{{
        "version": 1, "workspace_root": "/repo", "target_directory": "/repo/target",
        "workspace_members": [
            "path+file:///repo/packages/core/engine#0.1.0",
            "path+file:///repo/packages/modules/cam#0.1.0",
            "path+file:///repo/hosts/skia-shell#0.1.0"
        ],
        "packages": [
            {{
                "id": "path+file:///repo/packages/core/engine#0.1.0", "name": "nativeview-engine", "version": "0.1.0",
                "manifest_path": "/repo/packages/core/engine/Cargo.toml", "targets": {t_engine}, "features": {{}},
                "dependencies": [
                    {{ "name": "memmap2", "req": "^0.7", "kind": "build", "optional": false, "uses_default_features": true, "features": [], "target": null }},
                    {{ "name": "nv-cam", "req": "*", "kind": null, "optional": true, "uses_default_features": true, "features": [], "target": null, "path": "/repo/packages/modules/cam" }},
                    {{ "name": "nativeview-skia-shell", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null, "path": "/repo/hosts/skia-shell" }},
                    {{ "name": "criterion", "req": "^0.8", "kind": "dev", "optional": false, "uses_default_features": true, "features": [], "target": "cfg(any(target_arch = \"wasm32\", unix))" }},
                    {{ "name": "skia-safe", "req": "^0.1", "kind": "dev", "optional": false, "uses_default_features": true, "features": [], "target": "cfg(not(target_arch = \"wasm32\"))" }}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/modules/cam#0.1.0", "name": "nv-cam", "version": "0.1.0",
                "manifest_path": "/repo/packages/modules/cam/Cargo.toml", "targets": {t_cam},
                "features": {{ "web": [], "skia": [] }},
                "dependencies": [
                    {{ "name": "web-sys", "req": "^0.3", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }}
                ]
            }},
            {{ "id": "path+file:///repo/hosts/skia-shell#0.1.0", "name": "nativeview-skia-shell", "version": "0.1.0", "manifest_path": "/repo/hosts/skia-shell/Cargo.toml", "targets": {t_skia}, "features": {{}}, "dependencies": [] }},
            {{ "id": "registry+https://github.com/rust-lang/crates.io-index#memmap2@0.7.0", "name": "memmap2", "version": "0.7.0", "manifest_path": "/cargo/memmap2/Cargo.toml", "targets": {t_mmap}, "features": {{}}, "dependencies": [] }},
            {{ "id": "registry+https://github.com/rust-lang/crates.io-index#web-sys@0.3.0", "name": "web-sys", "version": "0.3.0", "manifest_path": "/cargo/web-sys/Cargo.toml", "targets": {t_websys}, "features": {{}}, "dependencies": [] }},
            {{ "id": "registry+https://github.com/rust-lang/crates.io-index#criterion@0.8.0", "name": "criterion", "version": "0.8.0", "manifest_path": "/cargo/criterion/Cargo.toml", "targets": {t_crit}, "features": {{}}, "dependencies": [] }},
            {{ "id": "registry+https://github.com/rust-lang/crates.io-index#skia-safe@0.1.0", "name": "skia-safe", "version": "0.1.0", "manifest_path": "/cargo/skia-safe/Cargo.toml", "targets": {t_skiasafe}, "features": {{}}, "dependencies": [] }}
        ],
        "resolve": {{
            "nodes": [
                {{
                    "id": "path+file:///repo/packages/core/engine#0.1.0",
                    "dependencies": [
                        "registry+https://github.com/rust-lang/crates.io-index#memmap2@0.7.0",
                        "path+file:///repo/packages/modules/cam#0.1.0",
                        "path+file:///repo/hosts/skia-shell#0.1.0",
                        "registry+https://github.com/rust-lang/crates.io-index#criterion@0.8.0",
                        "registry+https://github.com/rust-lang/crates.io-index#skia-safe@0.1.0"
                    ],
                    "deps": [
                        {{ "name": "memmap2", "pkg": "registry+https://github.com/rust-lang/crates.io-index#memmap2@0.7.0", "dep_kinds": [{{ "kind": "build", "target": null }}] }},
                        {{ "name": "nv_cam", "pkg": "path+file:///repo/packages/modules/cam#0.1.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "nativeview_skia_shell", "pkg": "path+file:///repo/hosts/skia-shell#0.1.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "criterion", "pkg": "registry+https://github.com/rust-lang/crates.io-index#criterion@0.8.0", "dep_kinds": [{{ "kind": "dev", "target": "cfg(any(target_arch = \"wasm32\", unix))" }}] }},
                        {{ "name": "skia_safe", "pkg": "registry+https://github.com/rust-lang/crates.io-index#skia-safe@0.1.0", "dep_kinds": [{{ "kind": "dev", "target": "cfg(not(target_arch = \"wasm32\"))" }}] }}
                    ]
                }},
                {{
                    "id": "path+file:///repo/packages/modules/cam#0.1.0",
                    "dependencies": ["registry+https://github.com/rust-lang/crates.io-index#web-sys@0.3.0"],
                    "deps": [{{ "name": "web_sys", "pkg": "registry+https://github.com/rust-lang/crates.io-index#web-sys@0.3.0", "dep_kinds": [{{ "kind": null, "target": null }}] }}]
                }},
                {{ "id": "path+file:///repo/hosts/skia-shell#0.1.0", "dependencies": [], "deps": [] }},
                {{ "id": "registry+https://github.com/rust-lang/crates.io-index#memmap2@0.7.0", "dependencies": [], "deps": [] }},
                {{ "id": "registry+https://github.com/rust-lang/crates.io-index#web-sys@0.3.0", "dependencies": [], "deps": [] }},
                {{ "id": "registry+https://github.com/rust-lang/crates.io-index#criterion@0.8.0", "dependencies": [], "deps": [] }},
                {{ "id": "registry+https://github.com/rust-lang/crates.io-index#skia-safe@0.1.0", "dependencies": [], "deps": [] }}
            ]
        }}
    }}"#,
        t_engine = lib_target("nativeview_engine", "/repo/packages/core/engine"),
        t_cam = lib_target("nv_cam", "/repo/packages/modules/cam"),
        t_skia = lib_target("nativeview_skia_shell", "/repo/hosts/skia-shell"),
        t_mmap = lib_target("memmap2", "/cargo/memmap2"),
        t_websys = lib_target("web_sys", "/cargo/web-sys"),
        t_crit = lib_target("criterion", "/cargo/criterion"),
        t_skiasafe = lib_target("skia_safe", "/cargo/skia-safe"),
    );
    let graph = PackageGraph::from_json(&synthetic).expect("valid synthetic guppy graph");
    assert!(!dag::check_no_memmap2_dep(&graph).is_empty());
    assert!(!dag::check_core_zero_platform_crates(&graph).is_empty());
    assert!(!dag::check_core_backend_module_deps(&graph).is_empty());
    assert!(
        dag::check_packages_to_hosts_deps(&graph)
            .iter()
            .any(|v| v.snippet.contains("nativeview-engine -> nativeview-skia-shell"))
    );

    let mod_v = dag::check_module_root_spec_and_wasm32_dev_deps(&graph);
    assert!(mod_v.iter().any(|v| v.snippet.contains("criterion")));
    assert!(!mod_v.iter().any(|v| v.snippet.contains("skia-safe")));
    assert!(
        mod_v
            .iter()
            .any(|v| v.reason.contains("mix `web` and `skia`"))
    );
}

#[test]
fn unit_guppy_dag_catches_proc_macros_and_wasm32_workspace_mediated_platform_chains() {
    let json = format!(
        r#"{{
        "version": 1, "workspace_root": "/repo", "target_directory": "/repo/target",
        "workspace_members": [
            "path+file:///repo/packages/core/core-macro#0.1.0",
            "path+file:///repo/packages/core/core-app#0.1.0",
            "path+file:///repo/packages/core/core-helper#0.1.0"
        ],
        "packages": [
            {{
                "id": "path+file:///repo/packages/core/core-macro#0.1.0", "name": "nv-core-macro", "version": "0.1.0",
                "manifest_path": "/repo/packages/core/core-macro/Cargo.toml", "targets": {t_cmacro}, "features": {{}},
                "dependencies": [
                    {{"name": "serde_json", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null}}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/core/core-app#0.1.0", "name": "nv-core-app", "version": "0.1.0",
                "manifest_path": "/repo/packages/core/core-app/Cargo.toml", "targets": {t_capp}, "features": {{}},
                "dependencies": [
                    {{"name": "memmap2", "req": "^0.7", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null}},
                    {{"name": "nv-core-helper", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": "cfg(target_arch = \"wasm32\")", "path": "/repo/packages/core/core-helper"}},
                    {{"name": "getrandom", "req": "^0.3", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": "cfg(target_arch = \"wasm32\")"}}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/core/core-helper#0.1.0", "name": "nv-core-helper", "version": "0.1.0",
                "manifest_path": "/repo/packages/core/core-helper/Cargo.toml", "targets": {t_chelper}, "features": {{}},
                "dependencies": [
                    {{"name": "web-sys", "req": "^0.3", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": "cfg(target_arch = \"wasm32\")"}}
                ]
            }},
            {{"id": "registry+https://github.com/rust-lang/crates.io-index#memmap2@0.7.0", "name": "memmap2", "version": "0.7.0", "manifest_path": "/cargo/memmap2/Cargo.toml", "targets": {t_mmap_macro}, "features": {{}}, "dependencies": []}},
            {{"id": "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0", "name": "serde_json", "version": "1.0.0", "manifest_path": "/cargo/serde_json/Cargo.toml", "targets": {t_sj}, "features": {{}}, "dependencies": []}},
            {{
                "id": "registry+https://github.com/rust-lang/crates.io-index#getrandom@0.3.0", "name": "getrandom", "version": "0.3.0",
                "manifest_path": "/cargo/getrandom/Cargo.toml", "targets": {t_getrand}, "features": {{}},
                "dependencies": [
                    {{"name": "wasm-bindgen", "req": "^0.2", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": "cfg(target_arch = \"wasm32\")"}}
                ]
            }},
            {{"id": "registry+https://github.com/rust-lang/crates.io-index#web-sys@0.3.0", "name": "web-sys", "version": "0.3.0", "manifest_path": "/cargo/web-sys/Cargo.toml", "targets": {t_websys}, "features": {{}}, "dependencies": []}},
            {{"id": "registry+https://github.com/rust-lang/crates.io-index#wasm-bindgen@0.2.0", "name": "wasm-bindgen", "version": "0.2.0", "manifest_path": "/cargo/wasm-bindgen/Cargo.toml", "targets": {t_wbg}, "features": {{}}, "dependencies": []}}
        ],
        "resolve": {{
            "nodes": [
                {{
                    "id": "path+file:///repo/packages/core/core-macro#0.1.0",
                    "dependencies": ["registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0"],
                    "deps": [{{"name": "serde_json", "pkg": "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0", "dep_kinds": [{{"kind": null, "target": null}}]}}]
                }},
                {{
                    "id": "path+file:///repo/packages/core/core-app#0.1.0",
                    "dependencies": [
                        "registry+https://github.com/rust-lang/crates.io-index#memmap2@0.7.0",
                        "path+file:///repo/packages/core/core-helper#0.1.0",
                        "registry+https://github.com/rust-lang/crates.io-index#getrandom@0.3.0"
                    ],
                    "deps": [
                        {{"name": "memmap2", "pkg": "registry+https://github.com/rust-lang/crates.io-index#memmap2@0.7.0", "dep_kinds": [{{"kind": null, "target": null}}]}},
                        {{"name": "nv_core_helper", "pkg": "path+file:///repo/packages/core/core-helper#0.1.0", "dep_kinds": [{{"kind": null, "target": "cfg(target_arch = \"wasm32\")"}}]}},
                        {{"name": "getrandom", "pkg": "registry+https://github.com/rust-lang/crates.io-index#getrandom@0.3.0", "dep_kinds": [{{"kind": null, "target": "cfg(target_arch = \"wasm32\")"}}]}}
                    ]
                }},
                {{
                    "id": "path+file:///repo/packages/core/core-helper#0.1.0",
                    "dependencies": ["registry+https://github.com/rust-lang/crates.io-index#web-sys@0.3.0"],
                    "deps": [{{"name": "web_sys", "pkg": "registry+https://github.com/rust-lang/crates.io-index#web-sys@0.3.0", "dep_kinds": [{{"kind": null, "target": "cfg(target_arch = \"wasm32\")"}}]}}]
                }},
                {{"id": "registry+https://github.com/rust-lang/crates.io-index#memmap2@0.7.0", "dependencies": [], "deps": []}},
                {{"id": "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0", "dependencies": [], "deps": []}},
                {{
                    "id": "registry+https://github.com/rust-lang/crates.io-index#getrandom@0.3.0",
                    "dependencies": ["registry+https://github.com/rust-lang/crates.io-index#wasm-bindgen@0.2.0"],
                    "deps": [{{"name": "wasm_bindgen", "pkg": "registry+https://github.com/rust-lang/crates.io-index#wasm-bindgen@0.2.0", "dep_kinds": [{{"kind": null, "target": "cfg(target_arch = \"wasm32\")"}}]}}]
                }},
                {{"id": "registry+https://github.com/rust-lang/crates.io-index#web-sys@0.3.0", "dependencies": [], "deps": []}},
                {{"id": "registry+https://github.com/rust-lang/crates.io-index#wasm-bindgen@0.2.0", "dependencies": [], "deps": []}}
            ]
        }}
    }}"#,
        t_cmacro = proc_macro_target("nv_core_macro", "/repo/packages/core/core-macro"),
        t_capp = lib_target("nv_core_app", "/repo/packages/core/core-app"),
        t_chelper = lib_target("nv_core_helper", "/repo/packages/core/core-helper"),
        t_mmap_macro = proc_macro_target("memmap2", "/cargo/memmap2"),
        t_sj = lib_target("serde_json", "/cargo/serde_json"),
        t_getrand = lib_target("getrandom", "/cargo/getrandom"),
        t_websys = lib_target("web_sys", "/cargo/web-sys"),
        t_wbg = lib_target("wasm_bindgen", "/cargo/wasm-bindgen"),
    );
    let graph = PackageGraph::from_json(&json).expect("valid proc-macro + wasm32 graph");

    // 1. Proc-macro core crate depending on banned `serde_json` must be caught.
    let v_sj = dag::check_zero_serde_json(&graph);
    assert!(
        v_sj.iter()
            .any(|v| v.snippet.contains("nv-core-macro -> serde_json")),
        "proc-macro core crate dep on serde_json must be caught: {v_sj:?}"
    );

    // 2. Normal core crate depending on a banned proc-macro crate must be caught.
    let v_dx = dag::check_no_memmap2_dep(&graph);
    assert!(
        v_dx.iter()
            .any(|v| v.snippet.contains("nv-core-app -> memmap2")),
        "normal core crate dep on banned proc-macro must be caught: {v_dx:?}"
    );

    // 3. Workspace-mediated `core -> workspace -> web-sys` behind `cfg(wasm32)` must be caught,
    //    while third-party `getrandom -> wasm-bindgen` behind `cfg(wasm32)` is allowed.
    let v_plat = dag::check_core_zero_platform_crates(&graph);
    assert!(
        v_plat
            .iter()
            .any(|v| v.snippet == "nv-core-app -> nv-core-helper -> web-sys"),
        "workspace-mediated wasm32 web-sys chain must be caught: {v_plat:?}"
    );
    assert!(
        !v_plat.iter().any(|v| v.snippet.contains("getrandom")),
        "third-party wasm32 shim getrandom -> wasm-bindgen must not false-positive: {v_plat:?}"
    );
}

#[test]
fn unit_guppy_dag_catches_iterative_workspace_proc_macro_and_build_chains() {
    let json = format!(
        r#"{{
        "version": 1, "workspace_root": "/repo", "target_directory": "/repo/target",
        "workspace_members": [
            "path+file:///repo/packages/core/core-app#0.1.0",
            "path+file:///repo/packages/core/core-derive#0.1.0",
            "path+file:///repo/packages/tools/build-helper#0.1.0"
        ],
        "packages": [
            {{
                "id": "path+file:///repo/packages/core/core-app#0.1.0", "name": "nv-core-app", "version": "0.1.0",
                "manifest_path": "/repo/packages/core/core-app/Cargo.toml", "targets": {t_app}, "features": {{}},
                "dependencies": [
                    {{"name": "nv-core-derive", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null, "path": "/repo/packages/core/core-derive"}},
                    {{"name": "nv-build-helper", "req": "*", "kind": "build", "optional": false, "uses_default_features": true, "features": [], "target": null, "path": "/repo/packages/tools/build-helper"}}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/core/core-derive#0.1.0", "name": "nv-core-derive", "version": "0.1.0",
                "manifest_path": "/repo/packages/core/core-derive/Cargo.toml", "targets": {t_derive}, "features": {{}},
                "dependencies": [
                    {{"name": "serde_json", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null}}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/tools/build-helper#0.1.0", "name": "nv-build-helper", "version": "0.1.0",
                "manifest_path": "/repo/packages/tools/build-helper/Cargo.toml", "targets": {t_helper}, "features": {{}},
                "dependencies": [
                    {{"name": "memmap2", "req": "^0.7", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null}}
                ]
            }},
            {{"id": "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0", "name": "serde_json", "version": "1.0.0", "manifest_path": "/cargo/serde_json/Cargo.toml", "targets": {t_sj}, "features": {{}}, "dependencies": []}},
            {{"id": "registry+https://github.com/rust-lang/crates.io-index#memmap2@0.7.0", "name": "memmap2", "version": "0.7.0", "manifest_path": "/cargo/memmap2/Cargo.toml", "targets": {t_mmap}, "features": {{}}, "dependencies": []}}
        ],
        "resolve": {{
            "nodes": [
                {{
                    "id": "path+file:///repo/packages/core/core-app#0.1.0",
                    "dependencies": [
                        "path+file:///repo/packages/core/core-derive#0.1.0",
                        "path+file:///repo/packages/tools/build-helper#0.1.0"
                    ],
                    "deps": [
                        {{"name": "nv_core_derive", "pkg": "path+file:///repo/packages/core/core-derive#0.1.0", "dep_kinds": [{{"kind": null, "target": null}}]}},
                        {{"name": "nv_build_helper", "pkg": "path+file:///repo/packages/tools/build-helper#0.1.0", "dep_kinds": [{{"kind": "build", "target": null}}]}}
                    ]
                }},
                {{
                    "id": "path+file:///repo/packages/core/core-derive#0.1.0",
                    "dependencies": ["registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0"],
                    "deps": [{{"name": "serde_json", "pkg": "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0", "dep_kinds": [{{"kind": null, "target": null}}]}}]
                }},
                {{
                    "id": "path+file:///repo/packages/tools/build-helper#0.1.0",
                    "dependencies": ["registry+https://github.com/rust-lang/crates.io-index#memmap2@0.7.0"],
                    "deps": [{{"name": "memmap2", "pkg": "registry+https://github.com/rust-lang/crates.io-index#memmap2@0.7.0", "dep_kinds": [{{"kind": null, "target": null}}]}}]
                }},
                {{"id": "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0", "dependencies": [], "deps": []}},
                {{"id": "registry+https://github.com/rust-lang/crates.io-index#memmap2@0.7.0", "dependencies": [], "deps": []}}
            ]
        }}
    }}"#,
        t_app = lib_target("nv_core_app", "/repo/packages/core/core-app"),
        t_derive = proc_macro_target("nv_core_derive", "/repo/packages/core/core-derive"),
        t_helper = lib_target("nv_build_helper", "/repo/packages/tools/build-helper"),
        t_sj = lib_target("serde_json", "/cargo/serde_json"),
        t_mmap = lib_target("memmap2", "/cargo/memmap2"),
    );
    let graph = PackageGraph::from_json(&json).expect("valid iterative workspace chain graph");

    let v_sj = dag::check_zero_serde_json(&graph);
    assert!(
        v_sj.iter()
            .any(|v| v.snippet == "nv-core-app -> nv-core-derive -> serde_json"),
        "expected full workspace proc-macro chain `nv-core-app -> nv-core-derive -> serde_json`: {v_sj:?}"
    );

    let v_dx = dag::check_no_memmap2_dep(&graph);
    assert!(
        v_dx.iter()
            .any(|v| v.snippet == "nv-core-app -> nv-build-helper -> memmap2"),
        "expected full workspace build-dep chain `nv-core-app -> nv-build-helper -> memmap2`: {v_dx:?}"
    );
}

#[test]
fn unit_zero_runtime_class_parsing_dag_check() {
    let json = format!(
        r#"{{
        "version": 1, "workspace_root": "/repo", "target_directory": "/repo/target",
        "workspace_members": [
            "path+file:///repo/packages/core/style-syntax#0.1.0",
            "path+file:///repo/packages/core/view-macros#0.1.0",
            "path+file:///repo/packages/core/view#0.1.0",
            "path+file:///repo/packages/core/style#0.1.0",
            "path+file:///repo/packages/core/helper#0.1.0",
            "path+file:///repo/packages/framework/ui#0.1.0",
            "path+file:///repo/packages/backends/web#0.1.0",
            "path+file:///repo/packages/tools/cli#0.1.0"
        ],
        "packages": [
            {{
                "id": "path+file:///repo/packages/core/style-syntax#0.1.0", "name": "nativeview-style-syntax", "version": "0.1.0",
                "manifest_path": "/repo/packages/core/style-syntax/Cargo.toml", "targets": {t_syn}, "features": {{}}, "dependencies": []
            }},
            {{
                "id": "path+file:///repo/packages/core/view-macros#0.1.0", "name": "nativeview-view-macros", "version": "0.1.0",
                "manifest_path": "/repo/packages/core/view-macros/Cargo.toml", "targets": {t_vmac}, "features": {{}},
                "dependencies": [
                    {{"name": "nativeview-style-syntax", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null, "path": "/repo/packages/core/style-syntax"}}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/core/view#0.1.0", "name": "nativeview-view", "version": "0.1.0",
                "manifest_path": "/repo/packages/core/view/Cargo.toml", "targets": {t_view}, "features": {{}},
                "dependencies": [
                    {{"name": "nativeview-view-macros", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null, "path": "/repo/packages/core/view-macros"}},
                    {{"name": "nativeview-style-syntax", "req": "*", "kind": "dev", "optional": false, "uses_default_features": true, "features": [], "target": null, "path": "/repo/packages/core/style-syntax"}}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/core/style#0.1.0", "name": "nativeview-style", "version": "0.1.0",
                "manifest_path": "/repo/packages/core/style/Cargo.toml", "targets": {t_style}, "features": {{}},
                "dependencies": [
                    {{"name": "nativeview-style-syntax", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null, "path": "/repo/packages/core/style-syntax"}}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/core/helper#0.1.0", "name": "nativeview-helper", "version": "0.1.0",
                "manifest_path": "/repo/packages/core/helper/Cargo.toml", "targets": {t_helper}, "features": {{}},
                "dependencies": [
                    {{"name": "nativeview-style-syntax", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null, "path": "/repo/packages/core/style-syntax"}}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/framework/ui#0.1.0", "name": "nativeview-ui", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/ui/Cargo.toml", "targets": {t_ui}, "features": {{}},
                "dependencies": [
                    {{"name": "nativeview-helper", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null, "path": "/repo/packages/core/helper"}}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/backends/web#0.1.0", "name": "nativeview-backend-web", "version": "0.1.0",
                "manifest_path": "/repo/packages/backends/web/Cargo.toml", "targets": {t_web}, "features": {{}},
                "dependencies": [
                    {{"name": "nativeview-style-syntax", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null, "path": "/repo/packages/core/style-syntax"}}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/tools/cli#0.1.0", "name": "nativeview-cli", "version": "0.1.0",
                "manifest_path": "/repo/packages/tools/cli/Cargo.toml", "targets": {t_cli}, "features": {{}},
                "dependencies": [
                    {{"name": "nativeview-style-syntax", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null, "path": "/repo/packages/core/style-syntax"}}
                ]
            }}
        ],
        "resolve": {{
            "nodes": [
                {{"id": "path+file:///repo/packages/core/style-syntax#0.1.0", "dependencies": [], "deps": []}},
                {{
                    "id": "path+file:///repo/packages/core/view-macros#0.1.0",
                    "dependencies": ["path+file:///repo/packages/core/style-syntax#0.1.0"],
                    "deps": [{{"name": "nativeview_style_syntax", "pkg": "path+file:///repo/packages/core/style-syntax#0.1.0", "dep_kinds": [{{"kind": null, "target": null}}]}}]
                }},
                {{
                    "id": "path+file:///repo/packages/core/view#0.1.0",
                    "dependencies": [
                        "path+file:///repo/packages/core/view-macros#0.1.0",
                        "path+file:///repo/packages/core/style-syntax#0.1.0"
                    ],
                    "deps": [
                        {{"name": "nativeview_view_macros", "pkg": "path+file:///repo/packages/core/view-macros#0.1.0", "dep_kinds": [{{"kind": null, "target": null}}]}},
                        {{"name": "nativeview_style_syntax", "pkg": "path+file:///repo/packages/core/style-syntax#0.1.0", "dep_kinds": [{{"kind": "dev", "target": null}}]}}
                    ]
                }},
                {{
                    "id": "path+file:///repo/packages/core/style#0.1.0",
                    "dependencies": ["path+file:///repo/packages/core/style-syntax#0.1.0"],
                    "deps": [{{"name": "nativeview_style_syntax", "pkg": "path+file:///repo/packages/core/style-syntax#0.1.0", "dep_kinds": [{{"kind": null, "target": null}}]}}]
                }},
                {{
                    "id": "path+file:///repo/packages/core/helper#0.1.0",
                    "dependencies": ["path+file:///repo/packages/core/style-syntax#0.1.0"],
                    "deps": [{{"name": "nativeview_style_syntax", "pkg": "path+file:///repo/packages/core/style-syntax#0.1.0", "dep_kinds": [{{"kind": null, "target": null}}]}}]
                }},
                {{
                    "id": "path+file:///repo/packages/framework/ui#0.1.0",
                    "dependencies": ["path+file:///repo/packages/core/helper#0.1.0"],
                    "deps": [{{"name": "nativeview_helper", "pkg": "path+file:///repo/packages/core/helper#0.1.0", "dep_kinds": [{{"kind": null, "target": null}}]}}]
                }},
                {{
                    "id": "path+file:///repo/packages/backends/web#0.1.0",
                    "dependencies": ["path+file:///repo/packages/core/style-syntax#0.1.0"],
                    "deps": [{{"name": "nativeview_style_syntax", "pkg": "path+file:///repo/packages/core/style-syntax#0.1.0", "dep_kinds": [{{"kind": null, "target": null}}]}}]
                }},
                {{
                    "id": "path+file:///repo/packages/tools/cli#0.1.0",
                    "dependencies": ["path+file:///repo/packages/core/style-syntax#0.1.0"],
                    "deps": [{{"name": "nativeview_style_syntax", "pkg": "path+file:///repo/packages/core/style-syntax#0.1.0", "dep_kinds": [{{"kind": null, "target": null}}]}}]
                }}
            ]
        }}
    }}"#,
        t_syn = lib_target("nativeview_style_syntax", "/repo/packages/core/style-syntax"),
        t_vmac = proc_macro_target("nativeview_view_macros", "/repo/packages/core/view-macros"),
        t_view = lib_target("nativeview_view", "/repo/packages/core/view"),
        t_style = lib_target("nativeview_style", "/repo/packages/core/style"),
        t_helper = lib_target("nativeview_helper", "/repo/packages/core/helper"),
        t_ui = lib_target("nativeview_ui", "/repo/packages/framework/ui"),
        t_web = lib_target("nativeview_backend_web", "/repo/packages/backends/web"),
        t_cli = lib_target("nativeview_cli", "/repo/packages/tools/cli"),
    );
    let graph = PackageGraph::from_json(&json).expect("valid synthetic style-syntax graph");
    let violations = dag::check_zero_runtime_class_parsing(&graph);

    // Forbidden direct and transitive runtime chains are caught:
    assert!(
        violations.iter().any(|v| v.snippet == "nativeview-style -> nativeview-style-syntax"),
        "expected direct runtime dep on nativeview-style to fail: {violations:?}"
    );
    assert!(
        violations
            .iter()
            .any(|v| v.snippet == "nativeview-ui -> nativeview-helper -> nativeview-style-syntax"),
        "expected transitive runtime dep on nativeview-ui to fail: {violations:?}"
    );
    assert!(
        violations
            .iter()
            .any(|v| v.snippet == "nativeview-backend-web -> nativeview-style-syntax"),
        "expected backend runtime dep to fail: {violations:?}"
    );
    // Allowed proc-macro, dev-dep, and CLI consumers must pass cleanly:
    assert!(
        !violations.iter().any(|v| v.path.contains("packages/core/view/")),
        "proc-macro + dev-dep in nativeview-view must be allowed: {violations:?}"
    );
    assert!(
        !violations.iter().any(|v| v.path.contains("view-macros")),
        "nativeview-view-macros must be allowed: {violations:?}"
    );
    assert!(
        !violations.iter().any(|v| v.path.contains("packages/tools/cli/")),
        "nativeview-cli must be allowed: {violations:?}"
    );
}

