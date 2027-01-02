//! Route edits to the crate that uses the component or owns its provider.

use std::fs;
use std::path::{Path, PathBuf};

use nativeview_test_support::toml_string;
use nativeview_cargo::canonicalize_preserving_missing;
use nativeview_engine::devtools::{
    DevToolsResponse, SourceChange, SourceEdit, SourcePlace, SourceRequest,
};

use super::{direct_ui_dependencies, line_col_of, mock_watch_loop, run_cargo_check, variant_root, workspace_root};
use crate::source::SharedSources;

fn two_crate_workspace(ws: &Path) -> (tempfile::TempDir, PathBuf, PathBuf) {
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
    (dir, common_dir, web_dir)
}

/// H3: Multi-crate workspace (`apps/common` + `apps/web`) copies into `apps/web/src/ui/` (never
/// `apps/common/`), leaves `apps/common/` untouched, and passes `cargo check --offline`.
#[test]
fn h3_two_crate_workspace_copies_into_target_app_crate_and_compiles() {
    let ws = workspace_root();
    let (dir, common_dir, web_dir) = two_crate_workspace(&ws);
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
{}"#,
            direct_ui_dependencies(&ws),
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
    let (line, col) = variant_root(&controls_src, "ButtonRecipe", "Primary");
    let resp = sources.serve(
        SourceRequest::edit(SourceEdit {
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

    run_cargo_check(dir.path(), &ws);
}

/// #2 (H3): Production `app_root = Some(apps/web)` (thin shell) where `UiProvider` and `Badge`
/// live in `apps/common` -> BOTH Level 2 and Level 3 land in `apps/common/src/ui/` and compile!
#[test]
fn r2_2_production_app_root_thin_shell_copies_into_owning_common_crate() {
    let ws = workspace_root();
    let ui_root = ws.join("packages/framework/ui");
    let (dir, common_dir, web_dir) = two_crate_workspace(&ws);
    fs::write(
        common_dir.join("Cargo.toml"),
        format!(
            "[package]\nname = \"r2-common\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\n{}",
            direct_ui_dependencies(&ws),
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
            "[package]\nname = \"r2-web\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nr2-common = {{ path = \"../common\" }}\nnativeview-view = {{ path = {} }}\n",
            toml_string(ws.join("packages/core/view")),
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
    let (l, c) = variant_root(&controls_src, "ButtonRecipe", "Primary");
    let r_l2 = sources.serve(
        SourceRequest::edit(SourceEdit {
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
        SourceRequest::edit(SourceEdit {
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

/// H3 (#2): Thin shell (`apps/web`) with `use nativeview::prelude::*;` (the default `nv new app`
/// import) that does NOT reference `Badge` must NOT be chosen over `apps/common` which uses
/// `Badge(...)`.
#[test]
fn h3_thin_shell_with_prelude_glob_routes_copy_to_common_crate_and_compiles() {
    let ws = workspace_root();
    let ui_root = ws.join("packages/framework/ui");
    let (dir, common_dir, web_dir) = two_crate_workspace(&ws);
    let nv = toml_string(ws.join("packages/nativeview"));
    fs::write(
        common_dir.join("Cargo.toml"),
        format!(
            "[package]\nname = \"h3-common\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nnativeview = {{ path = {nv}, default-features = false, features = [\"core\", \"ui\"] }}\n"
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
            "[package]\nname = \"h3-web\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nh3-common = {{ path = \"../common\" }}\nnativeview = {{ path = {nv}, default-features = false, features = [\"core\", \"ui\"] }}\n"
        ),
    )
    .unwrap();
    fs::write(web_dir.join("nativeview.toml"), "[ui]\ndir = \"src/ui\"\n").unwrap();

    let common_src = r#"use nativeview::prelude::*;

#[component]
pub fn SharedApp() -> impl View {
    view! {
        UiProvider {
            Badge("Live")
        }
    }
}
"#;
    // Thin shell imports `nativeview::prelude::*` (default from `nv new app`), never uses `Badge`!
    let web_src = r#"use nativeview::prelude::*;

#[component]
pub fn WebShell() -> impl View {
    view! { h3_common::SharedApp() }
}
"#;
    let common_lib = common_dir.join("src/lib.rs");
    let web_lib = web_dir.join("src/lib.rs");
    fs::write(&common_lib, common_src).unwrap();
    fs::write(&web_lib, web_src).unwrap();

    let common_canon = canonicalize_preserving_missing(&common_lib);
    let web_canon = canonicalize_preserving_missing(&web_lib);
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

    let badge_lib = ui_root.join("src/components/inputs/actions/badge.rs");
    let badge_src = fs::read_to_string(&badge_lib).unwrap();
    let (bl, bc) = line_col_of(&badge_src, "\"badge-root\"");
    let resp = sources.serve(
        SourceRequest::edit(SourceEdit {
            place: SourcePlace {
                file: badge_lib.display().to_string(),
                line: bl,
                col: bc,
                ..SourcePlace::default()
            },
            component: None,
            change: SourceChange::Text("h3-common-badge".into()),
        }),
        &watch,
    );
    assert!(
        matches!(resp, DevToolsResponse::Source(_)),
        "H3 failed: {resp:?}"
    );
    assert!(common_dir.join("src/ui/badge.rs").is_file());
    assert!(!web_dir.join("src/ui/badge.rs").exists());
    run_cargo_check(dir.path(), &ws);
}
