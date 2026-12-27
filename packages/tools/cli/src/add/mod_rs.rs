//! Shared `mod.rs` planning and rewriting helpers used by both `nv add` and `nv add --update`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

/// Maps target-dir-relative `.rs` paths to the `mod.rs` declarations needed in `target_dir` and
/// any subdirectories (excluding subdirectories that ship their own `mod.rs`).
pub(super) fn plan_dir_mod_entries(
    target_dir: &Path,
    rel_paths: &[PathBuf],
) -> BTreeMap<PathBuf, Vec<String>> {
    let owned_mod_dirs: BTreeSet<PathBuf> = rel_paths
        .iter()
        .filter_map(|rel| {
            (rel.file_name().and_then(|s| s.to_str()) == Some("mod.rs"))
                .then(|| rel.parent().map(|p| target_dir.join(p)))
                .flatten()
        })
        .collect();

    let mut dir_mods: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
    for rel in rel_paths {
        if rel.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let stem = rel
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_owned();
        if stem.is_empty() {
            continue;
        }
        match rel.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => {
                let sub_dir = target_dir.join(parent);
                if stem != "mod" && !owned_mod_dirs.contains(&sub_dir) {
                    dir_mods.entry(sub_dir).or_default().push(stem);
                }
                if let Some(top) = parent.components().next() {
                    dir_mods
                        .entry(target_dir.to_path_buf())
                        .or_default()
                        .push(top.as_os_str().to_string_lossy().into_owned());
                }
            }
            _ => {
                if stem != "mod" {
                    dir_mods.entry(target_dir.to_path_buf()).or_default().push(stem);
                }
            }
        }
    }
    dir_mods
}

/// Computes all `mod.rs` file writes needed for `dir_mods`, updating `UI_PRESET` in `root_mod_path`.
pub(super) fn plan_mod_rs_writes(
    dir_mods: &BTreeMap<PathBuf, Vec<String>>,
    root_mod_path: &Path,
    preset: &str,
) -> Result<Vec<(PathBuf, String)>, String> {
    let mut planned = Vec::new();
    for (dir_path, names) in dir_mods {
        let mod_path = dir_path.join("mod.rs");
        let existing_mod = if mod_path.exists() {
            Some(
                fs::read_to_string(&mod_path)
                    .map_err(|e| format!("failed to read `{}`: {e}", mod_path.display()))?,
            )
        } else {
            None
        };
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut next_mod = update_mod_rs(existing_mod.as_deref(), &refs);
        if mod_path == root_mod_path {
            next_mod = upsert_ui_preset_const(&next_mod, preset);
        }
        if existing_mod.as_deref() != Some(next_mod.as_str()) {
            planned.push((mod_path, next_mod));
        }
    }
    Ok(planned)
}

/// Plans `mod.rs` additions and removals for files added or dropped during `nv add --update`.
/// Any `mod.rs` in `owned_mod_paths` (shipped/managed directly by the updated item itself) is
/// never overwritten, and its directory stays declared in the parent `mod.rs`.
pub(super) fn plan_update_mod_rs_changes(
    ui_dir: &Path,
    added_files: &[PathBuf],
    deleted_files: &[PathBuf],
    planned_deletes: &[PathBuf],
    owned_mod_paths: &BTreeSet<PathBuf>,
) -> Result<Vec<(PathBuf, String, String)>, String> {
    if added_files.is_empty() && deleted_files.is_empty() {
        return Ok(Vec::new());
    }
    let deleted_set: BTreeSet<&Path> = planned_deletes.iter().map(PathBuf::as_path).collect();
    let mut additions: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
    let added_rels: Vec<PathBuf> = added_files
        .iter()
        .filter_map(|p| p.strip_prefix(ui_dir).ok().map(Path::to_path_buf))
        .collect();
    if !added_rels.is_empty() {
        for (dir, names) in plan_dir_mod_entries(ui_dir, &added_rels) {
            additions.entry(dir.join("mod.rs")).or_default().extend(names);
        }
    }

    let mut removals: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
    for full in deleted_files {
        let Ok(rel) = full.strip_prefix(ui_dir) else { continue };
        if rel.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let stem = rel.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        if stem.is_empty() {
            continue;
        }
        let parent_dir = full.parent().unwrap_or(ui_dir);
        let parent_mod = parent_dir.join("mod.rs");
        if stem != "mod" && parent_mod.is_file() && !owned_mod_paths.contains(&parent_mod) {
            removals.entry(parent_mod.clone()).or_default().push(stem.to_owned());
        }
        if parent_dir != ui_dir
            && let Some(top) = rel.components().next()
        {
            let top_name = top.as_os_str().to_string_lossy();
            let top_dir = ui_dir.join(top.as_os_str());
            let top_mod = top_dir.join("mod.rs");
            let still_has_rs = owned_mod_paths.contains(&top_mod)
                || dir_has_remaining_rs(&top_dir, &deleted_set, owned_mod_paths);
            let newly_added_in_top = added_files.iter().any(|p| p.starts_with(&top_dir));
            if !still_has_rs && !newly_added_in_top {
                let root_mod = ui_dir.join("mod.rs");
                if root_mod.is_file() && !owned_mod_paths.contains(&root_mod) {
                    removals
                        .entry(root_mod)
                        .or_default()
                        .push(top_name.into_owned());
                }
            }
        }
    }

    let all_mod_paths: BTreeSet<PathBuf> = additions
        .keys()
        .chain(removals.keys())
        .filter(|p| !owned_mod_paths.contains(*p))
        .cloned()
        .collect();
    let mut out = Vec::new();
    for mod_path in all_mod_paths {
        let existing = if mod_path.is_file() {
            fs::read_to_string(&mod_path)
                .map_err(|e| format!("failed to read `{}`: {e}", mod_path.display()))?
        } else {
            String::new()
        };
        let mut next = if existing.is_empty() {
            None
        } else {
            Some(existing.as_str())
        };
        let buf;
        if let Some(rem) = removals.get(&mod_path) {
            let add_names = additions.get(&mod_path);
            let rem_refs: Vec<&str> = rem
                .iter()
                .filter(|r| add_names.is_none_or(|a| !a.contains(*r)))
                .map(String::as_str)
                .collect();
            if let Some(cur) = next {
                buf = remove_mod_decls(cur, &rem_refs);
                next = Some(buf.as_str());
            }
        }
        let final_text = if let Some(add) = additions.get(&mod_path) {
            let add_refs: Vec<&str> = add.iter().map(String::as_str).collect();
            update_mod_rs(next, &add_refs)
        } else {
            next.unwrap_or_default().to_owned()
        };
        if final_text != existing {
            out.push((mod_path, existing, final_text));
        }
    }
    Ok(out)
}

/// Inserts or updates `pub const UI_PRESET: &str = "<preset>";` in the root UI `mod.rs` without
/// duplicating the constant across repeated `nv add` runs.
pub(super) fn upsert_ui_preset_const(mod_src: &str, preset: &str) -> String {
    let escaped = preset.replace('\\', "\\\\").replace('"', "\\\"");
    let target_line = format!("pub const UI_PRESET: &str = \"{escaped}\";");
    let mut replaced = false;
    let mut lines: Vec<String> = Vec::new();
    for line in mod_src.lines() {
        if line.trim_start().starts_with("pub const UI_PRESET:") {
            lines.push(target_line.clone());
            replaced = true;
        } else {
            lines.push(line.to_owned());
        }
    }
    if replaced {
        let mut out = lines.join("\n");
        out.push('\n');
        return out;
    }
    let mut insert_at = 0usize;
    while insert_at < lines.len()
        && (lines[insert_at].trim_start().starts_with("//!") || lines[insert_at].trim().is_empty())
    {
        insert_at += 1;
    }
    lines.insert(
        insert_at,
        "/// Active design-system preset configured in `nativeview.toml` (`[ui].preset`).".to_owned(),
    );
    lines.insert(insert_at + 1, target_line);
    lines.insert(insert_at + 2, String::new());
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// Inserts `pub mod <name>;` declarations into `mod.rs` without duplicating existing module lines.
pub fn update_mod_rs(existing: Option<&str>, added: &[&str]) -> String {
    let mut existing_mods: BTreeSet<String> = BTreeSet::new();
    let mut out = match existing {
        Some(src) => {
            for line in src.lines() {
                if let Some(name) = extract_mod_decl_name(line) {
                    existing_mods.insert(name.to_owned());
                }
            }
            let mut s = src.to_owned();
            if !s.is_empty() && !s.ends_with('\n') {
                s.push('\n');
            }
            s
        }
        None => String::from("//! Local UI component recipes generated by `nv add`.\n\n"),
    };

    let mut missing: Vec<&str> = added
        .iter()
        .copied()
        .filter(|name| !existing_mods.contains(*name))
        .collect();
    missing.sort_unstable();
    missing.dedup();

    for name in missing {
        out.push_str(&format!("pub mod {name};\n"));
    }

    out
}

/// Removes `pub mod <name>;` / `mod <name>;` lines matching `removed` from `mod.rs` text while
/// preserving unrelated module declarations, constants, and comments.
pub(super) fn remove_mod_decls(existing: &str, removed: &[&str]) -> String {
    if removed.is_empty() {
        return existing.to_owned();
    }
    let mut out = String::with_capacity(existing.len());
    for line in existing.split_inclusive('\n') {
        if let Some(name) = extract_mod_decl_name(line)
            && removed.contains(&name)
        {
            continue;
        }
        out.push_str(line);
    }
    out
}

/// Returns `true` if `dir` (or any subdirectory under `dir`) still contains at least one
/// non-deleted `.rs` file (excluding unowned auto-generated `mod.rs` files).
fn dir_has_remaining_rs(
    dir: &Path,
    deleted_set: &BTreeSet<&Path>,
    owned_mod_paths: &BTreeSet<PathBuf>,
) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            if dir_has_remaining_rs(&p, deleted_set, owned_mod_paths) {
                return true;
            }
            continue;
        }
        if deleted_set.contains(p.as_path())
            || p.extension().and_then(|x| x.to_str()) != Some("rs")
        {
            continue;
        }
        let is_mod = p.file_name().and_then(|x| x.to_str()) == Some("mod.rs");
        if !is_mod || owned_mod_paths.contains(&p) {
            return true;
        }
    }
    false
}

/// Extracts `<name>` from a module declaration line such as `pub mod button;` or `mod button;`.
fn extract_mod_decl_name(line: &str) -> Option<&str> {
    let without_comment = line.split("//").next().unwrap_or("").trim();
    let rest = without_comment.strip_suffix(';')?.trim();
    let after_mod = if let Some(r) = rest.strip_prefix("pub ") {
        let r = r.trim_start();
        if let Some(after_paren) = r.strip_prefix('(') {
            let close = after_paren.find(')')?;
            after_paren[close + 1..].trim_start().strip_prefix("mod ")?
        } else {
            r.strip_prefix("mod ")?
        }
    } else if let Some(after_pub_paren) = rest.strip_prefix("pub(") {
        let close = after_pub_paren.find(')')?;
        after_pub_paren[close + 1..]
            .trim_start()
            .strip_prefix("mod ")?
    } else {
        rest.strip_prefix("mod ")?
    };
    let ident = after_mod.trim();
    if !ident.is_empty() && ident.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        Some(ident)
    } else {
        None
    }
}
