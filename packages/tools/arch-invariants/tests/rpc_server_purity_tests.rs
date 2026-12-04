//! Positive and negative unit tests for `rpc_dag::check_framework_rpc_server_purity`
//! and `rpc_dag::check_zero_fnv_crate_dep` using synthetic `guppy` `PackageGraph` fixtures.

use guppy::graph::PackageGraph;
use nativeview_arch_invariants::rpc_dag::{check_framework_rpc_server_purity, check_zero_fnv_crate_dep};

fn lib_target(name: &str, dir: &str) -> String {
    format!(
        r#"[{{"kind":["lib"],"crate_types":["lib"],"name":"{name}","src_path":"{dir}/src/lib.rs","edition":"2021","doc":true,"doctest":true,"test":true}}]"#
    )
}

fn ext_pkg(name: &str, ver: &str) -> String {
    let id = format!("registry+https://github.com/rust-lang/crates.io-index#{name}@{ver}");
    let ident = name.replace('-', "_");
    let targets = lib_target(&ident, &format!("/cargo/{name}"));
    format!(
        r#"{{"id":"{id}","name":"{name}","version":"{ver}","manifest_path":"/cargo/{name}/Cargo.toml","targets":{targets},"features":{{}},"dependencies":[]}}"#
    )
}

fn ext_node(name: &str, ver: &str) -> String {
    format!(
        r#"{{"id":"registry+https://github.com/rust-lang/crates.io-index#{name}@{ver}","dependencies":[],"deps":[]}}"#
    )
}

#[test]
fn unit_framework_rpc_server_purity_positive_and_negative() {
    let bad_meta = format!(
        r#"{{
        "version": 1, "workspace_root": "/repo", "target_directory": "/repo/target",
        "workspace_members": [
            "path+file:///repo/packages/core/engine#0.1.0",
            "path+file:///repo/packages/framework/rpc#0.1.0",
            "path+file:///repo/packages/framework/server#0.1.0",
            "path+file:///repo/packages/framework/http-hyper#0.1.0",
            "path+file:///repo/packages/framework/ssr#0.1.0"
        ],
        "packages": [
            {{
                "id": "path+file:///repo/packages/core/engine#0.1.0",
                "name": "nativeview-engine", "version": "0.1.0",
                "manifest_path": "/repo/packages/core/engine/Cargo.toml",
                "targets": {t_engine}, "features": {{}},
                "dependencies": [
                    {{ "name": "nativeview-rpc", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null, "path": "/repo/packages/framework/rpc" }},
                    {{ "name": "fnv", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/framework/rpc#0.1.0",
                "name": "nativeview-rpc", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/rpc/Cargo.toml",
                "targets": {t_rpc}, "features": {{}},
                "dependencies": [
                    {{ "name": "serde_json", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }},
                    {{ "name": "tokio", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }},
                    {{ "name": "web-sys", "req": "^0.3", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/framework/server#0.1.0",
                "name": "nativeview-server", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/server/Cargo.toml",
                "targets": {t_server}, "features": {{}},
                "dependencies": [
                    {{ "name": "hyper", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }},
                    {{ "name": "dioxus-core", "req": "^0.7", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/framework/http-hyper#0.1.0",
                "name": "nativeview-http-hyper", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/http-hyper/Cargo.toml",
                "targets": {t_hyper}, "features": {{}},
                "dependencies": [
                    {{ "name": "tokio", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }},
                    {{ "name": "hyper", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }},
                    {{ "name": "axum", "req": "^0.8", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }},
                    {{ "name": "serde_json", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/framework/ssr#0.1.0",
                "name": "nativeview-ssr", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/ssr/Cargo.toml",
                "targets": {t_ssr}, "features": {{}},
                "dependencies": [
                    {{ "name": "tokio", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }},
                    {{ "name": "axum", "req": "^0.8", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }},
                    {{ "name": "serde_json", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }}
                ]
            }},
            {p_sj}, {p_tokio}, {p_websys}, {p_hyper}, {p_dioxus}, {p_axum}, {p_fnv}
        ],
        "resolve": {{
            "nodes": [
                {{
                    "id": "path+file:///repo/packages/core/engine#0.1.0",
                    "dependencies": [
                        "path+file:///repo/packages/framework/rpc#0.1.0",
                        "registry+https://github.com/rust-lang/crates.io-index#fnv@1.0.7"
                    ],
                    "deps": [
                        {{ "name": "nativeview_rpc", "pkg": "path+file:///repo/packages/framework/rpc#0.1.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "fnv", "pkg": "registry+https://github.com/rust-lang/crates.io-index#fnv@1.0.7", "dep_kinds": [{{ "kind": null, "target": null }}] }}
                    ]
                }},
                {{
                    "id": "path+file:///repo/packages/framework/rpc#0.1.0",
                    "dependencies": [
                        "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0",
                        "registry+https://github.com/rust-lang/crates.io-index#tokio@1.0.0",
                        "registry+https://github.com/rust-lang/crates.io-index#web-sys@0.3.0"
                    ],
                    "deps": [
                        {{ "name": "serde_json", "pkg": "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "tokio", "pkg": "registry+https://github.com/rust-lang/crates.io-index#tokio@1.0.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "web_sys", "pkg": "registry+https://github.com/rust-lang/crates.io-index#web-sys@0.3.0", "dep_kinds": [{{ "kind": null, "target": null }}] }}
                    ]
                }},
                {{
                    "id": "path+file:///repo/packages/framework/server#0.1.0",
                    "dependencies": [
                        "registry+https://github.com/rust-lang/crates.io-index#hyper@1.0.0",
                        "registry+https://github.com/rust-lang/crates.io-index#dioxus-core@0.7.0"
                    ],
                    "deps": [
                        {{ "name": "hyper", "pkg": "registry+https://github.com/rust-lang/crates.io-index#hyper@1.0.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "dioxus_core", "pkg": "registry+https://github.com/rust-lang/crates.io-index#dioxus-core@0.7.0", "dep_kinds": [{{ "kind": null, "target": null }}] }}
                    ]
                }},
                {{
                    "id": "path+file:///repo/packages/framework/http-hyper#0.1.0",
                    "dependencies": [
                        "registry+https://github.com/rust-lang/crates.io-index#tokio@1.0.0",
                        "registry+https://github.com/rust-lang/crates.io-index#hyper@1.0.0",
                        "registry+https://github.com/rust-lang/crates.io-index#axum@0.8.0",
                        "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0"
                    ],
                    "deps": [
                        {{ "name": "tokio", "pkg": "registry+https://github.com/rust-lang/crates.io-index#tokio@1.0.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "hyper", "pkg": "registry+https://github.com/rust-lang/crates.io-index#hyper@1.0.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "axum", "pkg": "registry+https://github.com/rust-lang/crates.io-index#axum@0.8.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "serde_json", "pkg": "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0", "dep_kinds": [{{ "kind": null, "target": null }}] }}
                    ]
                }},
                {{
                    "id": "path+file:///repo/packages/framework/ssr#0.1.0",
                    "dependencies": [
                        "registry+https://github.com/rust-lang/crates.io-index#tokio@1.0.0",
                        "registry+https://github.com/rust-lang/crates.io-index#axum@0.8.0",
                        "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0"
                    ],
                    "deps": [
                        {{ "name": "tokio", "pkg": "registry+https://github.com/rust-lang/crates.io-index#tokio@1.0.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "axum", "pkg": "registry+https://github.com/rust-lang/crates.io-index#axum@0.8.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "serde_json", "pkg": "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0", "dep_kinds": [{{ "kind": null, "target": null }}] }}
                    ]
                }},
                {n_sj}, {n_tokio}, {n_websys}, {n_hyper}, {n_dioxus}, {n_axum}, {n_fnv}
            ]
        }}
    }}"#,
        t_engine = lib_target("nativeview_engine", "/repo/packages/core/engine"),
        t_rpc = lib_target("nativeview_rpc", "/repo/packages/framework/rpc"),
        t_server = lib_target("nativeview_server", "/repo/packages/framework/server"),
        t_hyper = lib_target("nativeview_http_hyper", "/repo/packages/framework/http-hyper"),
        t_ssr = lib_target("nativeview_ssr", "/repo/packages/framework/ssr"),
        p_sj = ext_pkg("serde_json", "1.0.0"),
        p_tokio = ext_pkg("tokio", "1.0.0"),
        p_websys = ext_pkg("web-sys", "0.3.0"),
        p_hyper = ext_pkg("hyper", "1.0.0"),
        p_dioxus = ext_pkg("dioxus-core", "0.7.0"),
        p_axum = ext_pkg("axum", "0.8.0"),
        p_fnv = ext_pkg("fnv", "1.0.7"),
        n_sj = ext_node("serde_json", "1.0.0"),
        n_tokio = ext_node("tokio", "1.0.0"),
        n_websys = ext_node("web-sys", "0.3.0"),
        n_hyper = ext_node("hyper", "1.0.0"),
        n_dioxus = ext_node("dioxus-core", "0.7.0"),
        n_axum = ext_node("axum", "0.8.0"),
        n_fnv = ext_node("fnv", "1.0.7"),
    );

    let bad_graph = PackageGraph::from_json(&bad_meta).expect("valid synthetic guppy metadata");
    let violations = check_framework_rpc_server_purity(&bad_graph);
    assert!(
        violations.iter().any(|v| v.path.contains("core/engine")),
        "must catch core -> framework dep: {violations:?}"
    );
    assert!(
        violations
            .iter()
            .any(|v| v.path.contains("framework/rpc") && v.snippet.contains("serde_json")),
        "must catch serde_json in nativeview-rpc: {violations:?}"
    );
    assert!(
        violations
            .iter()
            .any(|v| v.path.contains("framework/rpc") && v.snippet.contains("tokio")),
        "must catch tokio in sans-I/O nativeview-rpc: {violations:?}"
    );
    assert!(
        violations
            .iter()
            .any(|v| v.path.contains("framework/rpc") && v.snippet.contains("web-sys")),
        "must catch web-sys in sans-I/O nativeview-rpc: {violations:?}"
    );
    assert!(
        violations
            .iter()
            .any(|v| v.path.contains("framework/server") && v.snippet.contains("hyper")),
        "must catch hyper in sans-I/O nativeview-server: {violations:?}"
    );
    assert!(
        violations
            .iter()
            .any(|v| v.path.contains("framework/server") && v.snippet.contains("dioxus-core")),
        "must catch dioxus-core in sans-I/O nativeview-server: {violations:?}"
    );
    assert!(
        violations
            .iter()
            .any(|v| v.path.contains("framework/http-hyper") && v.snippet.contains("axum")),
        "must catch runtime axum in nativeview-http-hyper: {violations:?}"
    );
    assert!(
        violations
            .iter()
            .any(|v| v.path.contains("framework/http-hyper") && v.snippet.contains("serde_json")),
        "must catch serde_json in nativeview-http-hyper: {violations:?}"
    );
    assert!(
        violations
            .iter()
            .any(|v| v.path.contains("framework/ssr") && v.snippet.contains("axum")),
        "must catch runtime axum in nativeview-ssr: {violations:?}"
    );
    assert!(
        violations
            .iter()
            .any(|v| v.path.contains("framework/ssr") && v.snippet.contains("serde_json")),
        "must catch serde_json in nativeview-ssr: {violations:?}"
    );

    let fnv_violations = check_zero_fnv_crate_dep(&bad_graph);
    assert!(
        fnv_violations
            .iter()
            .any(|v| v.path.contains("core/engine") && v.snippet.contains("fnv")),
        "must catch fnv crate dependency: {fnv_violations:?}"
    );

    // Clean negative case: http-hyper/ssr MAY depend on tokio+hyper; rpc/http-hyper/ssr MAY have dev-only serde_json/axum.
    let clean_meta = format!(
        r#"{{
        "version": 1, "workspace_root": "/repo", "target_directory": "/repo/target",
        "workspace_members": [
            "path+file:///repo/packages/framework/rpc#0.1.0",
            "path+file:///repo/packages/framework/server#0.1.0",
            "path+file:///repo/packages/framework/http-hyper#0.1.0",
            "path+file:///repo/packages/framework/ssr#0.1.0"
        ],
        "packages": [
            {{
                "id": "path+file:///repo/packages/framework/rpc#0.1.0",
                "name": "nativeview-rpc", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/rpc/Cargo.toml",
                "targets": {t_rpc}, "features": {{}},
                "dependencies": [
                    {{ "name": "serde_json", "req": "^1", "kind": "dev", "optional": false, "uses_default_features": true, "features": [], "target": null }}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/framework/server#0.1.0",
                "name": "nativeview-server", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/server/Cargo.toml",
                "targets": {t_server}, "features": {{}},
                "dependencies": [
                    {{ "name": "nativeview-rpc", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null, "path": "/repo/packages/framework/rpc" }}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/framework/http-hyper#0.1.0",
                "name": "nativeview-http-hyper", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/http-hyper/Cargo.toml",
                "targets": {t_hyper}, "features": {{}},
                "dependencies": [
                    {{ "name": "nativeview-server", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null, "path": "/repo/packages/framework/server" }},
                    {{ "name": "tokio", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }},
                    {{ "name": "hyper", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }},
                    {{ "name": "axum", "req": "^0.8", "kind": "dev", "optional": false, "uses_default_features": true, "features": [], "target": null }}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/framework/ssr#0.1.0",
                "name": "nativeview-ssr", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/ssr/Cargo.toml",
                "targets": {t_ssr}, "features": {{}},
                "dependencies": [
                    {{ "name": "nativeview-http-hyper", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null, "path": "/repo/packages/framework/http-hyper" }},
                    {{ "name": "tokio", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }},
                    {{ "name": "axum", "req": "^0.8", "kind": "dev", "optional": false, "uses_default_features": true, "features": [], "target": null }}
                ]
            }},
            {p_sj}, {p_tokio}, {p_hyper}, {p_axum}
        ],
        "resolve": {{
            "nodes": [
                {{
                    "id": "path+file:///repo/packages/framework/rpc#0.1.0",
                    "dependencies": ["registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0"],
                    "deps": [{{ "name": "serde_json", "pkg": "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0", "dep_kinds": [{{ "kind": "dev", "target": null }}] }}]
                }},
                {{
                    "id": "path+file:///repo/packages/framework/server#0.1.0",
                    "dependencies": ["path+file:///repo/packages/framework/rpc#0.1.0"],
                    "deps": [{{ "name": "nativeview_rpc", "pkg": "path+file:///repo/packages/framework/rpc#0.1.0", "dep_kinds": [{{ "kind": null, "target": null }}] }}]
                }},
                {{
                    "id": "path+file:///repo/packages/framework/http-hyper#0.1.0",
                    "dependencies": [
                        "path+file:///repo/packages/framework/server#0.1.0",
                        "registry+https://github.com/rust-lang/crates.io-index#tokio@1.0.0",
                        "registry+https://github.com/rust-lang/crates.io-index#hyper@1.0.0",
                        "registry+https://github.com/rust-lang/crates.io-index#axum@0.8.0"
                    ],
                    "deps": [
                        {{ "name": "nativeview_server", "pkg": "path+file:///repo/packages/framework/server#0.1.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "tokio", "pkg": "registry+https://github.com/rust-lang/crates.io-index#tokio@1.0.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "hyper", "pkg": "registry+https://github.com/rust-lang/crates.io-index#hyper@1.0.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "axum", "pkg": "registry+https://github.com/rust-lang/crates.io-index#axum@0.8.0", "dep_kinds": [{{ "kind": "dev", "target": null }}] }}
                    ]
                }},
                {{
                    "id": "path+file:///repo/packages/framework/ssr#0.1.0",
                    "dependencies": [
                        "path+file:///repo/packages/framework/http-hyper#0.1.0",
                        "registry+https://github.com/rust-lang/crates.io-index#tokio@1.0.0",
                        "registry+https://github.com/rust-lang/crates.io-index#axum@0.8.0"
                    ],
                    "deps": [
                        {{ "name": "nativeview_http_hyper", "pkg": "path+file:///repo/packages/framework/http-hyper#0.1.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "tokio", "pkg": "registry+https://github.com/rust-lang/crates.io-index#tokio@1.0.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "axum", "pkg": "registry+https://github.com/rust-lang/crates.io-index#axum@0.8.0", "dep_kinds": [{{ "kind": "dev", "target": null }}] }}
                    ]
                }},
                {n_sj}, {n_tokio}, {n_hyper}, {n_axum}
            ]
        }}
    }}"#,
        t_rpc = lib_target("nativeview_rpc", "/repo/packages/framework/rpc"),
        t_server = lib_target("nativeview_server", "/repo/packages/framework/server"),
        t_hyper = lib_target("nativeview_http_hyper", "/repo/packages/framework/http-hyper"),
        t_ssr = lib_target("nativeview_ssr", "/repo/packages/framework/ssr"),
        p_sj = ext_pkg("serde_json", "1.0.0"),
        p_tokio = ext_pkg("tokio", "1.0.0"),
        p_hyper = ext_pkg("hyper", "1.0.0"),
        p_axum = ext_pkg("axum", "0.8.0"),
        n_sj = ext_node("serde_json", "1.0.0"),
        n_tokio = ext_node("tokio", "1.0.0"),
        n_hyper = ext_node("hyper", "1.0.0"),
        n_axum = ext_node("axum", "0.8.0"),
    );

    let clean_graph =
        PackageGraph::from_json(&clean_meta).expect("valid clean synthetic guppy metadata");
    let clean_violations = check_framework_rpc_server_purity(&clean_graph);
    assert!(
        clean_violations.is_empty(),
        "clean framework graph must have 0 violations: {clean_violations:?}"
    );
    assert!(
        check_zero_fnv_crate_dep(&clean_graph).is_empty(),
        "clean graph must have 0 fnv violations"
    );
}

/// Verifies the cfg-agnostic non-dev walk catches target-gated normal dependencies across
/// arbitrary `cfg(...)` predicates (wasi, freebsd, android) as well as transitive build-script deps.
#[test]
fn unit_rpc_purity_cfg_agnostic_walk_catches_target_gated_and_transitive_build_deps() {
    let meta = format!(
        r#"{{
        "version": 1, "workspace_root": "/repo", "target_directory": "/repo/target",
        "workspace_members": [
            "path+file:///repo/packages/core/engine#0.1.0",
            "path+file:///repo/packages/framework/rpc#0.1.0",
            "path+file:///repo/packages/framework/server#0.1.0",
            "path+file:///repo/packages/framework/http-hyper#0.1.0"
        ],
        "packages": [
            {{
                "id": "path+file:///repo/packages/core/engine#0.1.0",
                "name": "nativeview-engine", "version": "0.1.0",
                "manifest_path": "/repo/packages/core/engine/Cargo.toml",
                "targets": {t_engine}, "features": {{}},
                "dependencies": [
                    {{ "name": "build-helper", "req": "^1", "kind": "build", "optional": false, "uses_default_features": true, "features": [], "target": null }}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/framework/rpc#0.1.0",
                "name": "nativeview-rpc", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/rpc/Cargo.toml",
                "targets": {t_rpc}, "features": {{}},
                "dependencies": [
                    {{ "name": "tokio", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": "cfg(target_os = \"wasi\")" }}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/framework/server#0.1.0",
                "name": "nativeview-server", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/server/Cargo.toml",
                "targets": {t_server}, "features": {{}},
                "dependencies": [
                    {{ "name": "serde_json", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": "cfg(target_os = \"freebsd\")" }}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/framework/http-hyper#0.1.0",
                "name": "nativeview-http-hyper", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/http-hyper/Cargo.toml",
                "targets": {t_hyper}, "features": {{}},
                "dependencies": [
                    {{ "name": "serde_json", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": "cfg(target_os = \"android\")" }}
                ]
            }},
            {{
                "id": "registry+https://github.com/rust-lang/crates.io-index#build-helper@1.0.0",
                "name": "build-helper", "version": "1.0.0",
                "manifest_path": "/cargo/build-helper/Cargo.toml",
                "targets": {t_helper}, "features": {{}},
                "dependencies": [
                    {{ "name": "fnv", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }}
                ]
            }},
            {p_sj}, {p_tokio}, {p_fnv}
        ],
        "resolve": {{
            "nodes": [
                {{
                    "id": "path+file:///repo/packages/core/engine#0.1.0",
                    "dependencies": ["registry+https://github.com/rust-lang/crates.io-index#build-helper@1.0.0"],
                    "deps": [{{ "name": "build_helper", "pkg": "registry+https://github.com/rust-lang/crates.io-index#build-helper@1.0.0", "dep_kinds": [{{ "kind": "build", "target": null }}] }}]
                }},
                {{
                    "id": "path+file:///repo/packages/framework/rpc#0.1.0",
                    "dependencies": ["registry+https://github.com/rust-lang/crates.io-index#tokio@1.0.0"],
                    "deps": [{{ "name": "tokio", "pkg": "registry+https://github.com/rust-lang/crates.io-index#tokio@1.0.0", "dep_kinds": [{{ "kind": null, "target": "cfg(target_os = \"wasi\")" }}] }}]
                }},
                {{
                    "id": "path+file:///repo/packages/framework/server#0.1.0",
                    "dependencies": ["registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0"],
                    "deps": [{{ "name": "serde_json", "pkg": "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0", "dep_kinds": [{{ "kind": null, "target": "cfg(target_os = \"freebsd\")" }}] }}]
                }},
                {{
                    "id": "path+file:///repo/packages/framework/http-hyper#0.1.0",
                    "dependencies": ["registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0"],
                    "deps": [{{ "name": "serde_json", "pkg": "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0", "dep_kinds": [{{ "kind": null, "target": "cfg(target_os = \"android\")" }}] }}]
                }},
                {{
                    "id": "registry+https://github.com/rust-lang/crates.io-index#build-helper@1.0.0",
                    "dependencies": ["registry+https://github.com/rust-lang/crates.io-index#fnv@1.0.7"],
                    "deps": [{{ "name": "fnv", "pkg": "registry+https://github.com/rust-lang/crates.io-index#fnv@1.0.7", "dep_kinds": [{{ "kind": null, "target": null }}] }}]
                }},
                {n_sj}, {n_tokio}, {n_fnv}
            ]
        }}
    }}"#,
        t_engine = lib_target("nativeview_engine", "/repo/packages/core/engine"),
        t_rpc = lib_target("nativeview_rpc", "/repo/packages/framework/rpc"),
        t_server = lib_target("nativeview_server", "/repo/packages/framework/server"),
        t_hyper = lib_target("nativeview_http_hyper", "/repo/packages/framework/http-hyper"),
        t_helper = lib_target("build_helper", "/cargo/build-helper"),
        p_sj = ext_pkg("serde_json", "1.0.0"),
        p_tokio = ext_pkg("tokio", "1.0.0"),
        p_fnv = ext_pkg("fnv", "1.0.7"),
        n_sj = ext_node("serde_json", "1.0.0"),
        n_tokio = ext_node("tokio", "1.0.0"),
        n_fnv = ext_node("fnv", "1.0.7"),
    );

    let graph = PackageGraph::from_json(&meta).expect("valid target-cfg synthetic graph");
    let violations = check_framework_rpc_server_purity(&graph);
    assert!(
        violations
            .iter()
            .any(|v| v.path.contains("framework/rpc") && v.snippet.contains("tokio")),
        "must catch wasi-gated tokio in nativeview-rpc: {violations:?}"
    );
    assert!(
        violations
            .iter()
            .any(|v| v.path.contains("framework/server") && v.snippet.contains("serde_json")),
        "must catch freebsd-gated serde_json in nativeview-server: {violations:?}"
    );
    assert!(
        violations
            .iter()
            .any(|v| v.path.contains("framework/http-hyper") && v.snippet.contains("serde_json")),
        "must catch android-gated serde_json in nativeview-http-hyper: {violations:?}"
    );
    let fnv_violations = check_zero_fnv_crate_dep(&graph);
    assert!(
        fnv_violations
            .iter()
            .any(|v| v.path.contains("core/engine") && v.snippet.contains("fnv")),
        "must catch transitive build-script fnv dependency: {fnv_violations:?}"
    );
}

/// Positive & negative unit tests for `packages/framework/http-wasip2` runtime bans and
/// `packages/framework/rpc-*` purity scanning.
#[test]
fn unit_http_wasip2_and_rpc_ext_purity_positive_and_negative() {
    let banned_wasip2 = [
        ("tokio", "1.0.0"),
        ("hyper", "1.0.0"),
        ("hyper-util", "0.1.0"),
        ("tower", "0.5.0"),
        ("tower-service", "0.3.0"),
        ("mio", "1.0.0"),
        ("dioxus-core", "0.7.0"),
        ("web-sys", "0.3.0"),
        ("wasm-bindgen", "0.2.0"),
        ("wstd", "0.5.0"),
        ("axum", "0.8.0"),
        ("serde_json", "1.0.0"),
    ];

    let mut ext_pkgs = Vec::new();
    let mut ext_nodes = Vec::new();
    let mut wasip2_deps_decl = Vec::new();
    let mut wasip2_deps_ids = Vec::new();
    let mut wasip2_deps_entries = Vec::new();

    for (name, ver) in banned_wasip2 {
        ext_pkgs.push(ext_pkg(name, ver));
        ext_nodes.push(ext_node(name, ver));
        let pkg_id = format!("registry+https://github.com/rust-lang/crates.io-index#{name}@{ver}");
        let ident = name.replace('-', "_");
        wasip2_deps_decl.push(format!(
            r#"{{ "name": "{name}", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": "cfg(target_os = \"wasi\")" }}"#
        ));
        wasip2_deps_ids.push(format!(r#""{pkg_id}""#));
        wasip2_deps_entries.push(format!(
            r#"{{ "name": "{ident}", "pkg": "{pkg_id}", "dep_kinds": [{{ "kind": null, "target": "cfg(target_os = \"wasi\")" }}] }}"#
        ));
    }

    let bad_meta = format!(
        r#"{{
        "version": 1, "workspace_root": "/repo", "target_directory": "/repo/target",
        "workspace_members": [
            "path+file:///repo/packages/framework/rpc#0.1.0",
            "path+file:///repo/packages/framework/rpc-edge#0.1.0",
            "path+file:///repo/packages/framework/server#0.1.0",
            "path+file:///repo/packages/framework/http-wasip2#0.1.0"
        ],
        "packages": [
            {{
                "id": "path+file:///repo/packages/framework/rpc#0.1.0",
                "name": "nativeview-rpc", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/rpc/Cargo.toml",
                "targets": {t_rpc}, "features": {{}}, "dependencies": []
            }},
            {{
                "id": "path+file:///repo/packages/framework/rpc-edge#0.1.0",
                "name": "nv-rpc-edge", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/rpc-edge/Cargo.toml",
                "targets": {t_rpc_edge}, "features": {{}},
                "dependencies": [
                    {{ "name": "serde_json", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }},
                    {{ "name": "axum", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/framework/server#0.1.0",
                "name": "nativeview-server", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/server/Cargo.toml",
                "targets": {t_server}, "features": {{}}, "dependencies": []
            }},
            {{
                "id": "path+file:///repo/packages/framework/http-wasip2#0.1.0",
                "name": "nativeview-http-wasip2", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/http-wasip2/Cargo.toml",
                "targets": {t_wasip2}, "features": {{}},
                "dependencies": [{wasip2_decl}]
            }},
            {pkgs}
        ],
        "resolve": {{
            "nodes": [
                {{ "id": "path+file:///repo/packages/framework/rpc#0.1.0", "dependencies": [], "deps": [] }},
                {{
                    "id": "path+file:///repo/packages/framework/rpc-edge#0.1.0",
                    "dependencies": [
                        "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0",
                        "registry+https://github.com/rust-lang/crates.io-index#axum@0.8.0"
                    ],
                    "deps": [
                        {{ "name": "serde_json", "pkg": "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "axum", "pkg": "registry+https://github.com/rust-lang/crates.io-index#axum@0.8.0", "dep_kinds": [{{ "kind": null, "target": null }}] }}
                    ]
                }},
                {{ "id": "path+file:///repo/packages/framework/server#0.1.0", "dependencies": [], "deps": [] }},
                {{
                    "id": "path+file:///repo/packages/framework/http-wasip2#0.1.0",
                    "dependencies": [{wasip2_ids}],
                    "deps": [{wasip2_entries}]
                }},
                {nodes}
            ]
        }}
    }}"#,
        t_rpc = lib_target("nativeview_rpc", "/repo/packages/framework/rpc"),
        t_rpc_edge = lib_target("nv_rpc_edge", "/repo/packages/framework/rpc-edge"),
        t_server = lib_target("nativeview_server", "/repo/packages/framework/server"),
        t_wasip2 = lib_target("nativeview_http_wasip2", "/repo/packages/framework/http-wasip2"),
        wasip2_decl = wasip2_deps_decl.join(","),
        wasip2_ids = wasip2_deps_ids.join(","),
        wasip2_entries = wasip2_deps_entries.join(","),
        pkgs = ext_pkgs.join(","),
        nodes = ext_nodes.join(","),
    );

    let bad_graph = PackageGraph::from_json(&bad_meta).expect("valid http-wasip2 synthetic graph");
    let violations = check_framework_rpc_server_purity(&bad_graph);

    for (name, _) in banned_wasip2 {
        assert!(
            violations
                .iter()
                .any(|v| v.path.contains("framework/http-wasip2") && v.snippet.contains(name)),
            "must ban `{name}` in packages/framework/http-wasip2: {violations:?}"
        );
    }
    assert!(
        violations
            .iter()
            .any(|v| v.path.contains("framework/rpc-edge") && v.snippet.contains("serde_json")),
        "must ban `serde_json` in packages/framework/rpc-*: {violations:?}"
    );
    assert!(
        violations
            .iter()
            .any(|v| v.path.contains("framework/rpc-edge") && v.snippet.contains("axum")),
        "must ban runtime `axum` in packages/framework/rpc-*: {violations:?}"
    );

    // Clean negative case: http-wasip2 MAY depend on wasip2 + nativeview-server + dev-only criterion;
    // rpc-* MAY have dev-only serde_json/axum.
    let clean_meta = format!(
        r#"{{
        "version": 1, "workspace_root": "/repo", "target_directory": "/repo/target",
        "workspace_members": [
            "path+file:///repo/packages/framework/rpc#0.1.0",
            "path+file:///repo/packages/framework/rpc-edge#0.1.0",
            "path+file:///repo/packages/framework/server#0.1.0",
            "path+file:///repo/packages/framework/http-wasip2#0.1.0"
        ],
        "packages": [
            {{
                "id": "path+file:///repo/packages/framework/rpc#0.1.0",
                "name": "nativeview-rpc", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/rpc/Cargo.toml",
                "targets": {t_rpc}, "features": {{}}, "dependencies": []
            }},
            {{
                "id": "path+file:///repo/packages/framework/rpc-edge#0.1.0",
                "name": "nv-rpc-edge", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/rpc-edge/Cargo.toml",
                "targets": {t_rpc_edge}, "features": {{}},
                "dependencies": [
                    {{ "name": "nativeview-rpc", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null, "path": "/repo/packages/framework/rpc" }},
                    {{ "name": "serde_json", "req": "^1", "kind": "dev", "optional": false, "uses_default_features": true, "features": [], "target": null }}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/framework/server#0.1.0",
                "name": "nativeview-server", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/server/Cargo.toml",
                "targets": {t_server}, "features": {{}},
                "dependencies": [
                    {{ "name": "nativeview-rpc", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null, "path": "/repo/packages/framework/rpc" }}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/framework/http-wasip2#0.1.0",
                "name": "nativeview-http-wasip2", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/http-wasip2/Cargo.toml",
                "targets": {t_wasip2}, "features": {{}},
                "dependencies": [
                    {{ "name": "nativeview-server", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null, "path": "/repo/packages/framework/server" }},
                    {{ "name": "wasip2", "req": "^2", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": "cfg(all(target_arch = \"wasm32\", target_os = \"wasi\"))" }},
                    {{ "name": "criterion", "req": "^0.8", "kind": "dev", "optional": false, "uses_default_features": true, "features": [], "target": null }}
                ]
            }},
            {p_wasip2}, {p_crit}, {p_sj}
        ],
        "resolve": {{
            "nodes": [
                {{ "id": "path+file:///repo/packages/framework/rpc#0.1.0", "dependencies": [], "deps": [] }},
                {{
                    "id": "path+file:///repo/packages/framework/rpc-edge#0.1.0",
                    "dependencies": [
                        "path+file:///repo/packages/framework/rpc#0.1.0",
                        "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0"
                    ],
                    "deps": [
                        {{ "name": "nativeview_rpc", "pkg": "path+file:///repo/packages/framework/rpc#0.1.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "serde_json", "pkg": "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0", "dep_kinds": [{{ "kind": "dev", "target": null }}] }}
                    ]
                }},
                {{
                    "id": "path+file:///repo/packages/framework/server#0.1.0",
                    "dependencies": ["path+file:///repo/packages/framework/rpc#0.1.0"],
                    "deps": [{{ "name": "nativeview_rpc", "pkg": "path+file:///repo/packages/framework/rpc#0.1.0", "dep_kinds": [{{ "kind": null, "target": null }}] }}]
                }},
                {{
                    "id": "path+file:///repo/packages/framework/http-wasip2#0.1.0",
                    "dependencies": [
                        "path+file:///repo/packages/framework/server#0.1.0",
                        "registry+https://github.com/rust-lang/crates.io-index#wasip2@2.0.1",
                        "registry+https://github.com/rust-lang/crates.io-index#criterion@0.8.2"
                    ],
                    "deps": [
                        {{ "name": "nativeview_server", "pkg": "path+file:///repo/packages/framework/server#0.1.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "wasip2", "pkg": "registry+https://github.com/rust-lang/crates.io-index#wasip2@2.0.1", "dep_kinds": [{{ "kind": null, "target": "cfg(all(target_arch = \"wasm32\", target_os = \"wasi\"))" }}] }},
                        {{ "name": "criterion", "pkg": "registry+https://github.com/rust-lang/crates.io-index#criterion@0.8.2", "dep_kinds": [{{ "kind": "dev", "target": null }}] }}
                    ]
                }},
                {n_wasip2}, {n_crit}, {n_sj}
            ]
        }}
    }}"#,
        t_rpc = lib_target("nativeview_rpc", "/repo/packages/framework/rpc"),
        t_rpc_edge = lib_target("nv_rpc_edge", "/repo/packages/framework/rpc-edge"),
        t_server = lib_target("nativeview_server", "/repo/packages/framework/server"),
        t_wasip2 = lib_target("nativeview_http_wasip2", "/repo/packages/framework/http-wasip2"),
        p_wasip2 = ext_pkg("wasip2", "2.0.1"),
        p_crit = ext_pkg("criterion", "0.8.2"),
        p_sj = ext_pkg("serde_json", "1.0.0"),
        n_wasip2 = ext_node("wasip2", "2.0.1"),
        n_crit = ext_node("criterion", "0.8.2"),
        n_sj = ext_node("serde_json", "1.0.0"),
    );

    let clean_graph =
        PackageGraph::from_json(&clean_meta).expect("valid clean http-wasip2 synthetic graph");
    let clean_violations = check_framework_rpc_server_purity(&clean_graph);
    assert!(
        clean_violations.is_empty(),
        "clean http-wasip2 + rpc-* graph must have 0 violations: {clean_violations:?}"
    );
}

/// Verifies that non-target verification cfgs (like `cfg(hax)` inside `libcrux-intrinsics`) and
/// unenabled optional third-party features do not cause false positives in `packages/framework/rpc-*`,
/// while real target-gated edges on any supported target still trigger violations.
#[test]
fn unit_rpc_purity_ignores_non_target_cfg_hax_and_unenabled_optional_third_party_features() {
    let meta = format!(
        r#"{{
        "version": 1, "workspace_root": "/repo", "target_directory": "/repo/target",
        "workspace_members": [
            "path+file:///repo/packages/framework/rpc#0.1.0",
            "path+file:///repo/packages/framework/server#0.1.0",
            "path+file:///repo/packages/framework/rpc-wire#0.1.0"
        ],
        "packages": [
            {{
                "id": "path+file:///repo/packages/framework/rpc#0.1.0",
                "name": "nativeview-rpc", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/rpc/Cargo.toml",
                "targets": {t_rpc}, "features": {{}}, "dependencies": []
            }},
            {{
                "id": "path+file:///repo/packages/framework/server#0.1.0",
                "name": "nativeview-server", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/server/Cargo.toml",
                "targets": {t_server}, "features": {{}}, "dependencies": []
            }},
            {{
                "id": "path+file:///repo/packages/framework/rpc-wire#0.1.0",
                "name": "nativeview-rpc-wire", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/rpc-wire/Cargo.toml",
                "targets": {t_rpc_wire}, "features": {{}},
                "dependencies": [
                    {{ "name": "crypto-dep", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }}
                ]
            }},
            {{
                "id": "registry+https://github.com/rust-lang/crates.io-index#crypto-dep@1.0.0",
                "name": "crypto-dep", "version": "1.0.0",
                "manifest_path": "/cargo/crypto-dep/Cargo.toml",
                "targets": {t_crypto},
                "features": {{ "default": [], "json-debug": ["dep:serde_json"] }},
                "dependencies": [
                    {{ "name": "hax-lib", "req": "^0.4", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": "cfg(hax)" }},
                    {{ "name": "serde_json", "req": "^1", "kind": null, "optional": true, "uses_default_features": true, "features": [], "target": null }}
                ]
            }},
            {{
                "id": "registry+https://github.com/rust-lang/crates.io-index#hax-lib@0.4.0",
                "name": "hax-lib", "version": "0.4.0",
                "manifest_path": "/cargo/hax-lib/Cargo.toml",
                "targets": {t_hax}, "features": {{}},
                "dependencies": [
                    {{ "name": "serde_json", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }}
                ]
            }},
            {p_sj}
        ],
        "resolve": {{
            "nodes": [
                {{ "id": "path+file:///repo/packages/framework/rpc#0.1.0", "dependencies": [], "deps": [] }},
                {{ "id": "path+file:///repo/packages/framework/server#0.1.0", "dependencies": [], "deps": [] }},
                {{
                    "id": "path+file:///repo/packages/framework/rpc-wire#0.1.0",
                    "dependencies": ["registry+https://github.com/rust-lang/crates.io-index#crypto-dep@1.0.0"],
                    "deps": [
                        {{ "name": "crypto_dep", "pkg": "registry+https://github.com/rust-lang/crates.io-index#crypto-dep@1.0.0", "dep_kinds": [{{ "kind": null, "target": null }}] }}
                    ]
                }},
                {{
                    "id": "registry+https://github.com/rust-lang/crates.io-index#crypto-dep@1.0.0",
                    "dependencies": [
                        "registry+https://github.com/rust-lang/crates.io-index#hax-lib@0.4.0",
                        "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0"
                    ],
                    "deps": [
                        {{ "name": "hax_lib", "pkg": "registry+https://github.com/rust-lang/crates.io-index#hax-lib@0.4.0", "dep_kinds": [{{ "kind": null, "target": "cfg(hax)" }}] }},
                        {{ "name": "serde_json", "pkg": "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0", "dep_kinds": [{{ "kind": null, "target": null }}] }}
                    ]
                }},
                {{
                    "id": "registry+https://github.com/rust-lang/crates.io-index#hax-lib@0.4.0",
                    "dependencies": ["registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0"],
                    "deps": [
                        {{ "name": "serde_json", "pkg": "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0", "dep_kinds": [{{ "kind": null, "target": null }}] }}
                    ]
                }},
                {n_sj}
            ]
        }}
    }}"#,
        t_rpc = lib_target("nativeview_rpc", "/repo/packages/framework/rpc"),
        t_server = lib_target("nativeview_server", "/repo/packages/framework/server"),
        t_rpc_wire = lib_target("nativeview_rpc_wire", "/repo/packages/framework/rpc-wire"),
        t_crypto = lib_target("crypto_dep", "/cargo/crypto-dep"),
        t_hax = lib_target("hax_lib", "/cargo/hax-lib"),
        p_sj = ext_pkg("serde_json", "1.0.0"),
        n_sj = ext_node("serde_json", "1.0.0"),
    );

    let graph = PackageGraph::from_json(&meta).expect("valid cfg(hax) synthetic graph");
    let violations = check_framework_rpc_server_purity(&graph);
    assert!(
        violations.is_empty(),
        "cfg(hax) and disabled optional third-party features must not false-positive: {violations:?}"
    );

    // Positive 1: enabling the optional third-party `json-debug` feature MUST catch `serde_json`.
    let enabled_feature_meta = meta.replace(
        r#""features": [], "target": null"#,
        r#""features": ["json-debug"], "target": null"#,
    );
    let enabled_graph =
        PackageGraph::from_json(&enabled_feature_meta).expect("valid feature-enabled graph");
    let enabled_violations = check_framework_rpc_server_purity(&enabled_graph);
    assert!(
        enabled_violations
            .iter()
            .any(|v| v.path.contains("framework/rpc-wire") && v.snippet.contains("serde_json")),
        "enabling third-party optional feature `json-debug` must catch serde_json: {enabled_violations:?}"
    );

    // Positive 2: a real target-gated edge (`cfg(target_os = "ios")`) MUST still be caught.
    let ios_meta = meta.replace(
        r#""target": "cfg(hax)""#,
        r#""target": "cfg(target_os = \"ios\")""#,
    );
    let ios_graph = PackageGraph::from_json(&ios_meta).expect("valid ios target-gated graph");
    let ios_violations = check_framework_rpc_server_purity(&ios_graph);
    assert!(
        ios_violations
            .iter()
            .any(|v| v.path.contains("framework/rpc-wire") && v.snippet.contains("serde_json")),
        "real target_os = ios edge must catch transitive serde_json: {ios_violations:?}"
    );
}

#[test]
fn unit_sync_sans_io_purity_positive_and_negative() {
    // 1. Negative (clean): pure sans-I/O `nativeview-sync` + `axum`-free `nativeview-sync-server` must pass with 0 violations.
    let clean_meta = format!(
        r#"{{
        "version": 1, "workspace_root": "/repo", "target_directory": "/repo/target",
        "workspace_members": [
            "path+file:///repo/packages/framework/rpc#0.1.0",
            "path+file:///repo/packages/framework/server#0.1.0",
            "path+file:///repo/packages/framework/sync#0.1.0",
            "path+file:///repo/packages/framework/sync-server#0.1.0"
        ],
        "packages": [
            {{
                "id": "path+file:///repo/packages/framework/rpc#0.1.0",
                "name": "nativeview-rpc", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/rpc/Cargo.toml",
                "targets": {t_rpc}, "features": {{}}, "dependencies": []
            }},
            {{
                "id": "path+file:///repo/packages/framework/server#0.1.0",
                "name": "nativeview-server", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/server/Cargo.toml",
                "targets": {t_server}, "features": {{}}, "dependencies": []
            }},
            {{
                "id": "path+file:///repo/packages/framework/sync#0.1.0",
                "name": "nativeview-sync", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/sync/Cargo.toml",
                "targets": {t_sync}, "features": {{}},
                "dependencies": [
                    {{ "name": "bytes", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/framework/sync-server#0.1.0",
                "name": "nativeview-sync-server", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/sync-server/Cargo.toml",
                "targets": {t_sync_srv}, "features": {{}},
                "dependencies": [
                    {{ "name": "bytes", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }}
                ]
            }},
            {p_bytes}
        ],
        "resolve": {{
            "nodes": [
                {{ "id": "path+file:///repo/packages/framework/rpc#0.1.0", "dependencies": [], "deps": [] }},
                {{ "id": "path+file:///repo/packages/framework/server#0.1.0", "dependencies": [], "deps": [] }},
                {{
                    "id": "path+file:///repo/packages/framework/sync#0.1.0",
                    "dependencies": ["registry+https://github.com/rust-lang/crates.io-index#bytes@1.0.0"],
                    "deps": [{{ "name": "bytes", "pkg": "registry+https://github.com/rust-lang/crates.io-index#bytes@1.0.0", "dep_kinds": [{{ "kind": null, "target": null }}] }}]
                }},
                {{
                    "id": "path+file:///repo/packages/framework/sync-server#0.1.0",
                    "dependencies": ["registry+https://github.com/rust-lang/crates.io-index#bytes@1.0.0"],
                    "deps": [{{ "name": "bytes", "pkg": "registry+https://github.com/rust-lang/crates.io-index#bytes@1.0.0", "dep_kinds": [{{ "kind": null, "target": null }}] }}]
                }},
                {n_bytes}
            ]
        }}
    }}"#,
        t_rpc = lib_target("nativeview_rpc", "/repo/packages/framework/rpc"),
        t_server = lib_target("nativeview_server", "/repo/packages/framework/server"),
        t_sync = lib_target("nativeview_sync", "/repo/packages/framework/sync"),
        t_sync_srv = lib_target("nativeview_sync_server", "/repo/packages/framework/sync-server"),
        p_bytes = ext_pkg("bytes", "1.0.0"),
        n_bytes = ext_node("bytes", "1.0.0"),
    );
    let clean_graph = PackageGraph::from_json(&clean_meta).expect("valid clean sync graph");
    assert!(nativeview_arch_invariants::rpc_dag::workspace_has_sync_crate(&clean_graph));
    let clean_violations = check_framework_rpc_server_purity(&clean_graph);
    assert!(clean_violations.is_empty(), "clean sync graph must pass: {clean_violations:?}");

    // 2. Positive: direct, optional feature-gated, and target-gated (`wasm32` / `wasi`) banned deps
    //    on `nativeview-sync` + runtime `axum`/`serde_json` on `nativeview-sync-server` must ALL be caught.
    let bad_meta = format!(
        r#"{{
        "version": 1, "workspace_root": "/repo", "target_directory": "/repo/target",
        "workspace_members": [
            "path+file:///repo/packages/framework/rpc#0.1.0",
            "path+file:///repo/packages/framework/server#0.1.0",
            "path+file:///repo/packages/framework/sync#0.1.0",
            "path+file:///repo/packages/framework/sync-server#0.1.0"
        ],
        "packages": [
            {{
                "id": "path+file:///repo/packages/framework/rpc#0.1.0",
                "name": "nativeview-rpc", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/rpc/Cargo.toml",
                "targets": {t_rpc}, "features": {{}}, "dependencies": []
            }},
            {{
                "id": "path+file:///repo/packages/framework/server#0.1.0",
                "name": "nativeview-server", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/server/Cargo.toml",
                "targets": {t_server}, "features": {{}}, "dependencies": []
            }},
            {{
                "id": "path+file:///repo/packages/framework/sync#0.1.0",
                "name": "nativeview-sync", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/sync/Cargo.toml",
                "targets": {t_sync},
                "features": {{ "opt-ws": ["dep:tungstenite"] }},
                "dependencies": [
                    {{ "name": "tokio", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }},
                    {{ "name": "dioxus-core", "req": "^0.7", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }},
                    {{ "name": "web-sys", "req": "^0.3", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": "cfg(target_arch = \"wasm32\")" }},
                    {{ "name": "wasip2", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": "cfg(target_os = \"wasi\")" }},
                    {{ "name": "smol", "req": "^2", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }},
                    {{ "name": "tungstenite", "req": "^0.26", "kind": null, "optional": true, "uses_default_features": true, "features": [], "target": null }},
                    {{ "name": "serde_json", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/framework/sync-server#0.1.0",
                "name": "nativeview-sync-server", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/sync-server/Cargo.toml",
                "targets": {t_sync_srv}, "features": {{}},
                "dependencies": [
                    {{ "name": "axum", "req": "^0.8", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }},
                    {{ "name": "serde_json", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }}
                ]
            }},
            {p_tokio}, {p_dioxus}, {p_websys}, {p_wasip2}, {p_smol}, {p_tung}, {p_sj}, {p_axum}
        ],
        "resolve": {{
            "nodes": [
                {{ "id": "path+file:///repo/packages/framework/rpc#0.1.0", "dependencies": [], "deps": [] }},
                {{ "id": "path+file:///repo/packages/framework/server#0.1.0", "dependencies": [], "deps": [] }},
                {{
                    "id": "path+file:///repo/packages/framework/sync#0.1.0",
                    "dependencies": [
                        "registry+https://github.com/rust-lang/crates.io-index#tokio@1.0.0",
                        "registry+https://github.com/rust-lang/crates.io-index#dioxus-core@0.7.0",
                        "registry+https://github.com/rust-lang/crates.io-index#web-sys@0.3.0",
                        "registry+https://github.com/rust-lang/crates.io-index#wasip2@1.0.0",
                        "registry+https://github.com/rust-lang/crates.io-index#smol@2.0.0",
                        "registry+https://github.com/rust-lang/crates.io-index#tungstenite@0.26.0",
                        "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0"
                    ],
                    "deps": [
                        {{ "name": "tokio", "pkg": "registry+https://github.com/rust-lang/crates.io-index#tokio@1.0.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "dioxus_core", "pkg": "registry+https://github.com/rust-lang/crates.io-index#dioxus-core@0.7.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "web_sys", "pkg": "registry+https://github.com/rust-lang/crates.io-index#web-sys@0.3.0", "dep_kinds": [{{ "kind": null, "target": "cfg(target_arch = \"wasm32\")" }}] }},
                        {{ "name": "wasip2", "pkg": "registry+https://github.com/rust-lang/crates.io-index#wasip2@1.0.0", "dep_kinds": [{{ "kind": null, "target": "cfg(target_os = \"wasi\")" }}] }},
                        {{ "name": "smol", "pkg": "registry+https://github.com/rust-lang/crates.io-index#smol@2.0.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "tungstenite", "pkg": "registry+https://github.com/rust-lang/crates.io-index#tungstenite@0.26.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "serde_json", "pkg": "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0", "dep_kinds": [{{ "kind": null, "target": null }}] }}
                    ]
                }},
                {{
                    "id": "path+file:///repo/packages/framework/sync-server#0.1.0",
                    "dependencies": [
                        "registry+https://github.com/rust-lang/crates.io-index#axum@0.8.0",
                        "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0"
                    ],
                    "deps": [
                        {{ "name": "axum", "pkg": "registry+https://github.com/rust-lang/crates.io-index#axum@0.8.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "serde_json", "pkg": "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0", "dep_kinds": [{{ "kind": null, "target": null }}] }}
                    ]
                }},
                {n_tokio}, {n_dioxus}, {n_websys}, {n_wasip2}, {n_smol}, {n_tung}, {n_sj}, {n_axum}
            ]
        }}
    }}"#,
        t_rpc = lib_target("nativeview_rpc", "/repo/packages/framework/rpc"),
        t_server = lib_target("nativeview_server", "/repo/packages/framework/server"),
        t_sync = lib_target("nativeview_sync", "/repo/packages/framework/sync"),
        t_sync_srv = lib_target("nativeview_sync_server", "/repo/packages/framework/sync-server"),
        p_tokio = ext_pkg("tokio", "1.0.0"),
        p_dioxus = ext_pkg("dioxus-core", "0.7.0"),
        p_websys = ext_pkg("web-sys", "0.3.0"),
        p_wasip2 = ext_pkg("wasip2", "1.0.0"),
        p_smol = ext_pkg("smol", "2.0.0"),
        p_tung = ext_pkg("tungstenite", "0.26.0"),
        p_sj = ext_pkg("serde_json", "1.0.0"),
        p_axum = ext_pkg("axum", "0.8.0"),
        n_tokio = ext_node("tokio", "1.0.0"),
        n_dioxus = ext_node("dioxus-core", "0.7.0"),
        n_websys = ext_node("web-sys", "0.3.0"),
        n_wasip2 = ext_node("wasip2", "1.0.0"),
        n_smol = ext_node("smol", "2.0.0"),
        n_tung = ext_node("tungstenite", "0.26.0"),
        n_sj = ext_node("serde_json", "1.0.0"),
        n_axum = ext_node("axum", "0.8.0"),
    );

    let bad_graph = PackageGraph::from_json(&bad_meta).expect("valid bad sync synthetic graph");
    let violations = check_framework_rpc_server_purity(&bad_graph);
    for banned in ["tokio", "dioxus-core", "web-sys", "wasip2", "smol", "tungstenite", "serde_json"] {
        assert!(
            violations
                .iter()
                .any(|v| v.path.contains("sync/Cargo.toml") && v.snippet.contains(banned)),
            "expected nativeview-sync {banned} violation: {violations:?}"
        );
    }
    assert!(
        violations
            .iter()
            .any(|v| v.path.contains("sync-server/Cargo.toml") && v.snippet.contains("axum")),
        "expected nativeview-sync-server axum violation: {violations:?}"
    );
    assert!(
        violations
            .iter()
            .any(|v| v.path.contains("sync-server/Cargo.toml") && v.snippet.contains("serde_json")),
        "expected nativeview-sync-server serde_json violation: {violations:?}"
    );
}

#[test]
fn unit_sync_dioxus_and_sync_web_purity_positive_and_negative() {
    let clean_meta = format!(
        r#"{{
        "version": 1, "workspace_root": "/repo", "target_directory": "/repo/target",
        "workspace_members": [
            "path+file:///repo/packages/framework/rpc#0.1.0",
            "path+file:///repo/packages/framework/server#0.1.0",
            "path+file:///repo/packages/framework/sync-dioxus#0.1.0",
            "path+file:///repo/packages/framework/sync-web#0.1.0"
        ],
        "packages": [
            {{
                "id": "path+file:///repo/packages/framework/rpc#0.1.0",
                "name": "nativeview-rpc", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/rpc/Cargo.toml",
                "targets": {t_rpc}, "features": {{}}, "dependencies": []
            }},
            {{
                "id": "path+file:///repo/packages/framework/server#0.1.0",
                "name": "nativeview-server", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/server/Cargo.toml",
                "targets": {t_server}, "features": {{}}, "dependencies": []
            }},
            {{
                "id": "path+file:///repo/packages/framework/sync-dioxus#0.1.0",
                "name": "nativeview-sync-dioxus", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/sync-dioxus/Cargo.toml",
                "targets": {t_sd}, "features": {{}},
                "dependencies": [
                    {{ "name": "dioxus-core", "req": "^0.7", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/framework/sync-web#0.1.0",
                "name": "nativeview-sync-web", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/sync-web/Cargo.toml",
                "targets": {t_sw}, "features": {{}},
                "dependencies": [
                    {{ "name": "web-sys", "req": "^0.3", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": "cfg(all(target_arch = \"wasm32\", target_os = \"unknown\"))" }},
                    {{ "name": "wasm-bindgen", "req": "^0.2", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": "cfg(all(target_arch = \"wasm32\", target_os = \"unknown\"))" }}
                ]
            }},
            {p_dioxus}, {p_websys}, {p_wb}
        ],
        "resolve": {{
            "nodes": [
                {{ "id": "path+file:///repo/packages/framework/rpc#0.1.0", "dependencies": [], "deps": [] }},
                {{ "id": "path+file:///repo/packages/framework/server#0.1.0", "dependencies": [], "deps": [] }},
                {{
                    "id": "path+file:///repo/packages/framework/sync-dioxus#0.1.0",
                    "dependencies": ["registry+https://github.com/rust-lang/crates.io-index#dioxus-core@0.7.0"],
                    "deps": [{{ "name": "dioxus_core", "pkg": "registry+https://github.com/rust-lang/crates.io-index#dioxus-core@0.7.0", "dep_kinds": [{{ "kind": null, "target": null }}] }}]
                }},
                {{
                    "id": "path+file:///repo/packages/framework/sync-web#0.1.0",
                    "dependencies": [
                        "registry+https://github.com/rust-lang/crates.io-index#web-sys@0.3.0",
                        "registry+https://github.com/rust-lang/crates.io-index#wasm-bindgen@0.2.0"
                    ],
                    "deps": [
                        {{ "name": "web_sys", "pkg": "registry+https://github.com/rust-lang/crates.io-index#web-sys@0.3.0", "dep_kinds": [{{ "kind": null, "target": "cfg(all(target_arch = \"wasm32\", target_os = \"unknown\"))" }}] }},
                        {{ "name": "wasm_bindgen", "pkg": "registry+https://github.com/rust-lang/crates.io-index#wasm-bindgen@0.2.0", "dep_kinds": [{{ "kind": null, "target": "cfg(all(target_arch = \"wasm32\", target_os = \"unknown\"))" }}] }}
                    ]
                }},
                {n_dioxus}, {n_websys}, {n_wb}
            ]
        }}
    }}"#,
        t_rpc = lib_target("nativeview_rpc", "/repo/packages/framework/rpc"),
        t_server = lib_target("nativeview_server", "/repo/packages/framework/server"),
        t_sd = lib_target("nativeview_sync_dioxus", "/repo/packages/framework/sync-dioxus"),
        t_sw = lib_target("nativeview_sync_web", "/repo/packages/framework/sync-web"),
        p_dioxus = ext_pkg("dioxus-core", "0.7.0"),
        p_websys = ext_pkg("web-sys", "0.3.0"),
        p_wb = ext_pkg("wasm-bindgen", "0.2.0"),
        n_dioxus = ext_node("dioxus-core", "0.7.0"),
        n_websys = ext_node("web-sys", "0.3.0"),
        n_wb = ext_node("wasm-bindgen", "0.2.0"),
    );
    let clean_graph = PackageGraph::from_json(&clean_meta).expect("valid clean sync-dioxus/web graph");
    assert!(nativeview_arch_invariants::rpc_dag::workspace_has_sync_dioxus_and_web_crates(&clean_graph));
    let clean_v = check_framework_rpc_server_purity(&clean_graph);
    assert!(clean_v.is_empty(), "clean sync-dioxus + sync-web must pass: {clean_v:?}");

    let bad_meta = format!(
        r#"{{
        "version": 1, "workspace_root": "/repo", "target_directory": "/repo/target",
        "workspace_members": [
            "path+file:///repo/packages/framework/rpc#0.1.0",
            "path+file:///repo/packages/framework/server#0.1.0",
            "path+file:///repo/packages/framework/sync-dioxus#0.1.0",
            "path+file:///repo/packages/framework/sync-web#0.1.0"
        ],
        "packages": [
            {{
                "id": "path+file:///repo/packages/framework/rpc#0.1.0",
                "name": "nativeview-rpc", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/rpc/Cargo.toml",
                "targets": {t_rpc}, "features": {{}}, "dependencies": []
            }},
            {{
                "id": "path+file:///repo/packages/framework/server#0.1.0",
                "name": "nativeview-server", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/server/Cargo.toml",
                "targets": {t_server}, "features": {{}}, "dependencies": []
            }},
            {{
                "id": "path+file:///repo/packages/framework/sync-dioxus#0.1.0",
                "name": "nativeview-sync-dioxus", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/sync-dioxus/Cargo.toml",
                "targets": {t_sd}, "features": {{}},
                "dependencies": [
                    {{ "name": "wstd", "req": "^0.5", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }},
                    {{ "name": "tokio", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }},
                    {{ "name": "hyper", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }},
                    {{ "name": "axum", "req": "^0.8", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }},
                    {{ "name": "web-sys", "req": "^0.3", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": "cfg(target_arch = \"wasm32\")" }},
                    {{ "name": "wasm-bindgen", "req": "^0.2", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": "cfg(target_arch = \"wasm32\")" }},
                    {{ "name": "serde_json", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/framework/sync-web#0.1.0",
                "name": "nativeview-sync-web", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/sync-web/Cargo.toml",
                "targets": {t_sw}, "features": {{}},
                "dependencies": [
                    {{ "name": "wstd", "req": "^0.5", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }},
                    {{ "name": "tokio", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }},
                    {{ "name": "hyper", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }},
                    {{ "name": "axum", "req": "^0.8", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }},
                    {{ "name": "web-sys", "req": "^0.3", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }},
                    {{ "name": "wasm-bindgen", "req": "^0.2", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": "cfg(target_arch = \"wasm32\")" }},
                    {{ "name": "js-sys", "req": "^0.3", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }},
                    {{ "name": "serde_json", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }}
                ]
            }},
            {p_wstd}, {p_tokio}, {p_hyper}, {p_axum}, {p_websys}, {p_wb}, {p_js}, {p_sj}
        ],
        "resolve": {{
            "nodes": [
                {{ "id": "path+file:///repo/packages/framework/rpc#0.1.0", "dependencies": [], "deps": [] }},
                {{ "id": "path+file:///repo/packages/framework/server#0.1.0", "dependencies": [], "deps": [] }},
                {{
                    "id": "path+file:///repo/packages/framework/sync-dioxus#0.1.0",
                    "dependencies": [
                        "registry+https://github.com/rust-lang/crates.io-index#wstd@0.5.0",
                        "registry+https://github.com/rust-lang/crates.io-index#tokio@1.0.0",
                        "registry+https://github.com/rust-lang/crates.io-index#hyper@1.0.0",
                        "registry+https://github.com/rust-lang/crates.io-index#axum@0.8.0",
                        "registry+https://github.com/rust-lang/crates.io-index#web-sys@0.3.0",
                        "registry+https://github.com/rust-lang/crates.io-index#wasm-bindgen@0.2.0",
                        "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0"
                    ],
                    "deps": [
                        {{ "name": "wstd", "pkg": "registry+https://github.com/rust-lang/crates.io-index#wstd@0.5.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "tokio", "pkg": "registry+https://github.com/rust-lang/crates.io-index#tokio@1.0.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "hyper", "pkg": "registry+https://github.com/rust-lang/crates.io-index#hyper@1.0.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "axum", "pkg": "registry+https://github.com/rust-lang/crates.io-index#axum@0.8.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "web_sys", "pkg": "registry+https://github.com/rust-lang/crates.io-index#web-sys@0.3.0", "dep_kinds": [{{ "kind": null, "target": "cfg(target_arch = \"wasm32\")" }}] }},
                        {{ "name": "wasm_bindgen", "pkg": "registry+https://github.com/rust-lang/crates.io-index#wasm-bindgen@0.2.0", "dep_kinds": [{{ "kind": null, "target": "cfg(target_arch = \"wasm32\")" }}] }},
                        {{ "name": "serde_json", "pkg": "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0", "dep_kinds": [{{ "kind": null, "target": null }}] }}
                    ]
                }},
                {{
                    "id": "path+file:///repo/packages/framework/sync-web#0.1.0",
                    "dependencies": [
                        "registry+https://github.com/rust-lang/crates.io-index#wstd@0.5.0",
                        "registry+https://github.com/rust-lang/crates.io-index#tokio@1.0.0",
                        "registry+https://github.com/rust-lang/crates.io-index#hyper@1.0.0",
                        "registry+https://github.com/rust-lang/crates.io-index#axum@0.8.0",
                        "registry+https://github.com/rust-lang/crates.io-index#web-sys@0.3.0",
                        "registry+https://github.com/rust-lang/crates.io-index#wasm-bindgen@0.2.0",
                        "registry+https://github.com/rust-lang/crates.io-index#js-sys@0.3.0",
                        "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0"
                    ],
                    "deps": [
                        {{ "name": "wstd", "pkg": "registry+https://github.com/rust-lang/crates.io-index#wstd@0.5.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "tokio", "pkg": "registry+https://github.com/rust-lang/crates.io-index#tokio@1.0.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "hyper", "pkg": "registry+https://github.com/rust-lang/crates.io-index#hyper@1.0.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "axum", "pkg": "registry+https://github.com/rust-lang/crates.io-index#axum@0.8.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "web_sys", "pkg": "registry+https://github.com/rust-lang/crates.io-index#web-sys@0.3.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "wasm_bindgen", "pkg": "registry+https://github.com/rust-lang/crates.io-index#wasm-bindgen@0.2.0", "dep_kinds": [{{ "kind": null, "target": "cfg(target_arch = \"wasm32\")" }}] }},
                        {{ "name": "js_sys", "pkg": "registry+https://github.com/rust-lang/crates.io-index#js-sys@0.3.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "serde_json", "pkg": "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0", "dep_kinds": [{{ "kind": null, "target": null }}] }}
                    ]
                }},
                {n_wstd}, {n_tokio}, {n_hyper}, {n_axum}, {n_websys}, {n_wb}, {n_js}, {n_sj}
            ]
        }}
    }}"#,
        t_rpc = lib_target("nativeview_rpc", "/repo/packages/framework/rpc"),
        t_server = lib_target("nativeview_server", "/repo/packages/framework/server"),
        t_sd = lib_target("nativeview_sync_dioxus", "/repo/packages/framework/sync-dioxus"),
        t_sw = lib_target("nativeview_sync_web", "/repo/packages/framework/sync-web"),
        p_wstd = ext_pkg("wstd", "0.5.0"),
        p_tokio = ext_pkg("tokio", "1.0.0"),
        p_hyper = ext_pkg("hyper", "1.0.0"),
        p_axum = ext_pkg("axum", "0.8.0"),
        p_websys = ext_pkg("web-sys", "0.3.0"),
        p_wb = ext_pkg("wasm-bindgen", "0.2.0"),
        p_js = ext_pkg("js-sys", "0.3.0"),
        p_sj = ext_pkg("serde_json", "1.0.0"),
        n_wstd = ext_node("wstd", "0.5.0"),
        n_tokio = ext_node("tokio", "1.0.0"),
        n_hyper = ext_node("hyper", "1.0.0"),
        n_axum = ext_node("axum", "0.8.0"),
        n_websys = ext_node("web-sys", "0.3.0"),
        n_wb = ext_node("wasm-bindgen", "0.2.0"),
        n_js = ext_node("js-sys", "0.3.0"),
        n_sj = ext_node("serde_json", "1.0.0"),
    );
    let bad_graph = PackageGraph::from_json(&bad_meta).expect("valid bad sync-dioxus/web graph");
    let bad_v = check_framework_rpc_server_purity(&bad_graph);
    for banned in [
        "wstd",
        "tokio",
        "hyper",
        "axum",
        "web-sys",
        "wasm-bindgen",
        "serde_json",
    ] {
        assert!(
            bad_v
                .iter()
                .any(|v| v.path.contains("sync-dioxus/Cargo.toml") && v.snippet.contains(banned)),
            "expected sync-dioxus {banned} violation: {bad_v:?}"
        );
    }
    for banned in [
        "wstd",
        "tokio",
        "hyper",
        "axum",
        "web-sys",
        "wasm-bindgen",
        "js-sys",
        "serde_json",
    ] {
        assert!(
            bad_v
                .iter()
                .any(|v| v.path.contains("sync-web/Cargo.toml") && v.snippet.contains(banned)),
            "expected sync-web {banned} violation: {bad_v:?}"
        );
    }
    // Verify `axum` is reported exactly once per crate (no duplicate violation).
    assert_eq!(
        bad_v
            .iter()
            .filter(|v| v.path.contains("sync-dioxus/Cargo.toml") && v.snippet.contains("axum"))
            .count(),
        1
    );
    assert_eq!(
        bad_v
            .iter()
            .filter(|v| v.path.contains("sync-web/Cargo.toml") && v.snippet.contains("axum"))
            .count(),
        1
    );
}

#[test]
fn unit_zero_fnv_allows_narrow_h2_edge_on_http2_server_crates_only() {
    let t_core = lib_target("nativeview_engine", "/repo/packages/core/engine");
    let t_sync = lib_target("nativeview_sync", "/repo/packages/framework/sync");
    let t_hyper = lib_target("nativeview_http_hyper", "/repo/packages/framework/http-hyper");
    let t_sync_srv = lib_target("nativeview_sync_server", "/repo/packages/framework/sync-server");
    let t_h2 = lib_target("h2", "/cargo/h2");
    let t_other = lib_target("other_crate", "/cargo/other-crate");
    let p_fnv = ext_pkg("fnv", "1.0.7");
    let n_fnv = ext_node("fnv", "1.0.7");

    // 1. Clean: `nativeview-http-hyper` & `nativeview-sync-server` reaching `fnv` strictly via `h2 -> fnv` passes.
    let ok_meta = format!(
        r#"{{
        "version": 1, "workspace_root": "/repo", "target_directory": "/repo/target",
        "workspace_members": [
            "path+file:///repo/packages/framework/http-hyper#0.1.0",
            "path+file:///repo/packages/framework/sync-server#0.1.0"
        ],
        "packages": [
            {{
                "id": "path+file:///repo/packages/framework/http-hyper#0.1.0",
                "name": "nativeview-http-hyper", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/http-hyper/Cargo.toml",
                "targets": {t_hyper}, "features": {{}},
                "dependencies": [
                    {{ "name": "h2", "req": "^0.4", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/framework/sync-server#0.1.0",
                "name": "nativeview-sync-server", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/sync-server/Cargo.toml",
                "targets": {t_sync_srv}, "features": {{}},
                "dependencies": [
                    {{ "name": "nativeview-http-hyper", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null, "path": "/repo/packages/framework/http-hyper" }}
                ]
            }},
            {{
                "id": "registry+https://github.com/rust-lang/crates.io-index#h2@0.4.21",
                "name": "h2", "version": "0.4.21",
                "manifest_path": "/cargo/h2/Cargo.toml",
                "targets": {t_h2}, "features": {{}},
                "dependencies": [
                    {{ "name": "fnv", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }}
                ]
            }},
            {p_fnv}
        ],
        "resolve": {{
            "nodes": [
                {{
                    "id": "path+file:///repo/packages/framework/http-hyper#0.1.0",
                    "dependencies": ["registry+https://github.com/rust-lang/crates.io-index#h2@0.4.21"],
                    "deps": [{{ "name": "h2", "pkg": "registry+https://github.com/rust-lang/crates.io-index#h2@0.4.21", "dep_kinds": [{{ "kind": null, "target": null }}] }}]
                }},
                {{
                    "id": "path+file:///repo/packages/framework/sync-server#0.1.0",
                    "dependencies": ["path+file:///repo/packages/framework/http-hyper#0.1.0"],
                    "deps": [{{ "name": "nativeview_http_hyper", "pkg": "path+file:///repo/packages/framework/http-hyper#0.1.0", "dep_kinds": [{{ "kind": null, "target": null }}] }}]
                }},
                {{
                    "id": "registry+https://github.com/rust-lang/crates.io-index#h2@0.4.21",
                    "dependencies": ["registry+https://github.com/rust-lang/crates.io-index#fnv@1.0.7"],
                    "deps": [{{ "name": "fnv", "pkg": "registry+https://github.com/rust-lang/crates.io-index#fnv@1.0.7", "dep_kinds": [{{ "kind": null, "target": null }}] }}]
                }},
                {n_fnv}
            ]
        }}
    }}"#
    );
    let ok_graph = PackageGraph::from_json(&ok_meta).expect("valid h2-fnv graph");
    let ok_v = check_zero_fnv_crate_dep(&ok_graph);
    assert!(
        ok_v.is_empty(),
        "narrow upstream h2->fnv on http-hyper/sync-server must be permitted: {ok_v:?}"
    );

    // 2. Violations: (a) direct fnv on http-hyper, (b) non-h2 transitive fnv on sync-server,
    //    and (c) h2->fnv on core/engine or sans-I/O sync MUST ALL FAIL.
    let bad_meta = format!(
        r#"{{
        "version": 1, "workspace_root": "/repo", "target_directory": "/repo/target",
        "workspace_members": [
            "path+file:///repo/packages/core/engine#0.1.0",
            "path+file:///repo/packages/framework/sync#0.1.0",
            "path+file:///repo/packages/framework/http-hyper#0.1.0",
            "path+file:///repo/packages/framework/sync-server#0.1.0"
        ],
        "packages": [
            {{
                "id": "path+file:///repo/packages/core/engine#0.1.0",
                "name": "nativeview-engine", "version": "0.1.0",
                "manifest_path": "/repo/packages/core/engine/Cargo.toml",
                "targets": {t_core}, "features": {{}},
                "dependencies": [
                    {{ "name": "h2", "req": "^0.4", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/framework/sync#0.1.0",
                "name": "nativeview-sync", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/sync/Cargo.toml",
                "targets": {t_sync}, "features": {{}},
                "dependencies": [
                    {{ "name": "h2", "req": "^0.4", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/framework/http-hyper#0.1.0",
                "name": "nativeview-http-hyper", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/http-hyper/Cargo.toml",
                "targets": {t_hyper}, "features": {{}},
                "dependencies": [
                    {{ "name": "h2", "req": "^0.4", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }},
                    {{ "name": "fnv", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/framework/sync-server#0.1.0",
                "name": "nativeview-sync-server", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/sync-server/Cargo.toml",
                "targets": {t_sync_srv}, "features": {{}},
                "dependencies": [
                    {{ "name": "h2", "req": "^0.4", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }},
                    {{ "name": "other-crate", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }}
                ]
            }},
            {{
                "id": "registry+https://github.com/rust-lang/crates.io-index#h2@0.4.21",
                "name": "h2", "version": "0.4.21",
                "manifest_path": "/cargo/h2/Cargo.toml",
                "targets": {t_h2}, "features": {{}},
                "dependencies": [
                    {{ "name": "fnv", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }}
                ]
            }},
            {{
                "id": "registry+https://github.com/rust-lang/crates.io-index#other-crate@1.0.0",
                "name": "other-crate", "version": "1.0.0",
                "manifest_path": "/cargo/other-crate/Cargo.toml",
                "targets": {t_other}, "features": {{}},
                "dependencies": [
                    {{ "name": "fnv", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }}
                ]
            }},
            {p_fnv}
        ],
        "resolve": {{
            "nodes": [
                {{
                    "id": "path+file:///repo/packages/core/engine#0.1.0",
                    "dependencies": ["registry+https://github.com/rust-lang/crates.io-index#h2@0.4.21"],
                    "deps": [{{ "name": "h2", "pkg": "registry+https://github.com/rust-lang/crates.io-index#h2@0.4.21", "dep_kinds": [{{ "kind": null, "target": null }}] }}]
                }},
                {{
                    "id": "path+file:///repo/packages/framework/sync#0.1.0",
                    "dependencies": ["registry+https://github.com/rust-lang/crates.io-index#h2@0.4.21"],
                    "deps": [{{ "name": "h2", "pkg": "registry+https://github.com/rust-lang/crates.io-index#h2@0.4.21", "dep_kinds": [{{ "kind": null, "target": null }}] }}]
                }},
                {{
                    "id": "path+file:///repo/packages/framework/http-hyper#0.1.0",
                    "dependencies": [
                        "registry+https://github.com/rust-lang/crates.io-index#h2@0.4.21",
                        "registry+https://github.com/rust-lang/crates.io-index#fnv@1.0.7"
                    ],
                    "deps": [
                        {{ "name": "h2", "pkg": "registry+https://github.com/rust-lang/crates.io-index#h2@0.4.21", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "fnv", "pkg": "registry+https://github.com/rust-lang/crates.io-index#fnv@1.0.7", "dep_kinds": [{{ "kind": null, "target": null }}] }}
                    ]
                }},
                {{
                    "id": "path+file:///repo/packages/framework/sync-server#0.1.0",
                    "dependencies": [
                        "registry+https://github.com/rust-lang/crates.io-index#h2@0.4.21",
                        "registry+https://github.com/rust-lang/crates.io-index#other-crate@1.0.0"
                    ],
                    "deps": [
                        {{ "name": "h2", "pkg": "registry+https://github.com/rust-lang/crates.io-index#h2@0.4.21", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "other_crate", "pkg": "registry+https://github.com/rust-lang/crates.io-index#other-crate@1.0.0", "dep_kinds": [{{ "kind": null, "target": null }}] }}
                    ]
                }},
                {{
                    "id": "registry+https://github.com/rust-lang/crates.io-index#h2@0.4.21",
                    "dependencies": ["registry+https://github.com/rust-lang/crates.io-index#fnv@1.0.7"],
                    "deps": [{{ "name": "fnv", "pkg": "registry+https://github.com/rust-lang/crates.io-index#fnv@1.0.7", "dep_kinds": [{{ "kind": null, "target": null }}] }}]
                }},
                {{
                    "id": "registry+https://github.com/rust-lang/crates.io-index#other-crate@1.0.0",
                    "dependencies": ["registry+https://github.com/rust-lang/crates.io-index#fnv@1.0.7"],
                    "deps": [{{ "name": "fnv", "pkg": "registry+https://github.com/rust-lang/crates.io-index#fnv@1.0.7", "dep_kinds": [{{ "kind": null, "target": null }}] }}]
                }},
                {n_fnv}
            ]
        }}
    }}"#
    );
    let bad_graph = PackageGraph::from_json(&bad_meta).expect("valid bad h2-fnv graph");
    let bad_v = check_zero_fnv_crate_dep(&bad_graph);
    for expected_path in [
        "core/engine/Cargo.toml",
        "framework/sync/Cargo.toml",
        "framework/http-hyper/Cargo.toml",
        "framework/sync-server/Cargo.toml",
    ] {
        assert!(
            bad_v.iter().any(|v| v.path.contains(expected_path)),
            "expected fnv violation on `{expected_path}`: {bad_v:?}"
        );
    }
}
