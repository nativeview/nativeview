//! `examples_dag`: packages never depend on examples.

use super::*;

#[test]
fn unit_examples_dag_covers_clean_vacuous_dev_transitive_target_gated_and_renamed_edges() {
    // 1. Clean graph: packages/tools/cli -> core/abi; examples/nativeview-docs-site -> (nativeview-docs, nativeview-ui).
    let clean_json = format!(
        r#"{{
        "version": 1, "workspace_root": "/repo", "target_directory": "/repo/target",
        "workspace_members": [
            "path+file:///repo/packages/tools/cli#0.1.0",
            "path+file:///repo/packages/core/abi#0.1.0",
            "path+file:///repo/packages/framework/docs#0.1.0",
            "path+file:///repo/packages/framework/ui#0.1.0",
            "path+file:///repo/examples/nativeview-docs-site#0.1.0"
        ],
        "packages": [
            {{
                "id": "path+file:///repo/packages/tools/cli#0.1.0", "name": "nativeview-cli", "version": "0.1.0",
                "manifest_path": "/repo/packages/tools/cli/Cargo.toml", "targets": {t_cli}, "features": {{}},
                "dependencies": [
                    {{"name": "nativeview-abi", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null, "path": "/repo/packages/core/abi"}}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/core/abi#0.1.0", "name": "nativeview-abi", "version": "0.1.0",
                "manifest_path": "/repo/packages/core/abi/Cargo.toml", "targets": {t_abi}, "features": {{}},
                "dependencies": []
            }},
            {{
                "id": "path+file:///repo/packages/framework/docs#0.1.0", "name": "nativeview-docs", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/docs/Cargo.toml", "targets": {t_docs}, "features": {{}},
                "dependencies": []
            }},
            {{
                "id": "path+file:///repo/packages/framework/ui#0.1.0", "name": "nativeview-ui", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/ui/Cargo.toml", "targets": {t_ui}, "features": {{}},
                "dependencies": []
            }},
            {{
                "id": "path+file:///repo/examples/nativeview-docs-site#0.1.0", "name": "nativeview-docs-site", "version": "0.1.0",
                "manifest_path": "/repo/examples/nativeview-docs-site/Cargo.toml", "targets": {t_site}, "features": {{}},
                "dependencies": [
                    {{"name": "nativeview-docs", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null, "path": "/repo/packages/framework/docs"}},
                    {{"name": "nativeview-ui", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null, "path": "/repo/packages/framework/ui"}}
                ]
            }}
        ],
        "resolve": {{
            "nodes": [
                {{"id": "path+file:///repo/packages/tools/cli#0.1.0", "dependencies": ["path+file:///repo/packages/core/abi#0.1.0"], "deps": [{{"name": "nativeview_abi", "pkg": "path+file:///repo/packages/core/abi#0.1.0", "dep_kinds": [{{"kind": null, "target": null}}]}}]}},
                {{"id": "path+file:///repo/packages/core/abi#0.1.0", "dependencies": [], "deps": []}},
                {{"id": "path+file:///repo/packages/framework/docs#0.1.0", "dependencies": [], "deps": []}},
                {{"id": "path+file:///repo/packages/framework/ui#0.1.0", "dependencies": [], "deps": []}},
                {{"id": "path+file:///repo/examples/nativeview-docs-site#0.1.0", "dependencies": ["path+file:///repo/packages/framework/docs#0.1.0", "path+file:///repo/packages/framework/ui#0.1.0"], "deps": [{{"name": "nativeview_docs", "pkg": "path+file:///repo/packages/framework/docs#0.1.0", "dep_kinds": [{{"kind": null, "target": null}}]}}, {{"name": "nativeview_ui", "pkg": "path+file:///repo/packages/framework/ui#0.1.0", "dep_kinds": [{{"kind": null, "target": null}}]}}]}}
            ]
        }}
    }}"#,
        t_cli = lib_target("nativeview_cli", "/repo/packages/tools/cli"),
        t_abi = lib_target("nativeview_abi", "/repo/packages/core/abi"),
        t_docs = lib_target("nativeview_docs", "/repo/packages/framework/docs"),
        t_ui = lib_target("nativeview_ui", "/repo/packages/framework/ui"),
        t_site = lib_target("nativeview_docs_site", "/repo/examples/nativeview-docs-site"),
    );
    let clean_graph = PackageGraph::from_json(&clean_json).expect("valid clean examples_dag graph");
    let clean_v = examples_dag::check_packages_zero_example_deps(&clean_graph);
    assert!(clean_v.is_empty(), "clean graph must have 0 violations: {clean_v:?}");

    // 2. Vacuous-pass guard: workspace missing `packages/tools/cli` must fail.
    let no_cli_json = format!(
        r#"{{
        "version": 1, "workspace_root": "/repo", "target_directory": "/repo/target",
        "workspace_members": ["path+file:///repo/packages/core/abi#0.1.0"],
        "packages": [
            {{"id": "path+file:///repo/packages/core/abi#0.1.0", "name": "nativeview-abi", "version": "0.1.0", "manifest_path": "/repo/packages/core/abi/Cargo.toml", "targets": {t_abi}, "features": {{}}, "dependencies": []}}
        ],
        "resolve": {{ "nodes": [{{"id": "path+file:///repo/packages/core/abi#0.1.0", "dependencies": [], "deps": []}}] }}
    }}"#,
        t_abi = lib_target("nativeview_abi", "/repo/packages/core/abi"),
    );
    let no_cli_graph = PackageGraph::from_json(&no_cli_json).expect("valid no-cli graph");
    let no_cli_v = examples_dag::check_packages_zero_example_deps(&no_cli_graph);
    assert!(
        no_cli_v.iter().any(|v| v.reason.contains("vacuous pass") && v.snippet.contains("packages/tools/cli")),
        "missing packages/tools/cli must trigger vacuous pass guard: {no_cli_v:?}"
    );

    // 3. Negative graph covering direct, transitive, dev-dependency, non-4-triple target-gated
    //    (ios, wasm32-wasip2), and renamed (`package = "nativeview-docs-site"`) edges.
    let bad_json = format!(
        r#"{{
        "version": 1, "workspace_root": "/repo", "target_directory": "/repo/target",
        "workspace_members": [
            "path+file:///repo/packages/tools/cli#0.1.0",
            "path+file:///repo/packages/core/direct-ios#0.1.0",
            "path+file:///repo/packages/core/dev-ex#0.1.0",
            "path+file:///repo/packages/core/mid#0.1.0",
            "path+file:///repo/packages/framework/docs#0.1.0",
            "path+file:///repo/packages/framework/ui#0.1.0",
            "path+file:///repo/examples/nativeview-docs-site#0.1.0",
            "path+file:///repo/examples/kitchen-sink#0.1.0"
        ],
        "packages": [
            {{
                "id": "path+file:///repo/packages/tools/cli#0.1.0", "name": "nativeview-cli", "version": "0.1.0",
                "manifest_path": "/repo/packages/tools/cli/Cargo.toml", "targets": {t_cli}, "features": {{}},
                "dependencies": [
                    {{"name": "nativeview-docs-site", "rename": "aliased_site", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": "wasm32-wasip2", "path": "/repo/examples/nativeview-docs-site"}},
                    {{"name": "nativeview-docs", "req": "*", "kind": "dev", "optional": false, "uses_default_features": true, "features": [], "target": null, "path": "/repo/packages/framework/docs"}},
                    {{"name": "nv-mid", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null, "path": "/repo/packages/core/mid"}}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/core/direct-ios#0.1.0", "name": "nv-direct-ios", "version": "0.1.0",
                "manifest_path": "/repo/packages/core/direct-ios/Cargo.toml", "targets": {t_ios}, "features": {{}},
                "dependencies": [
                    {{"name": "nativeview-example-kitchen-sink", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": "cfg(target_os = \"ios\")", "path": "/repo/examples/kitchen-sink"}}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/core/dev-ex#0.1.0", "name": "nv-dev-ex", "version": "0.1.0",
                "manifest_path": "/repo/packages/core/dev-ex/Cargo.toml", "targets": {t_dev}, "features": {{}},
                "dependencies": [
                    {{"name": "nativeview-example-kitchen-sink", "req": "*", "kind": "dev", "optional": false, "uses_default_features": true, "features": [], "target": null, "path": "/repo/examples/kitchen-sink"}}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/core/mid#0.1.0", "name": "nv-mid", "version": "0.1.0",
                "manifest_path": "/repo/packages/core/mid/Cargo.toml", "targets": {t_mid}, "features": {{}},
                "dependencies": [
                    {{"name": "nativeview-ui", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": "wasm32-wasip2", "path": "/repo/packages/framework/ui"}}
                ]
            }},
            {{"id": "path+file:///repo/packages/framework/docs#0.1.0", "name": "nativeview-docs", "version": "0.1.0", "manifest_path": "/repo/packages/framework/docs/Cargo.toml", "targets": {t_docs}, "features": {{}}, "dependencies": []}},
            {{"id": "path+file:///repo/packages/framework/ui#0.1.0", "name": "nativeview-ui", "version": "0.1.0", "manifest_path": "/repo/packages/framework/ui/Cargo.toml", "targets": {t_ui}, "features": {{}}, "dependencies": []}},
            {{"id": "path+file:///repo/examples/nativeview-docs-site#0.1.0", "name": "nativeview-docs-site", "version": "0.1.0", "manifest_path": "/repo/examples/nativeview-docs-site/Cargo.toml", "targets": {t_site}, "features": {{}}, "dependencies": []}},
            {{"id": "path+file:///repo/examples/kitchen-sink#0.1.0", "name": "nativeview-example-kitchen-sink", "version": "0.1.0", "manifest_path": "/repo/examples/kitchen-sink/Cargo.toml", "targets": {t_ks}, "features": {{}}, "dependencies": []}}
        ],
        "resolve": {{
            "nodes": [
                {{
                    "id": "path+file:///repo/packages/tools/cli#0.1.0",
                    "dependencies": [
                        "path+file:///repo/examples/nativeview-docs-site#0.1.0",
                        "path+file:///repo/packages/framework/docs#0.1.0",
                        "path+file:///repo/packages/core/mid#0.1.0"
                    ],
                    "deps": [
                        {{"name": "aliased_site", "pkg": "path+file:///repo/examples/nativeview-docs-site#0.1.0", "dep_kinds": [{{"kind": null, "target": "wasm32-wasip2"}}]}},
                        {{"name": "nativeview_docs", "pkg": "path+file:///repo/packages/framework/docs#0.1.0", "dep_kinds": [{{"kind": "dev", "target": null}}]}},
                        {{"name": "nv_mid", "pkg": "path+file:///repo/packages/core/mid#0.1.0", "dep_kinds": [{{"kind": null, "target": null}}]}}
                    ]
                }},
                {{
                    "id": "path+file:///repo/packages/core/direct-ios#0.1.0",
                    "dependencies": ["path+file:///repo/examples/kitchen-sink#0.1.0"],
                    "deps": [{{"name": "nativeview_example_kitchen_sink", "pkg": "path+file:///repo/examples/kitchen-sink#0.1.0", "dep_kinds": [{{"kind": null, "target": "cfg(target_os = \"ios\")"}}]}}]
                }},
                {{
                    "id": "path+file:///repo/packages/core/dev-ex#0.1.0",
                    "dependencies": ["path+file:///repo/examples/kitchen-sink#0.1.0"],
                    "deps": [{{"name": "nativeview_example_kitchen_sink", "pkg": "path+file:///repo/examples/kitchen-sink#0.1.0", "dep_kinds": [{{"kind": "dev", "target": null}}]}}]
                }},
                {{
                    "id": "path+file:///repo/packages/core/mid#0.1.0",
                    "dependencies": ["path+file:///repo/packages/framework/ui#0.1.0"],
                    "deps": [{{"name": "nativeview_ui", "pkg": "path+file:///repo/packages/framework/ui#0.1.0", "dep_kinds": [{{"kind": null, "target": "wasm32-wasip2"}}]}}]
                }},
                {{"id": "path+file:///repo/packages/framework/docs#0.1.0", "dependencies": [], "deps": []}},
                {{"id": "path+file:///repo/packages/framework/ui#0.1.0", "dependencies": [], "deps": []}},
                {{"id": "path+file:///repo/examples/nativeview-docs-site#0.1.0", "dependencies": [], "deps": []}},
                {{"id": "path+file:///repo/examples/kitchen-sink#0.1.0", "dependencies": [], "deps": []}}
            ]
        }}
    }}"#,
        t_cli = lib_target("nativeview_cli", "/repo/packages/tools/cli"),
        t_ios = lib_target("nv_direct_ios", "/repo/packages/core/direct-ios"),
        t_dev = lib_target("nv_dev_ex", "/repo/packages/core/dev-ex"),
        t_mid = lib_target("nv_mid", "/repo/packages/core/mid"),
        t_docs = lib_target("nativeview_docs", "/repo/packages/framework/docs"),
        t_ui = lib_target("nativeview_ui", "/repo/packages/framework/ui"),
        t_site = lib_target("nativeview_docs_site", "/repo/examples/nativeview-docs-site"),
        t_ks = lib_target("nativeview_example_kitchen_sink", "/repo/examples/kitchen-sink"),
    );
    let bad_graph = PackageGraph::from_json(&bad_json).expect("valid negative examples_dag graph");
    let bad_v = examples_dag::check_packages_zero_example_deps(&bad_graph);
    assert!(
        bad_v.iter().any(|v| v.snippet == "nativeview-cli -> nativeview-docs-site"),
        "expected renamed wasm32-wasip2 cli -> nativeview-docs-site violation: {bad_v:?}"
    );
    assert!(
        bad_v.iter().any(|v| v.snippet == "nativeview-cli -> nativeview-docs"),
        "expected dev-dep cli -> nativeview-docs violation: {bad_v:?}"
    );
    assert!(
        bad_v.iter().any(|v| v.snippet == "nativeview-cli -> nv-mid -> nativeview-ui"),
        "expected transitive wasm32-wasip2 cli -> nv-mid -> nativeview-ui violation: {bad_v:?}"
    );
    assert!(
        bad_v.iter().any(|v| v.snippet == "nv-direct-ios -> nativeview-example-kitchen-sink"),
        "expected ios target-gated packages/core -> examples/* violation: {bad_v:?}"
    );
    assert!(
        bad_v.iter().any(|v| v.snippet == "nv-dev-ex -> nativeview-example-kitchen-sink"),
        "expected dev-dep packages/core -> examples/* violation: {bad_v:?}"
    );
    assert_eq!(bad_v.len(), 5, "expected exactly 5 violations, got: {bad_v:?}");
}

#[test]
fn unit_examples_dag_allows_cli_source_catalog_only_ui_and_blocks_but_rejects_default_features() {
    let make_graph = |uses_default: bool, feats_json: &str| {
        let json = format!(
            r#"{{
            "version": 1, "workspace_root": "/repo", "target_directory": "/repo/target",
            "workspace_members": [
                "path+file:///repo/packages/tools/cli#0.1.0",
                "path+file:///repo/packages/framework/blocks#0.1.0",
                "path+file:///repo/packages/framework/ui#0.1.0"
            ],
            "packages": [
                {{
                    "id": "path+file:///repo/packages/tools/cli#0.1.0", "name": "nativeview-cli", "version": "0.1.0",
                    "manifest_path": "/repo/packages/tools/cli/Cargo.toml", "targets": {t_cli}, "features": {{}},
                    "dependencies": [
                        {{"name": "nativeview-ui", "req": "*", "kind": null, "optional": false, "uses_default_features": {uses_default}, "features": {feats_json}, "target": null, "path": "/repo/packages/framework/ui"}},
                        {{"name": "nativeview-blocks", "req": "*", "kind": null, "optional": false, "uses_default_features": {uses_default}, "features": {feats_json}, "target": null, "path": "/repo/packages/framework/blocks"}}
                    ]
                }},
                {{
                    "id": "path+file:///repo/packages/framework/blocks#0.1.0", "name": "nativeview-blocks", "version": "0.1.0",
                    "manifest_path": "/repo/packages/framework/blocks/Cargo.toml", "targets": {t_blocks},
                    "features": {{"source-catalog": [], "components": ["dep:nativeview-ui"]}},
                    "dependencies": [
                        {{"name": "nativeview-ui", "req": "*", "kind": null, "optional": true, "uses_default_features": false, "features": [], "target": null, "path": "/repo/packages/framework/ui"}}
                    ]
                }},
                {{
                    "id": "path+file:///repo/packages/framework/ui#0.1.0", "name": "nativeview-ui", "version": "0.1.0",
                    "manifest_path": "/repo/packages/framework/ui/Cargo.toml", "targets": {t_ui},
                    "features": {{"source-catalog": [], "core-controls": []}},
                    "dependencies": []
                }}
            ],
            "resolve": {{
                "nodes": [
                    {{
                        "id": "path+file:///repo/packages/tools/cli#0.1.0",
                        "dependencies": [
                            "path+file:///repo/packages/framework/ui#0.1.0",
                            "path+file:///repo/packages/framework/blocks#0.1.0"
                        ],
                        "deps": [
                            {{"name": "nativeview_ui", "pkg": "path+file:///repo/packages/framework/ui#0.1.0", "dep_kinds": [{{"kind": null, "target": null}}]}},
                            {{"name": "nativeview_blocks", "pkg": "path+file:///repo/packages/framework/blocks#0.1.0", "dep_kinds": [{{"kind": null, "target": null}}]}}
                        ]
                    }},
                    {{
                        "id": "path+file:///repo/packages/framework/blocks#0.1.0",
                        "dependencies": ["path+file:///repo/packages/framework/ui#0.1.0"],
                        "deps": [{{"name": "nativeview_ui", "pkg": "path+file:///repo/packages/framework/ui#0.1.0", "dep_kinds": [{{"kind": null, "target": null}}]}}]
                    }},
                    {{"id": "path+file:///repo/packages/framework/ui#0.1.0", "dependencies": [], "deps": []}}
                ]
            }}
        }}"#,
            t_cli = lib_target("nativeview_cli", "/repo/packages/tools/cli"),
            t_blocks = lib_target("nativeview_blocks", "/repo/packages/framework/blocks"),
            t_ui = lib_target("nativeview_ui", "/repo/packages/framework/ui"),
        );
        PackageGraph::from_json(&json).expect("valid synthetic cli catalog graph")
    };

    // Allowed: default-features = false, features = ["source-catalog"] only.
    let ok_v = examples_dag::check_packages_zero_example_deps(&make_graph(false, r#"["source-catalog"]"#));
    assert!(ok_v.is_empty(), "source-catalog-only cli links must be allowed: {ok_v:?}");

    // Rejected: uses_default_features = true.
    let bad_def = examples_dag::check_packages_zero_example_deps(&make_graph(true, r#"["source-catalog"]"#));
    assert!(
        bad_def.iter().any(|v| v.snippet.contains("nativeview-ui")),
        "default-features cli -> nativeview-ui must fail: {bad_def:?}"
    );

    // Rejected: extra widget feature alongside source-catalog.
    let bad_feat = examples_dag::check_packages_zero_example_deps(&make_graph(
        false,
        r#"["source-catalog", "core-controls"]"#,
    ));
    assert!(
        bad_feat.iter().any(|v| v.snippet.contains("nativeview-ui")),
        "widget-feature cli -> nativeview-ui must fail: {bad_feat:?}"
    );
}

