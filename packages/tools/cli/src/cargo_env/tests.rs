use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use super::*;

const SAMPLE_META: &[u8] = br#"{
    "target_directory": "/tmp/custom target",
    "workspace_root": "/repo",
    "packages": [
        {
            "id": "path+file:///ext#my-ext-app@0.1.0",
            "name": "my-ext-app",
            "manifest_path": "/ext/Cargo.toml",
            "features": { "default": ["web"], "web": [] },
            "targets": [
                { "name": "custom_lib", "kind": ["rlib", "cdylib"] }
            ]
        },
        {
            "id": "path+file:///ext/rlib#my-rlib-only@0.1.0",
            "name": "my-rlib-only",
            "manifest_path": "/ext/rlib/Cargo.toml",
            "features": {},
            "targets": [
                { "name": "my-rlib-only", "kind": ["rlib"] },
                { "name": "my-tool", "kind": ["bin"] }
            ]
        }
    ]
}"#;

#[test]
fn parses_metadata_targets_features_and_selects_cdylib_packages() {
    let meta = parse_cargo_metadata(SAMPLE_META).expect("parse sample metadata");
    assert_eq!(meta.target_directory, PathBuf::from("/tmp/custom target"));
    assert_eq!(meta.workspace_root, PathBuf::from("/repo"));
    assert_eq!(meta.packages.len(), 2);
    assert_eq!(meta.packages[0].id, "path+file:///ext#my-ext-app@0.1.0");
    assert_eq!(meta.packages[0].cdylib_name.as_deref(), Some("custom_lib"));
    assert!(meta.packages[0].has_feature("web"));
    assert!(!meta.packages[1].has_feature("web"));
    assert_eq!(meta.packages[1].cdylib_name, None);
    assert_eq!(meta.packages[1].bin_names, vec!["my-tool"]);

    let selected = select_cdylib_package(&meta, Some("my-ext-app"), None).unwrap();
    assert_eq!(selected.name, "my-ext-app");

    let by_manifest =
        select_cdylib_package(&meta, None, Some(Path::new("/ext/Cargo.toml"))).unwrap();
    assert_eq!(by_manifest.name, "my-ext-app");

    let rlib_err = select_cdylib_package(&meta, Some("my-rlib-only"), None).unwrap_err();
    assert!(rlib_err.contains("cdylib"), "got: {rlib_err}");

    let missing_err = select_cdylib_package(&meta, Some("does-not-exist"), None).unwrap_err();
    assert!(missing_err.contains("my-ext-app"), "got: {missing_err}");

    assert!(select_cdylib_package(&meta, None, None).is_err());
}

#[test]
fn nv_dev_records_places_in_whatever_the_app_links() {
    let dev_features = |features: &str, dependencies: &str| {
        let json = format!(
            r#"{{ "target_directory": "/t", "packages": [{{
                "id": "a", "name": "a", "manifest_path": "/a/Cargo.toml",
                "features": {{ {features} }}, "dependencies": [{dependencies}], "targets": []
            }}] }}"#
        );
        parse_cargo_metadata(json.as_bytes()).unwrap().packages[0].dev_features()
    };
    let dep = |name: &str| format!(r#"{{ "name": "{name}", "kind": null, "optional": false }}"#);

    assert_eq!(dev_features("", &dep("nativeview")), ["nativeview/origins"]);
    let renamed = r#"{ "name": "nativeview", "rename": "nv", "kind": null, "optional": false }"#;
    assert_eq!(dev_features("", renamed), ["nv/origins"]);
    let app_and_view = [dep("nativeview-view"), dep("nativeview-app")].join(",");
    assert_eq!(dev_features("", &app_and_view), ["nativeview-app/origins"]);
    assert_eq!(dev_features("", &dep("nativeview-view")), ["nativeview-view/origins"]);
    // An app that says itself what recording means, such as a thin `cdylib` around another crate.
    assert_eq!(dev_features(r#""origins": []"#, &dep("nativeview-app")), ["origins"]);
    // Nothing that would turn on a dependency the app does not link, or name one it lacks.
    for other in [
        r#"{ "name": "nativeview", "kind": null, "optional": true }"#,
        r#"{ "name": "nativeview", "kind": "dev", "optional": false }"#,
        r#"{ "name": "serde", "kind": null, "optional": false }"#,
    ] {
        assert!(dev_features("", other).is_empty(), "{other}");
    }
}

#[test]
fn resolves_target_dir_with_cwd_relative_cargo_target_dir_semantics() {
    let root = Path::new("/repo");
    let cwd = Path::new("/work/subdir");
    assert_eq!(
        resolve_target_dir_with_env(root, cwd, None, None),
        PathBuf::from("/repo/target")
    );
    assert_eq!(
        resolve_target_dir_with_env(root, cwd, None, Some(OsStr::new("  "))),
        PathBuf::from("/repo/target")
    );
    assert_eq!(
        resolve_target_dir_with_env(root, cwd, None, Some(OsStr::new("/tmp/custom-target"))),
        PathBuf::from("/tmp/custom-target")
    );
    // Relative CARGO_TARGET_DIR MUST resolve against cwd (matching Cargo), NOT workspace_root.
    assert_eq!(
        resolve_target_dir_with_env(root, cwd, None, Some(OsStr::new("rel-target"))),
        PathBuf::from("/work/subdir/rel-target")
    );
    assert_eq!(
        resolve_target_dir_with_env(
            root,
            cwd,
            Some(PathBuf::from("/override")),
            Some(OsStr::new("/tmp/ignored"))
        ),
        PathBuf::from("/override")
    );
    assert_eq!(
        resolve_target_dir_with_env(
            root,
            cwd,
            Some(PathBuf::from("rel-override")),
            Some(OsStr::new("/tmp/ignored"))
        ),
        PathBuf::from("/repo/rel-override")
    );
}

#[test]
fn dylib_and_exe_paths_cover_profiles_and_hyphens() {
    let dbg = dylib_path_in(Path::new("/cache/target"), "my-cool-app", false);
    let rel = dylib_path_in(Path::new("/cache/target"), "my-cool-app", true);
    let expected_name = dylib_filename("my_cool_app");
    assert_eq!(dbg, PathBuf::from("/cache/target/debug").join(&expected_name));
    assert_eq!(rel, PathBuf::from("/cache/target/release").join(&expected_name));
    assert_eq!(
        exe_filename("nativeview-skia-shell"),
        format!("nativeview-skia-shell{}", std::env::consts::EXE_SUFFIX)
    );
}

#[test]
fn collects_transitive_host_modules_and_permissions_deduped_and_sorted() {
    let raw = br#"{
        "target_directory": "/opt/nv/target",
        "workspace_root": "/opt/nv",
        "workspace_members": ["app@0.1.0"],
        "packages": [
            {
                "id": "app@0.1.0",
                "name": "my-app",
                "version": "0.2.0",
                "manifest_path": "/opt/app/Cargo.toml",
                "features": { "web": [] },
                "targets": [{ "name": "my_app", "kind": ["cdylib"] }]
            },
            {
                "id": "mid@0.1.0",
                "name": "mid-kit",
                "version": "0.1.0",
                "manifest_path": "/opt/nv/mid/Cargo.toml",
                "metadata": { "nativeview": { "permissions": { "notifications": true, "camera": ["apple"], "microphone": ["apple"] } } },
                "features": {},
                "targets": [{ "name": "mid_kit", "kind": ["rlib"] }]
            },
            {
                "id": "cam@0.1.0",
                "name": "nativeview-camera",
                "version": "0.1.0",
                "manifest_path": "/opt/nv/packages/modules/camera/Cargo.toml",
                "metadata": { "nativeview": { "host_module": "camera", "permissions": { "camera": ["android"] } } },
                "features": {},
                "targets": [{ "name": "nativeview_camera", "kind": ["rlib"] }]
            },
            {
                "id": "blur@0.1.0",
                "name": "nativeview-blur",
                "version": "0.1.0",
                "manifest_path": "/opt/nv/packages/modules/blur/Cargo.toml",
                "metadata": { "nativeview": { "host_module": "Blur" } },
                "features": {},
                "targets": [{ "name": "nativeview_blur", "kind": ["rlib"] }]
            },
            {
                "id": "unused-vid@0.1.0",
                "name": "nativeview-video",
                "version": "0.1.0",
                "manifest_path": "/opt/nv/packages/modules/video/Cargo.toml",
                "metadata": { "nativeview": { "host_module": "video", "permissions": { "bluetooth": true } } },
                "features": {},
                "targets": [{ "name": "nativeview_video", "kind": ["rlib"] }]
            },
            {
                "id": "dev-webview@0.1.0",
                "name": "nativeview-webview",
                "version": "0.1.0",
                "manifest_path": "/opt/nv/packages/modules/webview/Cargo.toml",
                "metadata": { "nativeview": { "host_module": "webview", "permissions": { "location": true } } },
                "features": {},
                "targets": [{ "name": "nativeview_webview", "kind": ["rlib"] }]
            },
            {
                "id": "tp@0.1.0",
                "name": "nativeview-time-picker",
                "version": "0.1.0",
                "manifest_path": "/opt/nv/packages/modules/time-picker/Cargo.toml",
                "metadata": {
                    "nativeview": {
                        "component": {
                            "optional": true,
                            "apple": { "subdir": "time-picker/apple" }
                        }
                    }
                },
                "features": {},
                "targets": [{ "name": "nativeview_time_picker", "kind": ["rlib"] }]
            },
            {
                "id": "st@0.1.0",
                "name": "nativeview-stepper",
                "version": "0.1.0",
                "manifest_path": "/opt/nv/packages/modules/stepper/Cargo.toml",
                "metadata": {
                    "nativeview": {
                        "component": {
                            "optional": true,
                            "apple": { "subdir": "stepper/apple" }
                        }
                    }
                },
                "features": {},
                "targets": [{ "name": "nativeview_stepper", "kind": ["rlib"] }]
            },
            {
                "id": "non-opt@0.1.0",
                "name": "nativeview-internal",
                "version": "0.1.0",
                "manifest_path": "/opt/nv/packages/modules/internal/Cargo.toml",
                "metadata": {
                    "nativeview": {
                        "component": {
                            "optional": false,
                            "apple": { "subdir": "internal/apple" }
                        }
                    }
                },
                "features": {},
                "targets": [{ "name": "nativeview_internal", "kind": ["rlib"] }]
            }
        ],
        "resolve": {
            "nodes": [
                {
                    "id": "app@0.1.0",
                    "dependencies": ["mid@0.1.0", "cam@0.1.0", "unused-vid@0.1.0", "dev-webview@0.1.0", "non-opt@0.1.0"],
                    "deps": [
                        { "pkg": "mid@0.1.0", "dep_kinds": [{ "kind": null, "target": null }] },
                        { "pkg": "cam@0.1.0", "dep_kinds": [{ "kind": null, "target": null }] },
                        { "pkg": "unused-vid@0.1.0", "dep_kinds": [{ "kind": "build", "target": null }] },
                        { "pkg": "dev-webview@0.1.0", "dep_kinds": [{ "kind": "dev", "target": null }] },
                        { "pkg": "non-opt@0.1.0", "dep_kinds": [{ "kind": null, "target": null }] }
                    ]
                },
                {
                    "id": "mid@0.1.0",
                    "dependencies": ["blur@0.1.0", "cam@0.1.0", "tp@0.1.0", "st@0.1.0"],
                    "deps": [
                        { "pkg": "blur@0.1.0", "dep_kinds": [{ "kind": null, "target": null }] },
                        { "pkg": "cam@0.1.0", "dep_kinds": [{ "kind": null, "target": null }] },
                        { "pkg": "tp@0.1.0", "dep_kinds": [{ "kind": null, "target": null }] },
                        { "pkg": "st@0.1.0", "dep_kinds": [{ "kind": null, "target": null }] }
                    ]
                },
                { "id": "cam@0.1.0", "dependencies": [], "deps": [] },
                { "id": "blur@0.1.0", "dependencies": [], "deps": [] },
                { "id": "unused-vid@0.1.0", "dependencies": [], "deps": [] },
                { "id": "dev-webview@0.1.0", "dependencies": [], "deps": [] },
                { "id": "tp@0.1.0", "dependencies": [], "deps": [] },
                { "id": "st@0.1.0", "dependencies": [], "deps": [] },
                { "id": "non-opt@0.1.0", "dependencies": [], "deps": [] }
            ]
        }
    }"#;

    let meta = parse_cargo_metadata(raw).expect("parse full graph");
    assert_eq!(meta.packages[0].version, "0.2.0");
    assert_eq!(meta.packages[2].host_module.as_deref(), Some("camera"));
    // dev-dependencies (`webview`), build-dependencies (`video`), and non-optional components MUST be excluded.
    let mods = app_context::collect_host_modules(&meta, "app@0.1.0");
    assert_eq!(mods, vec!["blur", "camera", "stepper", "time-picker"]);
    use crate::manifest::{ModulePermission, PermissionPlatforms as P};
    let perm = |key: &str, platforms| ModulePermission { key: key.to_owned(), platforms };
    assert_eq!(meta.packages[2].permissions, [perm("camera", P::ANDROID)]);
    // Same graph walk: dev (`location`) and build (`bluetooth`) dependencies contribute nothing;
    // `camera` from `mid` (apple) and `cam` (android) merges into one entry.
    let perms = app_context::collect_module_permissions(&meta, "app@0.1.0");
    assert_eq!(
        perms,
        [
            perm("camera", P::APPLE.union(P::ANDROID)),
            perm("microphone", P::APPLE),
            perm("notifications", P::ALL),
        ]
    );
    assert_eq!(app_context::collect_module_permissions(&meta, "cam@0.1.0"), [perm("camera", P::ANDROID)]);
    assert!(app_context::collect_module_permissions(&meta, "missing@0.1.0").is_empty());
}

#[test]
fn malformed_module_permissions_fail_metadata_parsing_with_the_package_name() {
    let meta_with = |perms: &str| {
        format!(
            r#"{{"target_directory": "/t", "workspace_root": "/w", "workspace_members": [],
            "packages": [{{"id": "m@0.1.0", "name": "nativeview-mod", "version": "0.1.0",
            "manifest_path": "/w/m/Cargo.toml", "features": {{}}, "targets": [],
            "metadata": {{"nativeview": {{"permissions": {perms}}}}}}}]}}"#
        )
    };
    for (perms, needle) in [
        (r#"["camera"]"#, "must be a table"),
        (r#"{"camera": false}"#, "'camera' must be `true` or a list of platforms"),
        (r#"{"camera": "apple"}"#, "'camera' must be `true` or a list of platforms"),
        (r#"{"camera": []}"#, "'camera': list at least one platform"),
        (r#"{"camera": ["ios"]}"#, "'camera': unknown platform 'ios'"),
        (r#"{"camera": [1]}"#, "'camera': platforms must be strings"),
    ] {
        let err = parse_cargo_metadata(meta_with(perms).as_bytes()).unwrap_err();
        assert!(err.starts_with("nativeview-mod: [package.metadata.nativeview.permissions]"), "{err}");
        assert!(err.contains(needle), "{perms}: {err}");
    }
    let ok = parse_cargo_metadata(meta_with(r#"{"camera": ["windows", "apple"]}"#).as_bytes()).unwrap();
    use crate::manifest::PermissionPlatforms as P;
    assert_eq!(ok.packages[0].permissions[0].platforms, P::APPLE.union(P::WINDOWS));
}

#[test]
fn sdk_root_precedence_and_external_app_target_directory_preservation() {
    let tmp = std::env::temp_dir().join(format!("nv-sdk-root-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let sdk_a = tmp.join("sdk-a");
    let sdk_b = tmp.join("sdk-b");
    let ext_app = tmp.join("ext-app");
    for sdk in [&sdk_a, &sdk_b] {
        std::fs::create_dir_all(sdk.join("hosts")).unwrap();
        std::fs::create_dir_all(sdk.join("packages/core/abi")).unwrap();
    }
    std::fs::create_dir_all(&ext_app).unwrap();

    let meta = CargoMetadata {
        target_directory: ext_app.join("target"),
        workspace_root: ext_app.clone(),
        workspace_members: Vec::new(),
        packages: vec![CargoPackageInfo {
            id: "nativeview-abi@0.1.0".into(),
            name: "nativeview-abi".into(),
            version: "0.1.0".into(),
            manifest_path: sdk_b.join("packages/core/abi/Cargo.toml"),
            cdylib_name: None,
            has_rlib: false,
            bin_names: Vec::new(),
            features: Vec::new(),
            default_features_non_empty: false,
            origins_targets: Vec::new(),
            path_deps: Vec::new(),
            deps: Vec::new(),
            host_module: None,
            spec_rel: None,
            permissions: Vec::new(),
        }],
        resolve_deps: std::collections::HashMap::new(),
    };

    // 1. Explicit `--sdk-root` beats `NV_SDK_ROOT` and `nativeview-abi` dependency.
    assert_eq!(
        app_context::resolve_sdk_root(
            Some(Path::new("sdk-a")),
            Some(sdk_b.to_str().unwrap()),
            &meta,
            &ext_app,
            &tmp,
        )
        .unwrap()
        .0,
        sdk_a
    );
    // 2. `NV_SDK_ROOT` beats `nativeview-abi` dependency.
    assert_eq!(
        app_context::resolve_sdk_root(None, Some("sdk-a"), &meta, &ext_app, &tmp).unwrap().0,
        sdk_a
    );
    // 3. `nativeview-abi` dependency ancestor wins when explicit & env are unset.
    assert_eq!(
        app_context::resolve_sdk_root(None, None, &meta, &ext_app, &tmp).unwrap().0,
        sdk_b
    );
    // 4. Invalid explicit `--sdk-root` fails cleanly.
    assert!(app_context::resolve_sdk_root(Some(&ext_app), None, &meta, &ext_app, &tmp).is_err());

    // Target directory: external app keeps its own target dir; in-SDK standalone example shares sdk/target;
    // custom `.cargo/config.toml` `build.target-dir` is never overwritten.
    assert_eq!(
        app_context::resolve_app_target_directory(
            &ext_app.join("target"),
            &ext_app,
            &ext_app,
            &sdk_a,
            None,
        ),
        ext_app.join("target")
    );
    let in_sdk_ex = sdk_a.join("packages/modules/camera/example");
    assert_eq!(
        app_context::resolve_app_target_directory(
            &in_sdk_ex.join("target"),
            &in_sdk_ex,
            &in_sdk_ex,
            &sdk_a,
            None,
        ),
        sdk_a.join("target")
    );
    assert_eq!(
        app_context::resolve_app_target_directory(
            &tmp.join("custom-config-target"),
            &in_sdk_ex,
            &in_sdk_ex,
            &sdk_a,
            None,
        ),
        tmp.join("custom-config-target")
    );
    assert_eq!(
        app_context::resolve_app_target_directory(
            &in_sdk_ex.join("target"),
            &in_sdk_ex,
            &in_sdk_ex,
            &sdk_a,
            Some(OsStr::new("  ")),
        ),
        sdk_a.join("target")
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn build_artifact_spec_formats_cargo_args_for_cdylib_staticlib_and_wasm() {
    let staticlib = BuildArtifactSpec {
        manifest_path: Some(PathBuf::from("/opt/nv/Cargo.toml")),
        working_dir: PathBuf::from("/opt/nv"),
        package: "nativeview-runtime".into(),
        package_id: String::new(),
        artifact_name: "nv_runtime".into(),
        kind: ArtifactKind::Staticlib,
        crate_type_override: Some("staticlib"),
        target_triple: None,
        no_default_features: false,
        features: Vec::new(),
        profile: BuildProfile::Release,
        custom_profile: None,
        locked: true,
        target_dir: Some(PathBuf::from("/opt/nv/target")),
        env: std::collections::BTreeMap::new(),
        expected_suffix: ".a".into(),
    };
    assert_eq!(
        staticlib.cargo_args(),
        vec![
            "rustc",
            "--manifest-path",
            "/opt/nv/Cargo.toml",
            "--locked",
            "--release",
            "-p",
            "nativeview-runtime",
            "--lib",
            "--crate-type",
            "staticlib",
        ]
    );

    let wasm = BuildArtifactSpec {
        manifest_path: Some(PathBuf::from("/opt/app/Cargo.toml")),
        working_dir: PathBuf::from("/opt/app"),
        package: "my-app".into(),
        package_id: "my-app@0.1.0".into(),
        artifact_name: "my_app".into(),
        kind: ArtifactKind::Cdylib,
        crate_type_override: None,
        target_triple: Some("wasm32-unknown-unknown".into()),
        no_default_features: true,
        features: vec!["web".into()],
        profile: BuildProfile::Debug,
        custom_profile: None,
        locked: false,
        target_dir: None,
        env: std::collections::BTreeMap::new(),
        expected_suffix: ".wasm".into(),
    };
    assert_eq!(
        wasm.cargo_args(),
        vec![
            "build",
            "--manifest-path",
            "/opt/app/Cargo.toml",
            "-p",
            "my-app",
            "--lib",
            "--no-default-features",
            "--features",
            "web",
            "--target",
            "wasm32-unknown-unknown",
        ]
    );
}

#[test]
fn packaged_sdk_manifest_is_recognized_and_kept_strictly_read_only() {
    let tmp = std::env::temp_dir().join(format!(
        "nv-sdk-manifest-test-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    let sdk_dir = tmp.join("sdk-v0.1.0");
    let app_dir = sdk_dir.join("nested-consumer");
    std::fs::create_dir_all(&app_dir).unwrap();
    std::fs::write(
        sdk_dir.join(sdk::SDK_MANIFEST_FILENAME),
        r#"{
            "schema_version": 1,
            "version": "0.1.0",
            "abi_version": 14,
            "git_sha": "deadbeef",
            "prebuilt_codegen": true,
            "artifacts": {}
        }"#,
    )
    .unwrap();

    assert!(is_nv_sdk_root(&sdk_dir));
    let sdk_root = NvSdkRoot(sdk_dir.clone());
    assert!(sdk_root.is_packaged_sdk());
    let manifest = sdk_root.manifest().unwrap().expect("manifest present");
    assert_eq!(manifest.version, "0.1.0");
    assert!(manifest.prebuilt_codegen);

    // Even if an app happens to sit under a packaged SDK, `resolve_app_target_directory` must
    // NEVER redirect Cargo's target dir to `<sdk_root>/target` (read-only SDK invariant).
    let target = app_context::resolve_app_target_directory(
        &app_dir.join("target"),
        &app_dir,
        &app_dir,
        &sdk_dir,
        None,
    );
    assert_eq!(target, app_dir.join("target"));
    assert_ne!(target, sdk_dir.join("target"));

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn select_cdylib_package_auto_resolves_split_leaf_cdylib_child_crate() {
    let raw = br#"{
        "target_directory": "/repo/target",
        "workspace_root": "/repo",
        "workspace_members": ["docs@0.1.0", "docs-cdylib@0.1.0"],
        "packages": [
            {
                "id": "docs@0.1.0",
                "name": "nativeview-docs-site",
                "version": "0.1.0",
                "manifest_path": "/repo/examples/nativeview-docs-site/Cargo.toml",
                "features": {},
                "targets": [
                    { "name": "nativeview_docs_site", "kind": ["lib"] },
                    { "name": "nativeview-docs-site", "kind": ["bin"] }
                ]
            },
            {
                "id": "docs-cdylib@0.1.0",
                "name": "nativeview-docs-site-cdylib",
                "version": "0.1.0",
                "manifest_path": "/repo/examples/nativeview-docs-site/cdylib/Cargo.toml",
                "features": {},
                "targets": [
                    { "name": "nativeview_docs_site_cdylib", "kind": ["cdylib"] }
                ]
            }
        ]
    }"#;
    let meta = parse_cargo_metadata(raw).expect("parse metadata");
    let by_pkg = select_cdylib_package(&meta, Some("nativeview-docs-site"), None)
        .expect("resolves parent package name to child cdylib crate");
    assert_eq!(by_pkg.name, "nativeview-docs-site-cdylib");
    assert_eq!(by_pkg.cdylib_name.as_deref(), Some("nativeview_docs_site_cdylib"));

    let by_manifest = select_cdylib_package(
        &meta,
        None,
        Some(Path::new("/repo/examples/nativeview-docs-site/Cargo.toml")),
    )
    .expect("resolves parent manifest path to child cdylib crate");
    assert_eq!(by_manifest.name, "nativeview-docs-site-cdylib");
}
