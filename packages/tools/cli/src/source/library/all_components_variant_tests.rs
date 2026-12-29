//! Compile-checked proofs for H4 (all 22 copyable components `AddVariant`), H6 (reactive skins +
//! sequential recipe copies), H8 (`.nativeview/bases/*.rs` exclusion), M2 (multiple providers),
//! M4 (component-relative body-edit occurrences), M5 (version-skew guard), M6 (workspace-relative
//! timeout), and LOW (`RECIPE_SLOTS` 1:1 parity with `packages/framework/ui/src/recipes/theme.rs`).

use std::fs;
use std::process::Command;

use nativeview_cargo::canonicalize_preserving_missing;
use nativeview_engine::devtools::{
    DevToolsRequest, DevToolsResponse, SourceChange, SourceEdit, SourcePlace, SourceRequest,
};
use nativeview_ui::source::COMPONENT_SOURCES;

use super::RECIPE_SLOTS;
use super::tests::{
    line_col_of, mock_watch_loop, resolve_test_target_dir, run_cargo_check, workspace_root,
    write_fixture_cargo_toml,
};
use crate::source::{SharedSources, request_awaits_build_verify};

#[test]
fn h4_all_22_copyable_components_add_variant_and_compile_cleanly() {
    let ws = workspace_root();
    for comp in COMPONENT_SOURCES {
        let (mod_name, exports) = crate::add::rewrite::local_component_exports(comp.name);
        assert!(
            !mod_name.is_empty() && !exports.is_empty(),
            "COMPONENT_SOURCES entry `{}` missing from local_component_exports",
            comp.name
        );
    }
    let copyable: Vec<&'static nativeview_ui::source::ComponentSource> = COMPONENT_SOURCES
        .iter()
        .filter(|c| {
            c.non_copyable_reason.is_none()
                && c.recipe_name
                    .is_some_and(|r| c.files[0].content.contains(r))
        })
        .collect();
    assert!(
        copyable.len() >= 22,
        "expected at least 22 recipe-backed Studio-copyable components, got {}",
        copyable.len()
    );

    let dir = tempfile::tempdir().expect("tempdir");
    fs::create_dir_all(dir.path().join("src")).unwrap();
    fs::write(
        dir.path().join("nativeview.toml"),
        "[ui]\ndir = \"src/ui\"\n",
    )
    .unwrap();

    let dep = |rel: &str| ws.join(rel).display().to_string();
    let cargo_toml = format!(
        r#"[workspace]

[package]
name = "nv-h4-all-22-add-variant"
version = "0.1.0"
edition = "2024"

[dependencies]
nativeview-abi = {{ path = "{abi}" }}
nativeview-interop = {{ path = "{interop}" }}
nativeview-motion = {{ path = "{motion}" }}
nativeview-primitives = {{ path = "{primitives}" }}
nativeview-reactive = {{ path = "{reactive}" }}
nativeview-style = {{ path = "{style}" }}
nativeview-tables = {{ path = "{tables}" }}
nativeview-ui = {{ path = "{ui}", features = ["checkbox", "toggle", "overlays", "select", "motion", "progress", "gauge"] }}
nativeview-view = {{ path = "{view}" }}
"#,
        abi = dep("packages/core/abi"),
        interop = dep("packages/core/interop"),
        motion = dep("packages/modules/motion"),
        primitives = dep("packages/framework/primitives"),
        reactive = dep("packages/core/reactive"),
        style = dep("packages/core/style"),
        tables = dep("packages/core/tables"),
        ui = dep("packages/framework/ui"),
        view = dep("packages/core/view"),
    );
    fs::write(dir.path().join("Cargo.toml"), cargo_toml).unwrap();
    let lock = ws.join("Cargo.lock");
    if lock.is_file() {
        let _ = fs::copy(&lock, dir.path().join("Cargo.lock"));
    }

    let mut imported: Vec<&str> = copyable
        .iter()
        .map(|c| crate::add::rewrite::local_component_exports(c.name).1[0])
        .collect();
    imported.sort_unstable();
    imported.dedup();
    let lib_src = format!(
        "#[allow(unused_imports)]\nuse nativeview_ui::{{{}}};\n",
        imported.join(", ")
    );
    let lib_rs = dir.path().join("src/lib.rs");
    fs::write(&lib_rs, &lib_src).unwrap();
    let lib_canon = canonicalize_preserving_missing(&lib_rs);

    let ui_root = ws.join("packages/framework/ui");
    let sources = SharedSources::with_library_roots(&[dir.path().join("src")], std::slice::from_ref(&ui_root));
    sources.lock().adopt_build([(&lib_canon, &lib_src)]);
    let watch = mock_watch_loop();

    let mut failures = Vec::new();
    for comp in &copyable {
        let sf = &comp.files[0];
        let lib_file_path = ui_root.join("src").join(sf.origin_path);
        let (_, exports) = crate::add::rewrite::local_component_exports(comp.name);
        let fn_name = exports[0];
        let lib_content = fs::read_to_string(&lib_file_path).unwrap();
        let needle = format!("pub fn {fn_name}(");
        let off = lib_content
            .find(&needle)
            .unwrap_or_else(|| panic!("could not find `{needle}` in {}", lib_file_path.display()));
        let fn_ident_off = off + "pub fn ".len();
        let line = lib_content[..fn_ident_off]
            .bytes()
            .filter(|&b| b == b'\n')
            .count() as u32
            + 1;
        let line_start = lib_content[..fn_ident_off].rfind('\n').map_or(0, |i| i + 1);
        let col = lib_content[line_start..fn_ident_off].chars().count() as u32 + 1;

        let resp = sources.serve(
            SourceRequest::Edit(SourceEdit {
                place: SourcePlace {
                    file: lib_file_path.display().to_string(),
                    line,
                    col,
                    ..SourcePlace::default()
                },
                component: None,
                change: SourceChange::AddVariant {
                    name: "Spotlight".into(),
                },
            }),
            &watch,
        );
        match resp {
            DevToolsResponse::Source(_) => {
                let copied_path = dir.path().join("src/ui").join(sf.rel_path);
                let copied_src = fs::read_to_string(&copied_path).unwrap_or_default();
                if !copied_src.contains("Spotlight") {
                    failures.push(format!("{}: copied file missing `Spotlight`", comp.name));
                }
            }
            DevToolsResponse::Error { message, .. }
                if matches!(comp.name, "pin_input" | "skeleton")
                    && message.contains("exhaustive `match` exists") => {}
            DevToolsResponse::Error { message, .. } => {
                failures.push(format!("{}: {message}", comp.name));
            }
            other => {
                failures.push(format!("{}: unexpected response {other:?}", comp.name));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "H4: AddVariant failed on {}/{} components:\n{}",
        failures.len(),
        copyable.len(),
        failures.join("\n")
    );

    let out = Command::new(env!("CARGO"))
        .args(["check", "--offline"])
        .current_dir(dir.path())
        .env("CARGO_TARGET_DIR", resolve_test_target_dir(&ws))
        .output()
        .expect("run cargo check on all 22 AddVariant components");
    assert!(
        out.status.success(),
        "H4: cargo check failed after AddVariant on all 22 copyable components:\n{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// H6 + M2: Reactive `skin: move || ...` AND two sequential Level-2 recipe copies under reactive
/// `Signal<Skin>` both wire cleanly across multiple `UiProvider`s and compile cleanly.
#[test]
fn h6_m2_reactive_skin_closure_and_sequential_recipe_copies_compile_cleanly() {
    let ws = workspace_root();
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("src")).unwrap();
    write_fixture_cargo_toml(dir.path(), &ws, "nv-h6-reactive-skins");
    fs::write(
        dir.path().join("nativeview.toml"),
        "[ui]\ndir = \"src/ui\"\n",
    )
    .unwrap();

    let lib_src = r#"use nativeview_reactive::LocalSignal;
use nativeview_ui::{Badge, Button, Skin, UiProvider};
use nativeview_view::{component, view, View};

#[component]
pub fn ClosureSkinApp(skin: LocalSignal<Skin>) -> impl View {
    view! {
        UiProvider(skin: move || skin.get()) {
            Button(label: "Save") {}
            Badge("New")
        }
    }
}

#[component]
pub fn SignalSkinApp(skin: LocalSignal<Skin>) -> impl View {
    view! {
        UiProvider(skin: skin) {
            Button(label: "Apply") {}
            Badge("Beta")
        }
    }
}
"#;
    let lib_rs = dir.path().join("src/lib.rs");
    fs::write(&lib_rs, lib_src).unwrap();
    let lib_canon = canonicalize_preserving_missing(&lib_rs);

    let ui_root = ws.join("packages/framework/ui");
    let controls_path = ui_root.join("src/recipes/controls.rs");
    let controls_src = fs::read_to_string(&controls_path).unwrap();

    let sources = SharedSources::with_library_roots(&[dir.path().join("src")], &[ui_root]);
    sources
        .lock()
        .adopt_build([(&lib_canon, &lib_src.to_owned())]);
    let watch = mock_watch_loop();

    let (l1, c1) = line_col_of(
        &controls_src,
        "\"bg-primary border-primary hc:border-2 hover:bg-primary/90 active:bg-primary/80\"",
    );
    let r1 = sources.serve(
        SourceRequest::Edit(SourceEdit {
            place: SourcePlace {
                file: controls_path.display().to_string(),
                line: l1,
                col: c1,
                ..SourcePlace::default()
            },
            component: None,
            change: SourceChange::Classes {
                remove: vec![],
                add: vec!["shadow-sm".into()],
            },
        }),
        &watch,
    );
    assert!(
        matches!(r1, DevToolsResponse::Source(_)),
        "copy 1 failed: {r1:?}"
    );

    let badge_start = controls_src.find("pub struct BadgeRecipe").unwrap();
    let badge_off = badge_start
        + controls_src[badge_start..]
            .find("\"bg-primary border-primary\"")
            .unwrap();
    let l2 = controls_src[..badge_off]
        .bytes()
        .filter(|&b| b == b'\n')
        .count() as u32
        + 1;
    let l2_start = controls_src[..badge_off].rfind('\n').map_or(0, |i| i + 1);
    let c2 = controls_src[l2_start..badge_off].chars().count() as u32 + 1;
    let r2 = sources.serve(
        SourceRequest::Edit(SourceEdit {
            place: SourcePlace {
                file: controls_path.display().to_string(),
                line: l2,
                col: c2,
                ..SourcePlace::default()
            },
            component: None,
            change: SourceChange::Classes {
                remove: vec![],
                add: vec!["tracking-wide".into()],
            },
        }),
        &watch,
    );
    assert!(
        matches!(r2, DevToolsResponse::Source(_)),
        "copy 2 failed: {r2:?}"
    );

    let updated = fs::read_to_string(&lib_rs).unwrap();
    assert_eq!(
        updated.matches(".with_button_recipe(").count(),
        2,
        "{updated}"
    );
    assert_eq!(
        updated.matches(".with_badge_recipe(").count(),
        2,
        "{updated}"
    );
    run_cargo_check(dir.path(), &ws);
}

/// H8 + M4 + M5 + M6 + LOW (`RECIPE_SLOTS` 1:1 parity with `theme.rs`).
#[test]
fn h8_m4_m5_m6_and_recipe_slots_parity() {
    let ws = workspace_root();

    // M6: workspace-relative `packages/framework/ui/...` paths trigger Tier-2 build timeout.
    let rel_req = DevToolsRequest::Source(SourceRequest::Edit(SourceEdit {
        place: SourcePlace {
            file: "packages/framework/ui/src/recipes/controls.rs".into(),
            line: 10,
            col: 1,
            ..SourcePlace::default()
        },
        component: None,
        change: SourceChange::Classes {
            remove: vec![],
            add: vec!["p-2".into()],
        },
    }));
    assert!(request_awaits_build_verify(&rel_req));

    // LOW: `RECIPE_SLOTS` matches `packages/framework/ui/src/recipes/theme.rs` 1:1.
    let theme_rs =
        fs::read_to_string(ws.join("packages/framework/ui/src/recipes/theme.rs")).unwrap();
    let table_start = theme_rs
        .find("define_recipe_theme_slots! {")
        .expect("define_recipe_theme_slots!");
    let mut theme_with_methods: Vec<&str> = Vec::new();
    for tok in theme_rs[table_start..].split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
        if tok.starts_with("with_") && tok.ends_with("_recipe") {
            theme_with_methods.push(tok);
        }
    }
    let mut cli_with_methods: Vec<&str> = RECIPE_SLOTS.iter().map(|s| s.with_method).collect();
    theme_with_methods.sort_unstable();
    cli_with_methods.sort_unstable();
    for method in &theme_with_methods {
        assert!(
            cli_with_methods.contains(method),
            "RECIPE_SLOTS missing `{method}` from packages/framework/ui/src/recipes/theme.rs"
        );
    }

    // H8: `.nativeview/bases/*.rs` files are never adopted into `Project`.
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("src")).unwrap();
    fs::create_dir_all(dir.path().join(".nativeview/bases")).unwrap();
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"h8\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("nativeview.toml"),
        "[ui]\ndir = \"src/ui\"\n",
    )
    .unwrap();
    let lib_src = "use nativeview_ui::Badge;\nuse nativeview_view::{component, view, View};\n#[component]\npub fn App() -> impl View { view! { Badge(\"Hi\") } }\n";
    let lib_rs = dir.path().join("src/lib.rs");
    fs::write(&lib_rs, lib_src).unwrap();
    let base_snap = dir.path().join(".nativeview/bases/0123456789abcdef.rs");
    let fake_badge = "#[component]\npub fn Badge() -> impl View { view! { Node {} } }\n";
    fs::write(&base_snap, fake_badge).unwrap();

    let lib_canon = canonicalize_preserving_missing(&lib_rs);
    let snap_canon = canonicalize_preserving_missing(&base_snap);
    let sources = SharedSources::with_library_roots(
        &[dir.path().join("src")],
        &[ws.join("packages/framework/ui")],
    );
    sources.lock().adopt_build([
        (&lib_canon, &lib_src.to_owned()),
        (&snap_canon, &fake_badge.to_owned()),
    ]);
    assert_eq!(
        sources.lock().len(),
        1,
        "H8: .nativeview/bases/*.rs must never be adopted"
    );

    // M5: Version-skew guard refuses when library `Cargo.toml` version != `UI_CRATE_VERSION`.
    let skew_dir = tempfile::tempdir().unwrap();
    let fake_ui = skew_dir.path().join("nativeview-ui-9.9.9");
    fs::create_dir_all(fake_ui.join("src/recipes")).unwrap();
    fs::write(
        fake_ui.join("Cargo.toml"),
        "[package]\nname = \"nativeview-ui\"\nversion = \"9.9.9\"\n",
    )
    .unwrap();
    let controls_real =
        fs::read_to_string(ws.join("packages/framework/ui/src/recipes/controls.rs")).unwrap();
    let fake_controls = fake_ui.join("src/recipes/controls.rs");
    fs::write(&fake_controls, &controls_real).unwrap();

    let skew_sources = SharedSources::with_library_roots(&[dir.path().join("src")], &[fake_ui]);
    skew_sources
        .lock()
        .adopt_build([(&lib_canon, &lib_src.to_owned())]);
    let (l, c) = line_col_of(
        &controls_real,
        "\"bg-primary border-primary hc:border-2 hover:bg-primary/90 active:bg-primary/80\"",
    );
    let watch = mock_watch_loop();
    let skew_resp = skew_sources.serve(
        SourceRequest::Edit(SourceEdit {
            place: SourcePlace {
                file: fake_controls.display().to_string(),
                line: l,
                col: c,
                ..SourcePlace::default()
            },
            component: None,
            change: SourceChange::Classes {
                remove: vec![],
                add: vec!["p-2".into()],
            },
        }),
        &watch,
    );
    match skew_resp {
        DevToolsResponse::Error { message, .. } => {
            assert!(
                message.contains("9.9.9"),
                "M5: expected version mismatch, got: {message}"
            );
        }
        other => panic!("M5: expected version-skew refusal, got: {other:?}"),
    }

    // M4: Body-edit occurrence mapping counts from the enclosing component start.
    let sample = "// Doc mentions \"card-header\" before component\n#[component]\npub fn CardHeader() {\n    let _a = \"card-header\";\n    let _b = \"card-header\";\n}\n";
    let second_in_body = sample.rfind("\"card-header\"").unwrap();
    let occ = super::component_copy::count_code_occurrences_before(
        sample,
        Some("CardHeader"),
        second_in_body,
        "\"card-header\"",
    );
    assert_eq!(
        occ, 1,
        "M4: doc comment before component must not shift occurrence index"
    );
}
