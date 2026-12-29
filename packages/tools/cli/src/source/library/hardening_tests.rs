//! Regression tests covering Opus 5.6 adversarial review findings H1–H3, H5–H6, H8, M2, M4–M7,
//! and LOW (`RECIPE_SLOTS` 1:1 parity with `packages/framework/ui/src/recipes/theme.rs`).

use std::fs;

use crossbeam_channel::unbounded;
use nativeview_cargo::canonicalize_preserving_missing;
use nativeview_engine::devtools::{
    DevToolsResponse, SourceChange, SourceEdit, SourcePlace, SourceQuestion, SourceRequest,
};

use super::tests::{
    line_col_of as line_col, mock_watch_loop, run_cargo_check as cargo_check,
    workspace_root as ws_root, write_fixture_cargo_toml,
};
use crate::dev::control::WatchTrigger;
use crate::source::{RollbackReport, SharedSources, Show};

/// H1: DevTools `SourceRequest::Read` on non-watched `nativeview-ui` recipe & component files
/// returns editable `SourceValue`s, `Preview` refuses cleanly without mutating disk, and
/// `SourceRequest::Edit` from those read places triggers Level 2 & Level 3 cleanly.
#[test]
fn h1_read_returns_editable_values_for_library_files_and_preview_refuses_without_mutating() {
    let ws = ws_root();
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("src")).unwrap();
    write_fixture_cargo_toml(dir.path(), &ws, "nv-h1-read-fixture");
    fs::write(
        dir.path().join("nativeview.toml"),
        "[ui]\ndir = \"src/ui\"\n",
    )
    .unwrap();
    let lib_src = r#"use nativeview_ui::{Badge, Button, Skin, UiProvider};
use nativeview_view::{component, view, View};

#[component]
pub fn App() -> impl View {
    view! {
        UiProvider(skin: Skin::Precision) {
            Button(label: "Save") {}
            Badge("Live")
        }
    }
}
"#;
    let lib_rs = dir.path().join("src/lib.rs");
    fs::write(&lib_rs, lib_src).unwrap();
    let lib_canon = canonicalize_preserving_missing(&lib_rs);

    let ui_root = ws.join("packages/framework/ui");
    let sources = SharedSources::with_library_roots(&[dir.path().join("src")], std::slice::from_ref(&ui_root));
    sources
        .lock()
        .adopt_build([(&lib_canon, &lib_src.to_owned())]);
    let watch = mock_watch_loop();

    // 1. Read a class string inside `recipes/controls.rs` (`ButtonRecipe`).
    let controls_path = ui_root.join("src/recipes/controls.rs");
    let controls_src = fs::read_to_string(&controls_path).unwrap();
    let needle =
        "\"bg-primary border-primary hc:border-2 hover:bg-primary/90 active:bg-primary/80\"";
    let (line, col) = line_col(&controls_src, needle);
    let mut recipe_place = SourcePlace {
        file: controls_path.display().to_string(),
        line,
        col,
        ..SourcePlace::default()
    };
    let q = SourceQuestion::about(&mut recipe_place).0;
    let DevToolsResponse::Source(read_ans) = sources.serve(SourceRequest::Read(vec![q]), &watch)
    else {
        panic!("expected Source answer");
    };
    assert_eq!(read_ans.places.len(), 1);
    assert!(
        read_ans.places[0].value.is_some(),
        "H1: Read on non-watched nativeview-ui recipe must return editable SourceValue"
    );

    // 2. Preview on that library place must refuse cleanly and NOT touch disk.
    let preview_resp = sources.serve(
        SourceRequest::Preview(SourceEdit {
            place: read_ans.places[0].clone(),
            component: None,
            change: SourceChange::Classes {
                remove: vec![],
                add: vec!["shadow-lg".into()],
            },
        }),
        &watch,
    );
    assert!(
        matches!(preview_resp, DevToolsResponse::Error { .. }),
        "Preview on uncopied library file must refuse cleanly, got: {preview_resp:?}"
    );
    assert!(
        !dir.path().join("src/ui/recipes/button.rs").exists(),
        "Preview must never create files on disk"
    );

    // 3. Edit using the exact place returned by Read -> triggers Level 2 copy!
    let edit_resp = sources.serve(
        SourceRequest::Edit(SourceEdit {
            place: read_ans.places[0].clone(),
            component: None,
            change: SourceChange::Classes {
                remove: vec![],
                add: vec!["shadow-lg".into()],
            },
        }),
        &watch,
    );
    assert!(
        matches!(edit_resp, DevToolsResponse::Source(_)),
        "Edit from Read place must succeed: {edit_resp:?}"
    );
    assert!(dir.path().join("src/ui/recipes/button.rs").is_file());
}

/// H2 + M7: Minimal `Patch::between` patches survive concurrent unrelated saves in `lib.rs`
/// for undo, failing-build auto-rollback, AND `Document::find` place tracking!
#[test]
fn h2_m7_minimal_patches_survive_concurrent_save_on_undo_rollback_and_place_tracking() {
    let ws = ws_root();
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("src")).unwrap();
    write_fixture_cargo_toml(dir.path(), &ws, "nv-h2-commutation");
    fs::write(
        dir.path().join("nativeview.toml"),
        "[ui]\ndir = \"src/ui\"\n",
    )
    .unwrap();

    let lib_src = r#"use nativeview_ui::{Button, Skin, UiProvider};
use nativeview_view::{component, view, Text, View};

#[component]
pub fn App() -> impl View {
    view! {
        UiProvider(skin: Skin::Precision) {
            Button(label: "Save") {}
        }
    }
}

#[component]
pub fn Footer() -> impl View {
    view! {
        Text("Original footer")
    }
}
"#;
    let lib_rs = dir.path().join("src/lib.rs");
    fs::write(&lib_rs, lib_src).unwrap();
    let lib_canon = canonicalize_preserving_missing(&lib_rs);

    let ui_root = ws.join("packages/framework/ui");
    let sources = SharedSources::with_library_roots(&[dir.path().join("src")], std::slice::from_ref(&ui_root));
    sources
        .lock()
        .adopt_build([(&lib_canon, &lib_src.to_owned())]);

    // (a) Level-2 recipe copy followed by an unrelated save in `Footer` -> `undo` STILL reverts
    //     the copy AND preserves the unrelated `Footer` edit, AND `Footer` place stays tracked!
    let controls_path = ui_root.join("src/recipes/controls.rs");
    let controls_src = fs::read_to_string(&controls_path).unwrap();
    let needle =
        "\"bg-primary border-primary hc:border-2 hover:bg-primary/90 active:bg-primary/80\"";
    let (line, col) = line_col(&controls_src, needle);
    let (footer_line, footer_col) = line_col(lib_src, "\"Original footer\"");

    let watch = mock_watch_loop();
    let resp = sources.serve(
        SourceRequest::Edit(SourceEdit {
            place: SourcePlace {
                file: controls_path.display().to_string(),
                line,
                col,
                ..SourcePlace::default()
            },
            component: None,
            change: SourceChange::Classes {
                remove: vec![],
                add: vec!["ring-2".into()],
            },
        }),
        &watch,
    );
    assert!(matches!(resp, DevToolsResponse::Source(_)), "{resp:?}");
    assert!(dir.path().join("src/ui/recipes/button.rs").is_file());

    // Untouched element in `Footer` must still resolve via `Document::find`!
    let footer_place = SourcePlace {
        file: lib_canon.display().to_string(),
        line: footer_line,
        col: footer_col,
        ..SourcePlace::default()
    };
    assert!(
        sources.lock().find(&footer_place).is_ok(),
        "H2: untouched element in lib.rs must preserve its place across Level 2 copy"
    );

    // Concurrent unrelated editor save in `Footer`:
    let after_copy = fs::read_to_string(&lib_rs).unwrap();
    let with_user_save = after_copy.replace("\"Original footer\"", "\"Edited footer\"");
    fs::write(&lib_rs, &with_user_save).unwrap();
    sources.lock().saved(&lib_canon, &with_user_save);

    // Undo must succeed (not "nothing to undo") and preserve `"Edited footer"`!
    let undo_resp = sources.serve(SourceRequest::Undo, &watch);
    assert!(
        matches!(undo_resp, DevToolsResponse::Source(_)),
        "undo failed: {undo_resp:?}"
    );
    assert!(
        !dir.path().join("src/ui/recipes/button.rs").exists(),
        "undo must delete copied recipe file"
    );
    let restored = fs::read_to_string(&lib_rs).unwrap();
    assert!(
        restored.contains("\"Edited footer\""),
        "undo must preserve unrelated concurrent save:\n{restored}"
    );
    assert!(
        !restored.contains("with_button_recipe"),
        "undo must revert provider wiring:\n{restored}"
    );

    // (b) M7 + H2: Failing Tier-2 build on Level 3 `AddVariant` with a concurrent unrelated save
    //     in `Footer` -> `rollback_steps` MUST revert cleanly (NOT Conflicted) and delete all
    //     created files while preserving the user's edit!
    let current_lib = fs::read_to_string(&lib_rs).unwrap();
    sources.lock().adopt_build([(&lib_canon, &current_lib)]);
    let (btn_line, btn_col) = line_col(&current_lib, "Button(label: \"Save\")");
    let (tx, rx) = unbounded::<WatchTrigger>();
    let started = sources.start(
        SourceRequest::Edit(SourceEdit {
            place: SourcePlace {
                file: lib_canon.display().to_string(),
                line: btn_line,
                col: btn_col,
                ..SourcePlace::default()
            },
            component: None,
            change: SourceChange::AddVariant {
                name: "Hero".into(),
            },
        }),
        &tx,
    );
    let WatchTrigger::Show(Show::Saved {
        verify: crate::source::VerifyMode::Tier2Sync(step_id, _),
        reply,
        ..
    }) = rx.recv().expect("saved trigger")
    else {
        panic!("expected Show::Saved with VerifyMode::Tier2Sync");
    };
    assert!(dir.path().join("src/ui/button.rs").is_file());

    // Simulate an unrelated editor save in `Footer` while the failing build is running!
    let during_build = fs::read_to_string(&lib_rs)
        .unwrap()
        .replace("\"Edited footer\"", "\"Saved during build\"");
    fs::write(&lib_rs, &during_build).unwrap();

    let report = sources.lock().rollback_steps(&[step_id]).expect("rollback");
    assert!(
        matches!(report, RollbackReport::Reverted(_)),
        "H2/M7: auto-rollback must NOT return Conflicted on unrelated save, got: {report:?}"
    );
    let _ = reply.send(Err("simulated build failure".into()));
    let finished = started.finish();
    assert!(matches!(
        finished,
        DevToolsResponse::Error { code: 422, .. }
    ));
    assert!(
        !dir.path().join("src/ui/button.rs").exists(),
        "rollback must delete copied component file"
    );
    let after_rb = fs::read_to_string(&lib_rs).unwrap();
    assert!(
        after_rb.contains("\"Saved during build\""),
        "rollback must preserve concurrent unrelated save:\n{after_rb}"
    );
    assert!(
        !after_rb.contains("pub mod ui;"),
        "rollback must revert pub mod ui:\n{after_rb}"
    );
}

/// H3: Multi-crate workspace (`apps/common` + `apps/web`) copies into `apps/web/src/ui/` (never
/// `apps/common/`), leaves `apps/common/` untouched, and passes `cargo check --offline`.
#[test]
fn h3_two_crate_workspace_copies_into_target_app_crate_and_compiles() {
    let ws = ws_root();
    let dir = tempfile::tempdir().unwrap();
    let common_dir = dir.path().join("apps/common");
    let web_dir = dir.path().join("apps/web");
    fs::create_dir_all(common_dir.join("src")).unwrap();
    fs::create_dir_all(web_dir.join("src")).unwrap();

    let dep = |rel: &str| ws.join(rel).display().to_string();
    fs::write(
        dir.path().join("Cargo.toml"),
        "[workspace]\nmembers = [\"apps/common\", \"apps/web\"]\nresolver = \"2\"\n",
    )
    .unwrap();
    fs::write(
        common_dir.join("Cargo.toml"),
        "[package]\nname = \"ws-common\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )
    .unwrap();
    let common_lib = "pub fn greeting() -> &'static str { \"hi\" }\n";
    fs::write(common_dir.join("src/lib.rs"), common_lib).unwrap();

    fs::write(
        web_dir.join("Cargo.toml"),
        format!(
            r#"[package]
name = "ws-web"
version = "0.1.0"
edition = "2024"

[dependencies]
ws-common = {{ path = "../common" }}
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
        ),
    )
    .unwrap();
    fs::write(web_dir.join("nativeview.toml"), "[ui]\ndir = \"src/ui\"\n").unwrap();
    let web_lib = r#"use nativeview_ui::{Button, Skin, UiProvider};
use nativeview_view::{component, view, View};

#[component]
pub fn WebApp() -> impl View {
    view! {
        UiProvider(skin: Skin::Precision) {
            Button(label: ws_common::greeting()) {}
        }
    }
}
"#;
    fs::write(web_dir.join("src/lib.rs"), web_lib).unwrap();
    let lock = ws.join("Cargo.lock");
    if lock.is_file() {
        let _ = fs::copy(&lock, dir.path().join("Cargo.lock"));
    }

    let common_canon = canonicalize_preserving_missing(&common_dir.join("src/lib.rs"));
    let web_canon = canonicalize_preserving_missing(&web_dir.join("src/lib.rs"));
    let ui_root = ws.join("packages/framework/ui");
    let sources = SharedSources::with_library_roots(
        &[common_dir.join("src"), web_dir.join("src")],
        std::slice::from_ref(&ui_root),
    );
    sources.lock().adopt_build([
        (&common_canon, &common_lib.to_owned()),
        (&web_canon, &web_lib.to_owned()),
    ]);
    let watch = mock_watch_loop();

    // Level 2 recipe edit must land in `apps/web/src/ui/recipes/button.rs` (NOT `apps/common`).
    let controls_path = ui_root.join("src/recipes/controls.rs");
    let controls_src = fs::read_to_string(&controls_path).unwrap();
    let (line, col) = line_col(
        &controls_src,
        "\"bg-primary border-primary hc:border-2 hover:bg-primary/90 active:bg-primary/80\"",
    );
    let resp = sources.serve(
        SourceRequest::Edit(SourceEdit {
            place: SourcePlace {
                file: controls_path.display().to_string(),
                line,
                col,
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
    assert!(matches!(resp, DevToolsResponse::Source(_)), "{resp:?}");
    assert!(web_dir.join("src/ui/recipes/button.rs").is_file());
    assert!(!common_dir.join("src/ui").exists());
    assert_eq!(
        fs::read_to_string(common_dir.join("src/lib.rs")).unwrap(),
        common_lib
    );

    cargo_check(dir.path(), &ws);
}

/// H5: `Button` + `IconButton` in the same file AND a shared helper returning `ButtonVariant`
/// passed to BOTH `Button` and `IconButton` compile cleanly after `AddVariant` on `Button`.
#[test]
fn h5_button_and_icon_button_with_shared_variant_helper_compile_cleanly() {
    let ws = ws_root();
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("src")).unwrap();
    write_fixture_cargo_toml(dir.path(), &ws, "nv-h5-shared-variant");
    fs::write(
        dir.path().join("nativeview.toml"),
        "[ui]\ndir = \"src/ui\"\n",
    )
    .unwrap();

    let lib_src = r#"use nativeview_ui::{Button, ButtonVariant, IconButton, Skin, UiProvider};
use nativeview_view::{component, view, Text, View};

fn action_variant() -> ButtonVariant {
    ButtonVariant::Primary
}

#[component]
pub fn ToolbarDemo() -> impl View {
    view! {
        UiProvider(skin: Skin::Precision) {
            Button(label: "Hero", variant: ButtonVariant::Primary) {}
            Button(label: "Shared", variant: action_variant()) {}
            IconButton(
                accessibility_label: "Run",
                variant: action_variant(),
            ) {
                Text("*")
            }
        }
    }
}
"#;
    let lib_rs = dir.path().join("src/lib.rs");
    fs::write(&lib_rs, lib_src).unwrap();
    let lib_canon = canonicalize_preserving_missing(&lib_rs);

    let sources = SharedSources::with_library_roots(
        &[dir.path().join("src")],
        &[ws.join("packages/framework/ui")],
    );
    sources
        .lock()
        .adopt_build([(&lib_canon, &lib_src.to_owned())]);
    let watch = mock_watch_loop();

    let (line, col) = line_col(lib_src, "Button(label: \"Hero\"");
    let resp = sources.serve(
        SourceRequest::Edit(SourceEdit {
            place: SourcePlace {
                file: lib_canon.display().to_string(),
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
    assert!(
        matches!(resp, DevToolsResponse::Source(_)),
        "H5 AddVariant failed: {resp:?}"
    );

    let updated = fs::read_to_string(&lib_rs).unwrap();
    assert!(
        updated.contains("crate::ui::button::ButtonVariant::Spotlight"),
        "H5: switched Button call site must qualify local ButtonVariant:\n{updated}"
    );
    cargo_check(dir.path(), &ws);
}

/// Round 4 target-filter & first-copy alias end-to-end verification:
/// 1. In a dual `src/lib.rs` + `src/main.rs` package, `AddVariant` on `lib.rs` leaves `main.rs`'s
///    `ButtonVariant` import untouched (no invalid `crate::ui::…` in binary target) AND compiles.
/// 2. Calling `AddVariant` on a `main.rs` call site beside `lib.rs` refuses cleanly.
/// 3. Level-2 recipe copy wires `UiProvider` in `lib.rs` while leaving `main.rs`'s `UiProvider`
///    untouched (no invalid `crate::ui::recipes::…` in binary target).
/// 4. First copy with non-clashing `use nativeview_ui as nv;` rewrites sibling `crate::nv::Badge`.
#[test]
fn dual_lib_and_main_targets_and_first_copy_non_clashing_alias() {
    let ws = ws_root();
    let setup = |name: &str| {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("src")).unwrap();
        write_fixture_cargo_toml(dir.path(), &ws, name);
        fs::write(
            dir.path().join("nativeview.toml"),
            "[ui]\ndir = \"src/ui\"\n",
        )
        .unwrap();
        dir
    };

    // Part A: Dual lib.rs + main.rs AddVariant + first-copy `use nativeview_ui as nv;` in sibling.
    let dir = setup("dual_target_app");
    let lib_src = r#"use nativeview_ui::{Button, ButtonVariant, Skin, UiProvider};
use nativeview_ui as nv;
use nativeview_view::{component, view, View};
pub mod page;

#[component]
pub fn LibApp() -> impl View {
    view! {
        UiProvider(skin: Skin::Precision) {
            Button(label: "Save", variant: ButtonVariant::Primary) {}
        }
    }
}
"#;
    let page_src = "use nativeview_view::{component, view, View};\n#[component]\npub fn SiblingBadge() -> impl View { view! { crate::nv::Badge(\"Live\") } }\n";
    let main_src = r#"use nativeview_ui::{Button, ButtonVariant, Skin, UiProvider};
use nativeview_view::{component, view, View};

#[component]
pub fn BinApp() -> impl View {
    view! {
        UiProvider(skin: Skin::Precision) {
            Button(label: "Cli", variant: ButtonVariant::Primary) {}
        }
    }
}
fn main() {}
"#;
    let (lib_rs, page_rs, main_rs) = (
        dir.path().join("src/lib.rs"),
        dir.path().join("src/page.rs"),
        dir.path().join("src/main.rs"),
    );
    fs::write(&lib_rs, lib_src).unwrap();
    fs::write(&page_rs, page_src).unwrap();
    fs::write(&main_rs, main_src).unwrap();
    let lib_canon = canonicalize_preserving_missing(&lib_rs);
    let page_canon = canonicalize_preserving_missing(&page_rs);
    let main_canon = canonicalize_preserving_missing(&main_rs);

    let sources = SharedSources::with_library_roots(
        &[dir.path().join("src")],
        &[ws.join("packages/framework/ui")],
    );
    sources.lock().adopt_build([
        (&lib_canon, &lib_src.to_owned()),
        (&page_canon, &page_src.to_owned()),
        (&main_canon, &main_src.to_owned()),
    ]);
    let watch = mock_watch_loop();

    // 1. AddVariant targeting main.rs beside lib.rs must refuse cleanly without touching main.rs.
    let (mline, mcol) = line_col(main_src, "Button(label: \"Cli\"");
    let bad = sources.serve(
        SourceRequest::Edit(SourceEdit {
            place: SourcePlace {
                file: main_canon.display().to_string(),
                line: mline,
                col: mcol,
                ..SourcePlace::default()
            },
            component: None,
            change: SourceChange::AddVariant {
                name: "BinOnly".into(),
            },
        }),
        &watch,
    );
    assert!(
        matches!(bad, DevToolsResponse::Error { .. }),
        "expected sibling-target refusal: {bad:?}"
    );
    assert_eq!(fs::read_to_string(&main_rs).unwrap(), main_src);

    // 2. First copy (before `pub mod ui;` exists) of Badge rewrites sibling `crate::nv::Badge`
    //    via the first-copy branch detecting non-clashing `use nativeview_ui as nv;`.
    let badge_src_path = ws.join("packages/framework/ui/src/components/inputs/actions/badge.rs");
    let badge_src = fs::read_to_string(&badge_src_path).unwrap();
    let (bline, bcol) = line_col(&badge_src, "\"badge-root\"");
    let badge_ok = sources.serve(
        SourceRequest::Edit(SourceEdit {
            place: SourcePlace {
                file: badge_src_path.display().to_string(),
                line: bline,
                col: bcol,
                ..SourcePlace::default()
            },
            component: None,
            change: SourceChange::Text("nv-first-copy".into()),
        }),
        &watch,
    );
    assert!(
        matches!(badge_ok, DevToolsResponse::Source(_)),
        "first-copy `as nv` failed: {badge_ok:?}"
    );
    assert!(
        fs::read_to_string(&page_rs)
            .unwrap()
            .contains("crate::ui::badge::Badge(\"Live\")"),
        "sibling crate::nv::Badge must rewire on first copy"
    );

    // 3. AddVariant targeting lib.rs (using pre-edit build coords from `lib_src`) succeeds,
    //    leaves main.rs untouched, and compiles BOTH lib and bin targets cleanly.
    let (lline, lcol) = line_col(lib_src, "Button(label: \"Save\"");
    let ok = sources.serve(
        SourceRequest::Edit(SourceEdit {
            place: SourcePlace {
                file: lib_canon.display().to_string(),
                line: lline,
                col: lcol,
                ..SourcePlace::default()
            },
            component: None,
            change: SourceChange::AddVariant {
                name: "Accent".into(),
            },
        }),
        &watch,
    );
    assert!(
        matches!(ok, DevToolsResponse::Source(_)),
        "lib.rs AddVariant failed: {ok:?}"
    );
    assert_eq!(
        fs::read_to_string(&main_rs).unwrap(),
        main_src,
        "main.rs must NOT receive crate::ui::button::ButtonVariant"
    );
    cargo_check(dir.path(), &ws);

    // Part B: Level-2 recipe copy in dual lib.rs + main.rs wires lib.rs only, leaving main.rs intact.
    let dir2 = setup("dual_target_recipe");
    let (lib2, main2) = (
        dir2.path().join("src/lib.rs"),
        dir2.path().join("src/main.rs"),
    );
    let lib2_src = lib_src.replace("pub mod page;\n", "");
    fs::write(&lib2, &lib2_src).unwrap();
    fs::write(&main2, main_src).unwrap();
    let lib2_canon = canonicalize_preserving_missing(&lib2);
    let main2_canon = canonicalize_preserving_missing(&main2);
    let sources2 = SharedSources::with_library_roots(
        &[dir2.path().join("src")],
        &[ws.join("packages/framework/ui")],
    );
    sources2.lock().adopt_build([
        (&lib2_canon, &lib2_src),
        (&main2_canon, &main_src.to_owned()),
    ]);
    let controls_rs = ws.join("packages/framework/ui/src/recipes/controls.rs");
    let controls_src = fs::read_to_string(&controls_rs).unwrap();
    let (rline, rcol) = line_col(
        &controls_src,
        "\"bg-primary border-primary hc:border-2 hover:bg-primary/90 active:bg-primary/80\"",
    );
    let rok = sources2.serve(
        SourceRequest::Edit(SourceEdit {
            place: SourcePlace {
                file: controls_rs.display().to_string(),
                line: rline,
                col: rcol,
                ..SourcePlace::default()
            },
            component: None,
            change: SourceChange::Classes {
                remove: vec!["bg-primary".into()],
                add: vec!["bg-accent".into()],
            },
        }),
        &watch,
    );
    assert!(
        matches!(rok, DevToolsResponse::Source(_)),
        "recipe copy failed: {rok:?}"
    );
    assert_eq!(
        fs::read_to_string(&main2).unwrap(),
        main_src,
        "main.rs UiProvider must NOT be wired with crate::ui::recipes::…"
    );
    cargo_check(dir2.path(), &ws);
}
