//! Round 3 adversarial review regression tests for H1 (`mod.rs` update on upstream add/drop,
//! compile-checked), H2 (`slider` + `@acme/fluid --force` + `--update-all` ownership transfer
//! safety), and L2 (trailing inline comment preservation when expanding `ui = { ... }`).

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use nativeview_cli::add::origin::{build_copied_origin, upsert_copied_origin_in_toml};
use nativeview_cli::add::{run_add_in, AddArgs};
use nativeview_cli::manifest::{CopiedItemKind, NvManifest};
use tempfile::TempDir;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .expect("workspace root")
        .to_path_buf()
}

fn run_cargo_check_offline(dir: &std::path::Path) {
    let ws = workspace_root();
    let target_dir = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| ws.join("target"));
    let out = Command::new(env!("CARGO"))
        .args(["check", "--offline"])
        .current_dir(dir)
        .env("CARGO_TARGET_DIR", target_dir)
        .output()
        .expect("run cargo check");
    assert!(
        out.status.success(),
        "cargo check failed in `{}`:\n{}\n{}",
        dir.display(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// H1 (#6): `@acme/kit` v1 ships `kit.rs` + `kit_old.rs`; v2 drops `kit_old.rs` and adds
/// `kit_new.rs` (referenced by `kit.rs`). `nv add --update @acme/kit` updates `mod.rs` (removing
/// `pub mod kit_old;` and adding `pub mod kit_new;` while keeping unrelated modules) so both v1
/// and v2 compile cleanly with `cargo check`!
#[test]
fn h1_update_syncs_mod_rs_on_upstream_added_and_dropped_files_and_compiles() {
    let tmp = TempDir::new().unwrap();
    let reg_dir = tmp.path().join("acme-reg");
    fs::create_dir_all(&reg_dir).unwrap();
    fs::create_dir_all(tmp.path().join("src")).unwrap();

    fs::write(
        tmp.path().join("Cargo.toml"),
        "[workspace]\n[package]\nname = \"h1-kit-update\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )
    .unwrap();
    fs::write(
        tmp.path().join("src/lib.rs"),
        "pub mod ui;\npub fn value() -> &'static str { ui::kit::kit_value() }\n",
    )
    .unwrap();
    fs::write(
        tmp.path().join("nativeview.toml"),
        "[ui]\ndir = \"src/ui\"\n\n[ui.registries]\n\"@acme\" = \"./acme-reg\"\n",
    )
    .unwrap();

    // Unrelated sibling item that must remain intact in `mod.rs`.
    fs::write(
        reg_dir.join("keep.json"),
        r#"{ "schema_version": 1, "name": "keep", "kind": "component", "description": "Keep", "files": [{ "path": "keep.rs", "content": "pub fn keep() -> u32 { 1 }\n" }] }"#,
    )
    .unwrap();

    let kit_v1 = r#"{
  "schema_version": 1,
  "name": "kit",
  "kind": "component",
  "description": "ACME kit v1",
  "files": [
    { "path": "kit.rs", "content": "pub fn kit_value() -> &'static str { super::kit_old::old_str() }\n" },
    { "path": "kit_old.rs", "content": "pub fn old_str() -> &'static str { \"v1\" }\n" }
  ]
}"#;
    fs::write(reg_dir.join("kit.json"), kit_v1).unwrap();

    run_add_in(
        &AddArgs {
            components: vec!["@acme/keep".into(), "@acme/kit".into()],
            ..AddArgs::default()
        },
        tmp.path(),
    )
    .expect("nv add v1 succeeds");
    run_cargo_check_offline(tmp.path());

    // Upstream v2 drops `kit_old.rs` and adds `kit_new.rs`.
    let kit_v2 = r#"{
  "schema_version": 1,
  "name": "kit",
  "kind": "component",
  "description": "ACME kit v2",
  "files": [
    { "path": "kit.rs", "content": "pub fn kit_value() -> &'static str { super::kit_new::new_str() }\n" },
    { "path": "kit_new.rs", "content": "pub fn new_str() -> &'static str { \"v2\" }\n" }
  ]
}"#;
    fs::write(reg_dir.join("kit.json"), kit_v2).unwrap();

    let report = run_add_in(
        &AddArgs {
            components: vec!["@acme/kit".into()],
            update: true,
            ..AddArgs::default()
        },
        tmp.path(),
    )
    .expect("nv add --update @acme/kit succeeds");
    assert!(report.conflicts.is_empty());
    assert!(!tmp.path().join("src/ui/kit_old.rs").exists());
    assert!(tmp.path().join("src/ui/kit_new.rs").is_file());

    let mod_rs = fs::read_to_string(tmp.path().join("src/ui/mod.rs")).unwrap();
    assert!(mod_rs.contains("pub mod keep;"), "unrelated module must stay:\n{mod_rs}");
    assert!(mod_rs.contains("pub mod kit;"), "{mod_rs}");
    assert!(mod_rs.contains("pub mod kit_new;"), "added module must be declared:\n{mod_rs}");
    assert!(!mod_rs.contains("pub mod kit_old;"), "dropped module must be removed:\n{mod_rs}");

    // Must compile cleanly with zero E0583 / E0433!
    run_cargo_check_offline(tmp.path());
}

/// H2 (#4 x #6): `nv add slider` -> `nv add @acme/fluid --force` (transfers `slider/fluid.rs` to
/// `acme__fluid`) -> `nv add --update-all` MUST skip `slider/fluid.rs` when updating `slider`,
/// leaving ACME's file and `[ui.copied.acme__fluid]` completely untouched!
#[test]
fn h2_update_all_respects_transferred_file_ownership_without_clobber_or_reclaim() {
    let tmp = TempDir::new().unwrap();
    let reg_dir = tmp.path().join("acme-reg");
    fs::create_dir_all(&reg_dir).unwrap();
    fs::write(
        tmp.path().join("nativeview.toml"),
        "[ui]\ndir = \"src/ui\"\n\n[ui.registries]\n\"@acme\" = \"./acme-reg\"\n",
    )
    .unwrap();

    let acme_fluid_v1 = r#"{
  "schema_version": 1,
  "name": "fluid",
  "kind": "component",
  "description": "ACME custom fluid engine",
  "files": [
    { "path": "slider/fluid.rs", "content": "// ACME custom fluid v1\npub fn acme_fluid() -> f32 { 42.0 }\n" }
  ]
}"#;
    fs::write(reg_dir.join("fluid.json"), acme_fluid_v1).unwrap();

    // 1. Install built-in `slider` (`slider/mod.rs` + `slider/fluid.rs`).
    run_add_in(
        &AddArgs {
            components: vec!["slider".into()],
            ..AddArgs::default()
        },
        tmp.path(),
    )
    .expect("nv add slider");

    // 2. Overwrite `slider/fluid.rs` with `@acme/fluid --force`.
    run_add_in(
        &AddArgs {
            components: vec!["@acme/fluid".into()],
            force: true,
            ..AddArgs::default()
        },
        tmp.path(),
    )
    .expect("nv add @acme/fluid --force");

    let copied_before = NvManifest::load_for_dir(tmp.path()).unwrap().ui.unwrap().copied;
    assert!(
        copied_before["slider"].files.iter().any(|f| f == "src/ui/slider/mod.rs")
            && !copied_before["slider"].files.iter().any(|f| f == "src/ui/slider/fluid.rs"),
        "H2: expected slider to keep mod.rs and drop transferred fluid.rs, got: {:?}",
        copied_before["slider"].files
    );
    assert_eq!(copied_before["acme__fluid"].files, vec!["src/ui/slider/fluid.rs"]);

    // 3. Run `nv add --update-all`: MUST NOT conflict on `slider/fluid.rs` or reclaim ownership!
    let report = run_add_in(
        &AddArgs {
            update_all: true,
            ..AddArgs::default()
        },
        tmp.path(),
    )
    .expect("nv add --update-all");
    assert!(report.conflicts.is_empty(), "H2: unexpected conflicts: {:?}", report.conflicts);
    assert!(report.update_errors.is_empty(), "H2: unexpected errors: {:?}", report.update_errors);
    assert!(
        report
            .update_notes
            .iter()
            .any(|n| n.contains("slider/fluid.rs") && n.contains("acme__fluid")),
        "H2: expected skip note mentioning ownership transfer, got: {:?}",
        report.update_notes
    );

    let fluid_after = fs::read_to_string(tmp.path().join("src/ui/slider/fluid.rs")).unwrap();
    assert!(
        fluid_after.contains("ACME custom fluid v1") && !fluid_after.contains("<<<<<<<"),
        "H2: ACME fluid.rs must stay untouched:\n{fluid_after}"
    );
    let copied_after = NvManifest::load_for_dir(tmp.path()).unwrap().ui.unwrap().copied;
    assert!(copied_after.contains_key("acme__fluid"), "H2: acme__fluid entry must survive");
    assert_eq!(copied_after["slider"].files, copied_before["slider"].files);
    assert_eq!(copied_after["acme__fluid"].files, vec!["src/ui/slider/fluid.rs"]);
}

/// L2: Trailing inline comment on `ui = { ... } # comment` survives expansion to `[ui] # comment`.
#[test]
fn l2_inline_ui_table_expansion_preserves_trailing_comment() {
    let initial = "# Header\nui = { dir = \"src/ui\" } # our ui table\n";
    let origin = build_copied_origin(
        "nativeview-ui",
        "0.2.0",
        "badge",
        CopiedItemKind::Component,
        &[("src/ui/badge.rs", "pub fn b() {}\n")],
    );
    let updated = upsert_copied_origin_in_toml(initial, "badge", &origin).unwrap();
    assert!(
        updated.contains("# our ui table"),
        "L2: trailing comment on inline ui table must survive:\n{updated}"
    );
    assert!(updated.contains("# Header"), "{updated}");
    let parsed = NvManifest::parse_toml(&updated).unwrap();
    assert!(parsed.ui.unwrap().copied.contains_key("badge"));
}

/// B1: `--update` must NEVER overwrite a `mod.rs` shipped by the item itself (`kit/mod.rs`).
/// v1 ships `kit/mod.rs` (`pub mod old; pub fn v() -> u32 { old::x() }`) + `kit/old.rs`;
/// v2 ships `kit/mod.rs` (`pub mod new; pub use new::x; pub fn v() -> u32 { new::x() }`) + `kit/new.rs`.
/// Both v1 and v2 must compile cleanly and upstream v2's `kit/mod.rs` body must survive intact!
#[test]
fn b1_update_preserves_item_shipped_nested_mod_rs_and_compiles() {
    let tmp = TempDir::new().unwrap();
    let reg_dir = tmp.path().join("acme-reg");
    fs::create_dir_all(&reg_dir).unwrap();
    fs::create_dir_all(tmp.path().join("src")).unwrap();

    fs::write(
        tmp.path().join("Cargo.toml"),
        "[workspace]\n[package]\nname = \"b1-nested-mod-rs\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )
    .unwrap();
    fs::write(
        tmp.path().join("src/lib.rs"),
        "pub mod ui;\npub fn value() -> u32 { ui::kit::v() }\n",
    )
    .unwrap();
    fs::write(
        tmp.path().join("nativeview.toml"),
        "[ui]\ndir = \"src/ui\"\n\n[ui.registries]\n\"@acme\" = \"./acme-reg\"\n",
    )
    .unwrap();

    let kit_v1 = r#"{
  "schema_version": 1,
  "name": "kit",
  "kind": "component",
  "description": "ACME nested kit v1",
  "files": [
    { "path": "kit/mod.rs", "content": "pub mod old;\npub fn v() -> u32 { old::x() }\n" },
    { "path": "kit/old.rs", "content": "pub fn x() -> u32 { 1 }\n" }
  ]
}"#;
    fs::write(reg_dir.join("kit.json"), kit_v1).unwrap();

    run_add_in(
        &AddArgs {
            components: vec!["@acme/kit".into()],
            ..AddArgs::default()
        },
        tmp.path(),
    )
    .expect("nv add v1");
    run_cargo_check_offline(tmp.path());

    let kit_v2 = r#"{
  "schema_version": 1,
  "name": "kit",
  "kind": "component",
  "description": "ACME nested kit v2",
  "files": [
    { "path": "kit/mod.rs", "content": "pub mod new;\npub use new::x;\npub fn v() -> u32 { new::x() }\n" },
    { "path": "kit/new.rs", "content": "pub fn x() -> u32 { 2 }\n" }
  ]
}"#;
    fs::write(reg_dir.join("kit.json"), kit_v2).unwrap();

    let report = run_add_in(
        &AddArgs {
            components: vec!["@acme/kit".into()],
            update: true,
            ..AddArgs::default()
        },
        tmp.path(),
    )
    .expect("nv add --update @acme/kit");
    assert!(report.conflicts.is_empty(), "{:?}", report.conflicts);
    assert!(!tmp.path().join("src/ui/kit/old.rs").exists());
    assert!(tmp.path().join("src/ui/kit/new.rs").is_file());

    let kit_mod = fs::read_to_string(tmp.path().join("src/ui/kit/mod.rs")).unwrap();
    assert_eq!(
        kit_mod,
        "pub mod new;\npub use new::x;\npub fn v() -> u32 { new::x() }\n",
        "B1: item-shipped kit/mod.rs must not be clobbered by plan_update_mod_rs_changes:\n{kit_mod}"
    );
    let ui_mod = fs::read_to_string(tmp.path().join("src/ui/mod.rs")).unwrap();
    assert!(ui_mod.contains("pub mod kit;"), "parent ui/mod.rs must keep kit:\n{ui_mod}");

    // Also verify `ui::kit::x()` re-export compiles!
    fs::write(
        tmp.path().join("src/lib.rs"),
        "pub mod ui;\npub fn value() -> u32 { ui::kit::v() + ui::kit::x() }\n",
    )
    .unwrap();
    run_cargo_check_offline(tmp.path());
}

/// Round 4 Finding #2: dropping a nested subdirectory (`kit/sub/mod.rs` + `kit/sub/a.rs`) while
/// `kit/mod.rs` remains MUST keep `pub mod kit;` in `ui/mod.rs` and compile cleanly.
#[test]
fn b1_dropping_nested_subdir_keeps_parent_mod_decl_and_compiles() {
    let tmp = TempDir::new().unwrap();
    let reg_dir = tmp.path().join("acme-reg");
    fs::create_dir_all(tmp.path().join("src")).unwrap();
    fs::create_dir_all(&reg_dir).unwrap();
    fs::write(
        tmp.path().join("Cargo.toml"),
        "[package]\nname = \"acme-nested-sub\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )
    .unwrap();
    fs::write(
        tmp.path().join("src/lib.rs"),
        "pub mod ui;\npub fn value() -> u32 { ui::kit::v() }\n",
    )
    .unwrap();
    fs::write(
        tmp.path().join("nativeview.toml"),
        "[ui]\ndir = \"src/ui\"\n\n[ui.registries]\n\"@acme\" = \"./acme-reg\"\n",
    )
    .unwrap();

    let kit_v1 = r#"{
  "schema_version": 1,
  "name": "kit",
  "kind": "component",
  "description": "ACME kit with nested subdir v1",
  "files": [
    { "path": "kit/mod.rs", "content": "pub mod sub;\npub fn v() -> u32 { sub::a::x() }\n" },
    { "path": "kit/sub/mod.rs", "content": "pub mod a;\n" },
    { "path": "kit/sub/a.rs", "content": "pub fn x() -> u32 { 7 }\n" }
  ]
}"#;
    fs::write(reg_dir.join("kit.json"), kit_v1).unwrap();
    run_add_in(
        &AddArgs { components: vec!["@acme/kit".into()], ..AddArgs::default() },
        tmp.path(),
    )
    .expect("nv add v1");
    run_cargo_check_offline(tmp.path());

    let kit_v2 = r#"{
  "schema_version": 1,
  "name": "kit",
  "kind": "component",
  "description": "ACME kit without nested subdir v2",
  "files": [
    { "path": "kit/mod.rs", "content": "pub fn v() -> u32 { 42 }\n" }
  ]
}"#;
    fs::write(reg_dir.join("kit.json"), kit_v2).unwrap();
    let report = run_add_in(
        &AddArgs { components: vec!["@acme/kit".into()], update: true, ..AddArgs::default() },
        tmp.path(),
    )
    .expect("nv add --update v2");
    assert!(report.conflicts.is_empty(), "{:?}", report.conflicts);
    assert!(!tmp.path().join("src/ui/kit/sub/a.rs").exists());
    let ui_mod = fs::read_to_string(tmp.path().join("src/ui/mod.rs")).unwrap();
    assert!(
        ui_mod.contains("pub mod kit;"),
        "ui/mod.rs must keep `pub mod kit;` when kit/mod.rs still ships:\n{ui_mod}"
    );
    run_cargo_check_offline(tmp.path());
}
