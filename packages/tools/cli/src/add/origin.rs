//! Copied-item origin metadata (`nativeview.toml` `[ui.copied.<key>]`) and content-addressed base
//! snapshot storage (`.nativeview/bases/<xxh64>.rs`) for three-way updates (`nv add --update`).
//!
//! Storing the exact unedited rendered base snapshot under `.nativeview/bases/<hash>.rs` guarantees
//! that a future `nativeview-ui` upgrade can run a true `(base, local, upstream)` three-way merge
//! offline without requiring git history or network access.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use nativeview_abi::xxh64;
use nativeview_ui::source::UI_CRATE_VERSION;
use toml_edit::{Array, DocumentMut, InlineTable, Item, Table, Value};

use crate::manifest::{CopiedItemKind, CopiedItemOrigin, NvManifest};

use super::recipes::{find_recipe, RecipeSource};
use super::registry::{RegistryItemKind, ResolvedRegistryItem};
use super::transform::DEFAULT_UI_CRATE;

/// Relative directory under the project root storing content-addressed base snapshots.
pub const BASE_STORE_DIR: &str = ".nativeview/bases";

/// Computes the 16-char lowercase hex `xxh64` hash of `content`.
#[must_use]
pub fn base_hash_hex(content: &str) -> String {
    format!("{:016x}", xxh64(content.as_bytes(), 0))
}

/// Computes a deterministic combined 16-char `xxh64` hash across one or more `(rel_path, content)`
/// files. For a single file, returns that file's exact [`base_hash_hex`].
#[must_use]
pub fn combined_base_hash(files: &[(&str, &str)]) -> String {
    if files.len() == 1 {
        return base_hash_hex(files[0].1);
    }
    let mut sorted: Vec<(&str, String)> = files
        .iter()
        .map(|(p, c)| (*p, base_hash_hex(c)))
        .collect();
    sorted.sort_by(|a, b| a.0.cmp(b.0));
    let mut buf = String::new();
    for (p, h) in sorted {
        buf.push_str(p);
        buf.push('=');
        buf.push_str(&h);
        buf.push('\n');
    }
    base_hash_hex(&buf)
}

/// Path to the content-addressed base snapshot file for `hash` under `project_root`.
#[must_use]
pub fn base_snapshot_path(project_root: &Path, hash: &str) -> PathBuf {
    project_root.join(BASE_STORE_DIR).join(format!("{hash}.rs"))
}

/// Writes `content` to `.nativeview/bases/<hash>.rs` and returns its 16-char hex hash.
pub fn write_base_snapshot(project_root: &Path, content: &str) -> Result<String, String> {
    let hash = base_hash_hex(content);
    let path = base_snapshot_path(project_root, &hash);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create `{}`: {e}", parent.display()))?;
    }
    if !path.is_file() {
        fs::write(&path, content)
            .map_err(|e| format!("failed to write base snapshot `{}`: {e}", path.display()))?;
    }
    Ok(hash)
}

/// Reads the base snapshot for `hash` from `.nativeview/bases/<hash>.rs`.
pub fn read_base_snapshot(project_root: &Path, hash: &str) -> Result<String, String> {
    let path = base_snapshot_path(project_root, hash);
    fs::read_to_string(&path).map_err(|e| {
        format!(
            "missing base snapshot `{}` ({e}); inspect changes with `nv add --diff` or overwrite with `--force`",
            path.display()
        )
    })
}

/// Maps a [`RegistryItemKind`] to a manifest [`CopiedItemKind`].
#[must_use]
pub const fn copied_kind_from_registry(kind: RegistryItemKind) -> CopiedItemKind {
    match kind {
        RegistryItemKind::Component => CopiedItemKind::Component,
        RegistryItemKind::Block => CopiedItemKind::Block,
        RegistryItemKind::Hook => CopiedItemKind::Hook,
        RegistryItemKind::Lib => CopiedItemKind::Lib,
        RegistryItemKind::Theme => CopiedItemKind::Theme,
        RegistryItemKind::Recipe => CopiedItemKind::Recipe,
        RegistryItemKind::Effect => CopiedItemKind::Effect,
    }
}

/// Returns the canonical `[ui.copied.<key>]` bare TOML key for `(kind, item_name)`.
#[must_use]
pub fn copied_key_for_item(kind: CopiedItemKind, item_name: &str) -> String {
    let mut snake = String::with_capacity(item_name.len() + 8);
    let mut prev_is_lower = false;
    for ch in item_name.trim().chars() {
        if ch.is_ascii_uppercase() {
            if prev_is_lower && !snake.ends_with('_') {
                snake.push('_');
            }
            snake.push(ch.to_ascii_lowercase());
            prev_is_lower = false;
        } else if ch.is_ascii_alphanumeric() {
            snake.push(ch);
            prev_is_lower = ch.is_ascii_lowercase();
        } else if !snake.is_empty() && !snake.ends_with('_') {
            snake.push('_');
            prev_is_lower = false;
        }
    }
    let snake = snake.trim_matches('_').to_owned();
    if kind == CopiedItemKind::Recipe && !snake.ends_with("_recipe") {
        format!("{snake}_recipe")
    } else {
        snake
    }
}

/// Returns the canonical `[ui.copied.<key>]` bare TOML key for `(kind, item_name, source_spec)`.
///
/// Built-in items (`source_spec == None`) use [`copied_key_for_item`]. Third-party items are
/// namespaced by their `@namespace` (e.g. `@acme/button` -> `acme__button`) or a deterministic
/// 8-hex-char spec hash (`ext_<hash8>__<item>`) so two external URL/path registries never collide.
#[must_use]
pub fn copied_key_for_origin(
    kind: CopiedItemKind,
    item_name: &str,
    source_spec: Option<&str>,
) -> String {
    let base = copied_key_for_item(kind, item_name);
    let Some(spec) = source_spec.map(str::trim).filter(|s| !s.is_empty()) else {
        return base;
    };
    if let Some(rest) = spec.strip_prefix('@')
        && let Some((ns, _)) = rest.split_once('/')
    {
        let ns_norm = copied_key_for_item(CopiedItemKind::Component, ns);
        if !ns_norm.is_empty() {
            return format!("{ns_norm}__{base}");
        }
    }
    let hash8 = format!("{:08x}", (xxh64(spec.as_bytes(), 0) >> 32) as u32);
    format!("ext_{hash8}__{base}")
}

/// Resolves the project root where `nativeview.toml` and `.nativeview/bases/` should be recorded.
///
/// When `target_dir` lives inside `project_root`, returns `Some(project_root)`. When `--dir` points
/// to an external directory outside `project_root` (e.g. a tempdir in tests), walks up from
/// `target_dir` for a local `nativeview.toml` or `Cargo.toml` and returns `None` if none is found
/// so unrelated working directories are never modified.
#[must_use]
pub fn resolve_origin_root(project_root: &Path, target_dir: &Path) -> Option<PathBuf> {
    if target_dir.starts_with(project_root) {
        return Some(project_root.to_path_buf());
    }
    for anc in target_dir.ancestors() {
        if anc.join("nativeview.toml").is_file() || anc.join("Cargo.toml").is_file() {
            return Some(anc.to_path_buf());
        }
        if anc.parent().is_none() {
            break;
        }
    }
    None
}

/// Builds a [`CopiedItemOrigin`] from project-relative `(rel_path, base_content)` pairs.
#[must_use]
pub fn build_copied_origin(
    crate_name: impl Into<String>,
    version: impl Into<String>,
    item: impl Into<String>,
    kind: CopiedItemKind,
    files_with_base: &[(&str, &str)],
) -> CopiedItemOrigin {
    build_copied_origin_full(crate_name, version, item, kind, files_with_base, None, None)
}

/// Builds a [`CopiedItemOrigin`] with optional third-party `source` spec and non-default
/// `ui_crate` import prefix (e.g. `Some("nativeview::ui")`).
#[must_use]
pub fn build_copied_origin_full(
    crate_name: impl Into<String>,
    version: impl Into<String>,
    item: impl Into<String>,
    kind: CopiedItemKind,
    files_with_base: &[(&str, &str)],
    source: Option<String>,
    ui_crate: Option<String>,
) -> CopiedItemOrigin {
    let base_hash = combined_base_hash(files_with_base);
    let files: Vec<String> = files_with_base.iter().map(|(p, _)| (*p).to_owned()).collect();
    let mut file_hashes = BTreeMap::new();
    if files_with_base.len() > 1 {
        for (p, content) in files_with_base {
            file_hashes.insert((*p).to_owned(), base_hash_hex(content));
        }
    }
    CopiedItemOrigin {
        crate_name: crate_name.into(),
        version: version.into(),
        item: item.into(),
        kind,
        base_hash,
        files,
        file_hashes,
        source,
        ui_crate,
    }
}

fn set_value_preserving_decor(tbl: &mut Table, key: &str, mut val: Value) {
    if let Some(existing) = tbl.get_mut(key).and_then(Item::as_value_mut) {
        *val.decor_mut() = existing.decor().clone();
        *existing = val;
    } else {
        tbl.insert(key, Item::Value(val));
    }
}

fn populate_copied_table(tbl: &mut Table, origin: &CopiedItemOrigin) {
    set_value_preserving_decor(tbl, "crate", Value::from(origin.crate_name.as_str()));
    set_value_preserving_decor(tbl, "version", Value::from(origin.version.as_str()));
    set_value_preserving_decor(tbl, "item", Value::from(origin.item.as_str()));
    set_value_preserving_decor(tbl, "kind", Value::from(origin.kind.as_str()));
    set_value_preserving_decor(tbl, "base_hash", Value::from(origin.base_hash.as_str()));

    let mut files_arr = Array::new();
    for f in &origin.files {
        files_arr.push(f.as_str());
    }
    set_value_preserving_decor(tbl, "files", Value::Array(files_arr));

    if origin.file_hashes.is_empty() {
        tbl.remove("file_hashes");
    } else {
        let mut inline = InlineTable::new();
        for (k, v) in &origin.file_hashes {
            inline.insert(k.as_str(), Value::from(v.as_str()));
        }
        set_value_preserving_decor(tbl, "file_hashes", Value::InlineTable(inline));
    }

    match &origin.source {
        Some(src) => set_value_preserving_decor(tbl, "source", Value::from(src.as_str())),
        None => {
            tbl.remove("source");
        }
    }

    match &origin.ui_crate {
        Some(uc) => set_value_preserving_decor(tbl, "ui_crate", Value::from(uc.as_str())),
        None => {
            tbl.remove("ui_crate");
        }
    }
}

/// Promotes an inline table (`ui = { dir = "src/ui" } # comment`) to a standard `[ui]` TOML
/// table in place, preserving leading and trailing inline comments.
fn ensure_table_mut<'a>(parent: &'a mut Table, key: &str, err_msg: &str) -> Result<&'a mut Table, String> {
    if !parent.contains_key(key) {
        let mut tbl = Table::new();
        tbl.set_implicit(true);
        parent.insert(key, Item::Table(tbl));
    } else if let Some(inline) = parent
        .get(key)
        .and_then(Item::as_value)
        .and_then(Value::as_inline_table)
        .cloned()
    {
        let prefix = parent
            .key(key)
            .and_then(|k| k.leaf_decor().prefix())
            .and_then(|r| r.as_str())
            .map(str::to_owned);
        let suffix = inline
            .decor()
            .suffix()
            .and_then(|r| r.as_str())
            .map(|s| s.trim_end_matches(&['\r', '\n'][..]).to_owned());
        let mut tbl = inline.into_table();
        if let Some(p) = prefix && !p.is_empty() {
            tbl.decor_mut().set_prefix(p);
        }
        if let Some(s) = suffix && !s.trim().is_empty() {
            tbl.decor_mut().set_suffix(s);
        }
        parent[key] = Item::Table(tbl);
    }
    parent[key].as_table_mut().ok_or_else(|| err_msg.to_owned())
}

/// Removes any file paths claimed by `claimed_files` from every `[ui.copied.<other>]` entry
/// (pruning empty entries completely) so `--force` installing a different registry item over the
/// same destination path transfers ownership cleanly with zero stale dual-owners.
fn prune_claimed_files_from_other_entries(
    copied_tbl: &mut Table,
    new_key: &str,
    claimed_files: &[String],
) {
    if claimed_files.is_empty() {
        return;
    }
    let claimed_norm: Vec<String> = claimed_files
        .iter()
        .map(|f| f.replace('\\', "/"))
        .collect();
    let other_keys: Vec<String> = copied_tbl
        .iter()
        .map(|(k, _)| k.to_owned())
        .filter(|k| k != new_key)
        .collect();

    let mut keys_to_remove = Vec::new();
    for other_key in other_keys {
        let Some(tbl) = copied_tbl.get_mut(&other_key).and_then(Item::as_table_mut) else {
            continue;
        };
        let Some(arr) = tbl.get("files").and_then(Item::as_array) else {
            continue;
        };
        let orig_files: Vec<String> = arr
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect();
        let remaining: Vec<String> = orig_files
            .iter()
            .filter(|f| !claimed_norm.contains(&f.replace('\\', "/")))
            .cloned()
            .collect();
        if remaining.len() == orig_files.len() {
            continue;
        }
        if remaining.is_empty() {
            keys_to_remove.push(other_key);
            continue;
        }
        let mut next_arr = Array::new();
        for f in &remaining {
            next_arr.push(f.as_str());
        }
        set_value_preserving_decor(tbl, "files", Value::Array(next_arr));
        if let Some(fh_inline) = tbl
            .get_mut("file_hashes")
            .and_then(Item::as_value_mut)
            .and_then(Value::as_inline_table_mut)
        {
            let stale: Vec<String> = fh_inline
                .iter()
                .map(|(k, _)| k.to_owned())
                .filter(|k| claimed_norm.contains(&k.replace('\\', "/")))
                .collect();
            for s in stale {
                fh_inline.remove(&s);
            }
            if remaining.len() == 1
                && let Some(only_hash) = fh_inline
                    .get(remaining[0].as_str())
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            {
                set_value_preserving_decor(tbl, "base_hash", Value::from(only_hash.as_str()));
                tbl.remove("file_hashes");
            }
        }
    }
    for k in keys_to_remove {
        copied_tbl.remove(&k);
    }
}

/// Validates that `existing_toml` (if non-empty) can accept `[ui.copied.*]` updates before writing
/// component files to disk so malformed manifests never leave untracked files behind.
pub(super) fn validate_manifest_writable(existing_toml: &str) -> Result<(), String> {
    if existing_toml.trim().is_empty() {
        return Ok(());
    }
    let mut doc: DocumentMut = existing_toml
        .parse()
        .map_err(|e| format!("failed to parse existing nativeview.toml: {e}"))?;
    let ui_tbl = ensure_table_mut(
        doc.as_table_mut(),
        "ui",
        "expected `[ui]` to be a TOML table in nativeview.toml",
    )?;
    let _ = ensure_table_mut(
        ui_tbl,
        "copied",
        "expected `[ui.copied]` to be a TOML table in nativeview.toml",
    )?;
    Ok(())
}

fn input_prefers_crlf(text: &str) -> bool {
    let crlf = text.matches("\r\n").count();
    let total_lf = text.matches('\n').count();
    crlf > 0 && crlf >= total_lf - crlf
}

/// Inserts or updates `[ui.copied.<key>]` in `existing_toml` losslessly via [`toml_edit`] so
/// every unrelated section, key order, CRLF/LF line ending, comment, inline header comment (e.g.
/// `[ui.registries] # ours`), and in-section comment is preserved verbatim, prunes any previous
/// `[ui.copied.*]` entry claiming the same file(s), and validates the result with
/// [`NvManifest::parse_toml`].
pub fn upsert_copied_origin_in_toml(
    existing_toml: &str,
    key: &str,
    origin: &CopiedItemOrigin,
) -> Result<String, String> {
    let preserve_crlf = input_prefers_crlf(existing_toml);
    let mut doc: DocumentMut = existing_toml
        .parse()
        .map_err(|e| format!("failed to parse existing nativeview.toml: {e}"))?;

    let ui_tbl = ensure_table_mut(
        doc.as_table_mut(),
        "ui",
        "expected `[ui]` to be a TOML table in nativeview.toml",
    )?;
    let copied_tbl = ensure_table_mut(
        ui_tbl,
        "copied",
        "expected `[ui.copied]` to be a TOML table in nativeview.toml",
    )?;

    prune_claimed_files_from_other_entries(copied_tbl, key, &origin.files);

    if let Some(inline) = copied_tbl
        .get(key)
        .and_then(Item::as_value)
        .and_then(Value::as_inline_table)
        .cloned()
    {
        copied_tbl[key] = Item::Table(inline.into_table());
    }

    if let Some(existing_entry) = copied_tbl.get_mut(key).and_then(Item::as_table_mut) {
        populate_copied_table(existing_entry, origin);
    } else {
        let mut entry = Table::new();
        populate_copied_table(&mut entry, origin);
        copied_tbl.insert(key, Item::Table(entry));
    }

    let mut next = doc.to_string();
    if preserve_crlf {
        next = next.replace("\r\n", "\n").replace('\n', "\r\n");
    }
    NvManifest::parse_toml(&next)
        .map_err(|e| format!("generated invalid nativeview.toml for [ui.copied.{key}]: {e}"))?;
    Ok(next)
}

/// Records `.nativeview/bases/` snapshots and `[ui.copied.<key>]` entries in `nativeview.toml`
/// for items installed by `nv add`, preserving third-party registry source specs and non-default
/// `ui_crate` import prefixes.
pub(super) fn record_added_origins(
    origin_root: &Path,
    ui_crate: &str,
    item_rendered_files: &[(&ResolvedRegistryItem, Vec<(PathBuf, String)>)],
) -> Result<(), String> {
    let manifest_path = origin_root.join("nativeview.toml");
    let mut manifest_toml = if manifest_path.is_file() {
        fs::read_to_string(&manifest_path)
            .map_err(|e| format!("failed to read `{}`: {e}", manifest_path.display()))?
    } else {
        String::new()
    };
    let mut changed_manifest = false;
    for (resolved, files) in item_rendered_files {
        let item = &resolved.item;
        let mut rel_pairs: Vec<(String, &str)> = Vec::with_capacity(files.len());
        for (full, content) in files {
            let Ok(rel) = full.strip_prefix(origin_root) else {
                continue;
            };
            write_base_snapshot(origin_root, content)?;
            rel_pairs.push((rel.to_string_lossy().replace('\\', "/"), content.as_str()));
        }
        if rel_pairs.is_empty() {
            continue;
        }
        let kind = copied_kind_from_registry(item.kind);
        let (crate_name, version, source_spec, recorded_ui_crate) = if resolved.is_builtin {
            let (cn, ver) = match find_recipe(&item.name).map(|r| r.source) {
                Some(RecipeSource::Ui(_)) => ("nativeview-ui".to_owned(), UI_CRATE_VERSION.to_owned()),
                Some(RecipeSource::Block(_)) => {
                    ("nativeview-blocks".to_owned(), UI_CRATE_VERSION.to_owned())
                }
                None => ("nativeview-ui".to_owned(), UI_CRATE_VERSION.to_owned()),
            };
            let uc = (ui_crate != DEFAULT_UI_CRATE).then(|| ui_crate.to_owned());
            (cn, ver, None, uc)
        } else {
            let cn = resolved
                .spec
                .strip_prefix('@')
                .and_then(|rest| rest.split_once('/'))
                .map(|(ns, _)| format!("@{ns}"))
                .unwrap_or_else(|| "registry".to_owned());
            (
                cn,
                item.schema_version.to_string(),
                Some(resolved.spec.clone()),
                None,
            )
        };
        let key = copied_key_for_origin(kind, &item.name, source_spec.as_deref());
        let pair_refs: Vec<(&str, &str)> = rel_pairs
            .iter()
            .map(|(p, c)| (p.as_str(), *c))
            .collect();
        let origin = build_copied_origin_full(
            crate_name,
            version,
            &item.name,
            kind,
            &pair_refs,
            source_spec,
            recorded_ui_crate,
        );
        manifest_toml = upsert_copied_origin_in_toml(&manifest_toml, &key, &origin)?;
        changed_manifest = true;
    }
    if changed_manifest {
        fs::write(&manifest_path, &manifest_toml)
            .map_err(|e| format!("failed to write `{}`: {e}", manifest_path.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upsert_copied_origin_preserves_existing_sections_and_replaces_in_place() {
        let initial = "# App manifest\n[app]\nname = \"Demo\"\n\n[ui]\ndir = \"src/ui\"\n";
        let origin1 = build_copied_origin(
            "nativeview-ui",
            "0.1.0",
            "button",
            CopiedItemKind::Component,
            &[("src/ui/button.rs", "fn v1() {}\n")],
        );
        let toml1 = upsert_copied_origin_in_toml(initial, "button", &origin1).unwrap();
        assert!(toml1.starts_with("# App manifest\n[app]\nname = \"Demo\"\n"));
        let parsed1 = NvManifest::parse_toml(&toml1).unwrap();
        let entry1 = parsed1.ui.unwrap().copied.remove("button").unwrap();
        assert_eq!(entry1.version, "0.1.0");
        assert_eq!(entry1.files, vec!["src/ui/button.rs"]);

        let origin2 = build_copied_origin(
            "nativeview-ui",
            "0.2.0",
            "button",
            CopiedItemKind::Component,
            &[("src/ui/button.rs", "fn v2() {}\n")],
        );
        let toml2 = upsert_copied_origin_in_toml(&toml1, "button", &origin2).unwrap();
        assert_eq!(toml2.matches("[ui.copied.button]").count(), 1);
        let parsed2 = NvManifest::parse_toml(&toml2).unwrap();
        let entry2 = parsed2.ui.unwrap().copied.remove("button").unwrap();
        assert_eq!(entry2.version, "0.2.0");
        assert_ne!(entry2.base_hash, entry1.base_hash);
    }

    #[test]
    fn copied_key_normalizes_pascal_and_kebab_names() {
        assert_eq!(copied_key_for_item(CopiedItemKind::Component, "button"), "button");
        assert_eq!(copied_key_for_item(CopiedItemKind::Block, "auth-card"), "auth_card");
        assert_eq!(
            copied_key_for_item(CopiedItemKind::Recipe, "ButtonRecipe"),
            "button_recipe"
        );
        assert_eq!(
            copied_key_for_item(CopiedItemKind::Recipe, "DropdownMenuRecipe"),
            "dropdown_menu_recipe"
        );
        assert_eq!(
            copied_key_for_origin(CopiedItemKind::Component, "button", Some("@acme/button")),
            "acme__button"
        );
    }

    #[test]
    fn upsert_copied_origin_preserves_inline_header_comments_and_table_comments() {
        let initial = "\
# Top comment
[app]
name = \"Demo\"

[ui]
dir = \"src/ui\"

# Keep this comment before copied button
[ui.copied.button] # button comment
crate = \"nativeview-ui\"
version = \"0.1.0\"
item = \"button\"
kind = \"component\"
base_hash = \"0123456789abcdef\"
files = [\"src/ui/button.rs\"]

# Keep this comment before registries
[ui.registries] # ours
\"@acme\" = \"./registry\"
";
        let origin2 = build_copied_origin_full(
            "nativeview-ui",
            "0.2.0",
            "button",
            CopiedItemKind::Component,
            &[("src/ui/button.rs", "fn v2() {}\n")],
            None,
            Some("nativeview::ui".to_owned()),
        );
        let updated = upsert_copied_origin_in_toml(initial, "button", &origin2).unwrap();
        assert!(updated.contains("[ui.registries] # ours"), "{updated}");
        assert!(updated.contains("\"@acme\" = \"./registry\""), "{updated}");
        assert!(updated.contains("# Keep this comment before registries"), "{updated}");
        assert!(updated.contains("# Keep this comment before copied button"), "{updated}");
        assert!(updated.contains("[ui.copied.button] # button comment"), "{updated}");
        let parsed = NvManifest::parse_toml(&updated).unwrap();
        let ui = parsed.ui.unwrap();
        assert!(ui.registries.contains_key("@acme"));
        let btn = ui.copied.get("button").unwrap();
        assert_eq!(btn.version, "0.2.0");
        assert_eq!(btn.ui_crate.as_deref(), Some("nativeview::ui"));
    }
}
