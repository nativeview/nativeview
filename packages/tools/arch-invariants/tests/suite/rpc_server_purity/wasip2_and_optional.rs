use super::*;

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
        ("async-std", "0.7.0"),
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

