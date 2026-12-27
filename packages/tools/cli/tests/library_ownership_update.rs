//! Integration regression tests for C1, C2, H7, H9, M1, and LOW CLI `--update` / `--diff`
//! behaviors.

use std::fs;
use std::process::Command;

use nativeview_cli::add::update::{update_copied_item_with_upstream, UpstreamFile};
use nativeview_cli::add::{run_add_in, AddArgs};
use nativeview_cli::manifest::NvManifest;
use tempfile::TempDir;

/// C1 + C2: Installing `@acme/button` from a named local registry records its third-party source
/// spec under a non-colliding key, preserves `[ui.registries] # ours` and all comments, and
/// `--update-all` updates from ACME (never overwriting with `nativeview-ui`!).
#[test]
fn c1_c2_third_party_registry_origin_preserved_across_update_all_and_comments_intact() {
    let tmp = TempDir::new().unwrap();
    let reg_dir = tmp.path().join("acme-registry");
    fs::create_dir_all(&reg_dir).unwrap();

    let acme_v1 = r#"{
  "schema_version": 1,
  "name": "button",
  "kind": "component",
  "description": "ACME custom button",
  "files": [
    {
      "path": "acme_button.rs",
      "content": "// ACME button v1\npub fn acme_button() -> &'static str {\n    \"acme-v1\"\n}\n// footer\n"
    }
  ]
}"#;
    fs::write(reg_dir.join("button.json"), acme_v1).unwrap();

    let manifest_initial = "\
# Project config
[app]
name = \"AcmeDemo\"

[ui]
dir = \"src/ui\"

# Third-party registries
[ui.registries] # ours
\"@acme\" = \"./acme-registry\"
";
    fs::write(tmp.path().join("nativeview.toml"), manifest_initial).unwrap();

    // 1. Install `@acme/button` via `nv add`.
    run_add_in(
        &AddArgs {
            components: vec!["@acme/button".into()],
            ..AddArgs::default()
        },
        tmp.path(),
    )
    .expect("nv add @acme/button succeeds");

    let manifest_after_add = fs::read_to_string(tmp.path().join("nativeview.toml")).unwrap();
    assert!(
        manifest_after_add.contains("[ui.registries] # ours"),
        "C2: inline header comment on [ui.registries] must survive:\n{manifest_after_add}"
    );
    assert!(
        manifest_after_add.contains("# Third-party registries"),
        "C2: comment before [ui.registries] must survive:\n{manifest_after_add}"
    );

    let parsed = NvManifest::load_for_dir(tmp.path()).unwrap();
    let copied = &parsed.ui.unwrap().copied;
    let acme_origin = copied
        .get("acme__button")
        .expect("C1: @acme/button must be stored under namespaced key acme__button");
    assert_eq!(acme_origin.crate_name, "@acme");
    assert_eq!(acme_origin.source.as_deref(), Some("@acme/button"));

    // 2. Make a non-overlapping local edit AND bump upstream ACME button to v2.
    let local_file = tmp.path().join("src/ui/acme_button.rs");
    let local_edited = fs::read_to_string(&local_file)
        .unwrap()
        .replace("// footer", "// local footer edit");
    fs::write(&local_file, &local_edited).unwrap();

    let acme_v2 = acme_v1.replace("acme-v1", "acme-v2");
    fs::write(reg_dir.join("button.json"), acme_v2).unwrap();

    // 3. Run `--update-all`: MUST update from ACME (never nativeview-ui!) and merge cleanly.
    let report = run_add_in(
        &AddArgs {
            update_all: true,
            ..AddArgs::default()
        },
        tmp.path(),
    )
    .expect("C1: --update-all must succeed for @acme/button");
    assert!(report.conflicts.is_empty());
    assert!(report.update_errors.is_empty());
    assert!(report.updated_items.contains(&"acme__button".to_owned()));

    let merged = fs::read_to_string(&local_file).unwrap();
    assert!(
        merged.contains("\"acme-v2\""),
        "C1: upstream ACME v2 edit must be applied:\n{merged}"
    );
    assert!(
        merged.contains("// local footer edit"),
        "C1: local edit must be preserved:\n{merged}"
    );
    assert!(
        !merged.contains("ButtonRecipe"),
        "C1: ACME item must NEVER be overwritten with nativeview-ui Button:\n{merged}"
    );
    let manifest_after_update = fs::read_to_string(tmp.path().join("nativeview.toml")).unwrap();
    assert!(manifest_after_update.contains("[ui.registries] # ours"));
}

/// H7: Umbrella-crate (`nativeview::ui::`) apps keep `nativeview::ui::` imports across
/// `nv add` AND `nv add --update`.
#[test]
fn h7_umbrella_crate_import_path_preserved_during_add_and_update() {
    let tmp = TempDir::new().unwrap();
    fs::write(
        tmp.path().join("Cargo.toml"),
        "[package]\nname = \"umbrella-app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nnativeview = \"0.1.0\"\n",
    )
    .unwrap();
    fs::write(tmp.path().join("nativeview.toml"), "[ui]\ndir = \"src/ui\"\n").unwrap();

    run_add_in(
        &AddArgs {
            components: vec!["badge".into()],
            ..AddArgs::default()
        },
        tmp.path(),
    )
    .expect("nv add badge in umbrella app");

    let badge_path = tmp.path().join("src/ui/badge.rs");
    let badge_src = fs::read_to_string(&badge_path).unwrap();
    assert!(
        badge_src.contains("nativeview::ui::"),
        "H7: initial add must use nativeview::ui:: in umbrella app"
    );
    assert!(
        !badge_src.contains("nativeview_ui::"),
        "H7: initial add must not emit nativeview_ui:: in umbrella app"
    );

    let parsed = NvManifest::load_for_dir(tmp.path()).unwrap();
    assert_eq!(
        parsed.ui.unwrap().copied["badge"].ui_crate.as_deref(),
        Some("nativeview::ui")
    );

    // Run `nv add badge --update` and verify zero `nativeview_ui::` regression!
    let report = run_add_in(
        &AddArgs {
            components: vec!["badge".into()],
            update: true,
            ..AddArgs::default()
        },
        tmp.path(),
    )
    .expect("H7: --update succeeds");
    assert!(report.conflicts.is_empty());
    let updated = fs::read_to_string(&badge_path).unwrap();
    assert!(
        updated.contains("nativeview::ui::") && !updated.contains("nativeview_ui::"),
        "H7: --update must preserve nativeview::ui:: imports"
    );
}

/// H9 + M1 + LOW:
/// - Conflict markers prevent re-running `--update` until resolved (zero marker nesting).
/// - Once the user resolves conflicts, re-running `--update` is a clean no-op (no recurring
///   conflict!) and a subsequent upstream release merges cleanly.
/// - `--update-all` does not abort healthy items when one sibling item is missing its base
///   snapshot, and reports the missing base in `update_errors`.
/// - `--update --diff` exits non-zero when conflicts exist.
#[test]
fn h9_m1_conflict_non_nesting_resolution_and_missing_base_batch_resilience() {
    let tmp = TempDir::new().unwrap();
    fs::write(tmp.path().join("nativeview.toml"), "[ui]\ndir = \"src/ui\"\n").unwrap();
    run_add_in(
        &AddArgs {
            components: vec!["badge".into(), "separator".into()],
            ..AddArgs::default()
        },
        tmp.path(),
    )
    .expect("nv add badge separator");

    let badge_path = tmp.path().join("src/ui/badge.rs");
    let orig_badge = fs::read_to_string(&badge_path).unwrap();
    let needle = "BadgeRecipeProps::default()";
    assert!(orig_badge.contains(needle));

    // Create overlapping local + upstream U1 edits on `badge.rs`.
    let local_v1 = orig_badge.replace(needle, "BadgeRecipeProps::default() /* local */");
    let upstream_u1 = orig_badge.replace(needle, "BadgeRecipeProps::default() /* upstream-1 */");
    fs::write(&badge_path, &local_v1).unwrap();

    let origin_v0 = NvManifest::load_for_dir(tmp.path())
        .unwrap()
        .ui
        .unwrap()
        .copied
        .remove("badge")
        .unwrap();

    // 1. `--diff` mode detects the conflict without touching disk.
    let diff_out = update_copied_item_with_upstream(
        tmp.path(),
        "badge",
        &origin_v0,
        "0.2.0",
        &[UpstreamFile {
            rel_path: "src/ui/badge.rs".into(),
            content: upstream_u1.clone(),
        }],
        false,
        true,
    )
    .expect("diff preview succeeds");
    assert_eq!(diff_out.conflicts.len(), 1);
    assert!(!diff_out.diff_output.is_empty());
    assert_eq!(fs::read_to_string(&badge_path).unwrap(), local_v1);

    // 2. Real `--update` writes conflict markers and advances recorded base to U1.
    let conflict_out = update_copied_item_with_upstream(
        tmp.path(),
        "badge",
        &origin_v0,
        "0.2.0",
        &[UpstreamFile {
            rel_path: "src/ui/badge.rs".into(),
            content: upstream_u1.clone(),
        }],
        false,
        false,
    )
    .expect("conflict update writes markers");
    assert_eq!(conflict_out.conflicts.len(), 1);
    let conflicted_text = fs::read_to_string(&badge_path).unwrap();
    assert!(conflicted_text.contains("<<<<<<< local"));

    let origin_v1 = NvManifest::load_for_dir(tmp.path())
        .unwrap()
        .ui
        .unwrap()
        .copied
        .remove("badge")
        .unwrap();
    assert_eq!(origin_v1.version, "0.2.0");

    // 3. H9: Re-running `--update` while conflict markers still exist MUST refuse cleanly
    //    (zero nested markers!).
    let err = update_copied_item_with_upstream(
        tmp.path(),
        "badge",
        &origin_v1,
        "0.2.0",
        &[UpstreamFile {
            rel_path: "src/ui/badge.rs".into(),
            content: upstream_u1.clone(),
        }],
        false,
        false,
    )
    .expect_err("H9: must refuse when unresolved conflict markers remain");
    assert!(
        err.contains("unresolved conflict markers"),
        "unexpected error: {err}"
    );

    // 4. User resolves conflict manually (keeping both comments). Re-running against U1 is a
    //    clean no-op, and a new non-overlapping upstream U2 merges cleanly!
    let resolved = orig_badge.replace(needle, "BadgeRecipeProps::default() /* local + upstream-1 */");
    fs::write(&badge_path, &resolved).unwrap();

    let noop = update_copied_item_with_upstream(
        tmp.path(),
        "badge",
        &origin_v1,
        "0.2.0",
        &[UpstreamFile {
            rel_path: "src/ui/badge.rs".into(),
            content: upstream_u1.clone(),
        }],
        false,
        false,
    )
    .expect("H9: re-running after resolving must succeed cleanly");
    assert!(noop.clean);
    assert!(noop.touched_files.is_empty());

    let upstream_u2 = format!("{upstream_u1}\n// upstream v0.3.0 note\n");
    let clean_u2 = update_copied_item_with_upstream(
        tmp.path(),
        "badge",
        &origin_v1,
        "0.3.0",
        &[UpstreamFile {
            rel_path: "src/ui/badge.rs".into(),
            content: upstream_u2,
        }],
        false,
        false,
    )
    .expect("H9: future U2 must merge cleanly against U1 base");
    assert!(clean_u2.clean);
    let after_u2 = fs::read_to_string(&badge_path).unwrap();
    assert!(after_u2.contains("/* local + upstream-1 */"));
    assert!(after_u2.contains("// upstream v0.3.0 note"));

    // 5. M1: Delete ONLY `badge`'s base snapshot -> `--update-all` must STILL update `separator`
    //    and report `badge`'s missing base in `update_errors`!
    let sep_origin = NvManifest::load_for_dir(tmp.path())
        .unwrap()
        .ui
        .unwrap()
        .copied;
    let badge_hash = &sep_origin["badge"].base_hash;
    fs::remove_file(tmp.path().join(format!(".nativeview/bases/{badge_hash}.rs"))).unwrap();

    let batch = run_add_in(
        &AddArgs {
            update_all: true,
            ..AddArgs::default()
        },
        tmp.path(),
    )
    .expect("M1: --update-all must not abort whole batch on one missing base");
    assert!(
        batch.updated_items.contains(&"separator".to_owned()),
        "M1: healthy sibling `separator` must still be processed"
    );
    assert_eq!(batch.update_errors.len(), 1);
    assert!(batch.update_errors[0].contains("missing base snapshot"));

    // 6. Verify CLI binary exits non-zero when `--update --diff` hits a conflict or update error!
    let nv_bin = env!("CARGO_BIN_EXE_nv");
    let status = Command::new(nv_bin)
        .args(["add", "--update-all", "--diff"])
        .current_dir(tmp.path())
        .status()
        .expect("run nv add --update-all --diff");
    assert!(
        !status.success(),
        "M1/LOW: `nv add --update-all --diff` must exit non-zero on update errors/conflicts"
    );
}

/// #4 (C1), #13, #14, #16:
/// - `--force` installing `@acme/button` over built-in `button` prunes `[ui.copied.button]` so
///   `--update-all` never merges `nativeview-ui` back into ACME's `button.rs`.
/// - Two distinct external `.json` registries naming `card` get distinct non-colliding origin keys.
/// - Inline `ui = { dir = "src/ui" }` in `nativeview.toml` is handled cleanly.
/// - `nv add button @acme/button` colliding on `button.rs` returns an explicit error.
#[test]
fn round2_force_owner_transfer_distinct_ext_keys_inline_ui_and_duplicate_target_error() {
    let tmp = TempDir::new().unwrap();
    let reg_a = tmp.path().join("reg-a");
    let reg_b = tmp.path().join("reg-b");
    fs::create_dir_all(&reg_a).unwrap();
    fs::create_dir_all(&reg_b).unwrap();

    let acme_btn_v1 = r#"{
  "schema_version": 1,
  "name": "button",
  "kind": "component",
  "description": "ACME button",
  "files": [{ "path": "button.rs", "content": "// ACME v1\npub fn acme() {}\n" }]
}"#;
    fs::write(reg_a.join("button.json"), acme_btn_v1).unwrap();
    fs::write(
        reg_a.join("card.json"),
        r#"{ "schema_version": 1, "name": "card", "kind": "component", "description": "A card", "files": [{ "path": "card_a.rs", "content": "pub fn card_a() {}\n" }] }"#,
    )
    .unwrap();
    fs::write(
        reg_b.join("card.json"),
        r#"{ "schema_version": 1, "name": "card", "kind": "component", "description": "B card", "files": [{ "path": "card_b.rs", "content": "pub fn card_b() {}\n" }] }"#,
    )
    .unwrap();

    // #14: Inline `ui = { ... }` table in `nativeview.toml`!
    fs::write(
        tmp.path().join("nativeview.toml"),
        "ui = { dir = \"src/ui\", registries = { \"@acme\" = \"./reg-a\" } }\n",
    )
    .unwrap();

    // #16: Duplicate target file path within one `nv add` invocation must error explicitly.
    let dup_err = run_add_in(
        &AddArgs {
            components: vec!["button".into(), "@acme/button".into()],
            ..AddArgs::default()
        },
        tmp.path(),
    )
    .expect_err("#16: conflicting items targeting button.rs must error");
    assert!(
        dup_err.contains("conflicting items") && dup_err.contains("button.rs"),
        "unexpected error: {dup_err}"
    );

    // #4: Install built-in `button`, then overwrite with `@acme/button --force`.
    run_add_in(
        &AddArgs {
            components: vec!["button".into()],
            ..AddArgs::default()
        },
        tmp.path(),
    )
    .expect("install built-in button");
    assert!(NvManifest::load_for_dir(tmp.path())
        .unwrap()
        .ui
        .unwrap()
        .copied
        .contains_key("button"));

    run_add_in(
        &AddArgs {
            components: vec!["@acme/button".into()],
            force: true,
            ..AddArgs::default()
        },
        tmp.path(),
    )
    .expect("overwrite with @acme/button --force");

    let copied = NvManifest::load_for_dir(tmp.path()).unwrap().ui.unwrap().copied;
    assert!(
        !copied.contains_key("button"),
        "#4: stale [ui.copied.button] must be pruned on --force transfer: {copied:?}"
    );
    assert!(copied.contains_key("acme__button"));

    // Bump ACME button to v2 and run `--update-all`: file stays pure ACME!
    fs::write(
        reg_a.join("button.json"),
        acme_btn_v1.replace("ACME v1", "ACME v2"),
    )
    .unwrap();
    let upd = run_add_in(
        &AddArgs {
            update_all: true,
            ..AddArgs::default()
        },
        tmp.path(),
    )
    .expect("--update-all after --force transfer");
    assert!(upd.conflicts.is_empty());
    let btn_src = fs::read_to_string(tmp.path().join("src/ui/button.rs")).unwrap();
    assert!(btn_src.contains("ACME v2") && !btn_src.contains("ButtonRecipe"), "{btn_src}");

    // #13: Two distinct external JSON specs both naming `card` get distinct origin keys.
    run_add_in(
        &AddArgs {
            components: vec![
                reg_a.join("card.json").display().to_string(),
                reg_b.join("card.json").display().to_string(),
            ],
            ..AddArgs::default()
        },
        tmp.path(),
    )
    .expect("install two external card specs");
    let copied2 = NvManifest::load_for_dir(tmp.path()).unwrap().ui.unwrap().copied;
    let card_keys: Vec<&String> = copied2.keys().filter(|k| k.ends_with("__card")).collect();
    assert_eq!(card_keys.len(), 2, "#13: expected 2 distinct external card keys, got {card_keys:?}");
}

/// #6, #7, #8, #15:
/// - Upstream-added files create cleanly or 3-way merge against `""` if locally present;
///   upstream-dropped files are deleted when unchanged and preserved with note when modified.
/// - Lossless `nativeview.toml` preserves CRLF AND standalone/inline comments INSIDE `[ui.copied.*]`.
/// - Package named `my-nativeview-app` depending only on `nativeview-view` is NOT misclassified
///   as umbrella `nativeview::ui`.
/// - `has_conflict_markers` detects leftover `=======` separator lines.
#[test]
fn round2_added_dropped_files_crlf_comments_dep_parsing_and_conflict_markers() {
    use nativeview_cli::add::merge::has_conflict_markers;
    use nativeview_cli::add::origin::{
        build_copied_origin, upsert_copied_origin_in_toml, write_base_snapshot,
    };
    use nativeview_cli::add::transform::detect_ui_crate_from_cargo_toml;
    use nativeview_cli::manifest::CopiedItemKind;

    // #15: Standalone `=======` separator line is detected as an unresolved conflict marker.
    assert!(has_conflict_markers("fn a() {}\n=======\nfn b() {}\n"));
    assert!(!has_conflict_markers("fn a() {}\n// ======= comment\n"));

    // #8: Package name `my-nativeview-app` with `nativeview-view` dep stays `nativeview_ui`.
    let dep_tmp = TempDir::new().unwrap();
    fs::write(
        dep_tmp.path().join("Cargo.toml"),
        "[package]\nname = \"my-nativeview-app\"\nversion = \"0.1.0\"\n\n[dependencies]\nnativeview-view = \"0.2.0\"\n",
    )
    .unwrap();
    assert_eq!(detect_ui_crate_from_cargo_toml(dep_tmp.path()), "nativeview_ui");
    fs::write(
        dep_tmp.path().join("Cargo.toml"),
        "[package]\nname = \"my-app\"\nversion = \"0.1.0\"\n\n[dependencies]\nnativeview = { version = \"0.2.0\", features = [\"core\", \"ui\"] }\n",
    )
    .unwrap();
    assert_eq!(detect_ui_crate_from_cargo_toml(dep_tmp.path()), "nativeview::ui");

    // #7: CRLF + standalone & inline comments INSIDE `[ui.copied.button]` survive intact!
    let crlf_initial = concat!(
        "[app]\r\n",
        "name = \"CrlfDemo\"\r\n\r\n",
        "[ui.copied.button]\r\n",
        "# keep standalone comment inside copied section\r\n",
        "crate = \"nativeview-ui\" # inline crate note\r\n",
        "version = \"0.1.0\" # inline version note\r\n",
        "item = \"button\"\r\n",
        "kind = \"component\"\r\n",
        "base_hash = \"0000000000000000\"\r\n",
        "files = [\"src/ui/button.rs\"]\r\n",
    );
    let next_origin = build_copied_origin(
        "nativeview-ui",
        "0.2.0",
        "button",
        CopiedItemKind::Component,
        &[("src/ui/button.rs", "pub fn v2() {}\n")],
    );
    let crlf_updated = upsert_copied_origin_in_toml(crlf_initial, "button", &next_origin).unwrap();
    assert!(
        !crlf_updated.replace("\r\n", "").contains('\n'),
        "#7: CRLF line endings must be preserved across entire file"
    );
    assert!(
        crlf_updated.contains("# keep standalone comment inside copied section"),
        "#7: standalone comment inside [ui.copied.button] must survive:\n{crlf_updated}"
    );
    assert!(
        crlf_updated.contains("# inline crate note") && crlf_updated.contains("# inline version note"),
        "#7: inline comments inside [ui.copied.button] must survive:\n{crlf_updated}"
    );

    // #6: Upstream-added file (clean + conflicting existing local) & upstream-dropped files
    //     (unchanged deleted vs locally modified kept with note).
    let tmp = TempDir::new().unwrap();
    fs::create_dir_all(tmp.path().join("src/ui/widget")).unwrap();
    fs::write(tmp.path().join("nativeview.toml"), "[ui]\ndir = \"src/ui\"\n").unwrap();

    let base_main = "pub fn main_part() {}\n";
    let base_drop_clean = "pub fn drop_clean() {}\n";
    let base_drop_dirty = "pub fn drop_dirty() {}\n";
    write_base_snapshot(tmp.path(), base_main).unwrap();
    write_base_snapshot(tmp.path(), base_drop_clean).unwrap();
    write_base_snapshot(tmp.path(), base_drop_dirty).unwrap();

    fs::write(tmp.path().join("src/ui/widget/mod.rs"), base_main).unwrap();
    fs::write(tmp.path().join("src/ui/widget/drop_clean.rs"), base_drop_clean).unwrap();
    fs::write(
        tmp.path().join("src/ui/widget/drop_dirty.rs"),
        "pub fn drop_dirty() { /* local edit */ }\n",
    )
    .unwrap();
    // Pre-existing local file colliding with an upstream-added file -> must conflict, not clobber!
    fs::write(
        tmp.path().join("src/ui/widget/existing_collide.rs"),
        "pub fn my_local_helper() {}\n",
    )
    .unwrap();

    let origin = build_copied_origin(
        "nativeview-ui",
        "0.1.0",
        "widget",
        CopiedItemKind::Component,
        &[
            ("src/ui/widget/mod.rs", base_main),
            ("src/ui/widget/drop_clean.rs", base_drop_clean),
            ("src/ui/widget/drop_dirty.rs", base_drop_dirty),
        ],
    );
    let outcome = update_copied_item_with_upstream(
        tmp.path(),
        "widget",
        &origin,
        "0.2.0",
        &[
            UpstreamFile {
                rel_path: "src/ui/widget/mod.rs".into(),
                content: "pub fn main_part() { /* v2 */ }\n".into(),
            },
            UpstreamFile {
                rel_path: "src/ui/widget/added_new.rs".into(),
                content: "pub fn added_new() {}\n".into(),
            },
            UpstreamFile {
                rel_path: "src/ui/widget/existing_collide.rs".into(),
                content: "pub fn upstream_helper() {}\n".into(),
            },
        ],
        false,
        false,
    )
    .expect("#6: update with added and dropped files must not error");

    assert!(tmp.path().join("src/ui/widget/added_new.rs").is_file());
    assert!(
        !tmp.path().join("src/ui/widget/drop_clean.rs").exists(),
        "#6: unchanged dropped file must be removed"
    );
    assert!(
        tmp.path().join("src/ui/widget/drop_dirty.rs").is_file(),
        "#6: locally modified dropped file must be kept on disk"
    );
    assert_eq!(outcome.conflicts.len(), 1);
    let collided = fs::read_to_string(tmp.path().join("src/ui/widget/existing_collide.rs")).unwrap();
    assert!(
        collided.contains("<<<<<<< local") && collided.contains("my_local_helper"),
        "#6: existing local file must 3-way merge against empty base without clobbering:\n{collided}"
    );
    assert!(
        outcome.notes.iter().any(|n| n.contains("removed `src/ui/widget/drop_clean.rs`"))
            && outcome.notes.iter().any(|n| n.contains("kept `src/ui/widget/drop_dirty.rs`"))
            && outcome.notes.iter().any(|n| n.contains("added new file `src/ui/widget/added_new.rs`")),
        "#6: expected clear notes for added & dropped files, got: {:?}",
        outcome.notes
    );
}
