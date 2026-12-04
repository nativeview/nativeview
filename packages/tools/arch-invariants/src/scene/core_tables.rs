//! Permanent `[INV:core-tables-minimal-box-set]` mechanical lock (Slice M6-4b).
//!
//! Locks `nve_tables::tables::CORE_TABLE_DESCS` to the exact 14 universal per-node core box,
//! style, typography, interaction, drag-drop, accessibility, scroll, and overlay tables. Any
//! optional capability or component table must live in its own crate under `packages/modules/*`.

use std::collections::BTreeSet;

use crate::{RepoIndex, Violation};

const CORE_TABLES_MOD_PATH: &str = "packages/core/tables/src/tables/mod.rs";

/// Exact locked set of 14 universal core table names in `nve_tables::tables::CORE_TABLE_DESCS`.
pub const CORE_BOX_TABLE_NAMES: &[&str] = &[
    "nve.layout",
    "nve.grid",
    "nve.grid_item",
    "nve.visual",
    "nve.typography",
    "nve.text",
    "nve.transform",
    "nve.responsive",
    "nve.interaction",
    "nve.drag_drop",
    "nve.accessibility",
    "nve.debug_id",
    "nve.scroll",
    "nve.overlay",
];

/// Enforces `[INV:core-tables-minimal-box-set]` against live `nve_tables::tables::CORE_TABLE_DESCS`.
pub fn check_core_tables_minimal_box_set(_idx: &RepoIndex) -> Vec<Violation> {
    let names: Vec<&str> = nve_tables::tables::CORE_TABLE_DESCS
        .iter()
        .map(|d| d.name)
        .collect();
    validate_core_table_names(&names)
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

#[cfg(test)]
mod tests {
    use super::{validate_core_table_names, CORE_BOX_TABLE_NAMES};

    #[test]
    fn live_core_table_descs_matches_exact_14_universal_tables() {
        assert_eq!(CORE_BOX_TABLE_NAMES.len(), 14);
        let live: Vec<&str> = nve_tables::tables::CORE_TABLE_DESCS
            .iter()
            .map(|d| d.name)
            .collect();
        let violations = validate_core_table_names(&live);
        assert!(
            violations.is_empty(),
            "live CORE_TABLE_DESCS drifted from exact 14 universal tables: {violations:#?}"
        );
    }

    #[test]
    fn rejects_extra_missing_or_duplicate_core_tables() {
        let mut extra = CORE_BOX_TABLE_NAMES.to_vec();
        extra.push("nve.table_semantics");
        let v_extra = validate_core_table_names(&extra);
        assert_eq!(v_extra.len(), 1);
        assert!(v_extra[0].reason.contains("nve.table_semantics"));

        let mut missing = CORE_BOX_TABLE_NAMES.to_vec();
        missing.retain(|&n| n != "nve.scroll");
        let v_missing = validate_core_table_names(&missing);
        assert_eq!(v_missing.len(), 1);
        assert!(v_missing[0].reason.contains("nve.scroll"));

        let mut dup = CORE_BOX_TABLE_NAMES.to_vec();
        dup.push("nve.layout");
        let v_dup = validate_core_table_names(&dup);
        assert_eq!(v_dup.len(), 1);
        assert!(v_dup[0].reason.contains("Duplicate"));
    }
}
