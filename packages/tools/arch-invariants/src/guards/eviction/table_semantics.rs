//! Permanent `[INV:no-table-semantics-in-core-or-backends]` mechanical guard (Slice M6-4b).
//!
//! Now that `TableSemantics`, `AriaSortDirection`, `TableSortDirection`, `ALL_TABLE_SEMANTICS_ATTRS`,
//! and `TableSemanticsWebSystem` live exclusively in `packages/modules/accessibility/*`, this guard
//! enforces zero tolerance for NV table-semantics symbols, definitions, or table keys in
//! production source under `packages/core/**` and `packages/backends/**` across every language.
//!
//! Legitimate non-TableSemantics identifiers (`Accessibility`, `AriaRole::Table`, `AriaRole::Row`,
//! `AriaRole::ColumnHeader`, `AriaRole::RowHeader`, `AriaRole::Cell`, `AriaRole::Grid`) remain
//! allowed without false positives.

use super::{run_eviction_check, scan_eviction_source, EvictionSpec};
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
        "NV_TABLE_TABLE_SEMANTICS",
        "NvTableSemantics",
        "NvAriaSortDirection",
        "NvAccessibilityTables",
        "nvAccessibilityTables",
        "NV_ACCESSIBILITY_TABLES",
        "table_semantics",
        "table_semantics_nodes",
        "nativeview_accessibility",
        "nativeview_accessibility_web",
    ],
    ident_prefixes: &[
        "NV_TABLE_TABLE_SEMANTICS_",
        "NV_ARIA_SORT_DIRECTION_",
    ],
    qualified_spells: &[
        "NvTables.TableSemantics",
        "NvTables.Values.AriaSortDirection",
    ],
    string_keys: &[
        "\"nv.table_semantics\"",
        "'nv.table_semantics'",
        "nv/accessibility/",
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

/// Scans one production source file (any language supported by `source_lexer`) for evicted NV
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
                "const KEY: &str = \"nv.table_semantics\";",
            ),
            (
                "packages/backends/web/src/aria.rs",
                "pub use nativeview_accessibility::ALL_TABLE_SEMANTICS_ATTRS;",
            ),
            (
                "packages/backends/web/src/lib.rs",
                "struct S { table_semantics_nodes: usize }",
            ),
            (
                "packages/backends/gtk/NvGtkA11y.cpp",
                "uint64_t k = NV_TABLE_TABLE_SEMANTICS_KEY;",
            ),
            (
                "packages/backends/apple/NvAppleA11y.mm",
                "uint8_t s = NV_ARIA_SORT_DIRECTION_ASCENDING;",
            ),
            (
                "packages/backends/swiftui/Sources/NativeViewSwiftUI/NvA11y.swift",
                "let t = NvTables.TableSemantics.key",
            ),
            (
                "packages/backends/flutter/lib/src/a11y.dart",
                "const key = 'nv.table_semantics';",
            ),
            (
                "packages/backends/flutter/lib/src/a11y.dart",
                "final key = TableSemanticsTable.key;",
            ),
            (
                "packages/core/host-dart/lib/src/tables.dart",
                "final t = nvAccessibilityTables;",
            ),
            (
                "packages/core/host-ts/src/tables.ts",
                "export const t = NV_ACCESSIBILITY_TABLES;",
            ),
            (
                "packages/backends/android/src/main/java/io/github/nativeview/android/A11y.java",
                "long k = NvAccessibilityTables.TABLE_SEMANTICS;",
            ),
            (
                "packages/backends/gtk/src/a11y.cpp",
                "#include <nv/accessibility/nv_accessibility_tables.generated.h>",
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
                "packages/backends/apple/NvAppleSceneNodes.mm",
                "case NV_ARIA_ROLE_TABLE: return A11yRole::Table;",
            ),
        ] {
            let hits = scan(rel, snippet);
            assert!(hits.is_empty(), "false positive on {rel}: {hits:?}");
        }
    }
}
