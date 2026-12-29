//! Round 3 adversarial review regression tests for H3 (thin-shell `apps/web` with
//! `use nativeview::prelude::*;`), H4 (per-scope import rewriting), H5 & M1 (`use nativeview_ui
//! as ui;` & `use nativeview::ui;` crate-root clash resolution, compile-checked), M2 (no `E0252`
//! duplicate import when `prelude::*` + `use crate::prelude::Badge;`), and L1 (nested `self` in
//! `use nativeview_ui::{parts::{self, X}, Badge}`).

use std::fs;
use std::path::Path;

use nativeview_cargo::canonicalize_preserving_missing;
use nativeview_engine::devtools::{
    DevToolsResponse, SourceChange, SourceEdit, SourcePlace, SourceRequest,
};

use super::import_rewrite::rewrite_app_file_for_copied_symbols;
use super::tests::{
    line_col_of, mock_watch_loop, run_cargo_check, workspace_root, write_fixture_cargo_toml,
};
use crate::source::SharedSources;

/// H4, M1, M2, L1 unit proofs for per-scope import rewriting.
#[test]
fn h4_m1_m2_l1_per_scope_import_rewriting_nested_self_and_duplicate_import_guard() {
    // H4 Repro 1: root has `prelude::*` + `Badge("x")`; `#[cfg(test)] mod tests` has explicit
    // `use nativeview::ui::Badge;`. BOTH root AND `mod tests` must be rewritten!
    let repro1 = r#"use nativeview::prelude::*;

pub fn app() {
    let _ = Badge("x");
}

#[cfg(test)]
mod tests {
    use nativeview::ui::Badge;
    fn t() { let _ = Badge("t"); }
}
"#;
    let (out1, _) = rewrite_app_file_for_copied_symbols(repro1, &["Badge"], "crate::ui::badge");
    assert_eq!(
        out1.matches("use crate::ui::badge::Badge;").count(),
        2,
        "H4 repro 1: BOTH file root and mod tests must get local Badge import:\n{out1}"
    );

    // H4 Repro 2: two sibling inline modules each with `use nativeview::prelude::*;` + `Badge`.
    let repro2 = r#"mod a {
    use nativeview::prelude::*;
    pub fn f() { let _ = Badge("a"); }
}
mod b {
    use nativeview::prelude::*;
    pub fn g() { let _ = Badge("b"); }
}
"#;
    let (out2, _) = rewrite_app_file_for_copied_symbols(repro2, &["Badge"], "crate::ui::badge");
    assert_eq!(
        out2.matches("use crate::ui::badge::Badge;").count(),
        2,
        "H4 repro 2: BOTH sibling modules must get local Badge import:\n{out2}"
    );

    // M1: plain `use nativeview::ui;` (no `as`) binds qualifier `ui` -> `ui::Badge` rewrites!
    let m1_src = "use nativeview::ui;\npub fn f() { let _ = ui::Badge(\"m1\"); }\n";
    let (m1_out, _) = rewrite_app_file_for_copied_symbols(m1_src, &["Badge"], "crate::ui::badge");
    assert!(
        m1_out.contains("crate::ui::badge::Badge(\"m1\")"),
        "M1: `use nativeview::ui;` must rewrite `ui::Badge`:\n{m1_out}"
    );

    // M2: `use nativeview::prelude::*;` + `use crate::prelude::Badge;` must NOT insert a
    // duplicate `use crate::ui::badge::Badge;` (`E0252`).
    let m2_src = "use nativeview::prelude::*;\nuse crate::prelude::Badge;\npub fn app() { let _ = Badge(\"ok\"); }\n";
    let (m2_out, m2_patch) =
        rewrite_app_file_for_copied_symbols(m2_src, &["Badge"], "crate::ui::badge");
    assert!(
        m2_patch.is_empty() && m2_out == m2_src,
        "M2: explicit `use crate::prelude::Badge;` must prevent duplicate E0252:\n{m2_out}"
    );

    // L1: nested `self` (`use nativeview_ui::{parts::{self, FieldText}, Badge};`) must NEVER emit
    // invalid `parts::self` (E0429).
    let l1_src = "use nativeview_ui::{parts::{self, FieldText}, Badge};\n";
    let (l1_out, _) = rewrite_app_file_for_copied_symbols(l1_src, &["Badge"], "crate::ui::badge");
    assert!(
        !l1_out.contains("::self"),
        "L1: must never emit invalid `::self` path (E0429):\n{l1_out}"
    );
    assert!(
        l1_out.contains("use nativeview_ui::{parts, parts::FieldText};")
            && l1_out.contains("use crate::ui::badge::Badge;"),
        "L1: unexpected rewrite:\n{l1_out}"
    );
}

/// H3 (#2): Thin shell (`apps/web`) with `use nativeview::prelude::*;` (the default `nv new app`
/// import) that does NOT reference `Badge` must NOT be chosen over `apps/common` which uses
/// `Badge(...)`.
#[test]
fn h3_thin_shell_with_prelude_glob_routes_copy_to_common_crate_and_compiles() {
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

    let nv = ws.join("packages/nativeview").display().to_string();
    fs::write(
        common_dir.join("Cargo.toml"),
        format!(
            "[package]\nname = \"h3-common\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nnativeview = {{ path = \"{nv}\", default-features = false, features = [\"core\", \"ui\"] }}\n"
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
            "[package]\nname = \"h3-web\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nh3-common = {{ path = \"../common\" }}\nnativeview = {{ path = \"{nv}\", default-features = false, features = [\"core\", \"ui\"] }}\n"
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
        SourceRequest::Edit(SourceEdit {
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

/// H5 + M1 + L1 (compile-checked):
/// 1. Crate root `lib.rs` with `use nativeview_ui as ui;` + nested `{parts::{self, ...}}` copies
///    `Badge` cleanly without `E0255` (`pub mod ui;` clash) or `E0429`, compiles, and undoes!
/// 2. Umbrella crate root `lib.rs` with plain `use nativeview::ui;` copies `Badge` cleanly
///    without `E0255` and compiles!
#[test]
fn h5_m1_crate_root_ui_alias_and_umbrella_use_ui_compile_cleanly_without_e0255() {
    let ws = workspace_root();
    let ui_root = ws.join("packages/framework/ui");

    // Case 1: `use nativeview_ui as ui;` + nested `self` in crate root `src/lib.rs`.
    let dir1 = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir1.path().join("src")).unwrap();
    write_fixture_cargo_toml(dir1.path(), &ws, "nv-h5-alias-ui");
    fs::write(
        dir1.path().join("nativeview.toml"),
        "[ui]\ndir = \"src/ui\"\n",
    )
    .unwrap();

    let lib1_src = r#"use nativeview_ui as ui;
#[allow(unused_imports)]
use nativeview_ui::{parts::{self, FieldText}, Badge};
use nativeview_view::{component, view, View};

#[component]
pub fn App() -> impl View {
    view! {
        ui::UiProvider {
            ui::Badge("ViaAlias")
            Badge("Direct")
            ui::Button(label: "Save") {}
        }
    }
}
"#;
    let lib1_rs = dir1.path().join("src/lib.rs");
    fs::write(&lib1_rs, lib1_src).unwrap();
    let lib1_canon = canonicalize_preserving_missing(&lib1_rs);
    let sources1 =
        SharedSources::with_library_roots(&[dir1.path().join("src")], std::slice::from_ref(&ui_root));
    sources1
        .lock()
        .adopt_build([(&lib1_canon, &lib1_src.to_owned())]);
    let watch = mock_watch_loop();

    let badge_lib = ui_root.join("src/components/inputs/actions/badge.rs");
    let badge_src = fs::read_to_string(&badge_lib).unwrap();
    let (bl, bc) = line_col_of(&badge_src, "\"badge-root\"");
    let r1 = sources1.serve(
        SourceRequest::Edit(SourceEdit {
            place: SourcePlace {
                file: badge_lib.display().to_string(),
                line: bl,
                col: bc,
                ..SourcePlace::default()
            },
            component: None,
            change: SourceChange::Text("h5-badge".into()),
        }),
        &watch,
    );
    assert!(
        matches!(r1, DevToolsResponse::Source(_)),
        "H5 case 1 failed: {r1:?}"
    );
    let after1 = fs::read_to_string(&lib1_rs).unwrap();
    assert!(after1.contains("pub mod ui;"), "{after1}");
    assert!(
        after1.contains("use nativeview_ui as __nv_ui_lib;"),
        "{after1}"
    );
    assert!(
        after1.contains("crate::ui::badge::Badge(\"ViaAlias\")"),
        "{after1}"
    );
    assert!(!after1.contains("::self"), "{after1}");
    run_cargo_check(dir1.path(), &ws);

    // Single undo restores `lib.rs` byte-exact!
    assert!(matches!(
        sources1.serve(SourceRequest::Undo, &watch),
        DevToolsResponse::Source(_)
    ));
    assert_eq!(fs::read_to_string(&lib1_rs).unwrap(), lib1_src);

    // Case 2: Umbrella crate root `lib.rs` with plain `use nativeview::ui;`.
    let dir2 = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir2.path().join("src")).unwrap();
    let nv = ws.join("packages/nativeview").display().to_string();
    fs::write(
        dir2.path().join("Cargo.toml"),
        format!(
            "[workspace]\n[package]\nname = \"nv-h5-m1-umbrella-ui\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nnativeview = {{ path = \"{nv}\", default-features = false, features = [\"core\", \"ui\"] }}\n"
        ),
    )
    .unwrap();
    let lock = ws.join("Cargo.lock");
    if lock.is_file() {
        let _ = fs::copy(&lock, dir2.path().join("Cargo.lock"));
    }
    fs::write(
        dir2.path().join("nativeview.toml"),
        "[ui]\ndir = \"src/ui\"\n",
    )
    .unwrap();

    let lib2_src = r#"use nativeview::prelude::{component, view, View};
use nativeview::ui;

#[component]
pub fn App() -> impl View {
    view! {
        ui::UiProvider {
            ui::Badge("UmbrellaUi")
            ui::Button(label: "Go") {}
        }
    }
}
"#;
    let lib2_rs = dir2.path().join("src/lib.rs");
    fs::write(&lib2_rs, lib2_src).unwrap();
    let lib2_canon = canonicalize_preserving_missing(&lib2_rs);
    let sources2 = SharedSources::with_library_roots(&[dir2.path().join("src")], &[ui_root]);
    sources2
        .lock()
        .adopt_build([(&lib2_canon, &lib2_src.to_owned())]);

    let r2 = sources2.serve(
        SourceRequest::Edit(SourceEdit {
            place: SourcePlace {
                file: badge_lib.display().to_string(),
                line: bl,
                col: bc,
                ..SourcePlace::default()
            },
            component: None,
            change: SourceChange::Text("h5-m1-badge".into()),
        }),
        &watch,
    );
    assert!(
        matches!(r2, DevToolsResponse::Source(_)),
        "H5/M1 case 2 failed: {r2:?}"
    );
    let after2 = fs::read_to_string(&lib2_rs).unwrap();
    assert!(
        after2.contains("use nativeview::ui as __nv_ui_lib;"),
        "{after2}"
    );
    assert!(
        after2.contains("crate::ui::badge::Badge(\"UmbrellaUi\")"),
        "{after2}"
    );
    run_cargo_check(dir2.path(), &ws);
}

fn write_umbrella_crate(dir: &std::path::Path, ws: &std::path::Path, pkg: &str) {
    fs::create_dir_all(dir.join("src")).unwrap();
    let nv = ws.join("packages/nativeview").display().to_string();
    fs::write(
        dir.join("Cargo.toml"),
        format!(
            "[workspace]\n[package]\nname = \"{pkg}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nnativeview = {{ path = \"{nv}\", default-features = false, features = [\"core\", \"ui\"] }}\n"
        ),
    )
    .unwrap();
    let lock = ws.join("Cargo.lock");
    if lock.is_file() {
        let _ = fs::copy(&lock, dir.join("Cargo.lock"));
    }
    fs::write(dir.join("nativeview.toml"), "[ui]\ndir = \"src/ui\"\n").unwrap();
}

/// B2.1, B2.2, B2.3 (compile-checked):
/// - B2.1: `use nativeview::ui::{self, Button};` & nested `use nativeview::{ui::{self, Button}};`
/// - B2.2: inner `mod settings { use nativeview::ui; pub fn page() { ui::Button(...) } }` keeps its
///   own local `ui::` untouched while crate-root `ui` is renamed to `__nv_ui_lib`
/// - B2.3: inline child `super::ui::Button` and sibling file `src/pages.rs` (`crate::ui::Button`,
///   `super::ui::Button`, `crate::ui::Badge`) all rewrite cleanly, compile, and undo byte-exact!
#[test]
fn b2_self_form_scoped_inner_ui_and_crate_super_ui_compile_cleanly() {
    let ws = workspace_root();
    let ui_root = ws.join("packages/framework/ui");
    let watch = mock_watch_loop();
    let badge_lib = ui_root.join("src/components/inputs/actions/badge.rs");
    let badge_src = fs::read_to_string(&badge_lib).unwrap();
    let (bl, bc) = line_col_of(&badge_src, "\"badge-root\"");

    // B2.1: `use nativeview::ui::{self, Button};` in crate root + nested `{ui::{self, Badge}}` unit proof.
    let nested_self =
        "use nativeview::{ui::{self, Button}};\npub fn f() { let _ = ui::Badge(\"n\"); }\n";
    let (nested_out, _) =
        rewrite_app_file_for_copied_symbols(nested_self, &["Badge"], "crate::ui::badge");
    assert!(
        nested_out.contains("crate::ui::badge::Badge(\"n\")"),
        "B2.1: nested `use nativeview::{{ui::{{self, Button}}}};` must bind `ui`: {nested_out}"
    );

    let dir1 = tempfile::tempdir().unwrap();
    write_umbrella_crate(dir1.path(), &ws, "nv-b2-1-self-form");
    let lib1_src = r#"use nativeview::prelude::{component, view, View};
use nativeview::ui::{self, Button};

#[component]
pub fn App() -> impl View {
    view! {
        ui::UiProvider {
            ui::Badge("SelfForm")
            Button(label: "Save") {}
        }
    }
}
"#;
    let lib1_rs = dir1.path().join("src/lib.rs");
    fs::write(&lib1_rs, lib1_src).unwrap();
    let lib1_canon = canonicalize_preserving_missing(&lib1_rs);
    let sources1 =
        SharedSources::with_library_roots(&[dir1.path().join("src")], std::slice::from_ref(&ui_root));
    sources1
        .lock()
        .adopt_build([(&lib1_canon, &lib1_src.to_owned())]);
    let r1 = sources1.serve(
        SourceRequest::Edit(SourceEdit {
            place: SourcePlace {
                file: badge_lib.display().to_string(),
                line: bl,
                col: bc,
                ..SourcePlace::default()
            },
            component: None,
            change: SourceChange::Text("b2-1-badge".into()),
        }),
        &watch,
    );
    assert!(
        matches!(r1, DevToolsResponse::Source(_)),
        "B2.1 failed: {r1:?}"
    );
    let after1 = fs::read_to_string(&lib1_rs).unwrap();
    assert!(
        after1.contains("use nativeview::ui::{self as __nv_ui_lib, Button};"),
        "{after1}"
    );
    assert!(
        after1.contains("crate::ui::badge::Badge(\"SelfForm\")"),
        "{after1}"
    );
    run_cargo_check(dir1.path(), &ws);

    // B2.2 + B2.3 combined compile-checked fixture:
    // - crate root has `use nativeview::ui;`
    // - inline `mod settings` declares its own `use nativeview::ui;` -> must NOT be renamed!
    // - inline `mod child` uses `super::ui::Button` -> MUST rename to `super::__nv_ui_lib::Button`!
    // - sibling `src/pages.rs` uses `crate::ui::Button`, `super::ui::Button`, `crate::ui::Badge`!
    let dir2 = tempfile::tempdir().unwrap();
    write_umbrella_crate(dir2.path(), &ws, "nv-b2-2-and-b2-3");
    let lib2_src = r#"use nativeview::prelude::{component, view, View};
use nativeview::ui;
pub mod pages;

mod settings {
    use nativeview::prelude::{component, view, View};
    use nativeview::ui;
    #[component]
    pub fn Page() -> impl View {
        view! { ui::Button(label: "LocalSettings") {} }
    }
}

mod child {
    use nativeview::prelude::{component, view, View};
    #[component]
    pub fn ChildBtn() -> impl View {
        view! { super::ui::Button(label: "SuperChild") {} }
    }
}

#[component]
pub fn App() -> impl View {
    view! {
        ui::UiProvider {
            ui::Badge("Root")
            settings::Page()
            child::ChildBtn()
            pages::PagesView()
        }
    }
}
"#;
    let pages_src = r#"use nativeview::prelude::{component, view, Stack, View};

#[component]
pub fn PagesView() -> impl View {
    view! {
        Stack {
            crate::ui::Badge("FromPages")
            crate::ui::Button(label: "CrateBtn") {}
            super::ui::Button(label: "SuperBtn") {}
        }
    }
}
"#;
    let lib2_rs = dir2.path().join("src/lib.rs");
    let pages_rs = dir2.path().join("src/pages.rs");
    fs::write(&lib2_rs, lib2_src).unwrap();
    fs::write(&pages_rs, pages_src).unwrap();
    let lib2_canon = canonicalize_preserving_missing(&lib2_rs);
    let pages_canon = canonicalize_preserving_missing(&pages_rs);
    let sources2 = SharedSources::with_library_roots(&[dir2.path().join("src")], &[ui_root]);
    sources2.lock().adopt_build([
        (&lib2_canon, &lib2_src.to_owned()),
        (&pages_canon, &pages_src.to_owned()),
    ]);

    let r2 = sources2.serve(
        SourceRequest::Edit(SourceEdit {
            place: SourcePlace {
                file: badge_lib.display().to_string(),
                line: bl,
                col: bc,
                ..SourcePlace::default()
            },
            component: None,
            change: SourceChange::Text("b2-23-badge".into()),
        }),
        &watch,
    );
    assert!(
        matches!(r2, DevToolsResponse::Source(_)),
        "B2.2/B2.3 failed: {r2:?}"
    );
    let after_lib2 = fs::read_to_string(&lib2_rs).unwrap();
    let after_pages = fs::read_to_string(&pages_rs).unwrap();
    assert!(
        after_lib2.contains("view! { ui::Button(label: \"LocalSettings\") {} }"),
        "B2.2: inner mod settings' own `ui::Button` must NOT be renamed:\n{after_lib2}"
    );
    assert!(
        after_lib2.contains("super::__nv_ui_lib::Button(label: \"SuperChild\")"),
        "B2.3: inline child `super::ui::Button` must rename to `super::__nv_ui_lib`:\n{after_lib2}"
    );
    assert!(
        after_pages.contains("crate::ui::badge::Badge(\"FromPages\")")
            && after_pages.contains("crate::__nv_ui_lib::Button(label: \"CrateBtn\")")
            && after_pages.contains("super::__nv_ui_lib::Button(label: \"SuperBtn\")"),
        "B2.3: sibling pages.rs must rewrite crate::ui and super::ui cleanly:\n{after_pages}"
    );
    run_cargo_check(dir2.path(), &ws);

    // Single undo restores BOTH `lib.rs` and `pages.rs` byte-exact!
    assert!(matches!(
        sources2.serve(SourceRequest::Undo, &watch),
        DevToolsResponse::Source(_)
    ));
    assert_eq!(fs::read_to_string(&lib2_rs).unwrap(), lib2_src);
    assert_eq!(fs::read_to_string(&pages_rs).unwrap(), pages_src);
}

/// Non-blocking scope fixes:
/// 1. Brace blocks inside closures, `if`/`match`/`loop`, and `trait` default methods rewrite local `use`.
/// 2. Root `prelude::*` whose `Badge` is used in an inline child `mod` via `use super::*;` is recognized.
/// 3. Locally defined items (`struct Badge`, `fn Badge`) block glob-shadow insertion (preventing `E0255`).
#[test]
fn scope_blocks_super_glob_and_local_definition_shadowing_guard() {
    let blocks_src = r#"pub fn demo(flag: bool) {
    let _c = || {
        use nativeview::ui::Badge;
        let _ = Badge("closure");
    };
    if flag {
        use nativeview::ui::Badge;
        let _ = Badge("if");
    }
    match flag {
        true => {
            use nativeview::ui::Badge;
            let _ = Badge("match");
        }
        false => {}
    }
}

pub trait HasDefault {
    fn render(&self) {
        use nativeview::ui::Badge;
        let _ = Badge("trait");
    }
}
"#;
    let (blocks_out, _) =
        rewrite_app_file_for_copied_symbols(blocks_src, &["Badge"], "crate::ui::badge");
    assert_eq!(
        blocks_out.matches("use crate::ui::badge::Badge;").count(),
        4,
        "closure, if, match, and trait default method must all rewrite:\n{blocks_out}"
    );

    // Root `prelude::*` used ONLY inside child `mod` via `use super::*;`.
    let super_glob_src = r#"use nativeview::prelude::*;

mod child {
    use super::*;
    pub fn view_badge() { let _ = Badge("via_super"); }
}
"#;
    let (super_out, _) =
        rewrite_app_file_for_copied_symbols(super_glob_src, &["Badge"], "crate::ui::badge");
    assert!(
        super_out.contains("use nativeview::prelude::*;\nuse crate::ui::badge::Badge;"),
        "root prelude::* used via child `use super::*;` must be shadowed:\n{super_out}"
    );

    // Local definition shadowing guard (must NEVER insert `use crate::ui::badge::Badge;` -> E0255).
    let local_struct = "use nativeview::prelude::*;\nstruct Badge;\nfn make() -> Badge { Badge }\n";
    let (ls_out, ls_patch) =
        rewrite_app_file_for_copied_symbols(local_struct, &["Badge"], "crate::ui::badge");
    assert!(
        ls_patch.is_empty() && ls_out == local_struct,
        "local `struct Badge` must block glob-shadow E0255:\n{ls_out}"
    );

    let local_fn = "use nativeview::prelude::*;\n#[allow(non_snake_case)]\nfn Badge() {}\nfn go() { Badge(); }\n";
    let (lf_out, lf_patch) =
        rewrite_app_file_for_copied_symbols(local_fn, &["Badge"], "crate::ui::badge");
    assert!(
        lf_patch.is_empty() && lf_out == local_fn,
        "local `fn Badge` must block glob-shadow E0255:\n{lf_out}"
    );
}

/// Round 4 Findings #1 & #3:
/// 1. Single-colon named arguments (`variant: ui::ButtonVariant::Primary`, `icon: ui::Badge("x")`)
///    and type ascriptions (`v: ui::ButtonVariant`) are rewritten/renamed (only `::`, `.`, `$` block).
/// 2. Inline child `use super::*;` inherits parent UI aliases (`ui::Badge`).
/// 3. Displaced crate-root `__nv_ui_lib` alias persists across a second copy (`Button` after `Badge`).
#[test]
fn single_colon_paths_super_glob_aliases_and_second_copy_displaced_alias() {
    use super::import_rewrite::rewrite_app_file_for_copied_symbols_with_root_alias;
    use super::root_alias::{
        detect_existing_root_ui_alias, is_same_crate_target_file, resolve_root_mod_alias_clash,
    };

    // 1. Named arg, type ascription, `..` struct update, and `0..` range are rewritten/renamed
    //    (while single `.` field access stays untouched).
    let src = "use nativeview::ui;\nfn row(v: ui::ButtonVariant, x: X) { let _s = S { a: 1, ..ui::S::default() }; let _r = 0..ui::LIMIT; let _f = x.ui; let _ = view! { ui::Button(variant: ui::ButtonVariant::Primary, icon: ui::Badge(\"x\")) {} }; }\nmod inner { use super::*; pub fn c() { let _ = ui::Badge(\"y\"); } }\n";
    let res = resolve_root_mod_alias_clash(src, "ui", Path::new("src/lib.rs")).expect("clash ok");
    let renamed_src = crate::add::rewrite::apply_edits(src, res.entry_edits);
    assert!(
        renamed_src.contains("v: __nv_ui_lib::ButtonVariant")
            && renamed_src.contains("..__nv_ui_lib::S::default()")
            && renamed_src.contains("0..__nv_ui_lib::LIMIT")
            && renamed_src.contains("let _f = x.ui;")
            && renamed_src.contains("variant: __nv_ui_lib::ButtonVariant::Primary")
            && renamed_src.contains("icon: __nv_ui_lib::Badge(\"x\")"),
        "single-colon and `..` paths must rename without touching `x.ui`:\n{renamed_src}"
    );
    let (rewritten, _) = rewrite_app_file_for_copied_symbols_with_root_alias(
        &renamed_src,
        &["Badge"],
        "crate::ui::badge",
        res.renamed_to.as_deref(),
    );
    assert!(
        rewritten.contains("icon: crate::ui::badge::Badge(\"x\")")
            && rewritten.contains("crate::ui::badge::Badge(\"y\")"),
        "single-colon `icon: __nv_ui_lib::Badge` and child `use super::*;` alias must rewire:\n{rewritten}"
    );

    // 2. Subsequent copy detects `__nv_ui_lib`, and first copy detects non-clashing `as nv`.
    let lib_after_first = format!("pub mod ui;\n{rewritten}");
    let detected = detect_existing_root_ui_alias(&lib_after_first, "ui");
    assert_eq!(detected.as_deref(), Some("__nv_ui_lib"));
    assert_eq!(
        detect_existing_root_ui_alias("use nativeview_ui as nv;\n", "ui").as_deref(),
        Some("nv")
    );
    let sibling = "pub fn page() { let _ = view! { crate::__nv_ui_lib::Button(label: \"Ok\") {} super::__nv_ui_lib::Button(label: \"Go\") {} }; }\n";
    let (sib_out, _) = rewrite_app_file_for_copied_symbols_with_root_alias(
        sibling,
        &["Button"],
        "crate::ui::button",
        detected.as_deref(),
    );
    assert!(
        sib_out.contains("crate::ui::button::Button(label: \"Ok\")")
            && sib_out.contains("crate::ui::button::Button(label: \"Go\")"),
        "second copy must rewrite crate::__nv_ui_lib and super::__nv_ui_lib:\n{sib_out}"
    );

    // 3. Target filter skips sibling bin/test/example targets when `lib.rs` is the target root.
    let src_root = Path::new("/app/src");
    let lib_rs = Path::new("/app/src/lib.rs");
    assert!(is_same_crate_target_file(
        src_root,
        lib_rs,
        Path::new("/app/src/pages.rs")
    ));
    assert!(!is_same_crate_target_file(
        src_root,
        lib_rs,
        Path::new("/app/src/main.rs")
    ));
    assert!(!is_same_crate_target_file(
        src_root,
        lib_rs,
        Path::new("/app/src/bin/tool.rs")
    ));
    assert!(!is_same_crate_target_file(
        src_root,
        lib_rs,
        Path::new("/app/tests/integ.rs")
    ));
}
