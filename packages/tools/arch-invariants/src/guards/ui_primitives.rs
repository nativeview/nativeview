//! `[INV:ui-composes-primitives]`: ensures styled components in `packages/framework/ui` compose
//! their canonical headless counterparts from `packages/framework/primitives` instead of
//! reimplementing ARIA/state logic, and forbids shadow primitives under
//! `packages/framework/docs/src/primitives/`.
//!
//! Existing bypasses are baselined in the shrink-only [`UI_BYPASSES_PRIMITIVES_ALLOWLIST`] and
//! [`DOCS_SHADOW_PRIMITIVES_ALLOWLIST`] tables registered in `placement::growth::RATCHET_TABLES`.
//! Both enforce stale-entry removal immediately once fixed.

use std::collections::BTreeSet;

use crate::is_ident_char;
use crate::source_lexer::{strip, Lang, Strip};
use crate::{RepoIndex, Violation};

pub const UI_PRIMITIVES_GUARD_FILE: &str =
    "packages/tools/arch-invariants/src/guards/ui_primitives.rs";

pub const PRIMITIVES_WIDGETS_DIR: &str = "packages/framework/primitives/src/widgets";
pub const UI_COMPONENTS_DIR: &str = "packages/framework/ui/src/components";
pub const DOCS_PRIMITIVES_DIR: &str = "packages/framework/docs/src/primitives";

/// Known `(ui_component_stem, primitives_widget_stem)` aliases.
pub const UI_COMPONENT_ALIASES: &[(&str, &str)] = &[
    ("disclosure", "accordion"),
    ("radio", "radio_group"),
];

/// Grouping directories under `packages/framework/primitives/src/widgets/` that contain widget
/// modules rather than being widgets themselves.
const PRIMITIVE_GROUP_DIRS: &[&str] = &["forms", "overlays"];

/// Helper module stems under `packages/framework/primitives/src/widgets/` that are not standalone
/// component widgets.
const PRIMITIVE_HELPER_STEMS: &[&str] = &["mod", "tests", "field"];

/// Category directories under `packages/framework/ui/src/components/` whose `mod.rs` only
/// re-exports child components.
const UI_GROUP_DIRS: &[&str] = &[
    "actions",
    "components",
    "date",
    "feedback",
    "inputs",
    "layout",
    "native",
    "overlays",
    "primitives",
    "selection",
    "table",
    "workbench",
];

/// Shrink-only allowlist of `packages/framework/ui/src/components/**` files matching a headless
/// primitive widget that do not yet import/compose `nativeview_primitives::`.
pub const UI_BYPASSES_PRIMITIVES_ALLOWLIST: &[&str] = &[
    "packages/framework/ui/src/components/inputs/radio.rs",
    "packages/framework/ui/src/components/inputs/slider.rs",
    "packages/framework/ui/src/components/layout/collapsible.rs",
    "packages/framework/ui/src/components/layout/disclosure.rs",
    "packages/framework/ui/src/components/layout/tabs.rs",
    "packages/framework/ui/src/components/overlays/dialog.rs",
    "packages/framework/ui/src/components/selection/combobox.rs",
    "packages/framework/ui/src/components/selection/select.rs",
];

/// Shrink-only allowlist of shadow primitive files under `packages/framework/docs/src/primitives/`.
/// Burn to 0 as docs primitives are replaced by `nativeview-primitives` / `nativeview-ui`.
pub const DOCS_SHADOW_PRIMITIVES_ALLOWLIST: &[&str] = &[
    "packages/framework/docs/src/primitives/demo.rs",
    "packages/framework/docs/src/primitives/lang.rs",
    "packages/framework/docs/src/primitives/mod.rs",
    "packages/framework/docs/src/primitives/module.rs",
    "packages/framework/docs/src/primitives/popover.rs",
    "packages/framework/docs/src/primitives/qr.rs",
    "packages/framework/docs/src/primitives/rustdoc.rs",
    "packages/framework/docs/src/primitives/search_field.rs",
    "packages/framework/docs/src/primitives/stage.rs",
    "packages/framework/docs/src/primitives/surface.rs",
    "packages/framework/docs/src/primitives/tabs.rs",
    "packages/framework/docs/src/primitives/zoom.rs",
];

/// Collects canonical headless widget stems from files under `packages/framework/primitives/src/widgets/`.
pub fn collect_primitive_widget_stems(files: &[String]) -> BTreeSet<String> {
    let prefix = format!("{PRIMITIVES_WIDGETS_DIR}/");
    let mut stems = BTreeSet::new();
    for rel in files {
        let Some(rest) = rel.strip_prefix(&prefix) else {
            continue;
        };
        if !rest.ends_with(".rs") {
            continue;
        }
        let parts: Vec<&str> = rest.split('/').collect();
        let candidate = match parts.as_slice() {
            // `widgets/<stem>.rs`
            [file] => file.strip_suffix(".rs"),
            // `widgets/<widget>/mod.rs` (skip grouping dirs)
            [dir, "mod.rs"] if !PRIMITIVE_GROUP_DIRS.contains(dir) => Some(*dir),
            // `widgets/{forms,overlays}/<stem>.rs`
            [group, file] if PRIMITIVE_GROUP_DIRS.contains(group) => file.strip_suffix(".rs"),
            // `widgets/{forms,overlays}/<widget>/mod.rs`
            [group, dir, "mod.rs"] if PRIMITIVE_GROUP_DIRS.contains(group) => Some(*dir),
            _ => None,
        };
        if let Some(stem) = candidate
            && !PRIMITIVE_HELPER_STEMS.contains(&stem)
            && !stem.ends_with("_test")
            && !stem.ends_with("_tests")
        {
            stems.insert(stem.to_string());
        }
    }
    stems
}

/// Extracts the component stem of a Rust production file under `packages/framework/ui/src/components/`.
///
/// Returns `None` for OS-native leaf wrappers (`inputs/native/*`), category `mod.rs` files, and
/// test files.
pub fn ui_component_stem(rel: &str) -> Option<&str> {
    let prefix = format!("{UI_COMPONENTS_DIR}/");
    let rest = rel.strip_prefix(&prefix)?;
    if !rest.ends_with(".rs") || rest.starts_with("inputs/native/") {
        return None;
    }
    let (parent, file) = match rest.rsplit_once('/') {
        Some((p, f)) => (p.rsplit('/').next().unwrap_or(p), f),
        None => ("components", rest),
    };
    let stem = file.strip_suffix(".rs")?;
    if stem == "tests" || stem.ends_with("_test") || stem.ends_with("_tests") {
        return None;
    }
    if stem == "mod" {
        if UI_GROUP_DIRS.contains(&parent) {
            None
        } else {
            Some(parent)
        }
    } else {
        Some(stem)
    }
}

/// Resolves a UI component stem (or known alias) to its canonical `primitives` widget stem.
pub fn matching_primitive_widget<'a>(
    stem: &str,
    primitives: &'a BTreeSet<String>,
) -> Option<&'a str> {
    if let Some(exact) = primitives.get(stem) {
        return Some(exact.as_str());
    }
    UI_COMPONENT_ALIASES
        .iter()
        .find(|&&(alias, _)| alias == stem)
        .and_then(|&(_, target)| primitives.get(target).map(String::as_str))
}

/// `true` when `rust_src` references `nativeview_primitives` in real code (comments and string
/// literals stripped, so a doc comment cannot satisfy the guard).
pub fn composes_primitives(rust_src: &str) -> bool {
    let code = strip(Lang::Rust, rust_src, Strip::CommentsAndStrings);
    let needle = "nativeview_primitives";
    code.match_indices(needle).any(|(at, _)| {
        let before = code[..at].chars().next_back();
        let after = &code[at + needle.len()..];
        let boundary_before = before.is_none_or(|c| !is_ident_char(c));
        let after_trimmed = after.trim_start();
        boundary_before
            && (after_trimmed.starts_with("::")
                || after_trimmed.starts_with(';')
                || after_trimmed.starts_with("as "))
    })
}

fn check_sorted_unique(table_name: &str, entries: &[&str], violations: &mut Vec<Violation>) {
    for pair in entries.windows(2) {
        if pair[0] > pair[1] {
            violations.push(Violation::new(
                UI_PRIMITIVES_GUARD_FILE,
                0,
                format!("{} > {}", pair[0], pair[1]),
                format!("{table_name} must stay sorted alphabetically ([INV:ui-composes-primitives])"),
            ));
        }
    }
    let mut seen = BTreeSet::new();
    for &entry in entries {
        if !seen.insert(entry) {
            violations.push(Violation::new(
                UI_PRIMITIVES_GUARD_FILE,
                0,
                entry,
                format!("duplicate {table_name} entry `{entry}` ([INV:ui-composes-primitives])"),
            ));
        }
    }
}

/// Pure `[INV:ui-composes-primitives]` check over file lists and UI component contents.
pub fn check_ui_composes_primitives_in(
    primitive_files: &[String],
    ui_files: &[(String, String)],
    docs_primitive_files: &[String],
    ui_allowlist: &[&str],
    docs_allowlist: &[&str],
) -> Vec<Violation> {
    let mut violations = Vec::new();
    check_sorted_unique("UI_BYPASSES_PRIMITIVES_ALLOWLIST", ui_allowlist, &mut violations);
    check_sorted_unique("DOCS_SHADOW_PRIMITIVES_ALLOWLIST", docs_allowlist, &mut violations);

    let primitive_stems = collect_primitive_widget_stems(primitive_files);
    let ui_allowed: BTreeSet<&str> = ui_allowlist.iter().copied().collect();
    let mut active_ui_bypasses: BTreeSet<&str> = BTreeSet::new();

    for (rel, src) in ui_files {
        let Some(stem) = ui_component_stem(rel) else {
            continue;
        };
        let Some(widget) = matching_primitive_widget(stem, &primitive_stems) else {
            continue;
        };
        if composes_primitives(src) {
            if ui_allowed.contains(rel.as_str()) {
                violations.push(Violation::new(
                    UI_PRIMITIVES_GUARD_FILE,
                    0,
                    rel.as_str(),
                    format!(
                        "stale UI_BYPASSES_PRIMITIVES_ALLOWLIST entry `{rel}`: component now composes `nativeview_primitives::`; delete this row ([INV:ui-composes-primitives])"
                    ),
                ));
            }
        } else {
            active_ui_bypasses.insert(rel.as_str());
            if !ui_allowed.contains(rel.as_str()) {
                violations.push(Violation::new(
                    rel.as_str(),
                    0,
                    format!("{stem} -> nativeview_primitives::{widget}"),
                    format!(
                        "UI component `{rel}` matches headless primitive `{widget}` but does not import/compose `nativeview_primitives::`; compose the primitive instead of reimplementing ARIA/state ([INV:ui-composes-primitives])"
                    ),
                ));
            }
        }
    }

    for &entry in ui_allowlist {
        if !active_ui_bypasses.contains(entry)
            && !violations.iter().any(|v| v.snippet == entry && v.reason.contains("stale UI_BYPASSES_PRIMITIVES_ALLOWLIST"))
        {
            violations.push(Violation::new(
                UI_PRIMITIVES_GUARD_FILE,
                0,
                entry,
                format!(
                    "stale UI_BYPASSES_PRIMITIVES_ALLOWLIST entry `{entry}`: no matching bypassing UI component exists; delete this row ([INV:ui-composes-primitives])"
                ),
            ));
        }
    }

    let docs_allowed: BTreeSet<&str> = docs_allowlist.iter().copied().collect();
    let docs_present: BTreeSet<&str> = docs_primitive_files
        .iter()
        .filter(|rel| rel.starts_with(&format!("{DOCS_PRIMITIVES_DIR}/")) && rel.ends_with(".rs"))
        .map(String::as_str)
        .collect();

    for &rel in &docs_present {
        if !docs_allowed.contains(rel) {
            violations.push(Violation::new(
                rel,
                0,
                rel,
                "shadow primitive file under `packages/framework/docs/src/primitives/` is forbidden: compose `nativeview-primitives` / `nativeview-ui` directly ([INV:ui-composes-primitives])",
            ));
        }
    }

    for &entry in docs_allowlist {
        if !docs_present.contains(entry) {
            violations.push(Violation::new(
                UI_PRIMITIVES_GUARD_FILE,
                0,
                entry,
                format!(
                    "stale DOCS_SHADOW_PRIMITIVES_ALLOWLIST entry `{entry}`: file is gone; delete this row ([INV:ui-composes-primitives])"
                ),
            ));
        }
    }

    violations
}

/// Live `[INV:ui-composes-primitives]` guard over `idx`.
pub fn check_ui_composes_primitives(idx: &RepoIndex) -> Vec<Violation> {
    let primitive_files = idx.rs_files_under(PRIMITIVES_WIDGETS_DIR);
    let ui_files: Vec<(String, String)> = idx
        .rs_files_under(UI_COMPONENTS_DIR)
        .into_iter()
        .filter(|rel| idx.is_production_source(rel))
        .filter_map(|rel| {
            let src = idx.read_text(&rel)?;
            Some((rel, src))
        })
        .collect();
    let docs_primitive_files = idx.rs_files_under(DOCS_PRIMITIVES_DIR);
    check_ui_composes_primitives_in(
        &primitive_files,
        &ui_files,
        &docs_primitive_files,
        UI_BYPASSES_PRIMITIVES_ALLOWLIST,
        DOCS_SHADOW_PRIMITIVES_ALLOWLIST,
    )
}
