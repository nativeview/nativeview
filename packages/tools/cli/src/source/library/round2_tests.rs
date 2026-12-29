//! Compile-checked Round 2 adversarial review regression tests (#1, #2, #3, #5, #9, #10, #11, #12).

use std::fs;
use std::path::Path;

use nativeview_cargo::canonicalize_preserving_missing;
use nativeview_engine::devtools::{
    DevToolsResponse, SourceChange, SourceEdit, SourcePlace, SourceRequest,
};

use super::component_copy::find_matching_code_offset;
use super::import_rewrite::rewrite_app_file_for_copied_symbols;
use super::tests::{
    line_col_of, mock_watch_loop, run_cargo_check, workspace_root, write_fixture_cargo_toml,
};
use crate::source::SharedSources;

fn write_nv_new_app_umbrella_cargo_toml(dir: &Path, ws: &Path, pkg_name: &str) {
    let nv = ws.join("packages/nativeview").display().to_string();
    let toml = format!(
        "[workspace]\n\n[package]\nname = \"{pkg_name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nnativeview = {{ path = \"{nv}\", default-features = false, features = [\"core\", \"ui\"] }}\n"
    );
    fs::write(dir.join("Cargo.toml"), toml).unwrap();
    let lock = ws.join("Cargo.lock");
    if lock.is_file() {
        let _ = fs::copy(&lock, dir.join("Cargo.lock"));
    }
}

/// #1 (CRITICAL): Real `nv new app` scaffold (`nativeview = { default-features = false,
/// features = ["core", "ui"] }` ONLY — zero direct sub-crate deps!) compiles cleanly with
/// `cargo check --offline` after BOTH Level 2 (`ButtonRecipe` `for`-copy) AND Level 3 (`Badge` +
/// `Button` copy + `AddVariant`).
#[test]
fn r2_1_nv_new_app_umbrella_scaffold_compiles_level2_and_level3() {
    let ws = workspace_root();
    let ui_root = ws.join("packages/framework/ui");
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("src")).unwrap();
    write_nv_new_app_umbrella_cargo_toml(dir.path(), &ws, "nv-umbrella-scaffold");
    fs::write(
        dir.path().join("nativeview.toml"),
        "[ui]\ndir = \"src/ui\"\n",
    )
    .unwrap();

    let lib_src = r#"use nativeview::prelude::*;

#[component]
pub fn App() -> impl View {
    view! {
        UiProvider(skin: Skin::Precision) {
            Badge("Live")
            Button(variant: ButtonVariant::Primary, label: "Save") {}
        }
    }
}
"#;
    let lib_rs = dir.path().join("src/lib.rs");
    fs::write(&lib_rs, lib_src).unwrap();
    let lib_canon = canonicalize_preserving_missing(&lib_rs);

    let sources = SharedSources::with_library_roots_and_app(
        &[dir.path().join("src")],
        std::slice::from_ref(&ui_root),
        Some(dir.path().to_path_buf()),
    );
    sources
        .lock()
        .adopt_build([(&lib_canon, &lib_src.to_owned())]);
    let watch = mock_watch_loop();

    // 1. Level 2: edit `CardRecipe` (using ButtonRecipe later for Level 3 Button test!)
    //    Actually test `ButtonRecipe` Level 2 -> compile -> undo -> Level 3 `Badge` + `Button`!
    let controls_path = ui_root.join("src/recipes/controls.rs");
    let controls_src = fs::read_to_string(&controls_path).unwrap();
    let (l, c) = line_col_of(
        &controls_src,
        "\"bg-primary border-primary hc:border-2 hover:bg-primary/90 active:bg-primary/80\"",
    );
    let l2_resp = sources.serve(
        SourceRequest::Edit(SourceEdit {
            place: SourcePlace {
                file: controls_path.display().to_string(),
                line: l,
                col: c,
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
        matches!(l2_resp, DevToolsResponse::Source(_)),
        "L2 umbrella failed: {l2_resp:?}"
    );
    let copied_recipe = fs::read_to_string(dir.path().join("src/ui/recipes/button.rs")).unwrap();
    assert!(
        copied_recipe.contains("use nativeview::style::recipe;"),
        "{copied_recipe}"
    );
    assert!(
        !copied_recipe.contains("nativeview_style::"),
        "{copied_recipe}"
    );
    assert!(
        !copied_recipe.contains("nativeview_ui::"),
        "{copied_recipe}"
    );
    run_cargo_check(dir.path(), &ws);

    // Undo Level 2 so Button isn't blocked by existing `with_button_recipe`, then test Level 3!
    let undo_resp = sources.serve(SourceRequest::Undo, &watch);
    assert!(matches!(undo_resp, DevToolsResponse::Source(_)));

    // 2. Level 3 `AddVariant` on `Badge` + `Button` in the pure umbrella scaffold!
    let (badge_l, badge_c) = line_col_of(lib_src, "Badge(\"Live\")");
    let badge_resp = sources.serve(
        SourceRequest::Edit(SourceEdit {
            place: SourcePlace {
                file: "src/lib.rs".into(),
                line: badge_l,
                col: badge_c,
                ..SourcePlace::default()
            },
            component: None,
            change: SourceChange::AddVariant {
                name: "Featured".into(),
            },
        }),
        &watch,
    );
    assert!(
        matches!(badge_resp, DevToolsResponse::Source(_)),
        "L3 Badge umbrella failed: {badge_resp:?}"
    );

    let (btn_l, btn_c) = line_col_of(lib_src, "Button(variant:");
    let btn_resp = sources.serve(
        SourceRequest::Edit(SourceEdit {
            place: SourcePlace {
                file: "src/lib.rs".into(),
                line: btn_l,
                col: btn_c,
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
        matches!(btn_resp, DevToolsResponse::Source(_)),
        "L3 Button umbrella failed: {btn_resp:?}"
    );

    let copied_btn = fs::read_to_string(dir.path().join("src/ui/button.rs")).unwrap();
    assert!(
        copied_btn.contains("impl nativeview::view::PropConvertFrom<"),
        "{copied_btn}"
    );
    let code_lines: String = copied_btn
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!code_lines.contains("nativeview_view::"), "{code_lines}");
    assert!(!code_lines.contains("nativeview_style::"), "{code_lines}");
    run_cargo_check(dir.path(), &ws);
}

/// #2 (H3): Production `app_root = Some(apps/web)` (thin shell) where `UiProvider` and `Badge`
/// live in `apps/common` -> BOTH Level 2 and Level 3 land in `apps/common/src/ui/` and compile!
#[test]
fn r2_2_production_app_root_thin_shell_copies_into_owning_common_crate() {
    let ws = workspace_root();
    let ui_root = ws.join("packages/framework/ui");
    let dir = tempfile::tempdir().unwrap();
    let common_dir = dir.path().join("apps/common");
    let web_dir = dir.path().join("apps/web");
    fs::create_dir_all(common_dir.join("src")).unwrap();
    fs::create_dir_all(web_dir.join("src")).unwrap();

    fs::write(
        dir.path().join("Cargo.toml"),
        "[workspace]\nmembers = [\"apps/common\", \"apps/web\"]\nresolver = \"2\"\n",
    )
    .unwrap();
    let lock = ws.join("Cargo.lock");
    if lock.is_file() {
        let _ = fs::copy(&lock, dir.path().join("Cargo.lock"));
    }

    let dep = |rel: &str| ws.join(rel).display().to_string();
    fs::write(
        common_dir.join("Cargo.toml"),
        format!(
            "[package]\nname = \"r2-common\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nnativeview-abi = {{ path = \"{}\" }}\nnativeview-interop = {{ path = \"{}\" }}\nnativeview-primitives = {{ path = \"{}\" }}\nnativeview-reactive = {{ path = \"{}\" }}\nnativeview-style = {{ path = \"{}\" }}\nnativeview-tables = {{ path = \"{}\" }}\nnativeview-ui = {{ path = \"{}\" }}\nnativeview-view = {{ path = \"{}\" }}\n",
            dep("packages/core/abi"),
            dep("packages/core/interop"),
            dep("packages/framework/primitives"),
            dep("packages/core/reactive"),
            dep("packages/core/style"),
            dep("packages/core/tables"),
            dep("packages/framework/ui"),
            dep("packages/core/view"),
        ),
    )
    .unwrap();
    fs::write(
        common_dir.join("nativeview.toml"),
        "[ui]\ndir = \"src/ui\"\n",
    )
    .unwrap();
    fs::write(
        web_dir.join("Cargo.toml"),
        format!(
            "[package]\nname = \"r2-web\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nr2-common = {{ path = \"../common\" }}\nnativeview-view = {{ path = \"{}\" }}\n",
            dep("packages/core/view"),
        ),
    )
    .unwrap();
    fs::write(web_dir.join("nativeview.toml"), "[ui]\ndir = \"src/ui\"\n").unwrap();

    let common_src = r#"use nativeview_ui::{Badge, Button, UiProvider};
use nativeview_view::{component, view, View};

#[component]
pub fn SharedApp() -> impl View {
    view! {
        UiProvider {
            Badge("Live")
            Button(label: "Save") {}
        }
    }
}
"#;
    let web_src = r#"use nativeview_view::{component, view, View};

#[component]
pub fn WebShell() -> impl View {
    view! { r2_common::SharedApp() }
}
"#;
    let common_lib = common_dir.join("src/lib.rs");
    let web_lib = web_dir.join("src/lib.rs");
    fs::write(&common_lib, common_src).unwrap();
    fs::write(&web_lib, web_src).unwrap();

    let common_canon = canonicalize_preserving_missing(&common_lib);
    let web_canon = canonicalize_preserving_missing(&web_lib);

    // Production `nv dev` sets `app_root = Some(apps/web)`!
    let sources = SharedSources::with_library_roots_and_app(
        &[common_dir.join("src"), web_dir.join("src")],
        std::slice::from_ref(&ui_root),
        Some(web_dir.clone()),
    );
    sources.lock().adopt_build([
        (&common_canon, &common_src.to_owned()),
        (&web_canon, &web_src.to_owned()),
    ]);
    let watch = mock_watch_loop();

    // 1. Level 2 recipe copy (library place only, no call site) must land in `apps/common`!
    let controls_path = ui_root.join("src/recipes/controls.rs");
    let controls_src = fs::read_to_string(&controls_path).unwrap();
    let (l, c) = line_col_of(
        &controls_src,
        "\"bg-primary border-primary hc:border-2 hover:bg-primary/90 active:bg-primary/80\"",
    );
    let r_l2 = sources.serve(
        SourceRequest::Edit(SourceEdit {
            place: SourcePlace {
                file: controls_path.display().to_string(),
                line: l,
                col: c,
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
        matches!(r_l2, DevToolsResponse::Source(_)),
        "L2 common failed: {r_l2:?}"
    );
    assert!(common_dir.join("src/ui/recipes/button.rs").is_file());
    assert!(!web_dir.join("src/ui/recipes/button.rs").exists());

    // 2. Level 3 library body edit on `Badge` (no call site) must ALSO land in `apps/common`!
    let badge_lib = ui_root.join("src/components/inputs/actions/badge.rs");
    let badge_lib_src = fs::read_to_string(&badge_lib).unwrap();
    let (bl, bc) = line_col_of(&badge_lib_src, "\"badge-root\"");
    let r_l3 = sources.serve(
        SourceRequest::Edit(SourceEdit {
            place: SourcePlace {
                file: badge_lib.display().to_string(),
                line: bl,
                col: bc,
                ..SourcePlace::default()
            },
            component: None,
            change: SourceChange::Text("common-badge-root".into()),
        }),
        &watch,
    );
    assert!(
        matches!(r_l3, DevToolsResponse::Source(_)),
        "L3 common failed: {r_l3:?}"
    );
    assert!(common_dir.join("src/ui/badge.rs").is_file());
    assert!(!web_dir.join("src/ui/badge.rs").exists());

    run_cargo_check(dir.path(), &ws);
}

/// #5 (H5): All 3 reactive `ButtonVariant` forms (`move || if ...`, `move || helper(...)`,
/// `LocalSignal<ButtonVariant>`) compile cleanly alongside `IconButton` after `AddVariant`.
#[test]
fn r2_5_reactive_button_variant_closures_and_local_signal_compile_alongside_icon_button() {
    let ws = workspace_root();
    let ui_root = ws.join("packages/framework/ui");
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("src")).unwrap();
    write_fixture_cargo_toml(dir.path(), &ws, "nv-r2-reactive-variant");
    fs::write(
        dir.path().join("nativeview.toml"),
        "[ui]\ndir = \"src/ui\"\n",
    )
    .unwrap();

    let lib_src = r#"use nativeview_reactive::{LocalSignal, Signal};
use nativeview_ui::{Button, ButtonVariant, IconButton};
use nativeview_view::{component, view, View};

fn pick_variant(active: bool) -> ButtonVariant {
    if active { ButtonVariant::Primary } else { ButtonVariant::Ghost }
}

#[component]
pub fn Toolbar(on: Signal<bool>, sig_var: LocalSignal<ButtonVariant>) -> impl View {
    view! {
        Button(variant: ButtonVariant::Primary, label: "Hero") {}
        Button(variant: move || if on.get() { ButtonVariant::Primary } else { ButtonVariant::Ghost }, label: "Inline") {}
        Button(variant: move || pick_variant(on.get()), label: "Helper") {}
        Button(variant: sig_var, label: "Signal") {}
        IconButton(variant: move || pick_variant(on.get()), accessibility_label: "Icon") {}
    }
}
"#;
    let lib_rs = dir.path().join("src/lib.rs");
    fs::write(&lib_rs, lib_src).unwrap();
    let lib_canon = canonicalize_preserving_missing(&lib_rs);

    let sources = SharedSources::with_library_roots(&[dir.path().join("src")], &[ui_root]);
    sources
        .lock()
        .adopt_build([(&lib_canon, &lib_src.to_owned())]);
    let watch = mock_watch_loop();

    let (l, c) = line_col_of(lib_src, "Button(variant: ButtonVariant::Primary");
    let resp = sources.serve(
        SourceRequest::Edit(SourceEdit {
            place: SourcePlace {
                file: "src/lib.rs".into(),
                line: l,
                col: c,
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
        "R2 #5 failed: {resp:?}"
    );
    let after = fs::read_to_string(&lib_rs).unwrap();
    assert!(
        after.contains("crate::ui::button::ButtonVariant::Spotlight"),
        "{after}"
    );
    run_cargo_check(dir.path(), &ws);
}

/// #9 (H6): Arbitrary `skin` expressions — struct field `st.skin` (`LocalSignal<Skin>`) AND
/// non-`Copy` `move || names[0]` capture — compile cleanly across two sequential Level-2 copies!
#[test]
fn r2_9_arbitrary_skin_struct_field_and_non_copy_closure_compile_cleanly() {
    let ws = workspace_root();
    let ui_root = ws.join("packages/framework/ui");
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("src")).unwrap();
    write_fixture_cargo_toml(dir.path(), &ws, "nv-r2-arbitrary-skins");
    fs::write(
        dir.path().join("nativeview.toml"),
        "[ui]\ndir = \"src/ui\"\n",
    )
    .unwrap();

    let lib_src = r#"use nativeview_reactive::LocalSignal;
use nativeview_ui::{Badge, Button, Skin, UiProvider};
use nativeview_view::{component, view, View};

pub struct ThemeState {
    pub skin: LocalSignal<Skin>,
}

#[component]
pub fn StructFieldSkin(st: ThemeState) -> impl View {
    view! {
        UiProvider(skin: st.skin) {
            Button(label: "Save") {}
            Badge("New")
        }
    }
}

#[component]
pub fn NonCopyClosureSkin() -> impl View {
    let names = vec![Skin::Editorial, Skin::Soft];
    view! {
        UiProvider(skin: move || names[0]) {
            Button(label: "Apply") {}
            Badge("Beta")
        }
    }
}
"#;
    let lib_rs = dir.path().join("src/lib.rs");
    fs::write(&lib_rs, lib_src).unwrap();
    let lib_canon = canonicalize_preserving_missing(&lib_rs);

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
        "R2 #9 copy 1 failed: {r1:?}"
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
        "R2 #9 copy 2 failed: {r2:?}"
    );
    run_cargo_check(dir.path(), &ws);
}

/// #3, #10, #11, #12:
/// - `pub use nativeview_ui::Badge` in `prelude.rs`, local `use` inside `fn` / `mod {}`,
///   `use nativeview_ui as ui;`, `#[allow(unused)]` + comment preservation, and
///   `use nativeview_ui::{self, Button};` (compile-checked, zero E0429!).
/// - Zero-switch refusal guard when no import/reference in the crate can be redirected.
/// - `find_matching_code_offset` refuses cleanly when the requested occurrence is missing.
/// - External modification to `nativeview.toml` before a Studio copy succeeds on first try.
#[test]
fn r2_3_10_11_12_import_rewrite_edge_cases_zero_switch_guard_and_manifest_sync() {
    // #10 unit checks: attrs/comments preserved, `{self, Button}` never emits `::self`,
    // `pub use`, inline `mod {}`, `fn`, and `use nativeview_ui as ui;` all rewrite cleanly.
    let sample = r#"// keep top comment
#[allow(unused_imports)]
use nativeview_ui::{self, Button};
#[cfg(all())]
pub use nativeview_ui::{Badge, Card};
use nativeview_ui as ui;

mod inner {
    use nativeview_ui::Badge;
    pub fn a() { let _ = Badge; }
}

fn local_fn() {
    use ui::Badge;
    let _ = (Badge, ui::Badge);
}
"#;
    let (rewritten_btn, _) =
        rewrite_app_file_for_copied_symbols(sample, &["Button"], "crate::ui::button");
    assert!(
        rewritten_btn.contains("// keep top comment"),
        "{rewritten_btn}"
    );
    assert!(
        rewritten_btn.contains("#[allow(unused_imports)]"),
        "{rewritten_btn}"
    );
    assert!(
        rewritten_btn.contains("use nativeview_ui;\n")
            && !rewritten_btn.contains("nativeview_ui::self"),
        "#10: must emit `use nativeview_ui;` and never `::self`:\n{rewritten_btn}"
    );
    assert!(
        rewritten_btn.contains("use crate::ui::button::Button;"),
        "{rewritten_btn}"
    );

    let (rewritten_badge, _) =
        rewrite_app_file_for_copied_symbols(&rewritten_btn, &["Badge"], "crate::ui::badge");
    assert!(
        rewritten_badge.contains("pub use crate::ui::badge::Badge;"),
        "{rewritten_badge}"
    );
    assert!(
        rewritten_badge.contains("pub use nativeview_ui::Card;"),
        "{rewritten_badge}"
    );
    assert_eq!(
        rewritten_badge.matches("#[cfg(all())]").count(),
        2,
        "#10: split #[cfg] must apply to both halves:\n{rewritten_badge}"
    );
    assert_eq!(
        rewritten_badge
            .matches("use crate::ui::badge::Badge;")
            .count(),
        3,
        "#3: pub use + mod inner + local fn must all rewrite:\n{rewritten_badge}"
    );
    assert!(
        rewritten_badge.contains("crate::ui::badge::Badge)"),
        "{rewritten_badge}"
    );

    // #11: Missing occurrence returns None instead of falling back to another match.
    let occ_src = "#[component]\npub fn Badge() { let _ = \"only-once\"; }\n";
    assert!(find_matching_code_offset(occ_src, Some("Badge"), "\"only-once\"", 0).is_some());
    assert!(
        find_matching_code_offset(occ_src, Some("Badge"), "\"only-once\"", 1).is_none(),
        "#11: missing occurrence must return None, never guess occurrence 0"
    );

    // Compile-checked fixture for #3 (`prelude.rs` `pub use`, `{self, Button}`), #12 (external
    // `nativeview.toml` edit synced cleanly), and zero-switch refusal guard!
    let ws = workspace_root();
    let ui_root = ws.join("packages/framework/ui");
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("src")).unwrap();
    write_fixture_cargo_toml(dir.path(), &ws, "nv-r2-imports");
    let manifest_path = dir.path().join("nativeview.toml");
    fs::write(&manifest_path, "[ui]\ndir = \"src/ui\"\n").unwrap();

    let prelude_src = "pub use nativeview_ui::Badge;\n";
    let lib_src = r#"pub mod prelude;
#[allow(unused_imports)]
use nativeview_ui::{self, Button};
use nativeview_ui::UiProvider;
use nativeview_view::{component, view, View};

#[component]
pub fn App() -> impl View {
    view! {
        UiProvider {
            crate::prelude::Badge("Hi")
            Button(label: "Go") {}
        }
    }
}
"#;
    let prelude_rs = dir.path().join("src/prelude.rs");
    let lib_rs = dir.path().join("src/lib.rs");
    fs::write(&prelude_rs, prelude_src).unwrap();
    fs::write(&lib_rs, lib_src).unwrap();

    let prelude_canon = canonicalize_preserving_missing(&prelude_rs);
    let lib_canon = canonicalize_preserving_missing(&lib_rs);
    let sources = SharedSources::with_library_roots(&[dir.path().join("src")], std::slice::from_ref(&ui_root));
    sources.lock().adopt_build([
        (&prelude_canon, &prelude_src.to_owned()),
        (&lib_canon, &lib_src.to_owned()),
    ]);
    let watch = mock_watch_loop();

    // #3 zero-switch refusal guard: copying `Separator` when nothing in the crate imports it!
    let sep_lib = ui_root.join("src/components/layout/separator.rs");
    let sep_src = fs::read_to_string(&sep_lib).unwrap();
    let (sl, sc) = line_col_of(&sep_src, "pub fn Separator(");
    let dead_resp = sources.serve(
        SourceRequest::Edit(SourceEdit {
            place: SourcePlace {
                file: sep_lib.display().to_string(),
                line: sl,
                col: sc + "pub fn ".len() as u32,
                ..SourcePlace::default()
            },
            component: None,
            change: SourceChange::AddVariant {
                name: "Hairline".into(),
            },
        }),
        &watch,
    );
    match dead_resp {
        DevToolsResponse::Error { message, .. } => {
            assert!(
                message.contains("would not be wired"),
                "unexpected guard error: {message}"
            );
        }
        other => panic!("#3: expected zero-switch refusal error, got: {other:?}"),
    }
    assert!(!dir.path().join("src/ui/separator.rs").exists());

    // #3 (`pub use` in `prelude.rs`): Level 3 body edit on `Badge` rewrites `src/prelude.rs`!
    let badge_lib = ui_root.join("src/components/inputs/actions/badge.rs");
    let badge_src = fs::read_to_string(&badge_lib).unwrap();
    let (bl, bc) = line_col_of(&badge_src, "\"badge-root\"");
    let r_badge = sources.serve(
        SourceRequest::Edit(SourceEdit {
            place: SourcePlace {
                file: badge_lib.display().to_string(),
                line: bl,
                col: bc,
                ..SourcePlace::default()
            },
            component: None,
            change: SourceChange::Text("prelude-badge".into()),
        }),
        &watch,
    );
    assert!(
        matches!(r_badge, DevToolsResponse::Source(_)),
        "R2 #3 Badge failed: {r_badge:?}"
    );
    assert!(
        fs::read_to_string(&prelude_rs)
            .unwrap()
            .contains("pub use crate::ui::badge::Badge;")
    );

    // #12: Simulate an external `nv add` edit directly to `nativeview.toml` on disk, then trigger
    // another Studio copy (`Button` Level 3 via `{self, Button}`!) -> MUST succeed on first try!
    let mut ext_toml = fs::read_to_string(&manifest_path).unwrap();
    ext_toml.push_str("\n# external nv add comment\n");
    fs::write(&manifest_path, &ext_toml).unwrap();

    let (btn_l, btn_c) = line_col_of(lib_src, "Button(label: \"Go\")");
    let r_btn = sources.serve(
        SourceRequest::Edit(SourceEdit {
            place: SourcePlace {
                file: "src/lib.rs".into(),
                line: btn_l,
                col: btn_c,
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
        matches!(r_btn, DevToolsResponse::Source(_)),
        "R2 #10/#12 Button failed: {r_btn:?}"
    );
    let lib_after = fs::read_to_string(&lib_rs).unwrap();
    assert!(
        lib_after.contains("use nativeview_ui;") && !lib_after.contains("nativeview_ui::self"),
        "{lib_after}"
    );
    assert!(
        fs::read_to_string(&manifest_path)
            .unwrap()
            .contains("# external nv add comment")
    );

    run_cargo_check(dir.path(), &ws);
}
