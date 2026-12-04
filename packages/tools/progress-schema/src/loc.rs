//! Non-generated source lines-of-code counters shared by `nv progress snapshot` and
//! `examples/nativeview-docs-site/build.rs` so progress history and treemap weights stay single-sourced.

use std::fs;
use std::path::Path;

/// Top-level workspace roots counted toward total repository source LOC.
pub const COUNTED_SOURCE_ROOTS: &[&str] = &["packages", "hosts", "examples"];

/// Returns true when `name` is a non-generated source file counted in LOC metrics.
pub fn is_counted_source_file(name: &str) -> bool {
    if name.starts_with('.') || name.contains(".generated.") {
        return false;
    }
    let Some((_, ext)) = name.rsplit_once('.') else {
        return false;
    };
    matches!(
        ext,
        "rs" | "c"
            | "h"
            | "cc"
            | "cpp"
            | "hpp"
            | "m"
            | "mm"
            | "swift"
            | "kt"
            | "java"
            | "dart"
            | "ts"
            | "tsx"
            | "js"
            | "mjs"
    )
}

/// Counts non-blank lines across non-generated source files under `dir`.
pub fn count_dir_source_loc(dir: &Path) -> u64 {
    let mut total: u64 = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(entries) = fs::read_dir(&cur) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            if path.is_dir() {
                if matches!(
                    name,
                    "target" | "node_modules" | "build" | "dist" | "pkg" | "generated"
                ) {
                    continue;
                }
                stack.push(path);
            } else if is_counted_source_file(name)
                && let Ok(bytes) = fs::read(&path)
            {
                let lines = bytes
                    .split(|&b| b == b'\n')
                    .filter(|line| line.iter().any(|b| !b.is_ascii_whitespace()))
                    .count();
                total = total.saturating_add(lines as u64);
            }
        }
    }
    total
}

/// Counts non-blank non-generated source lines across `packages/`, `hosts/`, and `examples/`.
pub fn count_repo_source_loc(repo_root: &Path) -> u64 {
    COUNTED_SOURCE_ROOTS
        .iter()
        .map(|root| count_dir_source_loc(&repo_root.join(root)))
        .fold(0u64, u64::saturating_add)
}
