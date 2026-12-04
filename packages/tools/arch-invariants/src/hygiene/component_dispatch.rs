//! Non-Rust backend extension of `[INV:zero-overhead-component-dispatch]` (Slice M6-4b).
//!
//! Ensures production source files in non-Rust backends (`packages/backends/{apple,swiftui,
//! android,compose,flutter,gtk,qt,windows}`) contain zero string-literal module table names
//! dynamically discovered from `#[nve_table(name = "...")]` under `packages/modules/` — enforcing
//! that component dispatch stays strictly slot-indexed / bitmask-driven through `ComponentRegistry`
//! and module leaves rather than ad-hoc table-name string matching inside backends.

use std::collections::BTreeSet;

use crate::scene::core_tables::discover_nve_tables_under;
use crate::source_lexer::{strip_path, Strip};
use crate::{is_self_invariant_file, line_at, RepoIndex, Violation};

/// Non-Rust backend roots scanned by `[INV:zero-overhead-component-dispatch]`.
pub const NON_RUST_BACKEND_ROOTS: &[&str] = &[
    "packages/backends/apple/",
    "packages/backends/swiftui/",
    "packages/backends/android/",
    "packages/backends/compose/",
    "packages/backends/flutter/",
    "packages/backends/gtk/",
    "packages/backends/qt/",
    "packages/backends/windows/",
];

/// Historical / shorthand component table aliases merged with AST-discovered module table names so
/// neither canonical `#[nve_table(name = ...)]` names nor legacy shorthands can reappear.
pub const HISTORICAL_COMPONENT_TABLE_ALIASES: &[&str] = &[
    "nve.charts",
    "nve.blur",
    "nve.video",
    "nve.webview",
    "nve.camera",
];

fn is_non_rust_backend_path(rel: &str) -> bool {
    NON_RUST_BACKEND_ROOTS.iter().any(|root| rel.starts_with(root))
}

/// Discovers every production `#[nve_table(name = "...")]` table name under `packages/modules/`
/// and merges [`HISTORICAL_COMPONENT_TABLE_ALIASES`].
pub fn discover_banned_module_table_names(idx: &RepoIndex) -> BTreeSet<String> {
    let mut names: BTreeSet<String> = discover_nve_tables_under(idx, "packages/modules")
        .into_iter()
        .filter_map(|(_, def)| def.table_name)
        .collect();
    assert!(
        !names.is_empty(),
        "zero_overhead_component_dispatch must discover >= 1 production #[nve_table(name = ...)] under packages/modules/"
    );
    for &alias in HISTORICAL_COMPONENT_TABLE_ALIASES {
        names.insert(alias.to_string());
    }
    names
}

/// Scans every non-Rust backend production source file for banned module table-name literals.
pub(crate) fn check_non_rust_backend_component_dispatch(
    idx: &RepoIndex,
    violations: &mut Vec<Violation>,
) {
    let banned_names = discover_banned_module_table_names(idx);
    let mut scanned = 0usize;
    for rel in idx.live_files(&["packages/backends"]) {
        if !is_non_rust_backend_path(&rel)
            || is_self_invariant_file(&rel)
            || !idx.is_production_source(&rel)
        {
            continue;
        }
        let Some(raw) = idx.read_text(&rel) else {
            continue;
        };
        scanned += 1;
        scan_non_rust_component_dispatch(&rel, &raw, &banned_names, violations);
    }
    assert!(
        scanned > 20,
        "zero_overhead_component_dispatch must scan > 20 non-Rust backend production files (got {scanned})"
    );
}

/// Scans one non-Rust backend production file for string-literal module table names
/// (ignoring comments via `source_lexer`).
pub fn scan_non_rust_component_dispatch(
    rel: &str,
    raw: &str,
    banned_names: &BTreeSet<String>,
    out: &mut Vec<Violation>,
) {
    let Some(code_with_strings) = strip_path(rel, raw, Strip::Comments) else {
        return;
    };
    for (idx, line) in code_with_strings.lines().enumerate() {
        if !line.contains("nve.") {
            continue;
        }
        let ln = idx + 1;
        for table_name in banned_names {
            let dq = format!("\"{table_name}\"");
            let sq = format!("'{table_name}'");
            if line.contains(&dq) || line.contains(&sq) {
                out.push(Violation::new(
                    rel,
                    ln,
                    line_at(raw, ln),
                    format!(
                        "String-literal module table name `{table_name}` is banned in backend production code ([INV:zero-overhead-component-dispatch]); dispatch via slot-indexed ComponentRegistry in module leaves"
                    ),
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use crate::repo_index;

    use super::{discover_banned_module_table_names, scan_non_rust_component_dispatch};

    fn scan(rel: &str, src: &str, banned: &BTreeSet<String>) -> Vec<String> {
        let mut out = Vec::new();
        scan_non_rust_component_dispatch(rel, src, banned, &mut out);
        out.into_iter().map(|v| v.reason).collect()
    }

    #[test]
    fn discovers_real_module_table_names_and_flags_them_across_non_rust_backends() {
        let banned = discover_banned_module_table_names(repo_index());
        for expected in [
            "nve.image",
            "nve.text_input",
            "nve.link",
            "nve.svg",
            "nve.canvas",
            "nve.chart",
            "nve.toggle",
            "nve.gauge",
            "nve.progress",
            "nve.date_text",
            "nve.blur_surface",
            "nve.video_player",
            "nve.web_view",
            "nve.camera.preview",
            "nve.table_semantics",
            "nve.adaptive_paint",
            "nve.shortcuts",
            "nve.stream_boundary",
            "nve.motion",
            "nve.island",
            "nve.widget.style",
            "nve.widget.action",
            "nve.web_html",
            "nve.web_element",
        ] {
            assert!(
                banned.contains(expected),
                "expected dynamically discovered module table `{expected}` in {banned:?}"
            );
        }

        for (rel, snippet) in [
            (
                "packages/backends/apple/NveAppleSurface.mm",
                "if (name == \"nve.image\") { draw(); }",
            ),
            (
                "packages/backends/swiftui/Sources/NveSwiftUI/NveSurface.swift",
                "let key = \"nve.text_input\"",
            ),
            (
                "packages/backends/android/src/main/java/dev/nve/android/View.java",
                "if (table.equals(\"nve.svg\")) return true;",
            ),
            (
                "packages/backends/compose/src/main/kotlin/dev/nve/compose/Node.kt",
                "val k = \"nve.canvas\"",
            ),
            (
                "packages/backends/flutter/lib/src/painter.dart",
                "const key = 'nve.blur_surface';",
            ),
            (
                "packages/backends/gtk/src/NveGtk.cpp",
                "const char* k = \"nve.table_semantics\";",
            ),
            (
                "packages/backends/qt/src/NveQt.cpp",
                "const char* k = \"nve.chart\";",
            ),
            (
                "packages/backends/windows/src/NveWin.cpp",
                "const char* k = \"nve.camera.preview\";",
            ),
            (
                "packages/backends/windows/src/NveWin.cpp",
                "const char* k = \"nve.web_view\";",
            ),
            (
                "packages/backends/gtk/src/NveGtk.cpp",
                "const char* k = \"nve.video_player\";",
            ),
            (
                "packages/backends/qt/src/NveQt.cpp",
                "const char* k = \"nve.adaptive_paint\";",
            ),
            (
                "packages/backends/swiftui/Sources/NveSwiftUI/NveSurface.swift",
                "let k = \"nve.shortcuts\"",
            ),
            (
                "packages/backends/android/src/main/java/dev/nve/android/View.java",
                "String k = \"nve.motion\";",
            ),
            (
                "packages/backends/compose/src/main/kotlin/dev/nve/compose/Node.kt",
                "val k = \"nve.island\"",
            ),
            (
                "packages/backends/flutter/lib/src/painter.dart",
                "const k = 'nve.widget.style';",
            ),
            (
                "packages/backends/apple/NveAppleSurface.mm",
                "const char* k = \"nve.web_html\";",
            ),
        ] {
            assert!(
                !scan(rel, snippet, &banned).is_empty(),
                "expected violation on {rel}: {snippet}"
            );
        }
    }

    #[test]
    fn allows_comments_and_core_table_names() {
        let banned = discover_banned_module_table_names(repo_index());
        for (rel, snippet) in [
            (
                "packages/backends/apple/NveAppleSurface.mm",
                "// \"nve.video_player\" and \"nve.web_view\" live in packages/modules/*",
            ),
            (
                "packages/backends/flutter/lib/src/painter.dart",
                "/// 'nve.text_input' is handled by NveTextInputFlutterOverlay\nconst core = 'nve.layout';",
            ),
            (
                "packages/backends/gtk/src/NveGtk.cpp",
                "const char* k = \"nve.accessibility\";",
            ),
        ] {
            let hits = scan(rel, snippet, &banned);
            assert!(hits.is_empty(), "false positive on {rel}: {hits:?}");
        }
    }
}
