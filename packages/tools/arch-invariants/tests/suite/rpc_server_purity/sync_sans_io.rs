use super::*;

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
                    {{ "name": "async-std", "req": "^0.7", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }},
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
            {p_tokio}, {p_async_std}, {p_websys}, {p_wasip2}, {p_smol}, {p_tung}, {p_sj}, {p_axum}
        ],
        "resolve": {{
            "nodes": [
                {{ "id": "path+file:///repo/packages/framework/rpc#0.1.0", "dependencies": [], "deps": [] }},
                {{ "id": "path+file:///repo/packages/framework/server#0.1.0", "dependencies": [], "deps": [] }},
                {{
                    "id": "path+file:///repo/packages/framework/sync#0.1.0",
                    "dependencies": [
                        "registry+https://github.com/rust-lang/crates.io-index#tokio@1.0.0",
                        "registry+https://github.com/rust-lang/crates.io-index#async-std@0.7.0",
                        "registry+https://github.com/rust-lang/crates.io-index#web-sys@0.3.0",
                        "registry+https://github.com/rust-lang/crates.io-index#wasip2@1.0.0",
                        "registry+https://github.com/rust-lang/crates.io-index#smol@2.0.0",
                        "registry+https://github.com/rust-lang/crates.io-index#tungstenite@0.26.0",
                        "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0"
                    ],
                    "deps": [
                        {{ "name": "tokio", "pkg": "registry+https://github.com/rust-lang/crates.io-index#tokio@1.0.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
                        {{ "name": "async_std", "pkg": "registry+https://github.com/rust-lang/crates.io-index#async-std@0.7.0", "dep_kinds": [{{ "kind": null, "target": null }}] }},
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
                {n_tokio}, {n_async_std}, {n_websys}, {n_wasip2}, {n_smol}, {n_tung}, {n_sj}, {n_axum}
            ]
        }}
    }}"#,
        t_rpc = lib_target("nativeview_rpc", "/repo/packages/framework/rpc"),
        t_server = lib_target("nativeview_server", "/repo/packages/framework/server"),
        t_sync = lib_target("nativeview_sync", "/repo/packages/framework/sync"),
        t_sync_srv = lib_target("nativeview_sync_server", "/repo/packages/framework/sync-server"),
        p_tokio = ext_pkg("tokio", "1.0.0"),
        p_async_std = ext_pkg("async-std", "0.7.0"),
        p_websys = ext_pkg("web-sys", "0.3.0"),
        p_wasip2 = ext_pkg("wasip2", "1.0.0"),
        p_smol = ext_pkg("smol", "2.0.0"),
        p_tung = ext_pkg("tungstenite", "0.26.0"),
        p_sj = ext_pkg("serde_json", "1.0.0"),
        p_axum = ext_pkg("axum", "0.8.0"),
        n_tokio = ext_node("tokio", "1.0.0"),
        n_async_std = ext_node("async-std", "0.7.0"),
        n_websys = ext_node("web-sys", "0.3.0"),
        n_wasip2 = ext_node("wasip2", "1.0.0"),
        n_smol = ext_node("smol", "2.0.0"),
        n_tung = ext_node("tungstenite", "0.26.0"),
        n_sj = ext_node("serde_json", "1.0.0"),
        n_axum = ext_node("axum", "0.8.0"),
    );

    let bad_graph = PackageGraph::from_json(&bad_meta).expect("valid bad sync synthetic graph");
    let violations = check_framework_rpc_server_purity(&bad_graph);
    for banned in ["tokio", "async-std", "web-sys", "wasip2", "smol", "tungstenite", "serde_json"] {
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
fn unit_sync_view_and_sync_web_purity_positive_and_negative() {
    let clean_meta = format!(
        r#"{{
        "version": 1, "workspace_root": "/repo", "target_directory": "/repo/target",
        "workspace_members": [
            "path+file:///repo/packages/framework/rpc#0.1.0",
            "path+file:///repo/packages/framework/server#0.1.0",
            "path+file:///repo/packages/framework/sync-view#0.1.0",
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
                "id": "path+file:///repo/packages/framework/sync-view#0.1.0",
                "name": "nativeview-sync-view", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/sync-view/Cargo.toml",
                "targets": {t_sd}, "features": {{}},
                "dependencies": [
                    {{ "name": "smallvec", "req": "^1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null }}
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
            {p_async_std}, {p_websys}, {p_wb}
        ],
        "resolve": {{
            "nodes": [
                {{ "id": "path+file:///repo/packages/framework/rpc#0.1.0", "dependencies": [], "deps": [] }},
                {{ "id": "path+file:///repo/packages/framework/server#0.1.0", "dependencies": [], "deps": [] }},
                {{
                    "id": "path+file:///repo/packages/framework/sync-view#0.1.0",
                    "dependencies": ["registry+https://github.com/rust-lang/crates.io-index#smallvec@1.0.0"],
                    "deps": [{{ "name": "smallvec", "pkg": "registry+https://github.com/rust-lang/crates.io-index#smallvec@1.0.0", "dep_kinds": [{{ "kind": null, "target": null }}] }}]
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
                {n_async_std}, {n_websys}, {n_wb}
            ]
        }}
    }}"#,
        t_rpc = lib_target("nativeview_rpc", "/repo/packages/framework/rpc"),
        t_server = lib_target("nativeview_server", "/repo/packages/framework/server"),
        t_sd = lib_target("nativeview_sync_view", "/repo/packages/framework/sync-view"),
        t_sw = lib_target("nativeview_sync_web", "/repo/packages/framework/sync-web"),
        p_async_std = ext_pkg("smallvec", "1.0.0"),
        p_websys = ext_pkg("web-sys", "0.3.0"),
        p_wb = ext_pkg("wasm-bindgen", "0.2.0"),
        n_async_std = ext_node("smallvec", "1.0.0"),
        n_websys = ext_node("web-sys", "0.3.0"),
        n_wb = ext_node("wasm-bindgen", "0.2.0"),
    );
    let clean_graph = PackageGraph::from_json(&clean_meta).expect("valid clean sync-view/web graph");
    assert!(nativeview_arch_invariants::rpc_dag::workspace_has_sync_view_and_web_crates(&clean_graph));
    let clean_v = check_framework_rpc_server_purity(&clean_graph);
    assert!(clean_v.is_empty(), "clean sync-view + sync-web must pass: {clean_v:?}");

    let bad_meta = format!(
        r#"{{
        "version": 1, "workspace_root": "/repo", "target_directory": "/repo/target",
        "workspace_members": [
            "path+file:///repo/packages/framework/rpc#0.1.0",
            "path+file:///repo/packages/framework/server#0.1.0",
            "path+file:///repo/packages/framework/sync-view#0.1.0",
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
                "id": "path+file:///repo/packages/framework/sync-view#0.1.0",
                "name": "nativeview-sync-view", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/sync-view/Cargo.toml",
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
                    "id": "path+file:///repo/packages/framework/sync-view#0.1.0",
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
        t_sd = lib_target("nativeview_sync_view", "/repo/packages/framework/sync-view"),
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
    let bad_graph = PackageGraph::from_json(&bad_meta).expect("valid bad sync-view/web graph");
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
                .any(|v| v.path.contains("sync-view/Cargo.toml") && v.snippet.contains(banned)),
            "expected sync-view {banned} violation: {bad_v:?}"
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
            .filter(|v| v.path.contains("sync-view/Cargo.toml") && v.snippet.contains("axum"))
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

