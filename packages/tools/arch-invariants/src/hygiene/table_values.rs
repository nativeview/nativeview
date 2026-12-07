//! `[INV:generated-table-values]`: no hand-written owned mirror of an `NvTable` schema.
//!
//! `#[derive(NvTable)]` emits `<Table>Value` (owned fields, `Default` from the table's default
//! words, bitwise-float `PartialEq`, `write(tx, node)`). A hand-written struct carrying exactly a
//! table's field names in the same crate is the mirror it replaced: a field added to the table
//! but forgotten there is silently never written. Only production tables count (a test-only
//! table named `{ width, height }` says nothing about a geometry `Size`), only derived value
//! types count as mirrors (a modifier holding one reactive prop per field is not one), and
//! tables with fewer than two fields are skipped (a lone field name is too common).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, LazyLock};

use syn::{Fields, Item};

use crate::source::memo::ContentMemo;
use crate::{RepoIndex, Violation};

const ROOTS: &[&str] = &["packages", "examples", "hosts"];

/// Known mirrors still to migrate onto the generated value: `(file, struct)`. Shrink-only: an
/// entry that no longer violates fails, so a migration must delete its row.
///
/// - `Transform2D`: `#[repr(C)]` sanitizing affine math type used by ~50 files; becomes
///   `TransformValue` plus inherent math helpers.
/// - `AdaptivePaintSpec`: `TypedStyle` extension with per-channel partial writes over
///   `ColorRgba` (the table stores `Rgba`); becomes `AdaptivePaintValue`.
pub const PENDING_TABLE_MIRRORS: &[(&str, &str)] = &[
    ("packages/core/tables/src/transform.rs", "Transform2D"),
    ("packages/modules/adaptive-paint/src/lib.rs", "AdaptivePaintSpec"),
];

#[derive(Clone)]
struct Named {
    file: String,
    line: usize,
    ident: String,
    fields: BTreeSet<String>,
    table: bool,
    derived: bool,
    test: bool,
}

static STRUCTS_MEMO: LazyLock<ContentMemo<bool, Arc<[Named]>>> = LazyLock::new(ContentMemo::new);

fn extract_named_structs(rel: &str, raw: &str, test: bool) -> Arc<[Named]> {
    if !raw.contains("struct") {
        return Arc::from([]);
    }
    let cached = STRUCTS_MEMO.get_or_insert(test, raw, || {
        let Ok(ast) = syn::parse_file(raw) else {
            return Arc::from([]);
        };
        let mut out = Vec::new();
        collect(&ast.items, "", test, &mut out);
        Arc::from(out)
    });
    if cached.is_empty() {
        return cached;
    }
    let stamped: Vec<Named> = cached
        .iter()
        .map(|s| Named { file: rel.to_owned(), ..s.clone() })
        .collect();
    Arc::from(stamped)
}

/// One Rust source of a crate: `(path, text, is test tooling)`.
pub type CrateFile = (String, String, bool);

/// Crate directory of `rel`: the nearest ancestor holding a `Cargo.toml`.
fn crate_dir(idx: &RepoIndex, rel: &str) -> Option<String> {
    let mut dir = rel;
    while let Some((parent, _)) = dir.rsplit_once('/') {
        if idx.is_file(&format!("{parent}/Cargo.toml")) {
            return Some(parent.to_owned());
        }
        dir = parent;
    }
    None
}

fn derives_nv_table(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|a| {
        a.path().is_ident("derive")
            && a.parse_args_with(syn::punctuated::Punctuated::<syn::Path, syn::Token![,]>::parse_terminated)
                .is_ok_and(|paths| paths.iter().any(|p| p.segments.last().is_some_and(|s| s.ident == "NvTable")))
    })
}

fn collect(items: &[Item], file: &str, test: bool, out: &mut Vec<Named>) {
    for item in items {
        match item {
            Item::Struct(s) => {
                let Fields::Named(named) = &s.fields else { continue };
                let fields: BTreeSet<String> =
                    named.named.iter().filter_map(|f| f.ident.as_ref().map(ToString::to_string)).collect();
                out.push(Named {
                    file: file.to_owned(),
                    line: s.ident.span().start().line,
                    ident: s.ident.to_string(),
                    fields,
                    table: derives_nv_table(&s.attrs),
                    derived: s.attrs.iter().any(|a| a.path().is_ident("derive")),
                    test,
                });
            }
            Item::Mod(m) => {
                if let Some((_, inner)) = &m.content {
                    collect(inner, file, test || crate::is_cfg_test_attr(&m.attrs), out);
                }
            }
            _ => {}
        }
    }
}

/// Pure core over each crate's sources (keyed by crate), skipping [`PENDING_TABLE_MIRRORS`]
/// and failing on pending rows that no longer violate.
pub fn table_value_mirrors(crates: &BTreeMap<String, Vec<CrateFile>>, pending: &[(&str, &str)]) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut pending_hit = BTreeSet::new();
    for files in crates.values() {
        if !files.iter().any(|(_, raw, test)| !*test && raw.contains("NvTable")) {
            continue;
        }
        let mut structs = Vec::new();
        for (rel, raw, test) in files {
            structs.extend(extract_named_structs(rel, raw, *test).iter().cloned());
        }
        for table in structs.iter().filter(|s| s.table && !s.test && s.fields.len() >= 2) {
            for mirror in structs.iter().filter(|s| !s.table && s.derived && s.fields == table.fields) {
                if let Some(p) = pending.iter().find(|(f, i)| *f == mirror.file && *i == mirror.ident) {
                    pending_hit.insert(*p);
                    continue;
                }
                violations.push(Violation::new(
                    &mirror.file,
                    mirror.line,
                    format!("struct {}", mirror.ident),
                    format!(
                        "`{}` hand-mirrors the fields of `#[derive(NvTable)] {}`; use the generated `{}Value` (`write`, `Default`, `PartialEq`) and put domain helpers in an inherent impl ([INV:generated-table-values])",
                        mirror.ident, table.ident, table.ident
                    ),
                ));
            }
        }
    }
    for (file, ident) in pending.iter().filter(|p| !pending_hit.contains(*p)) {
        violations.push(Violation::new(
            *file,
            0,
            *ident,
            format!("`{ident}` no longer mirrors an NvTable here: delete its `PENDING_TABLE_MIRRORS` row ([INV:generated-table-values])"),
        ));
    }
    violations
}

/// Enforces `[INV:generated-table-values]` over every Rust crate under `packages/`, `examples/`,
/// and `hosts/` that declares an `NvTable`.
pub fn check_no_hand_written_table_values(idx: &RepoIndex) -> Vec<Violation> {
    let mut crates: BTreeMap<String, Vec<CrateFile>> = BTreeMap::new();
    let mut table_crates = BTreeSet::new();
    for rel in ROOTS.iter().flat_map(|root| idx.rs_files_under(root)) {
        let Some(raw) = idx.read_text(&rel) else { continue };
        let Some(dir) = crate_dir(idx, &rel) else { continue };
        if raw.contains("NvTable") {
            table_crates.insert(dir.clone());
        }
        let test = idx.is_test_tooling(&rel);
        crates.entry(dir).or_default().push((rel, raw, test));
    }
    crates.retain(|dir, _| table_crates.contains(dir));
    table_value_mirrors(&crates, PENDING_TABLE_MIRRORS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_with(files: &[(&str, &str, bool)], pending: &[(&str, &str)]) -> Vec<Violation> {
        let files = files.iter().map(|(p, s, t)| ((*p).to_owned(), (*s).to_owned(), *t)).collect();
        table_value_mirrors(&BTreeMap::from([("c".to_owned(), files)]), pending)
    }

    fn run(src: &str) -> Vec<Violation> {
        run_with(&[("c/src/lib.rs", src, false)], &[])
    }

    const TABLE: &str = "#[derive(NvTable)] #[nv_table(name = \"t\")] pub struct Toggle { #[effect(paint)] pub checked: bool, #[effect(paint)] pub label: Str }";

    #[test]
    fn flags_exact_derived_field_mirror_and_ignores_others() {
        let v = run(&format!("{TABLE} #[derive(Clone)] pub struct ToggleRow {{ pub label: String, pub checked: bool }}"));
        assert_eq!(v.len(), 1, "{v:?}");
        assert!(v[0].reason.contains("ToggleValue"), "{}", v[0].reason);
        // Nested modules are scanned too.
        assert_eq!(run(&format!("{TABLE} mod m {{ #[derive(Default)] struct Mirror {{ checked: bool, label: String }} }}")).len(), 1);
        // A strict subset / superset, a one-field table, or a non-derived holder is not a mirror.
        assert!(run(&format!("{TABLE} #[derive(Clone)] pub struct Partial {{ pub checked: bool }}")).is_empty());
        assert!(run(&format!("{TABLE} #[derive(Clone)] pub struct Extra {{ pub checked: bool, pub label: String, pub x: u8 }}")).is_empty());
        assert!(run(&format!("{TABLE} pub struct Modifier {{ checked: Prop<bool>, label: TextProp }}")).is_empty());
        assert!(run("#[derive(NvTable)] struct One { #[effect(paint)] v: f32 } #[derive(Clone)] struct Other { v: f32 }").is_empty());
        // Path-qualified derive still counts as the table itself.
        assert!(run("#[derive(Debug, nativeview_store::NvTable)] struct T { a: u8, b: u8 }").is_empty());
        // Whitespace/newlines after `struct` must not bypass the pre-filter.
        let v_nl = run(&format!("{TABLE} #[derive(Clone)] pub struct\nToggleNl {{ pub label: String, pub checked: bool }}"));
        assert_eq!(v_nl.len(), 1, "{v_nl:?}");
    }

    #[test]
    fn test_only_tables_are_ignored_and_pending_rows_must_stay_live() {
        let mirror = "#[derive(Clone, Copy)] pub struct Size { pub checked: bool, pub label: u8 }";
        // A table in test tooling or a `#[cfg(test)]` module does not claim production field names.
        assert!(run_with(&[("c/tests/t.rs", TABLE, true), ("c/src/lib.rs", mirror, false)], &[]).is_empty());
        assert!(run(&format!("#[cfg(test)] mod tests {{ {TABLE} }} {mirror}")).is_empty());
        // A pending row silences exactly its mirror and fails once the mirror is gone.
        let pending = [("c/src/lib.rs", "Size")];
        assert!(run_with(&[("c/src/lib.rs", &format!("{TABLE} {mirror}"), false)], &pending).is_empty());
        let stale = run_with(&[("c/src/lib.rs", TABLE, false)], &pending);
        assert_eq!(stale.len(), 1, "{stale:?}");
        assert!(stale[0].reason.contains("PENDING_TABLE_MIRRORS"), "{}", stale[0].reason);
    }
}
