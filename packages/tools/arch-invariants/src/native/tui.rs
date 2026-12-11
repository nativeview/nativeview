//! Mechanical `[INV:tui-leaf-parity]` guard: every capability module under `packages/modules/<cap>/`
//! that ships a `skia/` leaf MUST also ship a `tui/` leaf (`packages/modules/<cap>/tui/Cargo.toml`),
//! or appear in the shrink-only [`TUI_LEAF_EXEMPTIONS`] allowlist with a concrete reason.
//!
//! [`TUI_LEAF_EXEMPTIONS`] is registered as `Direction::ShrinkOnly` in
//! `crate::placement::growth::RATCHET_TABLES`, so adding a row fails `placement_tables_only_shrink`
//! unless justified by a `Placement-Growth:` commit trailer. Any allowlisted module that gains a
//! `tui/` leaf or removes its `skia/` leaf fails immediately as a stale exemption until deleted.

use std::collections::BTreeSet;

use crate::placement::MIN_WHY_CHARS;
use crate::{RepoIndex, Violation};

/// Relative path to this guard file (reported on stale or malformed exemption violations).
pub const EXEMPTIONS_FILE: &str = "packages/tools/arch-invariants/src/native/tui.rs";

/// A capability module with a `skia/` leaf that is intentionally exempt from shipping a `tui/`
/// leaf.
///
/// The `why` field is ignored by `placement::growth`'s row parser so only `module` keys participate
/// in the shrink-only ratchet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TuiLeafExemption {
    pub module: &'static str,
    pub why: &'static str,
}

/// Shrink-only allowlist of `packages/modules/<cap>/` directories with a `skia/` leaf that do not
/// ship a `tui/` leaf, sorted alphabetically by module name.
///
/// Only genuinely non-terminal capabilities (host-chrome overlays, OS modal pickers, native child
/// view embeds, OS boot-screen lifecycles) belong here. Delete any row as soon as the module gains
/// a `tui/` leaf or removes its `skia/` leaf.
pub const TUI_LEAF_EXEMPTIONS: &[TuiLeafExemption] = &[
    TuiLeafExemption {
        module: "inspector",
        why: "Visual GPU/DOM layout and recomposition overlay inspector; non-terminal host chrome.",
    },
    TuiLeafExemption {
        module: "media-picker",
        why: "Native OS photo/video picker modal dialog and system camera capture; non-terminal OS UI.",
    },
    TuiLeafExemption {
        module: "native-component",
        why: "Host-native Fabric/platform view embed registry (UIView/HWND/GtkWidget); no native child view surface in a terminal.",
    },
    TuiLeafExemption {
        module: "splash",
        why: "Native OS app launch/boot screen hold and handoff overlay; terminals have no OS boot-screen lifecycle.",
    },
];

/// Discovers modules under `packages/modules/<cap>/` that have a `skia/` leaf (any tracked/live
/// file under `skia/`) and those that have a `tui/` leaf crate (`tui/Cargo.toml`).
pub fn discover_module_leaves(idx: &RepoIndex) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut skia_modules = BTreeSet::new();
    let mut tui_modules = BTreeSet::new();
    for module in idx.dirs_in("packages/modules") {
        let mod_dir = format!("packages/modules/{module}");
        let subdirs = idx.dirs_in(&mod_dir);
        if subdirs.iter().any(|d| d == "skia")
            && !idx.files_under(&format!("{mod_dir}/skia")).is_empty()
        {
            skia_modules.insert(module.clone());
        }
        if subdirs.iter().any(|d| d == "tui") && idx.is_file(&format!("{mod_dir}/tui/Cargo.toml")) {
            tui_modules.insert(module);
        }
    }
    (skia_modules, tui_modules)
}

/// Enforces `[INV:tui-leaf-parity]` across the live or overlaid repository index.
pub fn check_tui_leaf_parity(idx: &RepoIndex) -> Vec<Violation> {
    let (skia_modules, tui_modules) = discover_module_leaves(idx);
    check_tui_leaf_parity_with(&skia_modules, &tui_modules, TUI_LEAF_EXEMPTIONS)
}

/// Pure `[INV:tui-leaf-parity]` check over discovered `skia/` and `tui/` module sets and an
/// exemption table, exposed for synthetic mutation tests.
pub fn check_tui_leaf_parity_with(
    skia_modules: &BTreeSet<String>,
    tui_modules: &BTreeSet<String>,
    exemptions: &[TuiLeafExemption],
) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut exempt_set = BTreeSet::new();

    for pair in exemptions.windows(2) {
        if pair[0].module > pair[1].module {
            violations.push(Violation::new(
                EXEMPTIONS_FILE,
                0,
                format!("{} > {}", pair[0].module, pair[1].module),
                "TUI_LEAF_EXEMPTIONS must stay sorted alphabetically by module name ([INV:tui-leaf-parity])",
            ));
        }
    }

    for ex in exemptions {
        if !exempt_set.insert(ex.module) {
            violations.push(Violation::new(
                EXEMPTIONS_FILE,
                0,
                ex.module,
                format!(
                    "duplicate `TUI_LEAF_EXEMPTIONS` entry `{}` ([INV:tui-leaf-parity])",
                    ex.module
                ),
            ));
        }

        if ex.why.trim().chars().count() < MIN_WHY_CHARS {
            violations.push(Violation::new(
                EXEMPTIONS_FILE,
                0,
                ex.module,
                format!(
                    "`TUI_LEAF_EXEMPTIONS` entry `{}` must justify the exemption in >= {MIN_WHY_CHARS} characters ([INV:tui-leaf-parity])",
                    ex.module
                ),
            ));
        }

        if tui_modules.contains(ex.module) {
            violations.push(Violation::new(
                EXEMPTIONS_FILE,
                0,
                ex.module,
                format!(
                    "stale `TUI_LEAF_EXEMPTIONS` entry `{}`: module now has a `tui/` leaf (`packages/modules/{}/tui/Cargo.toml`); delete this exemption immediately ([INV:tui-leaf-parity])",
                    ex.module, ex.module
                ),
            ));
        } else if !skia_modules.contains(ex.module) {
            violations.push(Violation::new(
                EXEMPTIONS_FILE,
                0,
                ex.module,
                format!(
                    "stale `TUI_LEAF_EXEMPTIONS` entry `{}`: module has no `skia/` leaf under `packages/modules/{}/skia/`; delete this exemption ([INV:tui-leaf-parity])",
                    ex.module, ex.module
                ),
            ));
        }
    }

    for module in skia_modules {
        if !tui_modules.contains(module.as_str()) && !exempt_set.contains(module.as_str()) {
            violations.push(Violation::new(
                format!("packages/modules/{module}/skia"),
                0,
                module.as_str(),
                format!(
                    "module `{module}` has a `skia/` leaf but no `tui/` leaf (`packages/modules/{module}/tui/Cargo.toml`) and is not in `TUI_LEAF_EXEMPTIONS` ([INV:tui-leaf-parity])"
                ),
            ));
        }
    }

    violations
}
