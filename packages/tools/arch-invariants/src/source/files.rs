//! Language-aware production-source classification and line counting, shared by the 650-line
//! production file cap ([`crate::hygiene::check_production_file_sizes`]) and the placement guards
//! ([`crate::placement`]).
//!
//! A file is production source when it has a [`CODE_EXTS`] extension, is not generated
//! (`.generated.`, or the gitignored generated Java package), is not a Gradle build script, and is
//! not test / bench / e2e tooling. Rust test-ness comes from the module tree
//! ([`crate::rust_modules`]): a file is test code only when rustc reaches it solely through
//! `#[cfg(test)]` modules or test / bench targets; an unreached file inside a `src/` directory
//! counts as production. Other languages use directory conventions ([`TEST_DIRS`]) plus `_test.` /
//! `_tests.` / `.test.` / `.spec.` file names.
//!
//! Every extension under a scanned unit is either code or a [`NON_CODE_EXTS`] entry, so a new
//! source language fails loudly instead of going uncounted.

use std::path::Path;
use std::sync::{Arc, LazyLock};

use syn::spanned::Spanned;

use super::memo::ContentMemo;
use crate::rust_modules::{RustFileKind, RustFileKinds};
use crate::source_lexer::{strip_path, Strip};
use crate::is_cfg_test_attr;

/// Source-code extensions: counted by the LOC ratchets and scanned by the policy guards.
pub const CODE_EXTS: &[&str] = &[
    "rs", "swift", "kt", "kts", "java", "c", "cc", "cpp", "cxx", "h", "hh", "hpp", "hxx", "inl", "ipp",
    "m", "mm", "dart", "ts", "tsx", "mts", "cts", "js", "mjs", "cjs", "jsx", "qml", "cs",
    // Shaders.
    "frag", "vert", "glsl", "hlsl", "metal", "wgsl", "wesl",
];

/// Reviewed extensions that are not production source: docs, data, manifests, assets and build
/// or CI tooling scripts. Any other extension under a scanned unit fails.
pub const NON_CODE_EXTS: &[&str] = &[
    "md", "json", "txt", "toml", "lock", "gitignore", "yaml", "yml", "xml", "plist", "properties",
    "modulemap", "pro", "png", "jar", "html", "css", "svg", "sh", "bat", "py", "gradle", "cmake",
    "podspec", "in", "entitlements", "xcconfig", "pbxproj", "storyboard", "xcscheme", "xcprivacy", "arb", "ttf", "nvpack",
];

/// Test tooling directories of the non-Rust languages.
pub const TEST_DIRS: &[&str] = &["tests", "test", "testFixtures", "Tests", "androidTest", "e2e", "bench", "benches"];

const TEST_NAME_MARKERS: &[&str] = &["_test.", "_tests.", ".test.", ".spec."];

fn ext(rel: &str) -> Option<&str> {
    Path::new(rel).extension()?.to_str()
}

/// The code extension of `rel`, if it has one of [`CODE_EXTS`].
pub fn code_ext(rel: &str) -> Option<&'static str> {
    let ext = ext(rel)?;
    CODE_EXTS.iter().copied().find(|&e| e == ext)
}

/// An extension that is neither code nor a reviewed non-code kind (extensionless files are not
/// source in any scanned language).
pub fn unknown_ext(rel: &str) -> Option<&str> {
    ext(rel).filter(|e| !CODE_EXTS.contains(e) && !NON_CODE_EXTS.contains(e))
}

/// Generated output: `*.generated.*` files and generated Java packages under
/// `io/github/nativeview/**/generated/*.java`.
pub fn is_generated_source(rel: &str) -> bool {
    rel.contains(".generated.")
        || (rel.ends_with(".java")
            && rel.contains("/io/github/nativeview/")
            && rel.contains("/generated/"))
}

/// Test, bench or e2e tooling in any language.
pub fn is_test_tooling(rust: &RustFileKinds, rel: &str) -> bool {
    if rel.ends_with(".rs") {
        return match rust.kind(rel) {
            RustFileKind::Production => false,
            RustFileKind::Test => true,
            // Unreached outside `src/` or inside a non-Rust test tree (e.g. Gradle
            // `src/test/resources/.../*.rs` fixtures): inputs that no crate compiles as production.
            RustFileKind::Unreached => {
                !(rel.starts_with("src/") || rel.contains("/src/"))
                    || rel.split('/').rev().skip(1).any(|dir| TEST_DIRS.contains(&dir))
            }
        };
    }
    let mut parts = rel.split('/');
    let file = parts.next_back().unwrap_or("");
    parts.any(|dir| TEST_DIRS.contains(&dir)) || TEST_NAME_MARKERS.iter().any(|m| file.contains(m))
}

/// Production source code: a code extension, not generated, not a build script, not test tooling.
pub fn is_production_source(rust: &RustFileKinds, rel: &str) -> bool {
    code_ext(rel).is_some() && !is_generated_source(rel) && !rel.ends_with(".gradle.kts") && !is_test_tooling(rust, rel)
}

type LineRanges = Arc<[(usize, usize)]>;
static PROD_LOC_MEMO: LazyLock<ContentMemo<Option<&'static str>, usize>> = LazyLock::new(ContentMemo::new);
static CFG_TEST_MEMO: LazyLock<ContentMemo<(), LineRanges>> = LazyLock::new(ContentMemo::new);

/// Production lines of `content`: non-blank lines once comments are stripped, minus
/// `#[cfg(test)]` items in Rust files.
///
/// # Panics
/// When a Rust file does not parse with `syn` (every workspace Rust file must).
pub fn production_loc(rel: &str, content: &str) -> usize {
    PROD_LOC_MEMO.get_or_insert(code_ext(rel), content, || {
        let code = strip_path(rel, content, Strip::Comments).unwrap_or_else(|| content.to_string());
        let test_ranges = if rel.ends_with(".rs") && content.contains("cfg") {
            let ast = syn::parse_file(content).unwrap_or_else(|e| {
                let at = e.span().start();
                #[expect(clippy::panic, reason = "workspace Rust files must parse")]
                {
                    panic!("{rel}:{}:{}: {e}", at.line, at.column)
                }
            });
            if is_cfg_test_attr(&ast.attrs) { vec![(1, usize::MAX)] } else { cfg_test_line_ranges(&ast.items) }
        } else {
            Vec::new()
        };
        code.lines()
            .enumerate()
            .filter(|(i, line)| !line.trim().is_empty() && !test_ranges.iter().any(|&(s, e)| (s..=e).contains(&(i + 1))))
            .count()
    })
}

/// 1-based inclusive line ranges of `#[cfg(test)]` items in a Rust file (whole-file
/// `(1, usize::MAX)` when the file itself carries `#![cfg(test)]`). Returns empty for non-Rust
/// files or files that fail to parse.
pub fn rust_cfg_test_ranges(rel: &str, raw: &str) -> Vec<(usize, usize)> {
    if !rel.ends_with(".rs") || !raw.contains("cfg") {
        return Vec::new();
    }
    CFG_TEST_MEMO
        .get_or_insert((), raw, || {
            let Ok(ast) = syn::parse_file(raw) else {
                return Arc::from([]);
            };
            if is_cfg_test_attr(&ast.attrs) {
                Arc::from([(1, usize::MAX)])
            } else {
                Arc::from(cfg_test_line_ranges(&ast.items))
            }
        })
        .to_vec()
}

/// Whether 1-based `line_1based` falls inside any inclusive `(start, end)` range.
pub fn line_in_ranges(line_1based: usize, ranges: &[(usize, usize)]) -> bool {
    ranges.iter().any(|&(s, e)| (s..=e).contains(&line_1based))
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
        syn::Item::Union(u) => &u.attrs,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_generated_source_exempts_module_owned_java_and_dot_generated() {
        assert!(is_generated_source(
            "packages/core/host-java/src/main/java/io/github/nativeview/host/generated/NvAbi.java"
        ));
        assert!(is_generated_source(
            "packages/modules/camera/android/src/main/java/io/github/nativeview/camera/generated/CameraAbi.java"
        ));
        assert!(is_generated_source("packages/core/host-cxx/include/nv/generated/nv_abi.generated.h"));
        assert!(!is_generated_source(
            "packages/modules/camera/android/src/main/java/io/github/nativeview/camera/CameraHost.java"
        ));
    }

    #[test]
    fn cfg_test_detection_handles_whitespace_before_paren() {
        let src = "fn prod() {}\n#[cfg (test)]\nmod tests {\n    fn t() {}\n}\n";
        let ranges = rust_cfg_test_ranges("a.rs", src);
        assert_eq!(ranges, vec![(2, 5)]);
        assert_eq!(production_loc("a.rs", src), 1);

        let newline_src = "fn prod() {}\n#[cfg\n(test)]\nmod tests {\n    fn t() {}\n}\n";
        let nl_ranges = rust_cfg_test_ranges("b.rs", newline_src);
        assert_eq!(nl_ranges, vec![(2, 6)]);
        assert_eq!(production_loc("b.rs", newline_src), 1);
    }
}
