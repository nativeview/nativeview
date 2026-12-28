//! Permanent `[INV:core-tables-schema-only]` mechanical lock.
//!
//! Keeps `packages/core/tables/src/` strictly scoped to the 15 locked universal core `NodeStore`
//! table schemas, their direct field/`FlatResource` codecs, `RowPatch` builders, and cascade
//! predicates — never domain/capability helpers, browser/SSR/head utilities, WAI-ARIA semantic
//! engines, snapshot overlays, or shape geometry/tessellation kernels.
//!
//! [`CORE_TABLES_ALLOWED_MODULES`] is also registered as `Direction::ShrinkOnly` in
//! `placement::growth::RATCHET_TABLES`, so any new top-level module in `packages/core/tables/src/`
//! fails both this invariant and the placement-growth ratchet unless explicitly justified.

use std::collections::BTreeSet;

use crate::{RepoIndex, Violation};

const CORE_TABLES_SRC_PREFIX: &str = "packages/core/tables/src/";

/// Exact shrink-only allowlist of top-level files and module directories under
/// `packages/core/tables/src/`.
///
/// Every entry is `(top_level_entry, justification)`. Deleting a module requires deleting its row
/// in the same commit; adding a module fails `[INV:core-tables-schema-only]` and the shrink-only
/// ratchet.
pub const CORE_TABLES_ALLOWED_MODULES: &[(&str, &str)] = &[
    ("container", "CSS @container size/name query predicates and flat rule codec (Responsive::container_rules)"),
    ("filter", "CSS filter/backdrop-filter field codec (Visual::filter, Visual::backdrop_filter) and spec color-matrix lowering"),
    ("font_settings", "Typography OpenType variation and feature FlatResource codecs"),
    ("interaction.rs", "InteractionState u32 bitflags, CursorKind, StateStyleRule, and cascade traversal"),
    ("layout_ext.rs", "CSS Grid track/placement types, LayoutExt, and sticky clamping math for Layout/GridLayout"),
    ("lib.rs", "Crate root and public re-exports of core table schemas and field codecs"),
    ("media.rs", "CSS @media query predicates and ResponsiveRule codec (Responsive::rules)"),
    ("paint.rs", "BackgroundFill, LinearGradient, RadialGradient, and GradientStop field types (Visual::background_fill)"),
    ("shape", "Minimal BoxShape/RectShape IR and BoxShapeRes/BoxShapeView FlatResource wire codec (Visual::border_shape, Visual::clip_path)"),
    ("style", "StylePatchExt direct RowPatch word-table builder (ext.rs) and cascade layer helpers (layers.rs)"),
    ("tables", "The 15 locked universal core #[derive(NvTable)] schemas and their direct FlatResource codecs"),
    ("test_id.rs", "DebugId::test_id lookup helper (TestIdExt)"),
    ("transform", "Transform2D/Transform3D field type, Mat4 projective math, and 2D affine helpers for the Transform core table"),
    ("usage.rs", "Link-time UsageWitness statics and write-reachability queries for the 15 core NvTable schemas, #[witness(...)] fields, and StylePatchExt"),
    ("wide_color", "WideColor, ColorSpace, and f16 field codec for wide-gamut colors (BackgroundFill)"),
];

/// Evicted non-schema submodules inside allowed directories that must never return.
pub const FORBIDDEN_EVICTED_SUBMODULES: &[(&str, &str)] = &[
    ("packages/core/tables/src/filter/material.rs", "BlurMaterial presets belong in nativeview-style, not core/tables"),
    ("packages/core/tables/src/style/semantic.rs", "SemanticColor and TokenId belong in nativeview-abi, not core/tables"),
    ("packages/core/tables/src/shape/builders.rs", "Cutout/EdgeNotch/Callout lowering belongs in nativeview-engine::shape"),
    ("packages/core/tables/src/shape/corner.rs", "Superellipse corner emission belongs in nativeview-engine::shape"),
    ("packages/core/tables/src/shape/geometry.rs", "BoxShape path emission and hit-testing belong in nativeview-engine::shape"),
    ("packages/core/tables/src/shape/morph.rs", "Corner-shape interpolation belongs in nativeview-engine::shape"),
    ("packages/core/tables/src/shape/polygon.rs", "Rounded-polygon tessellation belongs in nativeview-engine::shape"),
    ("packages/core/tables/src/shape/squircle.rs", "G2 squircle curves belong in nativeview-engine::shape"),
];

/// Enforces `[INV:core-tables-schema-only]` against the live repository index.
pub fn check_core_tables_schema_only(idx: &RepoIndex) -> Vec<Violation> {
    let files = idx.files_under("packages/core/tables/src");
    let refs: Vec<&str> = files.iter().map(String::as_str).collect();
    validate_core_tables_src_files(&refs)
}

/// Pure validation helper for `[INV:core-tables-schema-only]`.
pub fn validate_core_tables_src_files(rel_paths: &[&str]) -> Vec<Violation> {
    let allowed: BTreeSet<&str> = CORE_TABLES_ALLOWED_MODULES.iter().map(|&(k, _)| k).collect();
    let mut seen_top: BTreeSet<&str> = BTreeSet::new();
    let mut violations = Vec::new();

    for &rel in rel_paths {
        let Some(rest) = rel.strip_prefix(CORE_TABLES_SRC_PREFIX) else {
            continue;
        };
        let top = rest.split('/').next().unwrap_or(rest);
        if top.is_empty() {
            continue;
        }
        seen_top.insert(top);

        if !allowed.contains(top) {
            violations.push(Violation::new(
                rel,
                0,
                top,
                format!(
                    "Unlisted top-level module `{top}` under `{CORE_TABLES_SRC_PREFIX}` violates [INV:core-tables-schema-only]; `packages/core/tables` holds only core NodeStore table schemas and direct field codecs/cascade predicates — place capability/runtime/geometry/web helpers in `packages/core/abi`, `packages/core/engine`, `packages/core/style`, `packages/backends/*`, or `packages/modules/*`"
                ),
            ));
        }

        if let Some(&(_, reason)) = FORBIDDEN_EVICTED_SUBMODULES.iter().find(|&&(p, _)| p == rel) {
            violations.push(Violation::new(
                rel,
                0,
                rel,
                format!("Evicted non-schema submodule `{rel}` returned in `packages/core/tables` ([INV:core-tables-schema-only]): {reason}"),
            ));
        }
    }

    for &(entry, _) in CORE_TABLES_ALLOWED_MODULES {
        if !seen_top.contains(entry) {
            violations.push(Violation::new(
                "packages/tools/arch-invariants/src/scene/schema_only.rs",
                0,
                entry,
                format!(
                    "Stale CORE_TABLES_ALLOWED_MODULES entry `{entry}` has no files under `{CORE_TABLES_SRC_PREFIX}` ([INV:core-tables-schema-only]); delete the stale allowlist row"
                ),
            ));
        }
    }

    violations
}

#[cfg(test)]
mod tests {
    use super::{
        CORE_TABLES_ALLOWED_MODULES, FORBIDDEN_EVICTED_SUBMODULES, check_core_tables_schema_only,
        validate_core_tables_src_files,
    };

    fn baseline_files() -> Vec<String> {
        CORE_TABLES_ALLOWED_MODULES
            .iter()
            .map(|&(entry, _)| {
                if entry.ends_with(".rs") {
                    format!("packages/core/tables/src/{entry}")
                } else {
                    format!("packages/core/tables/src/{entry}/mod.rs")
                }
            })
            .collect()
    }

    #[test]
    fn live_repo_satisfies_core_tables_schema_only() {
        let idx = crate::repo_index();
        let violations = check_core_tables_schema_only(idx);
        assert!(
            violations.is_empty(),
            "live packages/core/tables/src/ violated [INV:core-tables-schema-only]: {violations:#?}"
        );
    }

    #[test]
    fn synthetic_extra_file_and_dir_fail_core_tables_schema_only() {
        let mut files = baseline_files();
        files.push("packages/core/tables/src/client_hints.rs".to_string());
        files.push("packages/core/tables/src/keyboard/mod.rs".to_string());
        let refs: Vec<&str> = files.iter().map(String::as_str).collect();

        let violations = validate_core_tables_src_files(&refs);
        assert_eq!(violations.len(), 2, "expected 2 unlisted top-level violations: {violations:#?}");
        assert!(violations.iter().any(|v| v.path.ends_with("client_hints.rs") && v.reason.contains("[INV:core-tables-schema-only]")));
        assert!(violations.iter().any(|v| v.path.ends_with("keyboard/mod.rs") && v.reason.contains("[INV:core-tables-schema-only]")));
    }

    #[test]
    fn synthetic_stale_allowlist_entry_fails_core_tables_schema_only() {
        let mut files = baseline_files();
        files.retain(|p| !p.ends_with("/test_id.rs"));
        let refs: Vec<&str> = files.iter().map(String::as_str).collect();

        let violations = validate_core_tables_src_files(&refs);
        assert_eq!(violations.len(), 1, "expected 1 stale entry violation: {violations:#?}");
        assert!(violations[0].reason.contains("Stale CORE_TABLES_ALLOWED_MODULES entry `test_id.rs`"));
    }

    #[test]
    fn synthetic_reintroduced_evicted_submodule_fails_core_tables_schema_only() {
        let mut files = baseline_files();
        let (forbidden, _) = FORBIDDEN_EVICTED_SUBMODULES[0];
        files.push(forbidden.to_string());
        files.push("packages/core/tables/src/shape/geometry.rs".to_string());
        let refs: Vec<&str> = files.iter().map(String::as_str).collect();

        let violations = validate_core_tables_src_files(&refs);
        assert_eq!(violations.len(), 2, "expected 2 evicted submodule violations: {violations:#?}");
        assert!(violations.iter().any(|v| v.path == forbidden));
        assert!(violations.iter().any(|v| v.path == "packages/core/tables/src/shape/geometry.rs"));
    }
}
