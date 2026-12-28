//! Out-of-workspace fixture proofs for Slice 3D three-level library ownership:
//! 1. Level 2 recipe copy via `for` + `UiProvider` wiring + `cargo check` + atomic single-step undo.
//! 2. Level 3 component copy + `AddVariant` + opening closed library enums (`ButtonVariant`,
//!    `BadgeVariant`) + `cargo check` + atomic single-step undo.
//! 3. Clean refusals for `Sheet`, `Slider`, and apps with existing `with_*_recipe` / `extend_*`
//!    overrides (reporting exact `file:line`).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crossbeam_channel::unbounded;
use nativeview_engine::devtools::{
    DevToolsResponse, SourceChange, SourceEdit, SourcePlace, SourceQuestion, SourceRequest,
};

use crate::dev::control::WatchTrigger;
use crate::manifest::NvManifest;
use crate::source::{SharedSources, Show};

pub(super) fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf()
}

pub(super) fn resolve_test_target_dir(ws_root: &Path) -> PathBuf {
    match std::env::var_os("CARGO_TARGET_DIR") {
        Some(raw) => {
            let p = PathBuf::from(raw);
            if p.is_absolute() {
                p
            } else {
                let from_cwd = std::env::current_dir().ok().map(|c| c.join(&p));
                let from_ws = ws_root.join(&p);
                if from_cwd.as_ref().is_some_and(|d| d.exists()) {
                    from_cwd.unwrap()
                } else if from_ws.exists() {
                    from_ws
                } else {
                    from_cwd.unwrap_or(from_ws)
                }
            }
        }
        None => ws_root.join("target/agent"),
    }
}

pub(super) fn mock_watch_loop() -> crossbeam_channel::Sender<WatchTrigger> {
    let (tx, rx) = unbounded();
    std::thread::spawn(move || {
        while let Ok(WatchTrigger::Show(show)) = rx.recv() {
            match show {
                Show::Preview { reply, .. }
                | Show::EndPreview { reply }
                | Show::Saved { reply, .. } => {
                    let _ = reply.send(Ok(None));
                }
            }
        }
    });
    tx
}

pub(super) fn write_fixture_cargo_toml(dir: &Path, ws_root: &Path, pkg_name: &str) {
    let dep = |rel: &str| ws_root.join(rel).display().to_string();
    let toml = format!(
        r#"[workspace]

[package]
name = "{pkg_name}"
version = "0.1.0"
edition = "2024"

[dependencies]
nativeview-abi = {{ path = "{abi}" }}
nativeview-reactive = {{ path = "{reactive}" }}
nativeview-style = {{ path = "{style}" }}
nativeview-tables = {{ path = "{tables}" }}
nativeview-ui = {{ path = "{ui}" }}
nativeview-view = {{ path = "{view}" }}
"#,
        abi = dep("packages/core/abi"),
        reactive = dep("packages/core/reactive"),
        style = dep("packages/core/style"),
        tables = dep("packages/core/tables"),
        ui = dep("packages/framework/ui"),
        view = dep("packages/core/view"),
    );
    fs::write(dir.join("Cargo.toml"), toml).expect("write Cargo.toml");
    let lock_src = ws_root.join("Cargo.lock");
    if lock_src.is_file() {
        let _ = fs::copy(&lock_src, dir.join("Cargo.lock"));
    }
}

pub(super) fn run_cargo_check(fixture_dir: &Path, ws_root: &Path) {
    let out = Command::new(env!("CARGO"))
        .args(["check", "--offline"])
        .current_dir(fixture_dir)
        .env("CARGO_TARGET_DIR", resolve_test_target_dir(ws_root))
        .output()
        .expect("run cargo check on fixture");
    assert!(
        out.status.success(),
        "cargo check failed on out-of-workspace fixture `{}`:\n{}\n{}",
        fixture_dir.display(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

pub(super) fn line_col_of(src: &str, needle: &str) -> (u32, u32) {
    let off = src
        .find(needle)
        .unwrap_or_else(|| panic!("needle `{needle}` not found"));
    let line = src[..off].bytes().filter(|&b| b == b'\n').count() as u32 + 1;
    let line_start = src[..off].rfind('\n').map_or(0, |i| i + 1);
    let col = src[line_start..off].chars().count() as u32 + 1;
    (line, col)
}

#[test]
fn level2_recipe_copy_via_for_wires_provider_compiles_and_undoes_atomically() {
    let ws_root = workspace_root();
    let dir = tempfile::tempdir().expect("tempdir");
    fs::create_dir_all(dir.path().join("src")).unwrap();
    write_fixture_cargo_toml(dir.path(), &ws_root, "nv-slice3d-level2-fixture");
    let initial_manifest = "[app]\nname = \"Level2Fixture\"\n\n[ui]\ndir = \"src/ui\"\n";
    fs::write(dir.path().join("nativeview.toml"), initial_manifest).unwrap();

    let lib_src = r#"use nativeview_ui::{Button, ButtonVariant, Skin, UiProvider};
use nativeview_view::{component, view, View};

#[component]
pub fn App() -> impl View {
    view! {
        UiProvider(skin: Skin::Shadcn) {
            Button(variant: ButtonVariant::Primary) { "Save" }
        }
    }
}
"#;
    let lib_path = dir.path().join("src/lib.rs");
    fs::write(&lib_path, lib_src).unwrap();
    let lib_canon = lib_path.canonicalize().unwrap();

    // Watch ONLY `fixture/src`; register `packages/framework/ui` as a read-only non-watched dep!
    let ui_crate_dir = ws_root.join("packages/framework/ui");
    let sources = SharedSources::with_library_roots(
        &[dir.path().join("src")],
        std::slice::from_ref(&ui_crate_dir),
    );
    sources
        .lock()
        .adopt_build([(&lib_canon, &lib_src.to_owned())]);

    // Locate `ButtonRecipe`'s Primary root class string inside `packages/framework/ui/src/recipes/controls.rs`.
    let controls_path = ui_crate_dir.join("src/recipes/controls.rs");
    let controls_src = fs::read_to_string(&controls_path).unwrap();
    let target_lit =
        "\"bg-primary border-primary hc:border-2 hover:bg-primary/90 active:bg-primary/80\"";
    let (line, col) = line_col_of(&controls_src, target_lit);

    let triggers = mock_watch_loop();
    let edit = SourceEdit {
        place: SourcePlace {
            file: controls_path.display().to_string(),
            line,
            col,
            ..SourcePlace::default()
        },
        change: SourceChange::Classes {
            remove: vec!["bg-primary".into()],
            add: vec!["bg-accent".into(), "shadow-sm".into()],
        },
        component: None,
    };
    let DevToolsResponse::Source(ans) = sources.serve(SourceRequest::Edit(edit), &triggers) else {
        panic!("expected Source answer from Level 2 recipe copy");
    };
    assert!(ans.can_undo);
    assert!(
        ans.customized
            .as_deref()
            .is_some_and(|s| s.contains("nativeview-ui")),
        "expected customized badge, got {:?}",
        ans.customized
    );

    // 1. ONLY the recipe was copied (`src/ui/recipes/button.rs`); whole Button component was NOT copied!
    let copied_recipe_path = dir.path().join("src/ui/recipes/button.rs");
    assert!(copied_recipe_path.is_file(), "expected copied recipe file");
    assert!(
        !dir.path().join("src/ui/button.rs").exists(),
        "Level 2 must NOT copy whole Button component"
    );
    let recipe_after = fs::read_to_string(&copied_recipe_path).unwrap();
    assert!(
        recipe_after.contains("pub struct ButtonRecipe for nativeview_ui::recipes::ButtonRecipe"),
        "expected `for` override syntax:\n{recipe_after}"
    );
    assert!(
        recipe_after.contains("bg-accent") && recipe_after.contains("shadow-sm"),
        "expected edited class inside copied recipe:\n{recipe_after}"
    );
    assert!(!recipe_after.contains("bg-primary border-primary"));

    // 2. `UiProvider` wired `RecipeTheme::for_skin(use_theme().skin).with_button_recipe(...)`.
    let lib_after = fs::read_to_string(&lib_path).unwrap();
    assert!(lib_after.contains("pub mod ui;"), "{lib_after}");
    assert!(
        lib_after.contains(
            "recipes: move || Some(nativeview_ui::recipes::RecipeTheme::for_skin(nativeview_ui::use_theme().skin).with_button_recipe(crate::ui::recipes::button::ButtonRecipe))"
        ),
        "{lib_after}"
    );

    // 3. `nativeview.toml` recorded `[ui.copied.button_recipe]` and base snapshot exists.
    let manifest = NvManifest::load_for_dir(dir.path()).unwrap();
    let origin = manifest
        .ui
        .unwrap()
        .copied
        .remove("button_recipe")
        .expect("recorded button_recipe origin");
    assert_eq!(origin.crate_name, "nativeview-ui");
    assert_eq!(origin.item, "ButtonRecipe");
    assert_eq!(origin.files, vec!["src/ui/recipes/button.rs"]);
    assert!(
        dir.path()
            .join(".nativeview/bases")
            .join(format!("{}.rs", origin.base_hash))
            .is_file(),
        "base snapshot file must exist"
    );

    // 4. `SourceRequest::Read` on the copied recipe file surfaces `customized` status!
    let DevToolsResponse::Source(read_ans) = sources.serve(
        SourceRequest::Read(vec![SourceQuestion {
            place: SourcePlace {
                file: "src/ui/recipes/button.rs".into(),
                line: 1,
                col: 1,
                ..SourcePlace::default()
            },
            input: None,
            component: None,
        }]),
        &triggers,
    ) else {
        panic!("expected Source read answer");
    };
    assert!(
        read_ans
            .customized
            .as_deref()
            .is_some_and(|s| s.contains("Customized")),
        "expected customized status on read: {:?}",
        read_ans.customized
    );

    // 5. Real `cargo check --offline` proves the generated code compiles cleanly!
    run_cargo_check(dir.path(), &ws_root);

    // 6. Single atomic `undo` deletes created files and restores every byte!
    let DevToolsResponse::Source(undone) = sources.serve(SourceRequest::Undo, &triggers) else {
        panic!("expected undo response");
    };
    assert!(!undone.saved.is_empty());
    assert!(
        !copied_recipe_path.exists(),
        "undo must delete created recipe file"
    );
    assert!(
        !dir.path().join("src/ui").exists(),
        "undo must prune empty created dirs"
    );
    assert!(
        !dir.path().join(".nativeview").exists(),
        "undo must prune created base snapshot dir"
    );
    assert_eq!(fs::read_to_string(&lib_path).unwrap(), lib_src);
    assert_eq!(
        fs::read_to_string(dir.path().join("nativeview.toml")).unwrap(),
        initial_manifest
    );
}

#[test]
fn level3_component_copy_add_variant_opens_closed_enum_compiles_and_undoes_atomically() {
    let ws_root = workspace_root();
    let dir = tempfile::tempdir().expect("tempdir");
    fs::create_dir_all(dir.path().join("src")).unwrap();
    write_fixture_cargo_toml(dir.path(), &ws_root, "nv-slice3d-level3-fixture");
    let initial_manifest = "[app]\nname = \"Level3Fixture\"\n\n[ui]\ndir = \"src/ui\"\n";
    fs::write(dir.path().join("nativeview.toml"), initial_manifest).unwrap();

    let lib_src = r#"use nativeview_ui::{Badge, BadgeVariant, Button, ButtonVariant, Skin, UiProvider};
use nativeview_view::{component, view, View};

#[component]
pub fn App() -> impl View {
    view! {
        UiProvider(skin: Skin::Precision) {
            Button(variant: ButtonVariant::Primary) { "Deploy" }
            Badge(label: "Beta", variant: BadgeVariant::Accent)
        }
    }
}
"#;
    let lib_path = dir.path().join("src/lib.rs");
    fs::write(&lib_path, lib_src).unwrap();
    let lib_canon = lib_path.canonicalize().unwrap();

    let ui_crate_dir = ws_root.join("packages/framework/ui");
    let sources = SharedSources::with_library_roots(
        &[dir.path().join("src")],
        std::slice::from_ref(&ui_crate_dir),
    );
    sources
        .lock()
        .adopt_build([(&lib_canon, &lib_src.to_owned())]);

    let triggers = mock_watch_loop();
    let (btn_line, btn_col) = line_col_of(lib_src, "Button(variant:");
    let edit = SourceEdit {
        place: SourcePlace {
            file: "src/lib.rs".into(),
            line: 0,
            col: 0,
            now: Some((btn_line, btn_col)),
            ..SourcePlace::default()
        },
        change: SourceChange::AddVariant {
            name: "Spotlight".into(),
        },
        component: None,
    };
    let DevToolsResponse::Source(ans) = sources.serve(SourceRequest::Edit(edit), &triggers) else {
        panic!("expected Source answer from Level 3 Button copy + AddVariant");
    };
    assert!(ans.can_undo);

    // Verify copied `src/ui/button.rs` opened `ButtonVariant`, added `Spotlight`, and converts to native!
    let btn_path = dir.path().join("src/ui/button.rs");
    let btn_after = fs::read_to_string(&btn_path).unwrap();
    assert!(btn_after.contains("pub enum ButtonVariant"), "{btn_after}");
    assert!(btn_after.contains("Spotlight,"), "{btn_after}");
    assert!(btn_after.contains("Spotlight =>"), "{btn_after}");
    assert!(
        btn_after.contains("pub fn to_native_variant"),
        "{btn_after}"
    );
    assert!(
        !btn_after.contains("struct ButtonRecipe for "),
        "opened enum component must use standalone recipe!:\n{btn_after}"
    );

    // Verify `src/lib.rs` rewrote imports and switched the call site to `ButtonVariant::Spotlight`.
    let lib_after = fs::read_to_string(&lib_path).unwrap();
    assert!(lib_after.contains("pub mod ui;"), "{lib_after}");
    assert!(lib_after.contains("crate::ui::button::"), "{lib_after}");
    assert!(
        lib_after.contains("ButtonVariant::Spotlight"),
        "{lib_after}"
    );

    // Verify `[ui.copied.button]` recorded in `nativeview.toml`.
    let manifest = NvManifest::load_for_dir(dir.path()).unwrap();
    let copied = &manifest.ui.unwrap().copied;
    assert!(
        copied.contains_key("button"),
        "expected button in copied: {copied:?}"
    );

    // Real `cargo check --offline` proves copied Button + opened ButtonVariant compiles cleanly!
    run_cargo_check(dir.path(), &ws_root);

    // Single atomic undo restores every file byte-exact and deletes `src/ui/button.rs`!
    let DevToolsResponse::Source(_) = sources.serve(SourceRequest::Undo, &triggers) else {
        panic!("expected undo response");
    };
    assert!(!btn_path.exists(), "undo must delete src/ui/button.rs");
    assert!(
        !dir.path().join("src/ui").exists(),
        "undo must prune src/ui"
    );
    assert_eq!(fs::read_to_string(&lib_path).unwrap(), lib_src);
    assert_eq!(
        fs::read_to_string(dir.path().join("nativeview.toml")).unwrap(),
        initial_manifest
    );

    // Also prove Level 3 `AddVariant` on `Badge` opens `BadgeVariant`, compiles, and undoes!
    let (badge_line, badge_col) = line_col_of(lib_src, "Badge(label:");
    let badge_edit = SourceEdit {
        place: SourcePlace {
            file: "src/lib.rs".into(),
            now: Some((badge_line, badge_col)),
            ..SourcePlace::default()
        },
        change: SourceChange::AddVariant {
            name: "Featured".into(),
        },
        component: None,
    };
    let DevToolsResponse::Source(badge_ans) =
        sources.serve(SourceRequest::Edit(badge_edit), &triggers)
    else {
        panic!("expected Source answer from Level 3 Badge copy + AddVariant");
    };
    assert!(badge_ans.can_undo);
    let badge_path = dir.path().join("src/ui/badge.rs");
    let badge_after = fs::read_to_string(&badge_path).unwrap();
    assert!(
        badge_after.contains("pub enum BadgeVariant"),
        "{badge_after}"
    );
    assert!(badge_after.contains("Featured,"), "{badge_after}");
    assert!(badge_after.contains("Featured =>"), "{badge_after}");
    let lib_badge_after = fs::read_to_string(&lib_path).unwrap();
    assert!(
        lib_badge_after.contains("BadgeVariant::Featured"),
        "{lib_badge_after}"
    );
    run_cargo_check(dir.path(), &ws_root);

    let DevToolsResponse::Source(_) = sources.serve(SourceRequest::Undo, &triggers) else {
        panic!("expected Badge undo response");
    };
    assert!(!badge_path.exists(), "undo must delete src/ui/badge.rs");
    assert_eq!(fs::read_to_string(&lib_path).unwrap(), lib_src);
    assert_eq!(
        fs::read_to_string(dir.path().join("nativeview.toml")).unwrap(),
        initial_manifest
    );

    // Finally prove a body edit alone inside `nativeview-ui/src/components/inputs/actions/badge.rs`
    // copies `badge.rs` while keeping `nativeview_ui::BadgeVariant` untouched!
    let lib_badge_file = ui_crate_dir.join("src/components/inputs/actions/badge.rs");
    let lib_badge_src = fs::read_to_string(&lib_badge_file).unwrap();
    let (slot_l, slot_c) = line_col_of(&lib_badge_src, "\"badge-root\"");
    let body_edit = SourceEdit {
        place: SourcePlace {
            file: lib_badge_file.display().to_string(),
            line: slot_l,
            col: slot_c,
            ..SourcePlace::default()
        },
        change: SourceChange::Text("custom-badge-root".into()),
        component: None,
    };
    let DevToolsResponse::Source(_) = sources.serve(SourceRequest::Edit(body_edit), &triggers)
    else {
        panic!("expected Source answer from Level 3 body edit");
    };
    let body_copied = fs::read_to_string(&badge_path).unwrap();
    assert!(
        body_copied.contains("\"custom-badge-root\""),
        "{body_copied}"
    );
    assert!(
        !body_copied.contains("pub enum BadgeVariant"),
        "body edit alone must keep library BadgeVariant untouched:\n{body_copied}"
    );
    assert!(
        body_copied.contains("for nativeview_ui::recipes::BadgeRecipe"),
        "body edit alone keeps `for` recipe:\n{body_copied}"
    );
    run_cargo_check(dir.path(), &ws_root);
}

#[test]
fn refuses_non_copyable_sheet_slider_and_existing_recipe_overrides_with_file_and_line() {
    let ws_root = workspace_root();
    let ui_crate_dir = ws_root.join("packages/framework/ui");
    let dir = tempfile::tempdir().expect("tempdir");
    fs::create_dir_all(dir.path().join("src")).unwrap();
    fs::write(
        dir.path().join("Cargo.toml"),
        "[workspace]\n[package]\nname = \"refusal-fixture\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )
    .unwrap();

    let lib_src = r#"use nativeview_ui::{Button, RecipeTheme, Sheet, Slider, UiProvider};
use nativeview_view::{component, view, View};

#[component]
pub fn App() -> impl View {
    let custom_recipes = RecipeTheme::new()
        .with_button_recipe(nativeview_ui::recipes::ButtonRecipe)
        .extend_badge(|_, _| {});
    view! {
        UiProvider(recipes: custom_recipes) {
            Button("Save")
            Sheet(open: true) { |_| view! { Text("Hi") } }
            Slider(value: 50.0)
        }
    }
}
"#;
    let lib_path = dir.path().join("src/lib.rs");
    fs::write(&lib_path, lib_src).unwrap();
    let lib_canon = lib_path.canonicalize().unwrap();

    let sources = SharedSources::with_library_roots(
        &[dir.path().join("src")],
        std::slice::from_ref(&ui_crate_dir),
    );
    sources
        .lock()
        .adopt_build([(&lib_canon, &lib_src.to_owned())]);
    let triggers = mock_watch_loop();

    // 1. Refusal for `Sheet`
    let (sheet_l, sheet_c) = line_col_of(lib_src, "Sheet(open:");
    let sheet_resp = sources.serve(
        SourceRequest::Edit(SourceEdit {
            place: SourcePlace {
                file: "src/lib.rs".into(),
                now: Some((sheet_l, sheet_c)),
                ..SourcePlace::default()
            },
            change: SourceChange::AddVariant {
                name: "Drawer".into(),
            },
            component: None,
        }),
        &triggers,
    );
    match sheet_resp {
        DevToolsResponse::Error { message, .. } => {
            assert!(
                message.contains("Sheet") && message.contains("SheetRecipe"),
                "{message}"
            );
        }
        other => panic!("expected Sheet refusal, got {other:?}"),
    }

    // 2. Refusal for `Slider`
    let (slider_l, slider_c) = line_col_of(lib_src, "Slider(value:");
    let slider_resp = sources.serve(
        SourceRequest::Edit(SourceEdit {
            place: SourcePlace {
                file: "src/lib.rs".into(),
                now: Some((slider_l, slider_c)),
                ..SourcePlace::default()
            },
            change: SourceChange::AddVariant {
                name: "Thick".into(),
            },
            component: None,
        }),
        &triggers,
    );
    match slider_resp {
        DevToolsResponse::Error { message, .. } => {
            assert!(
                message.contains("Slider") && message.contains("SliderRecipe"),
                "{message}"
            );
        }
        other => panic!("expected Slider refusal, got {other:?}"),
    }

    // 3. Refusal for Level-2 ButtonRecipe edit when `.with_button_recipe(...)` exists (line 7)
    let controls_path = ui_crate_dir.join("src/recipes/controls.rs");
    let controls_src = fs::read_to_string(&controls_path).unwrap();
    let (btn_rec_l, btn_rec_c) = line_col_of(
        &controls_src,
        "\"bg-primary border-primary hc:border-2 hover:bg-primary/90 active:bg-primary/80\"",
    );
    let btn_rec_resp = sources.serve(
        SourceRequest::Edit(SourceEdit {
            place: SourcePlace {
                file: controls_path.display().to_string(),
                line: btn_rec_l,
                col: btn_rec_c,
                ..SourcePlace::default()
            },
            change: SourceChange::Classes {
                remove: vec!["bg-primary".into()],
                add: vec!["bg-accent".into()],
            },
            component: None,
        }),
        &triggers,
    );
    match btn_rec_resp {
        DevToolsResponse::Error { message, .. } => {
            assert!(
                message.contains("with_button_recipe") && message.contains(":7"),
                "expected existing override file:line in message: {message}"
            );
        }
        other => panic!("expected existing with_button_recipe refusal, got {other:?}"),
    }

    // 4. Refusal for Level-2 BadgeRecipe edit when `.extend_badge(...)` exists (line 8)
    let (badge_rec_l, badge_rec_c) = line_col_of(&controls_src, "\"bg-subtle border-border\"");
    let badge_rec_resp = sources.serve(
        SourceRequest::Edit(SourceEdit {
            place: SourcePlace {
                file: controls_path.display().to_string(),
                line: badge_rec_l,
                col: badge_rec_c,
                ..SourcePlace::default()
            },
            change: SourceChange::Classes {
                remove: vec!["bg-subtle".into()],
                add: vec!["bg-muted".into()],
            },
            component: None,
        }),
        &triggers,
    );
    match badge_rec_resp {
        DevToolsResponse::Error { message, .. } => {
            assert!(
                message.contains("extend_badge") && message.contains(":8"),
                "expected existing extend_badge file:line in message: {message}"
            );
        }
        other => panic!("expected existing extend_badge refusal, got {other:?}"),
    }

    // 5. Refusal for Level-3 Button copy when `.with_button_recipe(...)` exists (line 7)
    let (btn_call_l, btn_call_c) = line_col_of(lib_src, "Button(\"Save\")");
    let btn_copy_resp = sources.serve(
        SourceRequest::Edit(SourceEdit {
            place: SourcePlace {
                file: "src/lib.rs".into(),
                now: Some((btn_call_l, btn_call_c)),
                ..SourcePlace::default()
            },
            change: SourceChange::AddVariant {
                name: "Pill".into(),
            },
            component: None,
        }),
        &triggers,
    );
    match btn_copy_resp {
        DevToolsResponse::Error { message, .. } => {
            assert!(
                message.contains("with_button_recipe") && message.contains(":7"),
                "expected existing override file:line on component copy refusal: {message}"
            );
        }
        other => panic!("expected existing override refusal on Button copy, got {other:?}"),
    }

    assert_eq!(fs::read_to_string(&lib_path).unwrap(), lib_src);
    assert!(!dir.path().join("src/ui").exists());
}
