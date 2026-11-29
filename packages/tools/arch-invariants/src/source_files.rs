//! Language-aware production-source classification and line counting, shared by the 650-line
//! production file cap ([`crate::hygiene::check_production_file_sizes`]) and the placement LOC
//! ratchets ([`crate::placement::loc_ratchet`]).
//!
//! A file is production source when it has a code extension, is not generated (`.generated.`, or
//! the gitignored generated Java package), and is not test / bench / e2e / example tooling. Rust
//! uses [`is_test_or_bench_rs`]; other languages use their directory conventions (`tests/`,
//! `test/`, `Tests/`, `androidTest/`, `e2e/`, `bench/`, `example/`) plus `_test.` / `_tests.` /
//! `.test.` / `.spec.` file names.

use std::path::Path;

use syn::spanned::Spanned;

use crate::{is_cfg_test_attr, is_test_or_bench_rs};

/// Source-code extensions counted by the LOC ratchets (build scripts, manifests and docs are not).
pub const CODE_EXTS: &[&str] = &[
    "rs", "swift", "kt", "java", "c", "cc", "cpp", "h", "hpp", "m", "mm", "dart", "ts", "tsx",
    "mjs", "js", "qml",
];

const TEST_DIRS: &[&str] = &[
    "tests", "test", "Tests", "androidTest", "e2e", "bench", "benches", "example", "examples",
];

const TEST_NAME_MARKERS: &[&str] = &["_test.", "_tests.", ".test.", ".spec."];

/// The code extension of `rel`, if it has one of [`CODE_EXTS`].
pub fn code_ext(rel: &str) -> Option<&'static str> {
    let ext = Path::new(rel).extension()?.to_str()?;
    CODE_EXTS.iter().copied().find(|&e| e == ext)
}

/// Generated output: `*.generated.*` files and the generated Java package.
pub fn is_generated_source(rel: &str) -> bool {
    rel.contains(".generated.") || rel.contains("/dev/nve/host/generated/")
}

/// Test, bench, e2e or example tooling in any language.
pub fn is_test_tooling(rel: &str) -> bool {
    if rel.ends_with(".rs") {
        return is_test_or_bench_rs(rel);
    }
    let mut parts = rel.split('/');
    let file = parts.next_back().unwrap_or("");
    parts.any(|dir| TEST_DIRS.contains(&dir)) || TEST_NAME_MARKERS.iter().any(|m| file.contains(m))
}

/// Production source code: a code extension, not generated, not test tooling.
pub fn is_production_source(rel: &str) -> bool {
    code_ext(rel).is_some() && !is_generated_source(rel) && !is_test_tooling(rel)
}

/// Production lines of `content`: every line, minus `#[cfg(test)]` item bodies in Rust files.
///
/// # Panics
/// When a Rust file does not parse with `syn` (every workspace Rust file must).
pub fn production_loc(rel: &str, content: &str) -> usize {
    let total = content.lines().count();
    if !rel.ends_with(".rs") || !content.contains("cfg(test)") {
        return total;
    }
    let ast = syn::parse_file(content).unwrap_or_else(|e| {
        let at = e.span().start();
        #[expect(clippy::panic, reason = "workspace Rust files must parse")]
        {
            panic!("{rel}:{}:{}: {e}", at.line, at.column)
        }
    });
    let test_lines: usize = cfg_test_line_ranges(&ast.items)
        .iter()
        .map(|&(start, end)| end + 1 - start)
        .sum();
    total.saturating_sub(test_lines)
}

/// 1-based inclusive line ranges of `#[cfg(test)]` items, descending into inline modules.
pub fn cfg_test_line_ranges(items: &[syn::Item]) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    for item in items {
        if item_attrs(item).is_some_and(is_cfg_test_attr) {
            let span = item.span();
            ranges.push((span.start().line, span.end().line));
        } else if let syn::Item::Mod(m) = item
            && let Some((_, sub)) = &m.content
        {
            ranges.extend(cfg_test_line_ranges(sub));
        }
    }
    ranges
}

/// The attributes of an item kind that can carry `#[cfg(test)]`.
pub fn item_attrs(item: &syn::Item) -> Option<&[syn::Attribute]> {
    Some(match item {
        syn::Item::Mod(m) => &m.attrs,
        syn::Item::Fn(f) => &f.attrs,
        syn::Item::Struct(s) => &s.attrs,
        syn::Item::Enum(e) => &e.attrs,
        syn::Item::Trait(t) => &t.attrs,
        syn::Item::Macro(m) => &m.attrs,
        syn::Item::Type(t) => &t.attrs,
        syn::Item::Impl(i) => &i.attrs,
        syn::Item::Const(c) => &c.attrs,
        syn::Item::Static(s) => &s.attrs,
        syn::Item::Use(u) => &u.attrs,
        _ => return None,
    })
}
