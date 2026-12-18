//! Permanent `[INV:core-tables-minimal-box-set]` mechanical lock (Slice M6-4b).
//!
//! Locks `nativeview_tables::tables::CORE_TABLE_DESCS` and all production `#[derive(NvTable)]` /
//! `#[nv_table(name = ...)]` items under `packages/core/` to the exact 15 universal per-node core
//! box, style, typography, interaction, drag-drop, accessibility, scroll, overlay, and
//! shared-transition tables. Any optional capability or component table must live in its own crate
//! under `packages/modules/*`.

use std::collections::BTreeSet;

use syn::visit::{self, Visit};

use crate::{is_cfg_test_attr, is_self_invariant_file, line_at, RepoIndex, Violation, CODEGEN_FIXTURES_DIR};

const CORE_TABLES_MOD_PATH: &str = "packages/core/tables/src/tables/mod.rs";
const INTERACTION_TABLE_PATH: &str = "packages/core/tables/src/tables/interaction.rs";

/// Locked word count for `nativeview_tables::tables::Interaction` (`[INV:interaction-zero-word-growth]`).
pub const INTERACTION_LOCKED_WORDS: usize = 5;

/// Locked byte size for `nativeview_tables::interaction::InteractionState` (`u32`).
pub const INTERACTION_STATE_LOCKED_BYTES: usize = 4;

/// Exact locked set of 15 universal core table names in `nativeview_tables::tables::CORE_TABLE_DESCS`.
pub const CORE_BOX_TABLE_NAMES: &[&str] = &[
    "nv.layout",
    "nv.grid",
    "nv.grid_item",
    "nv.visual",
    "nv.typography",
    "nv.text",
    "nv.transform",
    "nv.responsive",
    "nv.interaction",
    "nv.drag_drop",
    "nv.accessibility",
    "nv.debug_id",
    "nv.scroll",
    "nv.overlay",
    "nv.shared_transition",
];

/// One production `#[derive(NvTable)]` / `#[nv_table(...)]` item discovered in a Rust AST.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NvTableDef {
    pub struct_name: String,
    pub table_name: Option<String>,
    pub line: usize,
    pub has_derive: bool,
    pub has_attr: bool,
}

fn inspect_nv_table_attrs(attrs: &[syn::Attribute]) -> (bool, bool, Option<String>) {
    let mut has_derive = false;
    let mut has_attr = false;
    let mut table_name = None;

    for attr in attrs {
        if attr.path().is_ident("derive") {
            let _ = attr.parse_nested_meta(|meta| {
                if meta.path.segments.last().is_some_and(|s| s.ident == "NvTable") {
                    has_derive = true;
                }
                Ok(())
            });
        } else if attr
            .path()
            .segments
            .last()
            .is_some_and(|s| s.ident == "nv_table")
        {
            has_attr = true;
            let _ = attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("name") {
                    let lit: syn::LitStr = meta.value()?.parse()?;
                    table_name = Some(lit.value());
                } else if meta.input.peek(syn::Token![=]) {
                    let _eq: syn::Token![=] = meta.input.parse()?;
                    while !meta.input.is_empty() && !meta.input.peek(syn::Token![,]) {
                        let _tt: proc_macro2::TokenTree = meta.input.parse()?;
                    }
                } else if meta.input.peek(syn::token::Paren) {
                    let _inner;
                    syn::parenthesized!(_inner in meta.input);
                }
                Ok(())
            });
        }
    }

    (has_derive, has_attr, table_name)
}

/// Extracts every non-`#[cfg(test)]` item carrying `#[derive(NvTable)]` or `#[nv_table(...)]`
/// from a parsed Rust file AST.
pub fn extract_nv_table_defs_ast(ast: &syn::File) -> Vec<NvTableDef> {
    if is_cfg_test_attr(&ast.attrs) {
        return Vec::new();
    }
    struct TableDefScan {
        defs: Vec<NvTableDef>,
    }
    impl TableDefScan {
        fn record(&mut self, ident: &syn::Ident, attrs: &[syn::Attribute]) {
            if is_cfg_test_attr(attrs) {
                return;
            }
            let (has_derive, has_attr, table_name) = inspect_nv_table_attrs(attrs);
            if has_derive || has_attr {
                self.defs.push(NvTableDef {
                    struct_name: ident.to_string(),
                    table_name,
                    line: ident.span().start().line,
                    has_derive,
                    has_attr,
                });
            }
        }
    }
    impl<'ast> Visit<'ast> for TableDefScan {
        fn visit_item_mod(&mut self, node: &'ast syn::ItemMod) {
            if is_cfg_test_attr(&node.attrs) {
                return;
            }
            visit::visit_item_mod(self, node);
        }
        fn visit_item_fn(&mut self, node: &'ast syn::ItemFn) {
            if is_cfg_test_attr(&node.attrs) {
                return;
            }
            visit::visit_item_fn(self, node);
        }
        fn visit_item_impl(&mut self, node: &'ast syn::ItemImpl) {
            if is_cfg_test_attr(&node.attrs) {
                return;
            }
            visit::visit_item_impl(self, node);
        }
        fn visit_item_struct(&mut self, node: &'ast syn::ItemStruct) {
            self.record(&node.ident, &node.attrs);
        }
        fn visit_item_enum(&mut self, node: &'ast syn::ItemEnum) {
            self.record(&node.ident, &node.attrs);
        }
    }
    let mut scan = TableDefScan { defs: Vec::new() };
    scan.visit_file(ast);
    scan.defs
}

/// Discovers every production `#[derive(NvTable)]` / `#[nv_table(...)]` item under `root`
/// (e.g. `"packages/core"` or `"packages/modules"`) using `idx.parse_rust`.
pub fn discover_nv_tables_under(idx: &RepoIndex, root: &str) -> Vec<(String, NvTableDef)> {
    let mut found = Vec::new();
    for rel in idx.rs_files_under(root) {
        if !idx.is_production_source(&rel)
            || is_self_invariant_file(&rel)
            || rel.starts_with(CODEGEN_FIXTURES_DIR)
        {
            continue;
        }
        let Some(raw) = idx.read_text(&rel) else {
            continue;
        };
        if !raw.contains("NvTable") && !raw.contains("nv_table") {
            continue;
        }
        let Some(parsed) = idx.parse_rust(&rel) else {
            continue;
        };
        for def in extract_nv_table_defs_ast(&parsed.ast) {
            found.push((rel.clone(), def));
        }
    }
    found
}

/// Enforces `[INV:core-tables-minimal-box-set]` against both live `CORE_TABLE_DESCS` and every
/// production `.rs` file under `packages/core/`.
pub fn check_core_tables_minimal_box_set(idx: &RepoIndex) -> Vec<Violation> {
    let names: Vec<&str> = nativeview_tables::tables::CORE_TABLE_DESCS
        .iter()
        .map(|d| d.name)
        .collect();
    let mut violations = validate_core_table_names(&names);
    let discovered = discover_nv_tables_under(idx, "packages/core");
    violations.extend(validate_discovered_core_tables(&discovered, |rel| idx.read_text(rel)));
    violations
}

/// Validates every AST-discovered production `NvTable` definition under `packages/core/` against
/// [`CORE_BOX_TABLE_NAMES`].
pub fn validate_discovered_core_tables(
    discovered: &[(String, NvTableDef)],
    read: impl Fn(&str) -> Option<String>,
) -> Vec<Violation> {
    let expected: BTreeSet<&str> = CORE_BOX_TABLE_NAMES.iter().copied().collect();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut violations = Vec::new();

    for (rel, def) in discovered {
        let snippet = read(rel)
            .map(|raw| line_at(&raw, def.line).to_string())
            .unwrap_or_else(|| def.struct_name.clone());
        match def.table_name.as_deref() {
            Some(name) => {
                if !expected.contains(name) {
                    violations.push(Violation::new(
                        rel,
                        def.line,
                        snippet,
                        format!(
                            "Stray NvTable `{}` (`{name}`) defined in production code under `packages/core/` ([INV:core-tables-minimal-box-set]); move capability tables to `packages/modules/<cap>/`",
                            def.struct_name
                        ),
                    ));
                } else if !seen.insert(name.to_string()) {
                    violations.push(Violation::new(
                        rel,
                        def.line,
                        snippet,
                        format!(
                            "Duplicate core NvTable definition `{}` (`{name}`) under `packages/core/` ([INV:core-tables-minimal-box-set])",
                            def.struct_name
                        ),
                    ));
                }
            }
            None => {
                violations.push(Violation::new(
                    rel,
                    def.line,
                    snippet,
                    format!(
                        "Stray `#[derive(NvTable)]` item `{}` without a core `#[nv_table(name = ...)]` under `packages/core/` ([INV:core-tables-minimal-box-set])",
                        def.struct_name
                    ),
                ));
            }
        }
    }

    for &req in CORE_BOX_TABLE_NAMES {
        if !seen.contains(req) {
            violations.push(Violation::new(
                CORE_TABLES_MOD_PATH,
                0,
                req,
                format!(
                    "Expected core table `{req}` was not discovered in production Rust source under `packages/core/` ([INV:core-tables-minimal-box-set])"
                ),
            ));
        }
    }

    violations
}

/// Validates a slice of core table names against [`CORE_BOX_TABLE_NAMES`].
pub fn validate_core_table_names(names: &[&str]) -> Vec<Violation> {
    let expected: BTreeSet<&str> = CORE_BOX_TABLE_NAMES.iter().copied().collect();
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut violations = Vec::new();

    for &name in names {
        if !seen.insert(name) {
            violations.push(Violation::new(
                CORE_TABLES_MOD_PATH,
                0,
                name,
                format!(
                    "Duplicate core table `{name}` in CORE_TABLE_DESCS ([INV:core-tables-minimal-box-set])"
                ),
            ));
        }
        if !expected.contains(name) {
            violations.push(Violation::new(
                CORE_TABLES_MOD_PATH,
                0,
                name,
                format!(
                    "Non-universal table `{name}` is forbidden in CORE_TABLE_DESCS ([INV:core-tables-minimal-box-set]); move capability tables to `packages/modules/<cap>/`"
                ),
            ));
        }
    }

    for &req in CORE_BOX_TABLE_NAMES {
        if !seen.contains(req) {
            violations.push(Violation::new(
                CORE_TABLES_MOD_PATH,
                0,
                req,
                format!(
                    "Missing universal core table `{req}` from CORE_TABLE_DESCS ([INV:core-tables-minimal-box-set])"
                ),
            ));
        }
    }

    violations
}

/// Enforces `[INV:interaction-zero-word-growth]` against live `Interaction::DESC` and
/// `InteractionState` layout.
pub fn check_interaction_zero_word_growth() -> Vec<Violation> {
    use nativeview_store::NvTable;
    let desc = nativeview_tables::tables::Interaction::DESC;
    validate_interaction_layout(
        desc.defaults.len(),
        desc.words(),
        core::mem::size_of::<nativeview_tables::interaction::InteractionState>(),
    )
}

/// Pure validation helper for `[INV:interaction-zero-word-growth]`.
pub fn validate_interaction_layout(
    defaults_len: usize,
    words: usize,
    state_size_bytes: usize,
) -> Vec<Violation> {
    let mut violations = Vec::new();
    if defaults_len != INTERACTION_LOCKED_WORDS {
        violations.push(Violation::new(
            INTERACTION_TABLE_PATH,
            0,
            format!("Interaction::DESC.defaults.len() == {defaults_len}"),
            format!(
                "`Interaction::DESC.defaults.len()` must remain exactly {INTERACTION_LOCKED_WORDS} words (got {defaults_len}) ([INV:interaction-zero-word-growth])"
            ),
        ));
    }
    if words != INTERACTION_LOCKED_WORDS {
        violations.push(Violation::new(
            INTERACTION_TABLE_PATH,
            0,
            format!("Interaction::DESC.words() == {words}"),
            format!(
                "`Interaction::DESC.words()` must remain exactly {INTERACTION_LOCKED_WORDS} words (got {words}) ([INV:interaction-zero-word-growth])"
            ),
        ));
    }
    if state_size_bytes != INTERACTION_STATE_LOCKED_BYTES {
        violations.push(Violation::new(
            "packages/core/tables/src/interaction.rs",
            0,
            format!("size_of::<InteractionState>() == {state_size_bytes}"),
            format!(
                "`InteractionState` must remain {INTERACTION_STATE_LOCKED_BYTES} bytes (`u32`) to preserve StateRules wire compatibility (got {state_size_bytes}) ([INV:interaction-zero-word-growth])"
            ),
        ));
    }
    violations
}

#[cfg(test)]
mod tests {
    use super::{
        check_interaction_zero_word_growth, extract_nv_table_defs_ast, validate_core_table_names,
        validate_discovered_core_tables, validate_interaction_layout, NvTableDef,
        CORE_BOX_TABLE_NAMES, INTERACTION_LOCKED_WORDS, INTERACTION_STATE_LOCKED_BYTES,
    };

    #[test]
    fn interaction_zero_word_growth_rejects_word_or_state_growth() {
        assert!(check_interaction_zero_word_growth().is_empty());
        assert!(validate_interaction_layout(
            INTERACTION_LOCKED_WORDS,
            INTERACTION_LOCKED_WORDS,
            INTERACTION_STATE_LOCKED_BYTES
        )
        .is_empty());
        let v_words = validate_interaction_layout(6, 6, 4);
        assert_eq!(v_words.len(), 2);
        assert!(v_words[0].reason.contains("[INV:interaction-zero-word-growth]"));
        let v_state = validate_interaction_layout(5, 5, 8);
        assert_eq!(v_state.len(), 1);
        assert!(v_state[0].reason.contains("InteractionState"));
    }

    #[test]
    fn live_core_table_descs_matches_exact_15_universal_tables() {
        assert_eq!(CORE_BOX_TABLE_NAMES.len(), 15);
        let live: Vec<&str> = nativeview_tables::tables::CORE_TABLE_DESCS
            .iter()
            .map(|d| d.name)
            .collect();
        let violations = validate_core_table_names(&live);
        assert!(
            violations.is_empty(),
            "live CORE_TABLE_DESCS drifted from exact 15 universal tables: {violations:#?}"
        );
    }

    #[test]
    fn rejects_extra_missing_or_duplicate_core_tables() {
        let mut extra = CORE_BOX_TABLE_NAMES.to_vec();
        extra.push("nv.table_semantics");
        let v_extra = validate_core_table_names(&extra);
        assert_eq!(v_extra.len(), 1);
        assert!(v_extra[0].reason.contains("nv.table_semantics"));

        let mut missing = CORE_BOX_TABLE_NAMES.to_vec();
        missing.retain(|&n| n != "nv.scroll");
        let v_missing = validate_core_table_names(&missing);
        assert_eq!(v_missing.len(), 1);
        assert!(v_missing[0].reason.contains("nv.scroll"));

        let mut dup = CORE_BOX_TABLE_NAMES.to_vec();
        dup.push("nv.layout");
        let v_dup = validate_core_table_names(&dup);
        assert_eq!(v_dup.len(), 1);
        assert!(v_dup[0].reason.contains("Duplicate"));
    }

    #[test]
    fn ast_discovery_catches_stray_nv_table_in_core_and_skips_cfg_test() {
        let src = r#"
#[derive(NvTable)]
#[nv_table(name = "nv.stray", storage = "sparse", flags = "publish")]
pub struct Stray {
    pub x: u32,
}

#[derive(crate::NvTable)]
#[nv_table(
    name = "nv.stray_multi",
    storage = "sparse",
    events = nativeview_abi::ScrollEvent,
    inherited
)]
pub struct StrayMulti {
    pub y: u32,
}

#[cfg(test)]
mod tests {
    #[derive(NvTable)]
    #[nv_table(name = "test.ignored", storage = "sparse")]
    struct TestOnly {
        v: u32,
    }
}
"#;
        let ast = syn::parse_file(src).expect("parse synthetic core file");
        let defs = extract_nv_table_defs_ast(&ast);
        assert_eq!(defs.len(), 2, "must ignore #[cfg(test)] items: {defs:#?}");
        assert_eq!(defs[0].struct_name, "Stray");
        assert_eq!(defs[0].table_name.as_deref(), Some("nv.stray"));
        assert_eq!(defs[1].struct_name, "StrayMulti");
        assert_eq!(defs[1].table_name.as_deref(), Some("nv.stray_multi"));

        let mut all_defs: Vec<(String, NvTableDef)> = CORE_BOX_TABLE_NAMES
            .iter()
            .enumerate()
            .map(|(i, &name)| {
                (
                    "packages/core/tables/src/tables/layout.rs".to_string(),
                    NvTableDef {
                        struct_name: format!("Core{i}"),
                        table_name: Some(name.to_string()),
                        line: i + 1,
                        has_derive: true,
                        has_attr: true,
                    },
                )
            })
            .collect();
        all_defs.push((
            "packages/core/tables/src/tables/stray.rs".to_string(),
            defs[0].clone(),
        ));
        let violations = validate_discovered_core_tables(&all_defs, |_| Some(src.to_string()));
        assert_eq!(violations.len(), 1, "expected stray violation: {violations:#?}");
        assert!(violations[0].reason.contains("nv.stray"));
        assert_eq!(violations[0].path, "packages/core/tables/src/tables/stray.rs");
    }
}
