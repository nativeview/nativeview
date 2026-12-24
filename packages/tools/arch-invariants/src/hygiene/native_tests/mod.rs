//! [INV:no-silent-tests]: a native test file with its own `main` runs only when a build names it.
//! CMake says nothing about a file it does not know, so an unregistered test reads as a passing one.
//!
//! (The Kotlin side of the invariant, `@Test` methods JUnit ignores, is `gradle/test-build.gradle.kts`.)

use std::sync::LazyLock;

use regex::Regex;

use crate::{RepoIndex, Violation};

const NATIVE_EXTS: &[&str] = &[".c", ".cc", ".cpp", ".m", ".mm"];

static MAIN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^\s*(?:extern\s+.C.\s+)?int\s+main\s*\(").expect("main regex"));

/// Words of a CMake file: `foreach(_suite draw_list codec/ascii)` names `draw_list` and `ascii`.
static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z0-9_-]+").expect("word regex"));

/// `scripts/lib/module-sdk-tests.sh` finds and runs these by name.
fn is_module_client_test(rel: &str) -> bool {
    let Some((dir, name)) = rel.rsplit_once('/') else { return false };
    let stem = name.strip_suffix(".cpp").unwrap_or("");
    dir.ends_with("/cxx/tests") && (stem == "client" || stem.starts_with("client_") || stem.ends_with("_client_test"))
}

/// Whether `rel` (`packages/core/demo/tests/runtime/hooks.cpp`) is named by a build file:
/// - a CMake file of one of its parent directories names its stem (`foreach` lists do),
/// - a CMake file of its package names its path from `tests/`, or
/// - any build file names its path from the package directory.
fn is_registered(rel: &str, build_files: &[(String, String)]) -> bool {
    let (_, name) = rel.rsplit_once('/').unwrap_or(("", rel));
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let package_len = rel.match_indices('/').nth(2).map_or(0, |(at, _)| at + 1);
    let (package, in_package) = rel.split_at(package_len);
    let from_package = rel.splitn(3, '/').nth(2).unwrap_or(rel);
    let from_tests = in_package.rfind("tests/").map_or(in_package, |at| &in_package[at..]);
    build_files.iter().any(|(file, text)| {
        let is_parent = file.strip_suffix("CMakeLists.txt").is_some_and(|dir| rel.starts_with(dir));
        text.contains(from_package)
            || (!package.is_empty() && file.starts_with(package) && file.ends_with("CMakeLists.txt") && text.contains(from_tests))
            || (is_parent && WORD.find_iter(text).any(|word| word.as_str() == stem))
    })
}

pub fn check_native_tests_are_registered(idx: &RepoIndex) -> Vec<Violation> {
    let build_files: Vec<(String, String)> = idx
        .tracked
        .iter()
        .filter(|rel| {
            rel.ends_with("CMakeLists.txt") || rel.ends_with(".cmake") || rel.ends_with(".sh") || rel.ends_with(".rs") && rel.contains("/tests/")
        })
        .filter_map(|rel| Some((rel.clone(), idx.read_text(rel)?)))
        .collect();
    idx.tracked
        .iter()
        // A program under `fixtures/` is compiled by the Rust test that reads it.
        .filter(|rel| rel.contains("/tests/") && !rel.contains("/fixtures/") && NATIVE_EXTS.iter().any(|ext| rel.ends_with(ext)))
        .filter(|rel| !is_module_client_test(rel))
        .filter(|rel| idx.read_text(rel).is_some_and(|text| MAIN.is_match(&text)))
        .filter(|rel| !is_registered(rel, &build_files))
        .map(|rel| Violation::new(rel, 1, rel, "no build runs this test: register it in a CMakeLists.txt (`nv_add_module_test`)"))
        .collect()
}

#[cfg(test)]
mod tests;
