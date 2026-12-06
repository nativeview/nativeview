//! [INV:island-attr-single-source]: the island DOM vocabulary is spelled once, in
//! `nativeview_island::attr`; every production SSR writer, browser controller, host page and
//! sanitizer uses those constants, so no second, unread vocabulary can drift in again.

use crate::source_files::{line_in_ranges, rust_cfg_test_ranges};
use crate::{RepoIndex, Violation, is_binary_ext, is_self_invariant_file};

/// The one file allowed to spell the island vocabulary.
pub const ISLAND_ATTR_OWNER: &str = "packages/modules/island/src/lib.rs";

/// Island attribute / event spellings (current and retired, HTML and `dataset` forms, and the
/// un-prefixed raw-attribute keys that `HtmlDataAttrs` would turn into `data-nv-…`).
const NEEDLES: &[&str] = &[
    "data-nv-island",
    "data-nv-hydrate",
    "data-nv-trigger",
    "nv:island-hydrated",
    "nvIsland",
    "nvHydrate",
    "nvTrigger",
    "\"nv-island\"",
    "\"nv-hydrate\"",
];

/// Production sources: code and host pages (docs, tests and e2e harnesses may name the attributes
/// they assert on).
const SCANNED_EXTS: &[&str] = &[
    ".rs", ".html", ".js", ".ts", ".kt", ".java", ".swift", ".dart", ".cpp", ".h", ".mm",
];

pub fn island_attr_needle(line: &str) -> Option<&'static str> {
    NEEDLES.iter().copied().find(|n| line.contains(n))
}

pub fn check_island_attr_single_source(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut scanned = 0usize;
    for rel in &idx.tracked {
        if rel == ISLAND_ATTR_OWNER
            || is_binary_ext(rel)
            || is_self_invariant_file(rel)
            || !SCANNED_EXTS.iter().any(|ext| rel.ends_with(ext))
            || rel.contains("/e2e/")
            || rel.contains("/tests/")
            || rel.contains("/benches/")
            || idx.is_test_tooling(rel)
        {
            continue;
        }
        let Some(content) = idx.read_text(rel) else {
            continue;
        };
        scanned += 1;
        let cfg_test = rust_cfg_test_ranges(rel, &content);
        for (i, line) in content.lines().enumerate() {
            if line_in_ranges(i + 1, &cfg_test) {
                continue;
            }
            if let Some(needle) = island_attr_needle(line) {
                violations.push(Violation::new(
                    rel,
                    i + 1,
                    line,
                    format!("`{needle}` spells the island vocabulary; use `nativeview_island::attr` ({ISLAND_ATTR_OWNER})"),
                ));
            }
        }
    }
    assert!(scanned > 0, "island_attr_single_source must scan > 0 files");
    violations
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn needles_cover_every_spelling_and_spare_unrelated_attrs() {
        for hit in [
            "write_attr(\"data-nv-island-host\", app, out);",
            "el.getAttribute('data-nv-hydrate')",
            "root.dataset.nvIslandState = state;",
            "(\"nv-hydrate\".to_owned(), v)",
            "new CustomEvent('nv:island-hydrated')",
        ] {
            assert!(island_attr_needle(hit).is_some(), "{hit}");
        }
        for miss in ["data-nv-root", "data-nv-app", "data-nv-hydration-probe", "nv-island-web"] {
            assert_eq!(island_attr_needle(miss), None, "{miss}");
        }
    }
}
