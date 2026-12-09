use super::*;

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
