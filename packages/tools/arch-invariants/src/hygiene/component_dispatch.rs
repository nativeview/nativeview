//! Non-Rust backend extension of `[INV:zero-overhead-component-dispatch]` (Slice M6-4b).
//!
//! Ensures production source files in non-Rust backends (`packages/backends/{apple,swiftui,
//! android,compose,flutter,gtk,qt,windows}`) contain zero string-literal evicted-component
//! table names (`"nve.image"`, `"nve.text_input"`, `"nve.svg"`, etc.) — enforcing that component
//! dispatch stays strictly slot-indexed / bitmask-driven through `ComponentRegistry` and module
//! leaves rather than ad-hoc table-name string matching inside backends.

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

/// Evicted-component table names forbidden as string literals in backend production source files.
pub const EVICTED_COMPONENT_TABLE_NAMES: &[&str] = &[
    "nve.image",
    "nve.text_input",
    "nve.link",
    "nve.svg",
    "nve.canvas",
    "nve.charts",
    "nve.chart",
    "nve.toggle",
    "nve.gauge",
    "nve.progress",
    "nve.date_text",
    "nve.blur",
    "nve.blur_surface",
    "nve.video",
    "nve.webview",
    "nve.camera",
    "nve.table_semantics",
];

fn is_non_rust_backend_path(rel: &str) -> bool {
    NON_RUST_BACKEND_ROOTS.iter().any(|root| rel.starts_with(root))
}

/// Scans every non-Rust backend production source file for evicted-component table-name literals.
pub(crate) fn check_non_rust_backend_component_dispatch(
    idx: &RepoIndex,
    violations: &mut Vec<Violation>,
) {
    let mut scanned = 0usize;
    for rel in &idx.tracked {
        if !is_non_rust_backend_path(rel)
            || is_self_invariant_file(rel)
            || !idx.is_production_source(rel)
        {
            continue;
        }
        let Some(raw) = idx.read_text(rel) else {
            continue;
        };
        scanned += 1;
        scan_non_rust_component_dispatch(rel, &raw, violations);
    }
    assert!(
        scanned > 20,
        "zero_overhead_component_dispatch must scan > 20 non-Rust backend production files (got {scanned})"
    );
}

/// Scans one non-Rust backend production file for string-literal evicted-component table names
/// (ignoring comments via `source_lexer`).
pub fn scan_non_rust_component_dispatch(rel: &str, raw: &str, out: &mut Vec<Violation>) {
    let Some(code_with_strings) = strip_path(rel, raw, Strip::Comments) else {
        return;
    };
    for (idx, line) in code_with_strings.lines().enumerate() {
        if !line.contains("nve.") {
            continue;
        }
        let ln = idx + 1;
        for &table_name in EVICTED_COMPONENT_TABLE_NAMES {
            let dq = format!("\"{table_name}\"");
            let sq = format!("'{table_name}'");
            if line.contains(&dq) || line.contains(&sq) {
                out.push(Violation::new(
                    rel,
                    ln,
                    line_at(raw, ln),
                    format!(
                        "String-literal evicted component table name `{table_name}` is banned in backend production code ([INV:zero-overhead-component-dispatch]); dispatch via slot-indexed ComponentRegistry in module leaves"
                    ),
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::scan_non_rust_component_dispatch;

    fn scan(rel: &str, src: &str) -> Vec<String> {
        let mut out = Vec::new();
        scan_non_rust_component_dispatch(rel, src, &mut out);
        out.into_iter().map(|v| v.reason).collect()
    }

    #[test]
    fn flags_evicted_component_table_literals_across_non_rust_backends() {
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
                "const key = 'nve.blur';",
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
                "const char* k = \"nve.charts\";",
            ),
            (
                "packages/backends/windows/src/NveWin.cpp",
                "const char* k = \"nve.camera\";",
            ),
            (
                "packages/backends/windows/src/NveWin.cpp",
                "const char* k = \"nve.webview\";",
            ),
            (
                "packages/backends/gtk/src/NveGtk.cpp",
                "const char* k = \"nve.video\";",
            ),
            (
                "packages/backends/qt/src/NveQt.cpp",
                "const char* k = \"nve.date_text\";",
            ),
            (
                "packages/backends/swiftui/Sources/NveSwiftUI/NveSurface.swift",
                "let k = \"nve.link\"",
            ),
            (
                "packages/backends/android/src/main/java/dev/nve/android/View.java",
                "String k = \"nve.toggle\";",
            ),
            (
                "packages/backends/compose/src/main/kotlin/dev/nve/compose/Node.kt",
                "val k = \"nve.gauge\"",
            ),
            (
                "packages/backends/flutter/lib/src/painter.dart",
                "const k = 'nve.progress';",
            ),
        ] {
            assert!(
                !scan(rel, snippet).is_empty(),
                "expected violation on {rel}: {snippet}"
            );
        }
    }

    #[test]
    fn allows_comments_and_core_table_names() {
        for (rel, snippet) in [
            (
                "packages/backends/apple/NveAppleSurface.mm",
                "// \"nve.image\" and \"nve.svg\" live in packages/modules/*",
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
            let hits = scan(rel, snippet);
            assert!(hits.is_empty(), "false positive on {rel}: {hits:?}");
        }
    }
}
