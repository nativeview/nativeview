//! Level 2 library ownership: editing a class string inside a `nativeview-ui` `recipe!` copies
//! **only** that recipe into `src/ui/recipes/<slot>.rs` using Slice 3C's `for` override syntax,
//! wires it into the app's `UiProvider` / `RecipeThemeProvider` / `ThemeProvider`, applies the
//! class edit, and records `[ui.copied.*]` origin metadata — all in one atomic `Project::apply_step`.

use nativeview_cargo::canonicalize_preserving_missing;
use nativeview_edit::{Document, StepOp};
use nativeview_engine::devtools::SourceEdit;
use nativeview_ui::source::{RecipeSourceFile, UI_CRATE_VERSION};
use nativeview_view_syntax::{Lex, LexTables};

use crate::add::origin::{
    base_hash_hex, build_copied_origin_full, copied_key_for_item, upsert_copied_origin_in_toml,
};
use crate::add::recipe_embed::render_standalone_recipe_file;
use crate::add::transform::DEFAULT_UI_CRATE;
use crate::add::update_mod_rs;
use crate::manifest::CopiedItemKind;

use super::provider_wire::{
    apply_ui_root_module_decls, find_existing_recipe_override, plan_provider_recipe_wiring,
};
use super::{
    LibraryEditResult, detect_provider_app_root, detect_ui_crate_path,
    diff_project_into_single_step, find_recipe_slot, load_ui_config, resolve_library_offset,
    stage_base_snapshot, stage_file_write, ui_mod_segments,
};
use crate::source::{Sources, change_of};

/// Structural address of a class string literal inside a `recipe! { ... }` macro block,
/// independent of line numbers or stripped `slots:`/`default_variants:` sections.
#[derive(Debug, Clone, PartialEq, Eq)]
enum RecipeClassAddress {
    Base {
        slot: Option<String>,
    },
    Variant {
        axis: String,
        arm: String,
        slot: Option<String>,
    },
    Compound {
        index: usize,
        slot: Option<String>,
    },
}

struct LocatedRecipeLiteral {
    recipe_name: String,
    address: RecipeClassAddress,
}

/// Executes Level-2 recipe copy + provider wiring + class edit atomically in `sources`.
pub(super) fn copy_recipe_and_edit(
    sources: &mut Sources,
    edit: &SourceEdit,
    _file: &RecipeSourceFile,
    lib_content: &str,
) -> Result<LibraryEditResult, String> {
    let lib_offset = resolve_library_offset(&edit.place, lib_content)?;
    let located = locate_recipe_class_literal(lib_content, lib_offset).ok_or_else(|| {
        format!(
            "place {} is not a class literal inside a `recipe!` definition",
            edit.place
        )
    })?;
    let slot = find_recipe_slot(&located.recipe_name).ok_or_else(|| {
        format!(
            "recipe `{}` does not have a `RecipeTheme` override slot",
            located.recipe_name
        )
    })?;

    let anchor_path = edit
        .component
        .as_ref()
        .and_then(|c| sources.file_of(c).ok());
    let app_root = detect_provider_app_root(sources, anchor_path.as_deref())
        .ok_or_else(|| "could not determine the app's root directory".to_owned())?;

    // Sync `nativeview.toml` from disk first so any external `nv add` update never causes a
    // false `"changed on disk before commit"` error on the next Studio copy.
    let manifest_path = canonicalize_preserving_missing(&app_root.join("nativeview.toml"));
    sources.sync_from_disk(&manifest_path)?;

    if let Some((override_path, line, method)) =
        find_existing_recipe_override(&sources.project, &app_root, slot)
    {
        return Err(format!(
            "cannot copy `{}` because `{}:{line}` already overrides it via `{method}`; edit that override directly",
            slot.recipe_name,
            override_path.display()
        ));
    }

    let ui_cfg = load_ui_config(&app_root)?;
    let ui_crate = detect_ui_crate_path(&app_root, &sources.project);
    let ui_segs = ui_mod_segments(&ui_cfg.dir);
    let ui_dir = app_root.join(&ui_cfg.dir);
    let recipes_dir = ui_dir.join("recipes");
    let recipe_file_path =
        canonicalize_preserving_missing(&recipes_dir.join(format!("{}.rs", slot.slot_name)));

    if recipe_file_path.exists() || sources.project.contains(&recipe_file_path) {
        return Err(format!(
            "`{}` already exists; edit that local recipe file directly",
            recipe_file_path.display()
        ));
    }

    let base_recipe_src =
        render_standalone_recipe_file(slot.recipe_name, ui_crate).ok_or_else(|| {
            format!(
                "recipe `{}` not found in `nativeview-ui` catalog",
                slot.recipe_name
            )
        })?;

    let target_offset =
        find_recipe_class_offset(&base_recipe_src, &located.address).ok_or_else(|| {
            format!(
                "could not map class literal `{:?}` into copied `{}`",
                located.address, slot.recipe_name
            )
        })?;
    let (change, _) = change_of(&edit.change)
        .ok_or_else(|| "unsupported edit inside library recipe".to_owned())?;
    let recipe_doc = Document::new(base_recipe_src.as_str());
    let class_patch = recipe_doc
        .patch(target_offset, &[], &change)
        .map_err(|e| e.to_string())?;
    let edited_recipe_src = class_patch.apply(&base_recipe_src);

    let recipe_rust_path = format!(
        "crate::{}::recipes::{}::{}",
        ui_segs.join("::"),
        slot.slot_name,
        slot.recipe_name
    );

    let mut scratch = sources.project.clone();

    // 1. Ensure `pub mod ui;` in `lib.rs` / `main.rs` first so provider wiring sees final offsets.
    let root_decls = apply_ui_root_module_decls(&mut scratch, &app_root, &ui_segs)?;

    // 2. Wire every matching `UiProvider` / `RecipeThemeProvider` / `ThemeProvider` in the
    //    primary crate target of `app_root`.
    let provider_patches = plan_provider_recipe_wiring(
        &scratch,
        &app_root,
        root_decls.entry_path.as_deref(),
        slot,
        ui_crate,
        &recipe_rust_path,
    )?;
    let provider_ops: Vec<StepOp> = provider_patches
        .into_iter()
        .map(|(path, patch)| StepOp::Edited { path, patch })
        .collect();
    scratch
        .apply_step(provider_ops)
        .map_err(|e| e.to_string())?;

    // 3. New recipe override file (`src/ui/recipes/<slot>.rs`), `mod.rs` files, base snapshot,
    //    and `nativeview.toml` `[ui.copied.<slot>_recipe]`.
    let mut file_ops = vec![StepOp::Created {
        path: recipe_file_path,
        text: edited_recipe_src,
    }];

    let recipes_mod_path = canonicalize_preserving_missing(&recipes_dir.join("mod.rs"));
    let existing_recipes_mod = scratch
        .document(&recipes_mod_path)
        .map(|d| d.text().to_owned())
        .or_else(|| std::fs::read_to_string(&recipes_mod_path).ok());
    let next_recipes_mod = update_mod_rs(existing_recipes_mod.as_deref(), &[slot.slot_name]);
    stage_file_write(
        &mut scratch,
        &mut file_ops,
        recipes_mod_path,
        next_recipes_mod,
    )?;

    let ui_mod_path = canonicalize_preserving_missing(&ui_dir.join("mod.rs"));
    let existing_ui_mod = scratch
        .document(&ui_mod_path)
        .map(|d| d.text().to_owned())
        .or_else(|| std::fs::read_to_string(&ui_mod_path).ok());
    let next_ui_mod = update_mod_rs(existing_ui_mod.as_deref(), &["recipes"]);
    stage_file_write(&mut scratch, &mut file_ops, ui_mod_path, next_ui_mod)?;

    let rel_recipe_path = format!(
        "{}/recipes/{}.rs",
        ui_cfg.dir.trim_end_matches('/'),
        slot.slot_name
    );
    let base_hash = base_hash_hex(&base_recipe_src);
    stage_base_snapshot(
        &scratch,
        &mut file_ops,
        &app_root,
        &base_hash,
        &base_recipe_src,
    );

    let key = copied_key_for_item(CopiedItemKind::Recipe, slot.recipe_name);
    let recorded_ui_crate = (ui_crate != DEFAULT_UI_CRATE).then(|| ui_crate.to_owned());
    let origin = build_copied_origin_full(
        "nativeview-ui",
        UI_CRATE_VERSION,
        slot.recipe_name,
        CopiedItemKind::Recipe,
        &[(rel_recipe_path.as_str(), base_recipe_src.as_str())],
        None,
        recorded_ui_crate,
    );
    let existing_toml = scratch
        .document(&manifest_path)
        .map(|d| d.text().to_owned())
        .or_else(|| std::fs::read_to_string(&manifest_path).ok())
        .unwrap_or_default();
    let next_toml = upsert_copied_origin_in_toml(&existing_toml, &key, &origin)?;
    stage_file_write(&mut scratch, &mut file_ops, manifest_path, next_toml)?;
    scratch.apply_step(file_ops).map_err(|e| e.to_string())?;

    // 4. Fold the complete diff into ONE atomic `Project::apply_step` on `next`.
    let mut next = sources.project.clone();
    let final_ops = diff_project_into_single_step(&mut next, &scratch)?;
    let (step_id, disk_ops) = next.apply_step(final_ops).map_err(|e| e.to_string())?;
    let step_id = step_id.ok_or_else(|| "recipe copy produced no changes".to_owned())?;
    let outcome = sources.commit_checked(&disk_ops)?;
    for (path, dirs) in outcome.created_dirs {
        sources.created_dirs.insert(path, dirs);
    }
    let paths = disk_ops
        .into_iter()
        .map(|op| op.path().to_path_buf())
        .collect();
    sources.project = next;

    Ok(LibraryEditResult {
        step_id,
        paths,
        shared: Vec::new(),
        label: format!("copied recipe `{}`", slot.recipe_name),
        customized: Some(format!(
            "Customized \u{00b7} nativeview-ui v{UI_CRATE_VERSION}"
        )),
    })
}

/// Locates which `recipe!` struct and structural [`RecipeClassAddress`] contains the string
/// literal at byte `offset` in `src`.
fn locate_recipe_class_literal(src: &str, offset: usize) -> Option<LocatedRecipeLiteral> {
    let tables = LexTables::tokenize(src).ok()?;
    let lex = tables.lex(src);
    let mut found = None;
    visit_recipe_literals(&lex, |recipe_name, addr, tok_start, tok_end| {
        if offset >= tok_start && offset < tok_end {
            found = Some(LocatedRecipeLiteral {
                recipe_name: recipe_name.to_owned(),
                address: addr,
            });
        }
    });
    found
}

/// Finds the byte offset of the string literal matching `target` inside a rendered recipe file.
fn find_recipe_class_offset(src: &str, target: &RecipeClassAddress) -> Option<usize> {
    let tables = LexTables::tokenize(src).ok()?;
    let lex = tables.lex(src);
    let mut found = None;
    visit_recipe_literals(&lex, |_recipe_name, addr, tok_start, _tok_end| {
        if &addr == target && found.is_none() {
            found = Some(tok_start);
        }
    });
    found
}

/// Locate an editable variant slot by its recipe identity, independent of its current utilities.
#[cfg(test)]
pub(super) fn variant_root(src: &str, recipe: &str, variant: &str) -> (u32, u32) {
    let tables = LexTables::tokenize(src).expect("recipe tokens");
    let lex = tables.lex(src);
    let mut position = None;
    visit_recipe_literals(&lex, |name, address, start, _| {
        if name == recipe
            && let RecipeClassAddress::Variant { axis, arm, slot } = address
            && axis == "variant"
            && arm == variant
            && slot.as_deref() == Some("root")
        {
            let at = lex.line_col(start);
            assert!(position.replace((at.line, at.col)).is_none(), "ambiguous {recipe}::{variant}");
        }
    });
    position.unwrap_or_else(|| panic!("missing {recipe}::{variant} root slot"))
}

fn visit_recipe_literals(
    lex: &Lex<'_>,
    mut on_lit: impl FnMut(&str, RecipeClassAddress, usize, usize),
) {
    let mut i = 0usize;
    while i + 2 < lex.len() {
        if lex.is_ident(i, "recipe") && lex.is_punct(i + 1, b'!') && lex.is_punct(i + 2, b'{') {
            let outer_open = i + 2;
            let outer_close = lex.close(outer_open);
            visit_one_recipe(lex, outer_open + 1, outer_close, &mut on_lit);
            i = outer_close + 1;
            continue;
        }
        i += 1;
    }
}

fn visit_one_recipe(
    lex: &Lex<'_>,
    start: usize,
    end: usize,
    on_lit: &mut impl FnMut(&str, RecipeClassAddress, usize, usize),
) {
    // Find `struct <Name> ... { ... }`
    let mut cur = start;
    let mut recipe_name = None;
    let mut body_open = None;
    while cur < end {
        if lex.is_ident(cur, "struct")
            && let Some(name) = lex.ident(cur + 1)
        {
            recipe_name = Some(name);
            let mut k = cur + 2;
            while k < end && !lex.is_punct(k, b'{') {
                k += 1;
            }
            if k < end && lex.is_punct(k, b'{') {
                body_open = Some(k);
            }
            break;
        }
        cur += 1;
    }
    let (Some(recipe_name), Some(open)) = (recipe_name, body_open) else {
        return;
    };
    let close = lex.close(open);

    let mut k = open + 1;
    while k < close {
        let Some(section) = lex.ident(k) else {
            k += 1;
            continue;
        };
        if !lex.is_punct(k + 1, b':') {
            k += 1;
            continue;
        }
        let val = k + 2;
        if val >= close {
            break;
        }
        match section {
            "base" => {
                if lex.is_punct(val, b'{') {
                    let b_close = lex.close(val);
                    visit_slot_map(lex, val + 1, b_close, |slot, s, e| {
                        on_lit(
                            recipe_name,
                            RecipeClassAddress::Base { slot: Some(slot) },
                            s,
                            e,
                        );
                    });
                    k = b_close + 1;
                } else if lex.is_string_lit(val) {
                    let t = lex.tokens[val];
                    on_lit(
                        recipe_name,
                        RecipeClassAddress::Base { slot: None },
                        t.start,
                        t.end,
                    );
                    k = val + 1;
                } else {
                    k = lex.step_over(val);
                }
            }
            "variants" if lex.is_punct(val, b'{') => {
                let v_close = lex.close(val);
                visit_variants_section(lex, recipe_name, val + 1, v_close, on_lit);
                k = v_close + 1;
            }
            "compound_variants" | "compound_slots" if lex.is_punct(val, b'[') => {
                let c_close = lex.close(val);
                visit_compounds_section(lex, recipe_name, val + 1, c_close, on_lit);
                k = c_close + 1;
            }
            _ => {
                k = lex.step_over(val);
            }
        }
    }
}

fn visit_slot_map(
    lex: &Lex<'_>,
    start: usize,
    end: usize,
    mut on_entry: impl FnMut(String, usize, usize),
) {
    let mut k = start;
    while k < end {
        if let Some(slot) = lex.ident(k)
            && lex.is_punct(k + 1, b':')
            && k + 2 < end
            && lex.is_string_lit(k + 2)
        {
            let t = lex.tokens[k + 2];
            on_entry(slot.to_owned(), t.start, t.end);
            k += 3;
            continue;
        }
        k = lex.step_over(k);
    }
}

fn visit_variants_section(
    lex: &Lex<'_>,
    recipe_name: &str,
    start: usize,
    end: usize,
    on_lit: &mut impl FnMut(&str, RecipeClassAddress, usize, usize),
) {
    let mut k = start;
    while k < end {
        let Some(axis_name) = lex.ident(k) else {
            k += 1;
            continue;
        };
        if !lex.is_punct(k + 1, b':') {
            k += 1;
            continue;
        }
        let mut brace = k + 2;
        while brace < end && !lex.is_punct(brace, b'{') {
            brace += 1;
        }
        if brace >= end {
            break;
        }
        let axis_close = lex.close(brace);
        let mut a = brace + 1;
        while a < axis_close {
            let Some(arm_name) = lex.ident(a) else {
                a += 1;
                continue;
            };
            if a + 3 < axis_close && lex.is_punct(a + 1, b'=') && lex.is_punct(a + 2, b'>') {
                let rhs = a + 3;
                if lex.is_punct(rhs, b'{') {
                    let rhs_close = lex.close(rhs);
                    visit_slot_map(lex, rhs + 1, rhs_close, |slot, s, e| {
                        on_lit(
                            recipe_name,
                            RecipeClassAddress::Variant {
                                axis: axis_name.to_owned(),
                                arm: arm_name.to_owned(),
                                slot: Some(slot),
                            },
                            s,
                            e,
                        );
                    });
                    a = rhs_close + 1;
                    continue;
                } else if lex.is_string_lit(rhs) {
                    let t = lex.tokens[rhs];
                    on_lit(
                        recipe_name,
                        RecipeClassAddress::Variant {
                            axis: axis_name.to_owned(),
                            arm: arm_name.to_owned(),
                            slot: None,
                        },
                        t.start,
                        t.end,
                    );
                    a = rhs + 1;
                    continue;
                }
            }
            a = lex.step_over(a);
        }
        k = axis_close + 1;
    }
}

fn visit_compounds_section(
    lex: &Lex<'_>,
    recipe_name: &str,
    start: usize,
    end: usize,
    on_lit: &mut impl FnMut(&str, RecipeClassAddress, usize, usize),
) {
    let mut k = start;
    let mut idx = 0usize;
    while k < end {
        if !lex.is_punct(k, b'{') {
            k += 1;
            continue;
        }
        let entry_close = lex.close(k);
        let mut m = k + 1;
        while m < entry_close {
            if matches!(lex.ident(m), Some("styles" | "class")) && lex.is_punct(m + 1, b':') {
                let rhs = m + 2;
                if rhs < entry_close && lex.is_punct(rhs, b'{') {
                    let s_close = lex.close(rhs);
                    visit_slot_map(lex, rhs + 1, s_close, |slot, s, e| {
                        on_lit(
                            recipe_name,
                            RecipeClassAddress::Compound {
                                index: idx,
                                slot: Some(slot),
                            },
                            s,
                            e,
                        );
                    });
                    m = s_close + 1;
                    continue;
                } else if rhs < entry_close && lex.is_string_lit(rhs) {
                    let t = lex.tokens[rhs];
                    on_lit(
                        recipe_name,
                        RecipeClassAddress::Compound {
                            index: idx,
                            slot: None,
                        },
                        t.start,
                        t.end,
                    );
                    m = rhs + 1;
                    continue;
                }
            }
            m = lex.step_over(m);
        }
        idx += 1;
        k = entry_close + 1;
    }
}
