use super::*;
use crate::cargo_env::{ArtifactKind, BuildArtifactSpec, BuildProfile, parse_cargo_metadata};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn plan_for(meta_json: &str, pkg_name: &str) -> DevOriginsPlan {
    let meta = parse_cargo_metadata(meta_json.as_bytes()).expect("parse metadata");
    let pkg = meta
        .packages
        .iter()
        .find(|p| p.name == pkg_name)
        .expect("target package present");
    meta.resolve_dev_origins(pkg)
}

#[test]
fn direct_origins_on_cdylib_preserves_explicit_user_override() {
    let json = r#"{
        "target_directory": "/repo/target",
        "workspace_root": "/repo",
        "workspace_members": ["wrap@0.1.0", "inner@0.1.0"],
        "packages": [
            {
                "id": "wrap@0.1.0",
                "name": "my-app-cdylib",
                "manifest_path": "/repo/app/cdylib/Cargo.toml",
                "features": { "origins": [] },
                "dependencies": [
                    { "name": "my-app", "kind": null, "optional": false, "path": "/repo/app" },
                    { "name": "nativeview-app", "kind": null, "optional": false }
                ],
                "targets": [{ "name": "my_app_cdylib", "kind": ["cdylib"] }]
            },
            {
                "id": "inner@0.1.0",
                "name": "my-app",
                "manifest_path": "/repo/app/Cargo.toml",
                "features": { "origins": ["nativeview-app/origins"] },
                "dependencies": [],
                "targets": [{ "name": "my_app", "kind": ["lib"] }]
            }
        ]
    }"#;
    let plan = plan_for(json, "my-app-cdylib");
    assert_eq!(
        plan,
        DevOriginsPlan {
            features: vec!["origins".to_owned()],
            extra_packages: Vec::new(),
        }
    );
}

#[test]
fn wrapper_cdylib_discovers_workspace_member_and_external_path_dep_with_origins() {
    let ws_json = r#"{
        "target_directory": "/repo/target",
        "workspace_root": "/repo",
        "workspace_members": ["wrap@0.1.0", "inner@0.1.0"],
        "packages": [
            {
                "id": "wrap@0.1.0",
                "name": "my-app-cdylib",
                "manifest_path": "/repo/my-app/cdylib/Cargo.toml",
                "features": {},
                "dependencies": [
                    {
                        "name": "my-app",
                        "rename": "app_core",
                        "kind": null,
                        "optional": false,
                        "uses_default_features": false,
                        "path": "/repo/my-app"
                    }
                ],
                "targets": [{ "name": "my_app_cdylib", "kind": ["cdylib"] }]
            },
            {
                "id": "inner@0.1.0",
                "name": "my-app",
                "manifest_path": "/repo/my-app/Cargo.toml",
                "features": { "default": ["web"], "web": [], "origins": ["nativeview-view/origins"] },
                "dependencies": [{ "name": "nativeview-view", "kind": null, "optional": false }],
                "targets": [{ "name": "my_app", "kind": ["lib"] }]
            }
        ],
        "resolve": {
            "nodes": [
                { "id": "wrap@0.1.0", "deps": [{ "pkg": "inner@0.1.0", "dep_kinds": [{ "kind": null }] }] },
                { "id": "inner@0.1.0", "deps": [] }
            ]
        }
    }"#;
    assert_eq!(
        plan_for(ws_json, "my-app-cdylib"),
        DevOriginsPlan {
            features: vec!["app_core/origins".to_owned()],
            extra_packages: Vec::new(),
        }
    );

    let ext_path_json = r#"{
        "target_directory": "/repo/target",
        "workspace_root": "/repo",
        "workspace_members": ["wrap@0.1.0"],
        "packages": [
            {
                "id": "wrap@0.1.0",
                "name": "my-app-cdylib",
                "manifest_path": "/repo/cdylib/Cargo.toml",
                "features": {},
                "dependencies": [
                    { "name": "shared-ui-app", "kind": null, "optional": false, "path": "/ext/shared-ui-app" }
                ],
                "targets": [{ "name": "my_app_cdylib", "kind": ["cdylib"] }]
            },
            {
                "id": "ext@0.1.0",
                "name": "shared-ui-app",
                "manifest_path": "/ext/shared-ui-app/Cargo.toml",
                "features": { "origins": ["nativeview-app/origins"] },
                "dependencies": [{ "name": "nativeview-app", "kind": null, "optional": false }],
                "targets": [{ "name": "shared_ui_app", "kind": ["lib"] }]
            }
        ]
    }"#;
    assert_eq!(
        plan_for(ext_path_json, "my-app-cdylib"),
        DevOriginsPlan {
            features: vec!["shared-ui-app/origins".to_owned()],
            extra_packages: Vec::new(),
        }
    );
}

#[test]
fn disambiguates_multiple_local_deps_ignoring_unrelated_origins_and_preferring_parent_app() {
    let json = r#"{
        "target_directory": "/repo/target",
        "workspace_root": "/repo",
        "workspace_members": ["wrap@0.1.0", "cors@0.1.0", "helper@0.1.0", "app@0.1.0"],
        "packages": [
            {
                "id": "wrap@0.1.0",
                "name": "acme-cdylib",
                "manifest_path": "/repo/acme/cdylib/Cargo.toml",
                "features": {},
                "dependencies": [
                    { "name": "aaa-cors", "kind": null, "optional": false, "path": "/repo/cors" },
                    { "name": "bbb-helper", "kind": null, "optional": false, "path": "/repo/helper" },
                    { "name": "acme", "kind": null, "optional": false, "path": "/repo/acme" }
                ],
                "targets": [{ "name": "acme_cdylib", "kind": ["cdylib"] }]
            },
            {
                "id": "cors@0.1.0",
                "name": "aaa-cors",
                "manifest_path": "/repo/cors/Cargo.toml",
                "features": { "origins": [] },
                "dependencies": [],
                "targets": [{ "name": "aaa_cors", "kind": ["lib"] }]
            },
            {
                "id": "helper@0.1.0",
                "name": "bbb-helper",
                "manifest_path": "/repo/helper/Cargo.toml",
                "features": { "origins": ["nativeview-view/origins"] },
                "dependencies": [{ "name": "nativeview-view", "kind": null, "optional": false }],
                "targets": [{ "name": "bbb_helper", "kind": ["lib"] }]
            },
            {
                "id": "app@0.1.0",
                "name": "acme",
                "manifest_path": "/repo/acme/Cargo.toml",
                "features": { "origins": ["nativeview-view/origins"] },
                "dependencies": [{ "name": "nativeview-view", "kind": null, "optional": false }],
                "targets": [{ "name": "acme", "kind": ["lib"] }]
            }
        ],
        "resolve": {
            "nodes": [
                { "id": "wrap@0.1.0", "deps": [
                    { "pkg": "cors@0.1.0", "dep_kinds": [{ "kind": null }] },
                    { "pkg": "helper@0.1.0", "dep_kinds": [{ "kind": null }] },
                    { "pkg": "app@0.1.0", "dep_kinds": [{ "kind": null }] }
                ] },
                { "id": "cors@0.1.0", "deps": [] },
                { "id": "helper@0.1.0", "deps": [] },
                { "id": "app@0.1.0", "deps": [] }
            ]
        }
    }"#;
    assert_eq!(
        plan_for(json, "acme-cdylib"),
        DevOriginsPlan {
            features: vec!["acme/origins".to_owned()],
            extra_packages: Vec::new(),
        }
    );

    let unrelated_only = json.replace(
        r#""features": { "origins": ["nativeview-view/origins"] }"#,
        r#""features": {}"#,
    );
    assert_eq!(
        plan_for(&unrelated_only, "acme-cdylib"),
        DevOriginsPlan {
            features: vec!["nativeview-view/origins".to_owned()],
            extra_packages: vec!["acme".to_owned()],
        }
    );
}

#[test]
fn multi_hop_diamond_and_default_features_false_select_safe_workspace_target() {
    let docs_like = r#"{
        "target_directory": "/repo/target",
        "workspace_root": "/repo",
        "workspace_members": ["wrap@0.1.0", "docs@0.1.0", "nv-app@0.1.0"],
        "packages": [
            {
                "id": "wrap@0.1.0",
                "name": "docs-cdylib",
                "manifest_path": "/repo/docs/cdylib/Cargo.toml",
                "features": {},
                "dependencies": [
                    { "name": "docs-site", "kind": null, "optional": false, "uses_default_features": false, "path": "/repo/docs" }
                ],
                "targets": [{ "name": "docs_cdylib", "kind": ["cdylib"] }]
            },
            {
                "id": "docs@0.1.0",
                "name": "docs-site",
                "manifest_path": "/repo/docs/Cargo.toml",
                "features": { "default": ["web"], "web": [] },
                "dependencies": [
                    { "name": "nativeview-app", "kind": null, "optional": false, "path": "/repo/core/app" }
                ],
                "targets": [{ "name": "docs_site", "kind": ["lib"] }]
            },
            {
                "id": "nv-app@0.1.0",
                "name": "nativeview-app",
                "manifest_path": "/repo/core/app/Cargo.toml",
                "features": { "default": [], "origins": [] },
                "dependencies": [],
                "targets": [{ "name": "nativeview_app", "kind": ["lib"] }]
            }
        ],
        "resolve": {
            "nodes": [
                { "id": "wrap@0.1.0", "deps": [{ "pkg": "docs@0.1.0", "dep_kinds": [{ "kind": null }] }] },
                { "id": "docs@0.1.0", "deps": [{ "pkg": "nv-app@0.1.0", "dep_kinds": [{ "kind": null }] }] },
                { "id": "nv-app@0.1.0", "deps": [] }
            ]
        }
    }"#;
    assert_eq!(
        plan_for(docs_like, "docs-cdylib"),
        DevOriginsPlan {
            features: vec!["nativeview-app/origins".to_owned()],
            extra_packages: vec!["nativeview-app".to_owned()],
        }
    );

    let diamond = r#"{
        "target_directory": "/repo/target",
        "workspace_root": "/repo",
        "workspace_members": ["wrap@0.1.0", "left@0.1.0", "right@0.1.0", "inner@0.1.0"],
        "packages": [
            {
                "id": "wrap@0.1.0",
                "name": "wrap",
                "manifest_path": "/repo/wrap/Cargo.toml",
                "features": {},
                "dependencies": [
                    { "name": "left", "kind": null, "optional": false },
                    { "name": "right", "kind": null, "optional": false }
                ],
                "targets": [{ "name": "wrap", "kind": ["cdylib"] }]
            },
            {
                "id": "left@0.1.0",
                "name": "left",
                "manifest_path": "/repo/left/Cargo.toml",
                "features": {},
                "dependencies": [
                    { "name": "inner", "kind": null, "optional": false, "uses_default_features": false }
                ],
                "targets": [{ "name": "left", "kind": ["lib"] }]
            },
            {
                "id": "right@0.1.0",
                "name": "right",
                "manifest_path": "/repo/right/Cargo.toml",
                "features": {},
                "dependencies": [
                    { "name": "inner", "kind": null, "optional": false, "uses_default_features": true }
                ],
                "targets": [{ "name": "right", "kind": ["lib"] }]
            },
            {
                "id": "inner@0.1.0",
                "name": "inner",
                "manifest_path": "/repo/inner/Cargo.toml",
                "features": { "default": ["extra"], "extra": [], "origins": ["nativeview-view/origins"] },
                "dependencies": [{ "name": "nativeview-view", "kind": null, "optional": false }],
                "targets": [{ "name": "inner", "kind": ["lib"] }]
            }
        ],
        "resolve": {
            "nodes": [
                { "id": "wrap@0.1.0", "deps": [
                    { "pkg": "left@0.1.0", "dep_kinds": [{ "kind": null }] },
                    { "pkg": "right@0.1.0", "dep_kinds": [{ "kind": null }] }
                ] },
                { "id": "left@0.1.0", "deps": [{ "pkg": "inner@0.1.0", "dep_kinds": [{ "kind": null }] }] },
                { "id": "right@0.1.0", "deps": [{ "pkg": "inner@0.1.0", "dep_kinds": [{ "kind": null }] }] },
                { "id": "inner@0.1.0", "deps": [] }
            ]
        }
    }"#;
    let plan = plan_for(diamond, "wrap");
    assert_eq!(
        plan,
        DevOriginsPlan {
            features: vec!["inner/origins".to_owned()],
            extra_packages: vec!["inner".to_owned()],
        }
    );

    let spec = BuildArtifactSpec {
        manifest_path: Some(PathBuf::from("/repo/wrap/Cargo.toml")),
        working_dir: PathBuf::from("/repo/wrap"),
        package: "wrap".into(),
        package_id: "wrap@0.1.0".into(),
        artifact_name: "wrap".into(),
        kind: ArtifactKind::Cdylib,
        crate_type_override: None,
        target_triple: None,
        no_default_features: false,
        features: plan.features.clone(),
        profile: BuildProfile::Debug,
        custom_profile: None,
        locked: false,
        target_dir: None,
        env: BTreeMap::new(),
        expected_suffix: ".dylib".into(),
    };
    assert_eq!(
        spec.cargo_args_with_extra_packages(&plan.extra_packages),
        vec![
            "build",
            "--manifest-path",
            "/repo/wrap/Cargo.toml",
            "-p",
            "wrap",
            "-p",
            "inner",
            "--lib",
            "--features",
            "inner/origins",
        ]
    );
}

#[test]
fn cycles_and_missing_or_opaque_external_origins_fall_back_gracefully() {
    let cyclic = r#"{
        "target_directory": "/repo/target",
        "workspace_root": "/repo",
        "workspace_members": ["a@0.1.0", "b@0.1.0"],
        "packages": [
            {
                "id": "a@0.1.0",
                "name": "a",
                "manifest_path": "/repo/a/Cargo.toml",
                "features": {},
                "dependencies": [{ "name": "b", "kind": null, "optional": false }],
                "targets": [{ "name": "a", "kind": ["cdylib"] }]
            },
            {
                "id": "b@0.1.0",
                "name": "b",
                "manifest_path": "/repo/b/Cargo.toml",
                "features": {},
                "dependencies": [{ "name": "a", "kind": null, "optional": false }],
                "targets": [{ "name": "b", "kind": ["lib"] }]
            }
        ],
        "resolve": {
            "nodes": [
                { "id": "a@0.1.0", "deps": [{ "pkg": "b@0.1.0", "dep_kinds": [{ "kind": null }] }] },
                { "id": "b@0.1.0", "deps": [{ "pkg": "a@0.1.0", "dep_kinds": [{ "kind": null }] }] }
            ]
        }
    }"#;
    assert_eq!(plan_for(cyclic, "a"), DevOriginsPlan::default());

    let opaque_ext = r#"{
        "target_directory": "/repo/target",
        "workspace_root": "/repo",
        "workspace_members": ["wrap@0.1.0"],
        "packages": [
            {
                "id": "wrap@0.1.0",
                "name": "wrap",
                "manifest_path": "/repo/wrap/Cargo.toml",
                "features": {},
                "dependencies": [{ "name": "mid", "kind": null, "optional": false, "path": "/ext/mid" }],
                "targets": [{ "name": "wrap", "kind": ["cdylib"] }]
            },
            {
                "id": "mid@0.1.0",
                "name": "mid",
                "manifest_path": "/ext/mid/Cargo.toml",
                "features": {},
                "dependencies": [{ "name": "nativeview-view", "kind": null, "optional": false }],
                "targets": [{ "name": "mid", "kind": ["lib"] }]
            },
            {
                "id": "nv-view@0.1.0",
                "name": "nativeview-view",
                "manifest_path": "/ext/view/Cargo.toml",
                "features": { "origins": [] },
                "dependencies": [],
                "targets": [{ "name": "nativeview_view", "kind": ["lib"] }]
            }
        ],
        "resolve": {
            "nodes": [
                { "id": "wrap@0.1.0", "deps": [{ "pkg": "mid@0.1.0", "dep_kinds": [{ "kind": null }] }] },
                { "id": "mid@0.1.0", "deps": [{ "pkg": "nv-view@0.1.0", "dep_kinds": [{ "kind": null }] }] },
                { "id": "nv-view@0.1.0", "deps": [] }
            ]
        }
    }"#;
    assert_eq!(plan_for(opaque_ext, "wrap"), DevOriginsPlan::default());
}

#[test]
fn docs_site_topology_prefers_nativeview_app_over_unrelated_widgets_view_crate() {
    let json = r#"{
        "target_directory": "/repo/target",
        "workspace_root": "/repo",
        "workspace_members": [
            "cdylib@0.1.0",
            "docs-site@0.1.0",
            "widgets-view@0.1.0",
            "nv-app@0.1.0",
            "nv-view@0.1.0"
        ],
        "packages": [
            {
                "id": "cdylib@0.1.0",
                "name": "nativeview-docs-site-cdylib",
                "manifest_path": "/repo/examples/nativeview-docs-site/cdylib/Cargo.toml",
                "features": {},
                "dependencies": [
                    {
                        "name": "nativeview-docs-site",
                        "kind": null,
                        "optional": false,
                        "uses_default_features": false,
                        "path": "/repo/examples/nativeview-docs-site"
                    }
                ],
                "targets": [{ "name": "nativeview_docs_site_cdylib", "kind": ["cdylib"] }]
            },
            {
                "id": "docs-site@0.1.0",
                "name": "nativeview-docs-site",
                "manifest_path": "/repo/examples/nativeview-docs-site/Cargo.toml",
                "features": { "default": ["web"], "web": [] },
                "dependencies": [
                    { "name": "nativeview-widgets-view", "kind": null, "optional": false, "path": "/repo/packages/widgets-view" },
                    { "name": "nativeview-app", "kind": null, "optional": false, "path": "/repo/packages/core/app" }
                ],
                "targets": [{ "name": "nativeview_docs_site", "kind": ["lib"] }]
            },
            {
                "id": "widgets-view@0.1.0",
                "name": "nativeview-widgets-view",
                "manifest_path": "/repo/packages/widgets-view/Cargo.toml",
                "features": { "origins": ["nativeview-view/origins"] },
                "dependencies": [
                    { "name": "nativeview-view", "kind": null, "optional": false, "path": "/repo/packages/core/view" }
                ],
                "targets": [{ "name": "nativeview_widgets_view", "kind": ["lib"] }]
            },
            {
                "id": "nv-app@0.1.0",
                "name": "nativeview-app",
                "manifest_path": "/repo/packages/core/app/Cargo.toml",
                "features": { "default": [], "origins": ["nativeview-view/origins"] },
                "dependencies": [
                    { "name": "nativeview-view", "kind": null, "optional": false, "path": "/repo/packages/core/view" }
                ],
                "targets": [{ "name": "nativeview_app", "kind": ["lib"] }]
            },
            {
                "id": "nv-view@0.1.0",
                "name": "nativeview-view",
                "manifest_path": "/repo/packages/core/view/Cargo.toml",
                "features": { "default": [], "origins": [] },
                "dependencies": [],
                "targets": [{ "name": "nativeview_view", "kind": ["lib"] }]
            }
        ],
        "resolve": {
            "nodes": [
                { "id": "cdylib@0.1.0", "deps": [{ "pkg": "docs-site@0.1.0", "dep_kinds": [{ "kind": null }] }] },
                { "id": "docs-site@0.1.0", "deps": [
                    { "pkg": "widgets-view@0.1.0", "dep_kinds": [{ "kind": null }] },
                    { "pkg": "nv-app@0.1.0", "dep_kinds": [{ "kind": null }] }
                ] },
                { "id": "widgets-view@0.1.0", "deps": [{ "pkg": "nv-view@0.1.0", "dep_kinds": [{ "kind": null }] }] },
                { "id": "nv-app@0.1.0", "deps": [{ "pkg": "nv-view@0.1.0", "dep_kinds": [{ "kind": null }] }] },
                { "id": "nv-view@0.1.0", "deps": [] }
            ]
        }
    }"#;
    assert_eq!(
        plan_for(json, "nativeview-docs-site-cdylib"),
        DevOriginsPlan {
            features: vec!["nativeview-app/origins".to_owned()],
            extra_packages: vec!["nativeview-app".to_owned()],
        }
    );
}

#[test]
fn optional_default_features_false_dep_and_shadowed_aliases_stay_safe() {
    // 1. Optional resolved dependency with `uses_default_features: false` and non-empty `default`
    //    must NOT be treated as default-active, falling through cleanly to `nativeview-app`.
    let optional_no_default = r#"{
        "target_directory": "/repo/target",
        "workspace_root": "/repo",
        "workspace_members": ["wrap@0.1.0", "opt-app@0.1.0", "nv-app@0.1.0"],
        "packages": [
            {
                "id": "wrap@0.1.0",
                "name": "wrap-cdylib",
                "manifest_path": "/repo/opt-app/cdylib/Cargo.toml",
                "features": {},
                "dependencies": [
                    {
                        "name": "opt-app",
                        "kind": null,
                        "optional": true,
                        "uses_default_features": false,
                        "path": "/repo/opt-app"
                    }
                ],
                "targets": [{ "name": "wrap_cdylib", "kind": ["cdylib"] }]
            },
            {
                "id": "opt-app@0.1.0",
                "name": "opt-app",
                "manifest_path": "/repo/opt-app/Cargo.toml",
                "features": { "default": ["web"], "web": [], "origins": ["nativeview-app/origins"] },
                "dependencies": [
                    { "name": "nativeview-app", "kind": null, "optional": false }
                ],
                "targets": [{ "name": "opt_app", "kind": ["lib"] }]
            },
            {
                "id": "nv-app@0.1.0",
                "name": "nativeview-app",
                "manifest_path": "/repo/core/app/Cargo.toml",
                "features": { "default": [], "origins": [] },
                "dependencies": [],
                "targets": [{ "name": "nativeview_app", "kind": ["lib"] }]
            }
        ],
        "resolve": {
            "nodes": [
                { "id": "wrap@0.1.0", "deps": [{ "pkg": "opt-app@0.1.0", "dep_kinds": [{ "kind": null }] }] },
                { "id": "opt-app@0.1.0", "deps": [{ "pkg": "nv-app@0.1.0", "dep_kinds": [{ "kind": null }] }] },
                { "id": "nv-app@0.1.0", "deps": [] }
            ]
        }
    }"#;
    assert_eq!(
        plan_for(optional_no_default, "wrap-cdylib"),
        DevOriginsPlan {
            features: vec!["nativeview-app/origins".to_owned()],
            extra_packages: vec!["nativeview-app".to_owned()],
        }
    );

    // 2. Shadowed alias on Step 4 branch A (`pkg.has_feature("origins")`):
    //    `wrap` has an optional dep aliased as `inner` pointing to an unrelated crate `decoy`.
    let shadow_branch_a = r#"{
        "target_directory": "/repo/target",
        "workspace_root": "/repo",
        "workspace_members": ["wrap@0.1.0", "mid@0.1.0", "inner@0.1.0", "decoy@0.1.0"],
        "packages": [
            {
                "id": "wrap@0.1.0",
                "name": "wrap",
                "manifest_path": "/repo/wrap/Cargo.toml",
                "features": {},
                "dependencies": [
                    { "name": "mid", "kind": null, "optional": false },
                    { "name": "decoy", "rename": "inner", "kind": null, "optional": true }
                ],
                "targets": [{ "name": "wrap", "kind": ["cdylib"] }]
            },
            {
                "id": "mid@0.1.0",
                "name": "mid",
                "manifest_path": "/repo/mid/Cargo.toml",
                "features": {},
                "dependencies": [{ "name": "inner", "kind": null, "optional": false }],
                "targets": [{ "name": "mid", "kind": ["lib"] }]
            },
            {
                "id": "inner@0.1.0",
                "name": "inner",
                "manifest_path": "/repo/inner/Cargo.toml",
                "features": { "origins": ["nativeview-view/origins"] },
                "dependencies": [{ "name": "nativeview-view", "kind": null, "optional": false }],
                "targets": [{ "name": "inner", "kind": ["lib"] }]
            },
            {
                "id": "decoy@0.1.0",
                "name": "decoy",
                "manifest_path": "/repo/decoy/Cargo.toml",
                "features": {},
                "dependencies": [],
                "targets": [{ "name": "decoy", "kind": ["lib"] }]
            }
        ],
        "resolve": {
            "nodes": [
                { "id": "wrap@0.1.0", "deps": [{ "pkg": "mid@0.1.0", "dep_kinds": [{ "kind": null }] }] },
                { "id": "mid@0.1.0", "deps": [{ "pkg": "inner@0.1.0", "dep_kinds": [{ "kind": null }] }] },
                { "id": "inner@0.1.0", "deps": [] }
            ]
        }
    }"#;
    assert_eq!(plan_for(shadow_branch_a, "wrap"), DevOriginsPlan::default());

    // 3. Shadowed alias on Step 4 branch B (`find_direct_core_nv_dep(pkg)`):
    //    `wrap` has a dep aliased as `nv_view` pointing to `decoy`, while `inner` aliases
    //    `nativeview-view` as `nv_view`.
    let shadow_branch_b = r#"{
        "target_directory": "/repo/target",
        "workspace_root": "/repo",
        "workspace_members": ["wrap@0.1.0", "inner@0.1.0", "decoy@0.1.0"],
        "packages": [
            {
                "id": "wrap@0.1.0",
                "name": "wrap",
                "manifest_path": "/repo/wrap/Cargo.toml",
                "features": {},
                "dependencies": [
                    { "name": "inner", "kind": null, "optional": false },
                    { "name": "decoy", "rename": "nv_view", "kind": null, "optional": true }
                ],
                "targets": [{ "name": "wrap", "kind": ["cdylib"] }]
            },
            {
                "id": "inner@0.1.0",
                "name": "inner",
                "manifest_path": "/repo/inner/Cargo.toml",
                "features": {},
                "dependencies": [
                    { "name": "nativeview-view", "rename": "nv_view", "kind": null, "optional": false }
                ],
                "targets": [{ "name": "inner", "kind": ["lib"] }]
            },
            {
                "id": "decoy@0.1.0",
                "name": "decoy",
                "manifest_path": "/repo/decoy/Cargo.toml",
                "features": {},
                "dependencies": [],
                "targets": [{ "name": "decoy", "kind": ["lib"] }]
            }
        ],
        "resolve": {
            "nodes": [
                { "id": "wrap@0.1.0", "deps": [{ "pkg": "inner@0.1.0", "dep_kinds": [{ "kind": null }] }] },
                { "id": "inner@0.1.0", "deps": [] }
            ]
        }
    }"#;
    assert_eq!(plan_for(shadow_branch_b, "wrap"), DevOriginsPlan::default());
}
