//! `examples_dag`: packages never depend on examples.

use super::*;

#[test]
fn unit_examples_dag_covers_clean_vacuous_dev_transitive_target_gated_and_renamed_edges() {
    // 1. Clean graph: packages/tools/cli -> core/abi; examples/nve-docs-site -> (nve-docs, nve-ui).
    let clean_json = format!(
        r#"{{
        "version": 1, "workspace_root": "/repo", "target_directory": "/repo/target",
        "workspace_members": [
            "path+file:///repo/packages/tools/cli#0.1.0",
            "path+file:///repo/packages/core/abi#0.1.0",
            "path+file:///repo/packages/framework/docs#0.1.0",
            "path+file:///repo/packages/framework/ui#0.1.0",
            "path+file:///repo/examples/nve-docs-site#0.1.0"
        ],
        "packages": [
            {{
                "id": "path+file:///repo/packages/tools/cli#0.1.0", "name": "nve-cli", "version": "0.1.0",
                "manifest_path": "/repo/packages/tools/cli/Cargo.toml", "targets": {t_cli}, "features": {{}},
                "dependencies": [
                    {{"name": "nve-abi", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null, "path": "/repo/packages/core/abi"}}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/core/abi#0.1.0", "name": "nve-abi", "version": "0.1.0",
                "manifest_path": "/repo/packages/core/abi/Cargo.toml", "targets": {t_abi}, "features": {{}},
                "dependencies": []
            }},
            {{
                "id": "path+file:///repo/packages/framework/docs#0.1.0", "name": "nve-docs", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/docs/Cargo.toml", "targets": {t_docs}, "features": {{}},
                "dependencies": []
            }},
            {{
                "id": "path+file:///repo/packages/framework/ui#0.1.0", "name": "nve-ui", "version": "0.1.0",
                "manifest_path": "/repo/packages/framework/ui/Cargo.toml", "targets": {t_ui}, "features": {{}},
                "dependencies": []
            }},
            {{
                "id": "path+file:///repo/examples/nve-docs-site#0.1.0", "name": "nve-docs-site", "version": "0.1.0",
                "manifest_path": "/repo/examples/nve-docs-site/Cargo.toml", "targets": {t_site}, "features": {{}},
                "dependencies": [
                    {{"name": "nve-docs", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null, "path": "/repo/packages/framework/docs"}},
                    {{"name": "nve-ui", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null, "path": "/repo/packages/framework/ui"}}
                ]
            }}
        ],
        "resolve": {{
            "nodes": [
                {{"id": "path+file:///repo/packages/tools/cli#0.1.0", "dependencies": ["path+file:///repo/packages/core/abi#0.1.0"], "deps": [{{"name": "nve_abi", "pkg": "path+file:///repo/packages/core/abi#0.1.0", "dep_kinds": [{{"kind": null, "target": null}}]}}]}},
                {{"id": "path+file:///repo/packages/core/abi#0.1.0", "dependencies": [], "deps": []}},
                {{"id": "path+file:///repo/packages/framework/docs#0.1.0", "dependencies": [], "deps": []}},
                {{"id": "path+file:///repo/packages/framework/ui#0.1.0", "dependencies": [], "deps": []}},
                {{"id": "path+file:///repo/examples/nve-docs-site#0.1.0", "dependencies": ["path+file:///repo/packages/framework/docs#0.1.0", "path+file:///repo/packages/framework/ui#0.1.0"], "deps": [{{"name": "nve_docs", "pkg": "path+file:///repo/packages/framework/docs#0.1.0", "dep_kinds": [{{"kind": null, "target": null}}]}}, {{"name": "nve_ui", "pkg": "path+file:///repo/packages/framework/ui#0.1.0", "dep_kinds": [{{"kind": null, "target": null}}]}}]}}
            ]
        }}
    }}"#,
        t_cli = lib_target("nve_cli", "/repo/packages/tools/cli"),
        t_abi = lib_target("nve_abi", "/repo/packages/core/abi"),
        t_docs = lib_target("nve_docs", "/repo/packages/framework/docs"),
        t_ui = lib_target("nve_ui", "/repo/packages/framework/ui"),
        t_site = lib_target("nve_docs_site", "/repo/examples/nve-docs-site"),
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
            {{"id": "path+file:///repo/packages/core/abi#0.1.0", "name": "nve-abi", "version": "0.1.0", "manifest_path": "/repo/packages/core/abi/Cargo.toml", "targets": {t_abi}, "features": {{}}, "dependencies": []}}
        ],
        "resolve": {{ "nodes": [{{"id": "path+file:///repo/packages/core/abi#0.1.0", "dependencies": [], "deps": []}}] }}
    }}"#,
        t_abi = lib_target("nve_abi", "/repo/packages/core/abi"),
    );
    let no_cli_graph = PackageGraph::from_json(&no_cli_json).expect("valid no-cli graph");
    let no_cli_v = examples_dag::check_packages_zero_example_deps(&no_cli_graph);
    assert!(
        no_cli_v.iter().any(|v| v.reason.contains("vacuous pass") && v.snippet.contains("packages/tools/cli")),
        "missing packages/tools/cli must trigger vacuous pass guard: {no_cli_v:?}"
    );

    // 3. Negative graph covering direct, transitive, dev-dependency, non-4-triple target-gated
    //    (ios, wasm32-wasip2), and renamed (`package = "nve-docs-site"`) edges.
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
            "path+file:///repo/examples/nve-docs-site#0.1.0",
            "path+file:///repo/examples/kitchen-sink#0.1.0"
        ],
        "packages": [
            {{
                "id": "path+file:///repo/packages/tools/cli#0.1.0", "name": "nve-cli", "version": "0.1.0",
                "manifest_path": "/repo/packages/tools/cli/Cargo.toml", "targets": {t_cli}, "features": {{}},
                "dependencies": [
                    {{"name": "nve-docs-site", "rename": "aliased_site", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": "wasm32-wasip2", "path": "/repo/examples/nve-docs-site"}},
                    {{"name": "nve-docs", "req": "*", "kind": "dev", "optional": false, "uses_default_features": true, "features": [], "target": null, "path": "/repo/packages/framework/docs"}},
                    {{"name": "nve-mid", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null, "path": "/repo/packages/core/mid"}}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/core/direct-ios#0.1.0", "name": "nve-direct-ios", "version": "0.1.0",
                "manifest_path": "/repo/packages/core/direct-ios/Cargo.toml", "targets": {t_ios}, "features": {{}},
                "dependencies": [
                    {{"name": "nve-example-kitchen-sink", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": "cfg(target_os = \"ios\")", "path": "/repo/examples/kitchen-sink"}}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/core/dev-ex#0.1.0", "name": "nve-dev-ex", "version": "0.1.0",
                "manifest_path": "/repo/packages/core/dev-ex/Cargo.toml", "targets": {t_dev}, "features": {{}},
                "dependencies": [
                    {{"name": "nve-example-kitchen-sink", "req": "*", "kind": "dev", "optional": false, "uses_default_features": true, "features": [], "target": null, "path": "/repo/examples/kitchen-sink"}}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/core/mid#0.1.0", "name": "nve-mid", "version": "0.1.0",
                "manifest_path": "/repo/packages/core/mid/Cargo.toml", "targets": {t_mid}, "features": {{}},
                "dependencies": [
                    {{"name": "nve-ui", "req": "*", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": "wasm32-wasip2", "path": "/repo/packages/framework/ui"}}
                ]
            }},
            {{"id": "path+file:///repo/packages/framework/docs#0.1.0", "name": "nve-docs", "version": "0.1.0", "manifest_path": "/repo/packages/framework/docs/Cargo.toml", "targets": {t_docs}, "features": {{}}, "dependencies": []}},
            {{"id": "path+file:///repo/packages/framework/ui#0.1.0", "name": "nve-ui", "version": "0.1.0", "manifest_path": "/repo/packages/framework/ui/Cargo.toml", "targets": {t_ui}, "features": {{}}, "dependencies": []}},
            {{"id": "path+file:///repo/examples/nve-docs-site#0.1.0", "name": "nve-docs-site", "version": "0.1.0", "manifest_path": "/repo/examples/nve-docs-site/Cargo.toml", "targets": {t_site}, "features": {{}}, "dependencies": []}},
            {{"id": "path+file:///repo/examples/kitchen-sink#0.1.0", "name": "nve-example-kitchen-sink", "version": "0.1.0", "manifest_path": "/repo/examples/kitchen-sink/Cargo.toml", "targets": {t_ks}, "features": {{}}, "dependencies": []}}
        ],
        "resolve": {{
            "nodes": [
                {{
                    "id": "path+file:///repo/packages/tools/cli#0.1.0",
                    "dependencies": [
                        "path+file:///repo/examples/nve-docs-site#0.1.0",
                        "path+file:///repo/packages/framework/docs#0.1.0",
                        "path+file:///repo/packages/core/mid#0.1.0"
                    ],
                    "deps": [
                        {{"name": "aliased_site", "pkg": "path+file:///repo/examples/nve-docs-site#0.1.0", "dep_kinds": [{{"kind": null, "target": "wasm32-wasip2"}}]}},
                        {{"name": "nve_docs", "pkg": "path+file:///repo/packages/framework/docs#0.1.0", "dep_kinds": [{{"kind": "dev", "target": null}}]}},
                        {{"name": "nve_mid", "pkg": "path+file:///repo/packages/core/mid#0.1.0", "dep_kinds": [{{"kind": null, "target": null}}]}}
                    ]
                }},
                {{
                    "id": "path+file:///repo/packages/core/direct-ios#0.1.0",
                    "dependencies": ["path+file:///repo/examples/kitchen-sink#0.1.0"],
                    "deps": [{{"name": "nve_example_kitchen_sink", "pkg": "path+file:///repo/examples/kitchen-sink#0.1.0", "dep_kinds": [{{"kind": null, "target": "cfg(target_os = \"ios\")"}}]}}]
                }},
                {{
                    "id": "path+file:///repo/packages/core/dev-ex#0.1.0",
                    "dependencies": ["path+file:///repo/examples/kitchen-sink#0.1.0"],
                    "deps": [{{"name": "nve_example_kitchen_sink", "pkg": "path+file:///repo/examples/kitchen-sink#0.1.0", "dep_kinds": [{{"kind": "dev", "target": null}}]}}]
                }},
                {{
                    "id": "path+file:///repo/packages/core/mid#0.1.0",
                    "dependencies": ["path+file:///repo/packages/framework/ui#0.1.0"],
                    "deps": [{{"name": "nve_ui", "pkg": "path+file:///repo/packages/framework/ui#0.1.0", "dep_kinds": [{{"kind": null, "target": "wasm32-wasip2"}}]}}]
                }},
                {{"id": "path+file:///repo/packages/framework/docs#0.1.0", "dependencies": [], "deps": []}},
                {{"id": "path+file:///repo/packages/framework/ui#0.1.0", "dependencies": [], "deps": []}},
                {{"id": "path+file:///repo/examples/nve-docs-site#0.1.0", "dependencies": [], "deps": []}},
                {{"id": "path+file:///repo/examples/kitchen-sink#0.1.0", "dependencies": [], "deps": []}}
            ]
        }}
    }}"#,
        t_cli = lib_target("nve_cli", "/repo/packages/tools/cli"),
        t_ios = lib_target("nve_direct_ios", "/repo/packages/core/direct-ios"),
        t_dev = lib_target("nve_dev_ex", "/repo/packages/core/dev-ex"),
        t_mid = lib_target("nve_mid", "/repo/packages/core/mid"),
        t_docs = lib_target("nve_docs", "/repo/packages/framework/docs"),
        t_ui = lib_target("nve_ui", "/repo/packages/framework/ui"),
        t_site = lib_target("nve_docs_site", "/repo/examples/nve-docs-site"),
        t_ks = lib_target("nve_example_kitchen_sink", "/repo/examples/kitchen-sink"),
    );
    let bad_graph = PackageGraph::from_json(&bad_json).expect("valid negative examples_dag graph");
    let bad_v = examples_dag::check_packages_zero_example_deps(&bad_graph);
    assert!(
        bad_v.iter().any(|v| v.snippet == "nve-cli -> nve-docs-site"),
        "expected renamed wasm32-wasip2 cli -> nve-docs-site violation: {bad_v:?}"
    );
    assert!(
        bad_v.iter().any(|v| v.snippet == "nve-cli -> nve-docs"),
        "expected dev-dep cli -> nve-docs violation: {bad_v:?}"
    );
    assert!(
        bad_v.iter().any(|v| v.snippet == "nve-cli -> nve-mid -> nve-ui"),
        "expected transitive wasm32-wasip2 cli -> nve-mid -> nve-ui violation: {bad_v:?}"
    );
    assert!(
        bad_v.iter().any(|v| v.snippet == "nve-direct-ios -> nve-example-kitchen-sink"),
        "expected ios target-gated packages/core -> examples/* violation: {bad_v:?}"
    );
    assert!(
        bad_v.iter().any(|v| v.snippet == "nve-dev-ex -> nve-example-kitchen-sink"),
        "expected dev-dep packages/core -> examples/* violation: {bad_v:?}"
    );
    assert_eq!(bad_v.len(), 5, "expected exactly 5 violations, got: {bad_v:?}");
}

