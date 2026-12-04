//! Permanent `[INV:no-table-semantics-in-core-or-backends]` mechanical guard (Slice M6-4b).
//!
//! Now that `TableSemantics`, `AriaSortDirection`, `TableSortDirection`, `ALL_TABLE_SEMANTICS_ATTRS`,
//! and `TableSemanticsWebSystem` live exclusively in `packages/modules/accessibility/*`, this guard
//! enforces zero tolerance for NVE table-semantics symbols, definitions, or table keys in
//! production source under `packages/core/**` and `packages/backends/**` across every language.
//!
//! Legitimate non-TableSemantics identifiers (`Accessibility`, `AriaRole::Table`, `AriaRole::Row`,
//! `AriaRole::ColumnHeader`, `AriaRole::RowHeader`, `AriaRole::Cell`, `AriaRole::Grid`) remain
//! allowed without false positives.

use super::eviction::{run_eviction_check, scan_eviction_source, EvictionSpec};
use crate::{RepoIndex, Violation};

const SPEC: EvictionSpec = EvictionSpec {
    inv_id: "no-table-semantics-in-core-or-backends",
    capability: "TableSemantics",
    owner_hint: "packages/modules/accessibility/*",
    exact_idents: &[
        "TableSemantics",
        "TableSemanticsRef",
        "TableSemanticsMut",
        "TableSemanticsTable",
        "AriaSortDirection",
        "TableSortDirection",
        "ALL_TABLE_SEMANTICS_ATTRS",
        "TableSemanticsWebSystem",
        "NVE_TABLE_TABLE_SEMANTICS",
        "NveTableSemantics",
        "NveAriaSortDirection",
        "NveAccessibilityTables",
        "nveAccessibilityTables",
        "NVE_ACCESSIBILITY_TABLES",
        "table_semantics",
        "table_semantics_nodes",
        "nve_accessibility",
        "nve_accessibility_web",
    ],
    ident_prefixes: &[
        "NVE_TABLE_TABLE_SEMANTICS_",
        "NVE_ARIA_SORT_DIRECTION_",
    ],
    qualified_spells: &[
        "NveTables.TableSemantics",
        "NveTables.Values.AriaSortDirection",
    ],
    string_keys: &[
        "\"nve.table_semantics\"",
        "'nve.table_semantics'",
        "nve/accessibility/",
    ],
    rust_item_names: &["TableSemantics", "AriaSortDirection", "TableSortDirection"],
    rust_mod_names: &["table_semantics"],
    non_rust_type_names: &["TableSemantics", "AriaSortDirection"],
    enum_variants: &[],
};

/// Enforces `[INV:no-table-semantics-in-core-or-backends]` over every tracked production source
/// file under `packages/core/` and `packages/backends/`.
pub fn check_no_table_semantics_in_core_or_backends(idx: &RepoIndex) -> Vec<Violation> {
    run_eviction_check(idx, &SPEC)
}

/// Scans one production source file (any language supported by `source_lexer`) for evicted NVE
/// table-semantics symbols, table keys, or definitions.
pub fn scan_table_semantics_eviction_source(rel: &str, raw: &str, out: &mut Vec<Violation>) {
    scan_eviction_source(&SPEC, rel, raw, out);
}

#[cfg(test)]
mod tests {
    use super::scan_table_semantics_eviction_source;

    fn scan(rel: &str, src: &str) -> Vec<String> {
        let mut out = Vec::new();
        scan_table_semantics_eviction_source(rel, src, &mut out);
        out.into_iter().map(|v| v.reason).collect()
    }

    #[test]
    fn catches_table_semantics_definitions_symbols_keys_and_generated_consts() {
        for (rel, snippet) in [
            (
                "packages/core/tables/src/tables/table_semantics.rs",
                "pub struct TableSemantics { pub row_count: u32 }",
            ),
            (
                "packages/core/tables/src/tables/mod.rs",
                "pub mod table_semantics;",
            ),
            (
                "packages/core/tables/src/tables/interaction.rs",
                "pub enum AriaSortDirection { None = 0, Ascending = 1 }",
            ),
            (
                "packages/core/tables/src/tables/interaction.rs",
                "pub type TableSortDirection = u8;",
            ),
            (
                "packages/backends/web/src/aria.rs",
                "const KEY: &str = \"nve.table_semantics\";",
            ),
            (
                "packages/backends/web/src/aria.rs",
                "pub use nve_accessibility::ALL_TABLE_SEMANTICS_ATTRS;",
            ),
            (
                "packages/backends/web/src/lib.rs",
                "struct S { table_semantics_nodes: usize }",
            ),
            (
                "packages/backends/gtk/NveGtkA11y.cpp",
                "uint64_t k = NVE_TABLE_TABLE_SEMANTICS_KEY;",
            ),
            (
                "packages/backends/apple/NveAppleA11y.mm",
                "uint8_t s = NVE_ARIA_SORT_DIRECTION_ASCENDING;",
            ),
            (
                "packages/backends/swiftui/Sources/NveSwiftUI/NveA11y.swift",
                "let t = NveTables.TableSemantics.key",
            ),
            (
                "packages/backends/flutter/lib/src/a11y.dart",
                "const key = 'nve.table_semantics';",
            ),
            (
                "packages/backends/flutter/lib/src/a11y.dart",
                "final key = TableSemanticsTable.key;",
            ),
            (
                "packages/core/host-dart/lib/src/tables.dart",
                "final t = nveAccessibilityTables;",
            ),
            (
                "packages/core/host-ts/src/tables.ts",
                "export const t = NVE_ACCESSIBILITY_TABLES;",
            ),
            (
                "packages/backends/android/src/main/java/dev/nve/android/A11y.java",
                "long k = NveAccessibilityTables.TABLE_SEMANTICS;",
            ),
            (
                "packages/backends/gtk/src/a11y.cpp",
                "#include <nve/accessibility/nve_accessibility_tables.generated.h>",
            ),
        ] {
            assert!(
                !scan(rel, snippet).is_empty(),
                "expected violation for {rel}: {snippet}"
            );
        }
    }

    #[test]
    fn allows_core_accessibility_table_roles_and_comments() {
        for (rel, snippet) in [
            (
                "packages/core/tables/src/tables/interaction.rs",
                "pub enum AriaRole { Table = 15, Row = 16, ColumnHeader = 17, RowHeader = 18, Cell = 19 }\n// TableSemantics lives in packages/modules/accessibility",
            ),
            (
                "packages/backends/web/src/aria.rs",
                "pub const ALL_ACCESSIBILITY_ATTRS: [&str; 1] = [\"role\"];",
            ),
            (
                "packages/backends/apple/NveAppleSceneNodes.mm",
                "case NVE_ARIA_ROLE_TABLE: return A11yRole::Table;",
            ),
        ] {
            let hits = scan(rel, snippet);
            assert!(hits.is_empty(), "false positive on {rel}: {hits:?}");
        }
    }
}
