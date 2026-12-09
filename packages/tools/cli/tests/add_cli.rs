//! End-to-end integration tests for `nv add` (copy-in component recipe generator).

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use nativeview_cli::add::recipes::{find_recipe, BUILTIN_RECIPES};
use nativeview_cli::add::{run_add, update_mod_rs, AddArgs};
use nativeview_style_syntax::parse_classes;
use tempfile::TempDir;

fn nv_bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_nv"))
}

#[test]
fn nv_add_list_shows_all_nine_builtin_recipes() {
    let args = AddArgs {
        components: Vec::new(),
        list: true,
        dir: PathBuf::from("src/ui"),
        force: false,
        dry_run: false,
    };
    let report = run_add(&args).expect("list succeeds");
    let listing = report.listing.expect("listing populated");

    for expected in [
        "button", "badge", "card", "input", "dialog", "tabs", "switch", "checkbox", "select",
    ] {
        assert!(
            listing.contains(expected),
            "listing missing `{expected}`:\n{listing}"
        );
        assert!(find_recipe(expected).is_some(), "missing recipe `{expected}`");
    }
    assert_eq!(BUILTIN_RECIPES.len(), 9);

    let output = nv_bin().args(["add", "--list"]).output().expect("spawn nv");
    assert!(output.status.success(), "nv add --list exited non-zero");
    let stdout = String::from_utf8(output.stdout).expect("utf8 stdout");
    assert!(stdout.contains("button"));
    assert!(stdout.contains("select"));
}

#[test]
fn nv_add_writes_components_updates_mod_rs_without_duplicates_and_protects_overwrites() {
    let tmp = TempDir::new().expect("tempdir");
    let ui_dir = tmp.path().join("src/ui");

    // 1. `--dry-run` creates nothing on disk.
    let dry_report = run_add(&AddArgs {
        components: vec!["button".into(), "card".into()],
        list: false,
        dir: ui_dir.clone(),
        force: false,
        dry_run: true,
    })
    .expect("dry-run succeeds");
    assert!(dry_report.dry_run);
    assert_eq!(dry_report.component_files.len(), 2);
    assert!(dry_report.mod_rs.is_some());
    assert!(!ui_dir.exists(), "--dry-run must not create directories");

    // 2. Real write creates `button.rs`, `card.rs`, and `mod.rs`.
    let report = run_add(&AddArgs {
        components: vec!["button".into(), "card".into(), "Button".into()],
        list: false,
        dir: ui_dir.clone(),
        force: false,
        dry_run: false,
    })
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

    // Refuses overwrite without `--force`.
    let err = run_add(&AddArgs {
        components: vec!["button".into()],
        list: false,
        dir: ui_dir.clone(),
        force: false,
        dry_run: false,
    })
    .expect_err("must refuse overwrite without --force");
    assert!(err.contains("refusing to overwrite"), "unexpected error: {err}");
    assert!(err.contains("--force"), "error should mention --force: {err}");
    assert_eq!(
        fs::read_to_string(ui_dir.join("button.rs")).expect("read custom"),
        "// user customization\n",
        "existing file must remain untouched"
    );

    // Adding a new component (`badge`) appends `pub mod badge;` without duplicating existing mods.
    run_add(&AddArgs {
        components: vec!["badge".into()],
        list: false,
        dir: ui_dir.clone(),
        force: false,
        dry_run: false,
    })
    .expect("nv add badge succeeds");
    let mod_after = fs::read_to_string(ui_dir.join("mod.rs")).expect("read mod.rs");
    assert_eq!(mod_after.matches("pub mod button;").count(), 1);
    assert_eq!(mod_after.matches("pub mod card;").count(), 1);
    assert_eq!(mod_after.matches("pub mod badge;").count(), 1);
    assert!(mod_after.contains("pub fn custom_helper() {}"));
    syn::parse_file(&mod_after).expect("updated mod.rs must be valid Rust");

    // `--force` overwrites cleanly without duplicating `pub mod button;`.
    run_add(&AddArgs {
        components: vec!["button".into()],
        list: false,
        dir: ui_dir.clone(),
        force: true,
        dry_run: false,
    })
    .expect("nv add --force succeeds");
    let overwritten = fs::read_to_string(ui_dir.join("button.rs")).expect("read button.rs");
    assert!(overwritten.contains("pub struct ButtonRecipe"));
    let mod_final = fs::read_to_string(ui_dir.join("mod.rs")).expect("read mod.rs");
    assert_eq!(mod_final.matches("pub mod button;").count(), 1);
}

#[test]
fn nv_add_suggests_close_matches_for_unknown_components() {
    let tmp = TempDir::new().expect("tempdir");

    let err = run_add(&AddArgs {
        components: vec!["buton".into()],
        list: false,
        dir: tmp.path().to_path_buf(),
        force: false,
        dry_run: false,
    })
    .expect_err("unknown component must fail");
    assert!(
        err.contains("Did you mean 'button'?"),
        "expected edit-distance suggestion, got: {err}"
    );

    let err2 = run_add(&AddArgs {
        components: vec!["tab".into()],
        list: false,
        dir: tmp.path().to_path_buf(),
        force: false,
        dry_run: false,
    })
    .expect_err("unknown component must fail");
    assert!(
        err2.contains("Did you mean 'tabs'?"),
        "expected edit-distance suggestion for `tab`, got: {err2}"
    );

    let err_far = run_add(&AddArgs {
        components: vec!["zzzzzzzz".into()],
        list: false,
        dir: tmp.path().to_path_buf(),
        force: false,
        dry_run: false,
    })
    .expect_err("unknown component must fail");
    assert!(!err_far.contains("Did you mean"));

    let err_empty = run_add(&AddArgs {
        components: Vec::new(),
        list: false,
        dir: tmp.path().to_path_buf(),
        force: false,
        dry_run: false,
    })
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
fn every_nv_add_recipe_parses_with_syn_and_has_valid_tailwind_classes() {
    let tmp = TempDir::new().expect("tempdir");
    let ui_dir = tmp.path().join("ui");
    let all_names: Vec<String> = BUILTIN_RECIPES.iter().map(|r| r.name.to_owned()).collect();

    let report = run_add(&AddArgs {
        components: all_names,
        list: false,
        dir: ui_dir.clone(),
        force: false,
        dry_run: false,
    })
    .expect("add all recipes succeeds");

    assert_eq!(report.component_files.len(), BUILTIN_RECIPES.len());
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
