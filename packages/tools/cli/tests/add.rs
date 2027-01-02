//! End-to-end integration tests for `nv add` (copy-in component recipe generator).

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use nativeview_cli::add::recipes::{find_recipe, BUILTIN_RECIPES};
use nativeview_cli::add::registry::{expand_env_vars, load_registry_item};
use nativeview_cli::add::{run_add, run_add_in, update_mod_rs, AddArgs};
use nativeview_cli::manifest::NvManifest;
use nativeview_style_syntax::parse_classes;
use tempfile::TempDir;

fn make_args(
    components: Vec<String>,
    dir: Option<PathBuf>,
    list: bool,
    force: bool,
    dry_run: bool,
    diff: bool,
) -> AddArgs {
    AddArgs { components, list, dir, force, dry_run, diff, ..AddArgs::default() }
}

fn nv_bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_nv"))
}

#[test]
fn nv_add_list_shows_all_forty_five_builtin_items() {
    let args = make_args(Vec::new(), Some(PathBuf::from("src/ui")), true, false, false, false);
    let report = run_add(&args).expect("list succeeds");
    let listing = report.listing.expect("listing populated");

    for expected in [
        "button", "badge", "card", "input", "pin_input", "dialog", "alert_dialog", "popover",
        "sheet", "tabs", "switch", "checkbox", "select", "dropdown_menu", "tooltip", "hover_card",
        "slider", "radio_group", "accordion", "collapsible", "sidebar", "skeleton", "spinner",
        "empty_state", "toggle", "password_input", "hold_to_confirm", "breadcrumb", "skip_link",
        "linkified_text", "auth-card", "sidebar-shell", "settings-panel", "dashboard-shell",
        "data-table-view", "ai-chat-thread", "file-dropzone", "command-dialog", "pricing-card",
        "use-debounce", "use-media-query", "theme-shadcn-zinc", "theme-rose", "theme-emerald",
        "number-ticker", "animated-tabs-pill", "marquee", "bento-grid", "shimmer-button",
        "spotlight-card",
    ] {
        assert!(
            listing.contains(expected),
            "listing missing `{expected}`:\n{listing}"
        );
        assert!(find_recipe(expected).is_some(), "missing recipe `{expected}`");
    }
    assert!(BUILTIN_RECIPES.len() >= 44);

    let output = nv_bin().args(["add", "--list"]).output().expect("spawn nv");
    assert!(output.status.success(), "nv add --list exited non-zero");
    let stdout = String::from_utf8(output.stdout).expect("utf8 stdout");
    assert!(stdout.contains("button"));
    assert!(stdout.contains("auth-card"));
}

#[test]
fn nv_add_writes_components_updates_mod_rs_without_duplicates_and_protects_overwrites() {
    let tmp = TempDir::new().expect("tempdir");
    let ui_dir = tmp.path().join("src/ui");

    // 1. `--dry-run` creates nothing on disk.
    let dry_report = run_add(&make_args(
        vec!["button".into(), "card".into()],
        Some(ui_dir.clone()),
        false,
        false,
        true,
        false,
    ))
    .expect("dry-run succeeds");
    assert!(dry_report.dry_run);
    assert_eq!(dry_report.component_files.len(), 2);
    assert!(dry_report.mod_rs.is_some());
    assert!(!ui_dir.exists(), "--dry-run must not create directories");

    // 2. Real write creates `button.rs`, `card.rs`, and `mod.rs`.
    let report = run_add(&make_args(
        vec!["button".into(), "card".into(), "Button".into()],
        Some(ui_dir.clone()),
        false,
        false,
        false,
        false,
    ))
    .expect("nv add button card succeeds");
    assert_eq!(report.component_files.len(), 2);
    assert!(ui_dir.join("button.rs").exists());
    assert!(ui_dir.join("card.rs").exists());
    assert!(ui_dir.join("mod.rs").exists());

    // 3. Customize `button.rs` and `mod.rs` to verify overwrite protection and non-duplication.
    fs::write(ui_dir.join("button.rs"), "// user customization\n").expect("write custom");
    let mut custom_mod = fs::read_to_string(ui_dir.join("mod.rs")).expect("read mod.rs");
    custom_mod.push_str("// user helper\npub fn custom_helper() {}\n");
    fs::write(ui_dir.join("mod.rs"), &custom_mod).expect("write custom mod.rs");

    // `--diff` produces a structural Myers unified diff (`@@ ... @@`) without touching disk.
    let diff_report = run_add(&make_args(
        vec!["button".into()],
        Some(ui_dir.clone()),
        false,
        false,
        false,
        true,
    ))
    .expect("diff succeeds");
    let diff_text = diff_report.diff_output.expect("diff output");
    assert!(diff_text.contains("@@ "), "expected unified diff hunk header: {diff_text}");
    assert!(diff_text.contains("-// user customization"), "diff: {diff_text}");
    assert!(diff_text.contains("ButtonRecipe"), "diff: {diff_text}");

    // Refuses overwrite without `--force`.
    let err = run_add(&make_args(
        vec!["button".into()],
        Some(ui_dir.clone()),
        false,
        false,
        false,
        false,
    ))
    .expect_err("must refuse overwrite without --force");
    assert!(err.contains("refusing to overwrite"), "unexpected error: {err}");
    assert!(err.contains("--force"), "error should mention --force: {err}");
    assert_eq!(
        fs::read_to_string(ui_dir.join("button.rs")).expect("read custom"),
        "// user customization\n",
        "existing file must remain untouched"
    );

    // Adding a new component (`badge`) appends `pub mod badge;` without duplicating existing mods.
    run_add(&make_args(
        vec!["badge".into()],
        Some(ui_dir.clone()),
        false,
        false,
        false,
        false,
    ))
    .expect("nv add badge succeeds");
    let mod_after = fs::read_to_string(ui_dir.join("mod.rs")).expect("read mod.rs");
    assert_eq!(mod_after.matches("pub mod button;").count(), 1);
    assert_eq!(mod_after.matches("pub mod card;").count(), 1);
    assert_eq!(mod_after.matches("pub mod badge;").count(), 1);
    assert!(mod_after.contains("pub fn custom_helper() {}"));
    syn::parse_file(&mod_after).expect("updated mod.rs must be valid Rust");

    // `--force` overwrites cleanly without duplicating `pub mod button;`.
    run_add(&make_args(
        vec!["button".into()],
        Some(ui_dir.clone()),
        false,
        true,
        false,
        false,
    ))
    .expect("nv add --force succeeds");
    let overwritten = fs::read_to_string(ui_dir.join("button.rs")).expect("read button.rs");
    assert!(overwritten.contains("pub struct ButtonRecipe for nativeview_ui::recipes::ButtonRecipe"));

    // Inserting one comment line at the top must produce a compact unified diff hunk, not mark
    // the entire rest of the file as changed.
    let with_banner = format!("// local header comment\n{overwritten}");
    fs::write(ui_dir.join("button.rs"), &with_banner).expect("write shifted button.rs");
    let shifted_diff = run_add(&make_args(
        vec!["button".into()],
        Some(ui_dir.clone()),
        false,
        false,
        false,
        true,
    ))
    .expect("shifted diff succeeds")
    .diff_output
    .expect("shifted diff output");
    assert!(shifted_diff.contains("-// local header comment\n"));
    let changed_lines = shifted_diff
        .lines()
        .filter(|l| (l.starts_with('+') || l.starts_with('-')) && !l.starts_with("+++") && !l.starts_with("---"))
        .count();
    assert_eq!(
        changed_lines, 1,
        "inserting one line must diff as 1 deleted line, not cascade:\n{shifted_diff}"
    );
    let mod_final = fs::read_to_string(ui_dir.join("mod.rs")).expect("read mod.rs");
    assert_eq!(mod_final.matches("pub mod button;").count(), 1);
}

#[test]
fn nv_add_suggests_close_matches_for_unknown_components() {
    let tmp = TempDir::new().expect("tempdir");

    let err = run_add(&make_args(
        vec!["buton".into()],
        Some(tmp.path().to_path_buf()),
        false,
        false,
        false,
        false,
    ))
    .expect_err("unknown component must fail");
    assert!(
        err.contains("Did you mean 'button'?"),
        "expected edit-distance suggestion, got: {err}"
    );

    let err2 = run_add(&make_args(
        vec!["tab".into()],
        Some(tmp.path().to_path_buf()),
        false,
        false,
        false,
        false,
    ))
    .expect_err("unknown component must fail");
    assert!(
        err2.contains("Did you mean 'tabs'?"),
        "expected edit-distance suggestion for `tab`, got: {err2}"
    );

    let err_far = run_add(&make_args(
        vec!["zzzzzzzz".into()],
        Some(tmp.path().to_path_buf()),
        false,
        false,
        false,
        false,
    ))
    .expect_err("unknown component must fail");
    assert!(!err_far.contains("Did you mean"));

    let err_empty = run_add(&make_args(
        Vec::new(),
        Some(tmp.path().to_path_buf()),
        false,
        false,
        false,
        false,
    ))
    .expect_err("empty component list without --list must fail");
    assert!(err_empty.contains("--list"));
}

#[test]
fn update_mod_rs_handles_pub_crate_and_inline_comments_without_duplicating() {
    let existing = "//! UI\npub(crate) mod button; // existing\nmod card;\n";
    let updated = update_mod_rs(Some(existing), &["button", "card", "dialog"]);
    assert_eq!(updated.matches("button").count(), 1);
    assert_eq!(updated.matches("card").count(), 1);
    assert_eq!(updated.matches("pub mod dialog;").count(), 1);
    syn::parse_file(&updated).expect("updated mod.rs parses cleanly");
}

#[test]
fn nv_add_resolves_block_transitive_dependencies_and_local_registries_from_manifest() {
    let tmp = TempDir::new().expect("tempdir");
    let reg_dir = tmp.path().join("registries/acme");
    fs::create_dir_all(&reg_dir).expect("create local registry");
    fs::write(
        reg_dir.join("hero.json"),
        r#"{
  "schema_version": 1,
  "name": "hero",
  "kind": "block",
  "description": "Acme hero block",
  "registry_dependencies": ["button"],
  "crate_dependencies": ["nativeview-primitives"],
  "files": [
    { "path": "blocks/hero.rs", "content": "pub fn hero_marker() -> &'static str { \"acme\" }\n" }
  ]
}"#,
    )
    .expect("write hero.json");

    fs::write(
        tmp.path().join("nativeview.toml"),
        r#"[ui]
dir = "src/design"
preset = "shadcn"

[ui.registries]
"@acme" = "./registries/acme"
"#,
    )
    .expect("write nativeview.toml");

    // Verify manifest parses `[ui]` + `[ui.registries]` (both string and detailed table forms).
    let manifest = NvManifest::load_for_dir(tmp.path()).expect("parse nativeview.toml");
    let ui = manifest.ui.expect("ui section");
    assert_eq!(ui.dir, "src/design");
    assert_eq!(ui.preset, "shadcn");
    assert_eq!(
        ui.registries.get("@acme").map(|t| t.url.as_str()),
        Some("./registries/acme")
    );

    // Installing `auth-card` + `@acme/hero` resolves transitive deps (`card`, `input`, `button`)
    // into `[ui].dir` (`src/design`) and updates both `src/design/mod.rs` and `src/design/blocks/mod.rs`.
    let report = run_add_in(
        &make_args(
            vec!["auth-card".into(), "@acme/hero".into()],
            None,
            false,
            false,
            false,
            false,
        ),
        tmp.path(),
    )
    .expect("install block + @acme/hero");
    let design_dir = tmp.path().join("src/design");
    assert_eq!(report.dir, design_dir);
    assert!(design_dir.join("card.rs").exists());
    assert!(design_dir.join("input.rs").exists());
    assert!(design_dir.join("button.rs").exists());
    assert!(design_dir.join("blocks/auth_card.rs").exists());
    assert!(design_dir.join("blocks/hero.rs").exists());

    let root_mod = fs::read_to_string(design_dir.join("mod.rs")).expect("read root mod.rs");
    assert!(root_mod.contains("pub mod blocks;"));
    assert!(root_mod.contains("pub mod button;"));
    syn::parse_file(&root_mod).expect("valid root mod.rs");

    let blocks_mod =
        fs::read_to_string(design_dir.join("blocks/mod.rs")).expect("read blocks/mod.rs");
    assert!(blocks_mod.contains("pub mod auth_card;"));
    assert!(blocks_mod.contains("pub mod hero;"));
    syn::parse_file(&blocks_mod).expect("valid blocks/mod.rs");
}

#[test]
fn every_nv_add_recipe_parses_with_syn_and_has_valid_tailwind_classes() {
    let tmp = TempDir::new().expect("tempdir");
    let ui_dir = tmp.path().join("ui");
    let all_names: Vec<String> = BUILTIN_RECIPES.iter().map(|r| r.name.to_owned()).collect();

    let report = run_add(&make_args(
        all_names,
        Some(ui_dir.clone()),
        false,
        false,
        false,
        false,
    ))
    .expect("add all recipes succeeds");

    // Multi-file components (`slider/` = 3 files, `sheet/` = 5 files) produce > 56 files total.
    assert!(
        report.component_files.len() >= BUILTIN_RECIPES.len(),
        "expected >= {} files, got {}",
        BUILTIN_RECIPES.len(),
        report.component_files.len()
    );
    for path in &report.component_files {
        let src = fs::read_to_string(path).expect("read generated file");
        let parsed = syn::parse_file(&src);
        assert!(
            parsed.is_ok(),
            "{} failed syn::parse_file: {:?}",
            path.display(),
            parsed.err()
        );
        if let Ok(ast) = parsed {
            assert!(
                !ast.items.is_empty(),
                "{} parsed to empty item list",
                path.display()
            );
        }
        validate_utility_literals_in_template(&path.display().to_string(), &src);
    }

    let mod_src = fs::read_to_string(ui_dir.join("mod.rs")).expect("read mod.rs");
    syn::parse_file(&mod_src).expect("generated mod.rs parses with syn");
}

#[test]
fn manifest_parses_detailed_registry_headers_and_preset_codes() {
    let tmp = TempDir::new().expect("tempdir");
    fs::write(
        tmp.path().join("nativeview.toml"),
        r#"[ui]
dir = "src/ui"
preset = "nv1:shadcn:dark:compact:r8:padaptive"

[ui.registries."@private"]
url = "https://registry.example.com/{name}.json"

[ui.registries."@private".headers]
Authorization = "Bearer ${NV_TEST_REG_TOKEN}"
"#,
    )
    .expect("write nativeview.toml");

    let manifest = NvManifest::load_for_dir(tmp.path()).expect("parse detailed registry");
    let ui = manifest.ui.expect("ui section");
    assert_eq!(ui.preset, "nv1:shadcn:dark:compact:r8:padaptive");
    let target = ui.registries.get("@private").expect("@private registry");
    assert_eq!(target.url, "https://registry.example.com/{name}.json");
    assert_eq!(
        target.headers.get("Authorization").map(String::as_str),
        Some("Bearer ${NV_TEST_REG_TOKEN}")
    );

    // Env var expansion errors cleanly when unset.
    let err = expand_env_vars("Bearer ${NV_DEFINITELY_UNSET_TOKEN_12345}")
        .expect_err("unset env var must fail");
    assert!(err.contains("NV_DEFINITELY_UNSET_TOKEN_12345"));
    assert_eq!(expand_env_vars("static-value").expect("plain"), "static-value");
}

#[test]
fn nv_add_button_reports_only_the_umbrella_dependency() {
    let tmp = TempDir::new().unwrap();
    fs::write(tmp.path().join("Cargo.toml"), "[dependencies]\nnativeview = '0.2'\n").unwrap();
    let output = nv_bin().current_dir(tmp.path()).args(["add", "button"]).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(stdout.lines().last(), Some("Ensure these crates are in Cargo.toml: nativeview"));
}

#[test]
fn custom_primitives_rewrite_registry_imports_without_changing_comments_or_strings() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    fs::write(root.join("nativeview.toml"), "[ui]\nprimitives = 'crate::controls'\n").unwrap();
    let source = r#"use nativeview_primitives as prims;
mod bare { pub use nativeview_primitives; }
mod legacy { pub extern crate nativeview_primitives; }
use ::nativeview_primitives::c;
// use nativeview_primitives as prims;
const S: &str = "extern crate nativeview_primitives;";"#;
    let item = serde_json::json!({
        "name": "sample",
        "crate_dependencies": ["nativeview-primitives", "other-dep"],
        "files": [{"path": "sample.rs", "content": source}],
    });
    fs::write(root.join("sample.json"), item.to_string()).unwrap();
    let args = AddArgs { components: vec!["./sample.json".into()], ..AddArgs::default() };
    let report = run_add_in(&args, root).unwrap();
    assert_eq!(report.crate_dependencies, ["other-dep"]);
    let installed = fs::read_to_string(root.join("src/ui/sample.rs")).unwrap();
    syn::parse_file(&installed).unwrap();
    assert_eq!(
        installed,
        r#"use crate::controls as prims;
mod bare { pub use crate::controls as nativeview_primitives; }
mod legacy { pub use crate::controls as nativeview_primitives; }
use crate::controls::c;
// use nativeview_primitives as prims;
const S: &str = "extern crate nativeview_primitives;";"#
    );
}

#[test]
fn copied_button_uses_the_apps_primitives_on_install_and_update() {
    for (dependency, config, expected) in [
        ("nativeview-ui", "", "nativeview_ui::primitives"),
        ("nativeview", "", "nativeview::primitives"),
        ("nativeview-ui", "primitives = 'crate::controls'", "crate::controls"),
        ("nativeview", "primitives = 'crate::controls'", "crate::controls"),
        ("nativeview", "primitives = '::acme::headless'", "::acme::headless"),
    ] {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();
        let cargo = format!("[dependencies]\n{dependency} = '0.2'\n");
        fs::write(root.join("Cargo.toml"), &cargo).unwrap();
        fs::write(root.join("nativeview.toml"), format!("[ui]\n{config}\n")).unwrap();
        let mut args = AddArgs { components: vec!["button".into()], ..AddArgs::default() };
        let report = run_add_in(&args, root).unwrap();
        if expected == "::acme::headless" {
            assert_eq!(report.crate_dependencies, ["acme", "nativeview"]);
        } else if dependency == "nativeview" {
            assert_eq!(report.crate_dependencies, ["nativeview"]);
        } else {
            assert!(report.crate_dependencies.iter().any(|d| d == "nativeview-ui"));
            assert!(!report.crate_dependencies.iter().any(|d| d == "nativeview-primitives"));
        }
        let path = root.join("src/ui/button.rs");
        let installed = fs::read_to_string(&path).unwrap();
        assert!(installed.contains(&format!("use {expected}::")), "{installed}");

        args.update = true;
        let update = run_add_in(&args, root).unwrap();
        assert!(update.update_errors.is_empty() && update.conflicts.is_empty(), "{update:?}");
        assert_eq!(fs::read_to_string(path).unwrap(), installed);
        assert_eq!(fs::read_to_string(root.join("Cargo.toml")).unwrap(), cargo);
    }
}

#[test]
fn manifest_wires_custom_primitives_path_and_preset_into_generated_files() {
    let tmp = TempDir::new().expect("tempdir");
    fs::write(
        tmp.path().join("nativeview.toml"),
        r#"[ui]
dir = "src/ui"
preset = "nv1:shadcn:dark:compact:r8:a250_180_53:padaptive"
primitives = "acme_primitives::headless"
"#,
    )
    .expect("write nativeview.toml");

    let report = run_add_in(
        &make_args(
            vec!["hover_card".into(), "file-dropzone".into()],
            None,
            false,
            false,
            false,
            false,
        ),
        tmp.path(),
    )
    .expect("nv add with custom primitives + preset succeeds");

    assert_eq!(report.preset, "nv1:shadcn:dark:compact:r8:a250_180_53:padaptive");
    assert!(
        report.crate_dependencies.iter().any(|d| d == "acme-primitives"),
        "expected rewritten crate dep acme-primitives, got: {:?}",
        report.crate_dependencies
    );
    assert!(
        !report.crate_dependencies.iter().any(|d| d == "nativeview-primitives"),
        "default nativeview-primitives dep should be replaced: {:?}",
        report.crate_dependencies
    );

    let hover_src =
        fs::read_to_string(tmp.path().join("src/ui/hover_card.rs")).expect("hover_card.rs");
    assert!(hover_src.contains("acme_primitives::headless::"));
    assert!(
        hover_src
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .all(|l| !l.contains("nativeview_primitives::")),
        "hover_card code lines must rewrite nativeview_primitives:::\n{hover_src}"
    );

    let dropzone_src =
        fs::read_to_string(tmp.path().join("src/ui/blocks/file_dropzone.rs")).expect("dropzone");
    assert!(dropzone_src.contains("use acme_primitives::headless::dropzone::"));
    assert!(
        dropzone_src
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .all(|l| !l.contains("nativeview_primitives::")),
        "file_dropzone code lines must rewrite nativeview_primitives:::\n{dropzone_src}"
    );

    let root_mod = fs::read_to_string(tmp.path().join("src/ui/mod.rs")).expect("mod.rs");
    assert!(
        root_mod.contains("pub const UI_PRESET: &str = \"nv1:shadcn:dark:compact:r8:a250_180_53:padaptive\";"),
        "root mod.rs missing UI_PRESET:\n{root_mod}"
    );
    syn::parse_file(&root_mod).expect("root mod.rs with UI_PRESET parses");

    // Re-running `nv add` for another item must not duplicate `UI_PRESET`.
    run_add_in(
        &make_args(vec!["separator".into()], None, false, false, false, false),
        tmp.path(),
    )
    .expect("second nv add succeeds");
    let root_mod_after = fs::read_to_string(tmp.path().join("src/ui/mod.rs")).expect("mod.rs");
    assert_eq!(root_mod_after.matches("pub const UI_PRESET:").count(), 1);
    syn::parse_file(&root_mod_after).expect("updated mod.rs parses");

    // Reject invalid `nv1:` preset codes structurally.
    let bad_dir = TempDir::new().expect("tempdir");
    fs::write(
        bad_dir.path().join("nativeview.toml"),
        "[ui]\npreset = \"nv1:garbage\"\n",
    )
    .expect("write bad manifest");
    assert!(
        NvManifest::load_for_dir(bad_dir.path()).is_err(),
        "nv1:garbage must be rejected"
    );
}

/// Validates every quoted utility class string inside `recipe! { ... }` and `tw!("...")`
/// invocations against `nativeview_style_syntax::parse_classes`.
fn validate_utility_literals_in_template(label: &str, src: &str) {
    let mut rest = src;
    while let Some(idx) = rest.find("tw!(\"") {
        let after = &rest[idx + 5..];
        let end = after.find('"').expect("closing quote for tw!");
        let class_str = &after[..end];
        let parsed = parse_classes(class_str);
        assert!(
            parsed.is_ok(),
            "{label}: invalid utility in tw!(\"{class_str}\"): {:?}",
            parsed.err()
        );
        rest = &after[end + 1..];
    }

    if let Some(start) = src.find("recipe! {") {
        let block = &src[start..];
        let mut depth = 0usize;
        let mut end = block.len();
        for (i, ch) in block.char_indices() {
            match ch {
                '{' => depth += 1,
                '}' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        end = i + 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        let recipe_body = &block[..end];
        for line in recipe_body.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("//") {
                continue;
            }
            if let Some((_, rhs)) = trimmed.split_once(": \"")
                && let Some(close) = rhs.find('"')
            {
                let class_str = &rhs[..close];
                let parsed = parse_classes(class_str);
                assert!(
                    parsed.is_ok(),
                    "{label}: invalid utility in recipe! \"{class_str}\": {:?}",
                    parsed.err()
                );
            }
        }
    }
}

/// On Windows, an absolute path begins with a drive and not with `/`.
#[test]
fn nv_add_reads_an_item_from_every_kind_of_path() {
    let tmp = TempDir::new().unwrap();
    let item = tmp.path().join("items/card.json");
    fs::create_dir_all(item.parent().unwrap()).unwrap();
    fs::write(
        &item,
        r#"{ "schema_version": 1, "name": "card", "kind": "component", "description": "A card", "files": [{ "path": "card.rs", "content": "" }] }"#,
    )
    .unwrap();
    let absolute = item.to_str().unwrap();
    let url = format!("file://{}{}", if cfg!(windows) { "/" } else { "" }, absolute.replace('\\', "/"));
    for spec in [absolute, &url, "./items/card.json", "items/card.json"] {
        let found = load_registry_item(spec, &BTreeMap::new(), tmp.path());
        assert_eq!(found.map(|item| item.name).as_deref(), Ok("card"), "{spec}");
    }
    let missing = load_registry_item("items/no.json", &BTreeMap::new(), tmp.path()).unwrap_err();
    assert!(missing.contains("failed to read registry item"), "{missing}");
    let missing = load_registry_item("@acme/card.json", &BTreeMap::new(), tmp.path()).unwrap_err();
    assert!(missing.contains("unknown registry namespace"), "{missing}");
}
