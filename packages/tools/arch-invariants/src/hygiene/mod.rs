//! Repository hygiene invariants: open-only BACKLOG, generated-file naming & zero tracked
//! artifacts, `Zero-JSON` ban, personal paths/endpoints ratchet, crate `README.md` + doctest
//! hook enforcement, and the monotonic 650-line production source ratchet across all languages
//! (`CODE_EXTS`) in `packages/`, `hosts/`, and `examples/`.

pub mod bench;
pub mod component_dispatch;
pub mod dir_clutter;
pub mod docs_prose;
pub mod dom_readback;
pub mod extension_points;
pub mod handles;
pub mod hot_path;
pub mod island_attrs;
pub mod legacy_prefix;
pub mod namespaced_includes;
pub mod publish_closure;
pub mod purity;
pub mod stutter_names;
pub mod table_values;
pub mod theme;
pub mod workspace_hack;
pub mod zero_python;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

pub use crate::persistence_guard::{
    BANNED_LEGACY_PERSISTENCE_PATH_TOKENS, BANNED_LEGACY_PERSISTENCE_SYMBOLS,
    check_banned_legacy_persistence_paths, check_banned_legacy_persistence_symbols,
    detect_banned_legacy_persistence_symbol, is_banned_legacy_persistence_path,
};
use crate::source_files::{line_in_ranges, rust_cfg_test_ranges};
use crate::{
    DOC_EXCLUDES, RepoIndex, Violation, is_binary_ext, is_self_invariant_file,
};

pub const MAX_PROD_LINES: usize = 650;

/// Strictly sorted monotonic allowlist of production source files > 650 lines across `packages/`,
/// `hosts/`, and `examples/` (all languages in `CODE_EXTS`).
/// Fails if any listed file exceeds its ceiling OR drops to <= 650 lines (forcing ratchet downward to zero).
pub const EXISTING_OVERSIZE_ALLOWLIST: &[(&str, usize)] = &[];

/// Monotonic ratchet of pre-existing personal-path hits: `(path, max_hits)` (empty since Track 1B-1e).
const PENDING_CLEANUP_PERSONAL_PATHS: &[(&str, usize)] = &[];

const PERSONAL_SCAN_EXTS: &[&str] = &[
    ".rs",
    ".ts",
    ".js",
    ".mjs",
    ".swift",
    ".kt",
    ".kts",
    ".java",
    ".dart",
    ".cpp",
    ".hpp",
    ".h",
    ".c",
    ".mm",
    ".sh",
    ".toml",
    ".json",
    ".yml",
    ".yaml",
    ".properties",
    ".mdx",
    ".md",
];

pub fn check_backlog_open_only(idx: &RepoIndex) -> Vec<Violation> {
    let content = idx
        .read_text("docs/BACKLOG.md")
        .expect("docs/BACKLOG.md must exist");
    let mut violations = Vec::new();
    for (i, line) in content.lines().enumerate() {
        let t = line.trim_start();
        if t.starts_with("- [x]")
            || t.starts_with("- [X]")
            || t.starts_with("* [x]")
            || t.starts_with("* [X]")
        {
            violations.push(Violation::new(
                "docs/BACKLOG.md",
                i + 1,
                line,
                "docs/BACKLOG.md must stay open-only; move completed items to docs/CHANGELOG.md",
            ));
        }
    }
    violations
}

/// Askama template directories (`nativeview-codegen`): templates carry the `@generated`
/// banner of the files they render; they are sources, not generated output.
const ASKAMA_TEMPLATE_DIRS: &[&str] = &[
    "packages/core/codegen/templates/",
];

pub fn check_generated_files_and_artifacts(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    for rel in &idx.tracked {
        if rel.contains(".generated.") {
            violations.push(Violation::new(
                rel,
                0,
                rel,
                "Generated `*.generated.*` files must be gitignored and never tracked",
            ));
        }
        if rel.ends_with(".java") && rel.contains("/generated/") {
            violations.push(Violation::new(
                rel,
                0,
                rel,
                "Generated Java files under `**/generated/*.java` must never be tracked",
            ));
        }
        if rel.ends_with(".trace.json") || rel.ends_with(".perfetto.json") {
            violations.push(Violation::new(
                rel,
                0,
                rel,
                "Trace artifacts (`*.trace.json` / `*.perfetto.json`) must never be tracked",
            ));
        }
        if is_tracked_build_artifact_path(rel) {
            violations.push(Violation::new(
                rel,
                0,
                rel,
                "Build directories (`cxx/build*`, `{hosts,packages/{backends,packs,modules,core}}/**/{build,.build,.gradle,.kotlin,.dart_tool}`) must never be tracked",
            ));
        }

        if is_binary_ext(rel) || rel == "Cargo.lock" || is_self_invariant_file(rel) {
            continue;
        }
        if let Some(content) = idx.read_text(rel)
            && let Some((line_no, line)) = misnamed_generated_banner(rel, &content)
        {
            violations.push(Violation::new(
                rel,
                line_no,
                line,
                "Non-Java `@generated` file must include `.generated.` in its filename",
            ));
        }
    }
    violations
}

/// Returns `true` when `rel` sits inside a build/tooling artifact directory that must never be
/// tracked in git (`cxx/build*`, or `{build,.build,.gradle,.kotlin,.dart_tool}` under
/// `hosts/`, `packages/backends/`, `packages/packs/`, `packages/modules/`, or `packages/core/`).
/// A Rust module directory named `src/build/` is not treated as a build artifact.
pub fn is_tracked_build_artifact_path(rel: &str) -> bool {
    if rel.starts_with("cxx/build") {
        return true;
    }
    let in_guarded_root = rel.starts_with("hosts/")
        || rel.starts_with("packages/backends/")
        || rel.starts_with("packages/packs/")
        || rel.starts_with("packages/modules/")
        || rel.starts_with("packages/core/");
    if !in_guarded_root {
        return false;
    }
    let mut prev: Option<&str> = None;
    for seg in rel.split('/') {
        let is_build_dir = matches!(seg, ".build" | ".gradle" | ".kotlin" | ".dart_tool")
            || (seg == "build" && prev != Some("src"));
        if is_build_dir {
            return true;
        }
        prev = Some(seg);
    }
    false
}

/// The `@generated` banner line (1-based) of a file that carries one but is not named as generated
/// output: non-Java files need `.generated.` in the name, Java lives in `io/github/nativeview/host/generated/`.
/// Codegen templates carry the banner they emit; they are sources, not output. Text goldens under `<crate>/tests/golden/` pin generator output verbatim, banner included:
/// references, not output.
pub fn misnamed_generated_banner<'a>(rel: &str, content: &'a str) -> Option<(usize, &'a str)> {
    if ASKAMA_TEMPLATE_DIRS.iter().any(|dir| rel.starts_with(dir)) || rel.contains("/tests/golden/") {
        return None;
    }
    let (i, line) = content.lines().take(25).enumerate().find(|(_, line)| {
        let t = line.trim();
        let is_comment = ["//", "/*", "*", "#", "<!--"].iter().any(|p| t.starts_with(p));
        is_comment && t.contains("@generated")
    })?;
    let in_java_gen = rel.ends_with(".java") && rel.contains("/generated/");
    let has_dot_gen =
        std::path::Path::new(rel).file_name().and_then(|n| n.to_str()).is_some_and(|n| n.contains(".generated."));
    (!in_java_gen && !has_dot_gen).then_some((i + 1, line))
}

pub fn check_zero_json_buzzword(idx: &RepoIndex) -> Vec<Violation> {
    let needle = ["zero", "-", "json"].concat();
    let mut violations = Vec::new();
    for rel in &idx.tracked {
        if is_binary_ext(rel)
            || rel == "Cargo.lock"
            || DOC_EXCLUDES.contains(&rel.as_str())
            || is_self_invariant_file(rel)
        {
            continue;
        }
        if let Some(content) = idx.read_text(rel) {
            for (i, line) in content.lines().enumerate() {
                if contains_ascii_ci(line, &needle) {
                    violations.push(Violation::new(
                        rel,
                        i + 1,
                        line,
                        "Marketing buzzword `Zero-JSON` is banned in manifests, code, and active docs",
                    ));
                }
            }
        }
    }
    violations
}

pub fn check_personal_endpoints_or_paths(idx: &RepoIndex) -> Vec<Violation> {
    let pending: BTreeMap<&str, usize> = PENDING_CLEANUP_PERSONAL_PATHS.iter().copied().collect();
    let mut pending_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut violations = Vec::new();

    for rel in &idx.tracked {
        if is_binary_ext(rel)
            || is_self_invariant_file(rel)
            || rel == "docs/CHANGELOG.md"
            || !PERSONAL_SCAN_EXTS.iter().any(|ext| rel.ends_with(ext))
        {
            continue;
        }
        let is_test_or_doc = idx.is_test_tooling(rel)
            || rel.contains("/tests/")
            || rel.contains("examples/")
            || rel.ends_with(".md")
            || rel.ends_with(".mdx");
        let Some(content) = idx.read_text_arc(rel) else {
            continue;
        };
        if let Some(&max_hits) = pending.get(rel.as_str()) {
            let cfg_test_ranges = if is_test_or_doc {
                Vec::new()
            } else {
                rust_cfg_test_ranges(rel, &content)
            };
            for (i, line) in content.lines().enumerate() {
                let in_cfg_test = is_test_or_doc || line_in_ranges(i + 1, &cfg_test_ranges);
                if let Some(reason) = detect_personal_endpoint_or_path(line, in_cfg_test) {
                    let count = pending_counts.entry(rel.clone()).or_insert(0);
                    *count += 1;
                    if *count > max_hits {
                        violations.push(Violation::new(
                            rel,
                            i + 1,
                            line,
                            format!("Personal-path hits in `{rel}` grew to {count} (ceiling {max_hits}): {reason}"),
                        ));
                    }
                }
            }
        } else {
            let tag = if is_test_or_doc { "personal_paths_doc" } else { "personal_paths_prod" };
            let hits = crate::source::memo::memo_file_scan(tag, rel, &content, |r, text| {
                let cfg_test_ranges = if is_test_or_doc {
                    Vec::new()
                } else {
                    rust_cfg_test_ranges(r, text)
                };
                let mut out = Vec::new();
                for (i, line) in text.lines().enumerate() {
                    let in_cfg_test = is_test_or_doc || line_in_ranges(i + 1, &cfg_test_ranges);
                    if let Some(reason) = detect_personal_endpoint_or_path(line, in_cfg_test) {
                        out.push(Violation::new(r, i + 1, line, reason));
                    }
                }
                out
            });
            violations.extend(hits.iter().cloned());
        }
    }

    for &(p, max_hits) in PENDING_CLEANUP_PERSONAL_PATHS {
        let actual = pending_counts.get(p).copied().unwrap_or(0);
        if actual < max_hits {
            violations.push(Violation::new(
                p,
                0,
                format!("actual={actual}, allowlist={max_hits}"),
                "PENDING_CLEANUP_PERSONAL_PATHS entry dropped below ceiling — lower or delete it",
            ));
        }
    }
    violations
}

pub fn detect_personal_endpoint_or_path(line: &str, is_test_or_doc: bool) -> Option<&'static str> {
    if contains_ascii_ci(line, ".ts.net")
        || contains_ascii_ci(line, "ngrok.io")
        || contains_ascii_ci(line, "trycloudflare.com")
    {
        return Some("Hardcoded personal tunnel/Tailscale endpoint is forbidden");
    }
    if has_user_home_prefix(line, "/Users/")
        || has_user_home_prefix(line, "/home/")
        || ["C:\\Users\\", "c:\\Users\\", "C:/Users/", "c:/Users/"]
            .iter()
            .any(|p| has_user_home_prefix(line, p))
    {
        return Some("Hardcoded local user home directory path is forbidden");
    }
    if !is_test_or_doc && contains_rfc1918_ip(line) {
        return Some("Hardcoded private RFC1918 IP address in production code is forbidden");
    }
    None
}

/// Checks every `packages/**` crate has `README.md` (>= 5 non-empty lines) and checks whether
/// every library crate's `src/lib.rs` includes `doc = include_str!("../README.md")` under `doctest`.
pub fn check_crate_readmes_and_doctest_hooks(idx: &RepoIndex) -> (Vec<Violation>, Vec<Violation>) {
    let manifests: Vec<String> = idx
        .files_under("packages")
        .into_iter()
        .filter(|r| {
            r.ends_with("/Cargo.toml")
                && !ASKAMA_TEMPLATE_DIRS.iter().any(|dir| r.starts_with(dir))
        })
        .collect();
    assert!(!manifests.is_empty(), "expected crates under packages/");
    let mut v_readme = Vec::new();
    let mut v_doctest = Vec::new();
    for manifest in &manifests {
        let crate_dir = manifest.trim_end_matches("/Cargo.toml");
        let (readme, doctest) = crate_readme_and_doctest_hook(crate_dir, |rel| idx.read_text(rel));
        v_readme.extend(readme);
        v_doctest.extend(doctest);
    }
    (v_readme, v_doctest)
}

const SYNCED_README_MARKER: &str =
    "<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->";

/// The README (>= 5 non-empty lines) and `src/lib.rs` doctest-hook rules for one repository-relative
/// crate directory, reading repository-relative files through `read`.
pub fn crate_readme_and_doctest_hook(
    crate_dir: &str,
    read: impl Fn(&str) -> Option<String>,
) -> (Option<Violation>, Option<Violation>) {
    let rel = format!("{crate_dir}/README.md");
    let readme_content = read(&rel);
    let is_synced_from_lib = readme_content
        .as_deref()
        .is_some_and(|c| c.starts_with(SYNCED_README_MARKER));
    let readme = match readme_content {
        None => Some(Violation::new(rel, 0, "", "Every workspace crate under packages/ must have a factual README.md")),
        Some(content) => {
            let non_empty = content.lines().filter(|l| !l.trim().is_empty()).count();
            (non_empty < 5).then(|| {
                Violation::new(rel, 1, format!("{non_empty} non-empty lines"), "Crate README.md must have >= 5 non-empty lines")
            })
        }
    };
    let lib_rel = format!("{crate_dir}/src/lib.rs");
    let doctest = read(&lib_rel).and_then(|src| {
        if is_synced_from_lib {
            let has_inner_doc = src.lines().any(|l| l.trim_start().starts_with("//!"));
            return (!has_inner_doc).then(|| {
                Violation::new(
                    lib_rel,
                    1,
                    "synced README.md without crate-level `//!` docs",
                    "Crates synced by `cargo xtask docs sync` must carry crate-level `//!` docs in `src/lib.rs`",
                )
            });
        }
        let has_hook = syn::parse_file(&src).is_ok_and(|ast| has_readme_doctest_attr(&ast));
        (!has_hook).then(|| {
            Violation::new(
                lib_rel,
                1,
                "missing #![cfg_attr(doctest, doc = include_str!(\"../README.md\"))]",
                "Every `packages/**` library crate must wire README.md into rustdoc doctests or sync from `src/lib.rs` via `cargo xtask docs sync`",
            )
        })
    });
    (readme, doctest)
}

fn cfg_meta_mentions_doctest(meta: &syn::Meta) -> bool {
    match meta {
        syn::Meta::Path(p) => p.is_ident("doctest"),
        syn::Meta::List(list) if list.path.is_ident("all") => list
            .parse_args_with(
                syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated,
            )
            .is_ok_and(|items| items.iter().any(cfg_meta_mentions_doctest)),
        _ => false,
    }
}

fn has_readme_doctest_attr(ast: &syn::File) -> bool {
    ast.attrs.iter().any(|attr| {
        if !attr.path().is_ident("cfg_attr") {
            return false;
        }
        let Ok(items) = attr.parse_args_with(
            syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated,
        ) else {
            return false;
        };
        let mut iter = items.iter();
        let Some(cond) = iter.next() else {
            return false;
        };
        if !cfg_meta_mentions_doctest(cond) {
            return false;
        }
        iter.any(|m| {
            matches!(
                m,
                syn::Meta::NameValue(nv)
                    if nv.path.is_ident("doc")
                        && matches!(
                            &nv.value,
                            syn::Expr::Macro(em)
                                if em.mac.path.is_ident("include_str")
                                    && em.mac.tokens.to_string().replace(' ', "") == "\"../README.md\""
                        )
            )
        })
    })
}

/// Monotonic 650-line production source file ratchet across `packages/`, `hosts/`, `examples/`,
/// and `cxx/` covering every language in [`crate::source_files::CODE_EXTS`] (excluding tests,
/// benches, e2e, generated outputs, and `.gradle.kts` via [`RepoIndex::is_production_source`]).
pub fn check_production_file_sizes(idx: &RepoIndex) -> Vec<Violation> {
    let mut files = idx.files_under("packages");
    files.extend(idx.files_under("hosts"));
    files.extend(idx.files_under("examples"));
    files.extend(idx.files_under("cxx"));
    assert!(
        !files.is_empty(),
        "expected source files under packages/, hosts/, examples/ and cxx/"
    );

    let mut checked = 0usize;
    let violations = check_production_file_sizes_with(
        files.iter().map(String::as_str),
        |rel| idx.is_production_source(rel),
        |rel| {
            let text = idx.read_text_arc(rel)?;
            checked += 1;
            Some(text)
        },
    );
    assert!(
        checked > 0,
        "expected production source files under packages/, hosts/, examples/ and cxx/"
    );
    violations
}

/// Pure file-size ratchet core used by [`check_production_file_sizes`] and unit tests.
pub fn check_production_file_sizes_with<'a>(
    files: impl IntoIterator<Item = &'a str>,
    is_prod: impl Fn(&str) -> bool,
    mut read_text: impl FnMut(&str) -> Option<Arc<str>>,
) -> Vec<Violation> {
    assert!(
        EXISTING_OVERSIZE_ALLOWLIST
            .windows(2)
            .all(|w| w[0].0 < w[1].0),
        "EXISTING_OVERSIZE_ALLOWLIST must stay strictly sorted"
    );
    let allowlist: BTreeMap<&str, usize> = EXISTING_OVERSIZE_ALLOWLIST.iter().copied().collect();
    let mut still_oversize = BTreeSet::new();
    let mut violations = Vec::new();

    for rel in files {
        if !is_prod(rel) {
            continue;
        }
        let Some(content) = read_text(rel) else {
            continue;
        };
        let lines = content.lines().count();
        if lines > MAX_PROD_LINES {
            if let Some(&max_lines) = allowlist.get(rel) {
                still_oversize.insert(rel.to_owned());
                if lines > max_lines {
                    violations.push(Violation::new(
                        rel,
                        0,
                        format!("{lines} lines (ratchet ceiling {max_lines})"),
                        "Allowlisted oversize file grew past its monotonic ceiling; split instead of growing",
                    ));
                }
            } else {
                violations.push(Violation::new(
                    rel,
                    0,
                    format!("{lines} lines (limit {MAX_PROD_LINES})"),
                    "Production source file exceeds 650 lines; split into focused submodules",
                ));
            }
        }
    }

    for &(listed, _) in EXISTING_OVERSIZE_ALLOWLIST {
        if !still_oversize.contains(listed) {
            violations.push(Violation::new(
                listed,
                0,
                listed,
                "Allowlisted file is now <= 650 lines — delete from EXISTING_OVERSIZE_ALLOWLIST",
            ));
        }
    }
    violations
}

pub fn has_16_hex_literal(line: &str) -> bool {
    hex_literal_digit_counts(line).any(|digits| digits == 16)
}

/// Hex-digit counts (ignoring `_` separators) of every `0x`/`0X` literal in `line`.
pub fn hex_literal_digit_counts(line: &str) -> impl Iterator<Item = usize> + '_ {
    let bytes = line.as_bytes();
    let mut i = 0;
    std::iter::from_fn(move || {
        while i + 2 < bytes.len() {
            if bytes[i] == b'0' && (bytes[i + 1] == b'x' || bytes[i + 1] == b'X') {
                let mut j = i + 2;
                let mut digits = 0usize;
                while j < bytes.len() && (bytes[j].is_ascii_hexdigit() || bytes[j] == b'_') {
                    digits += usize::from(bytes[j].is_ascii_hexdigit());
                    j += 1;
                }
                i = j;
                if digits > 0 {
                    return Some(digits);
                }
            } else {
                i += 1;
            }
        }
        None
    })
}

pub(crate) fn contains_ascii_ci(haystack: &str, needle: &str) -> bool {
    let nb = needle.as_bytes();
    !nb.is_empty()
        && haystack
            .as_bytes()
            .windows(nb.len())
            .any(|w| w.eq_ignore_ascii_case(nb))
}

fn has_user_home_prefix(line: &str, prefix: &str) -> bool {
    let mut pos = 0;
    while let Some(idx) = line[pos..].find(prefix) {
        let rest = &line[pos + idx + prefix.len()..];
        let seg: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-' || *c == '.')
            .collect();
        if !seg.is_empty() && !matches!(seg.as_str(), "Shared" | "runner" | "user_placeholder") {
            return true;
        }
        pos += idx + prefix.len();
    }
    false
}

fn contains_rfc1918_ip(line: &str) -> bool {
    let bytes = line.as_bytes();
    for i in 0..bytes.len() {
        if !bytes[i].is_ascii_digit()
            || (i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'.'))
        {
            continue;
        }
        let end = bytes[i..]
            .iter()
            .take_while(|b| b.is_ascii_digit() || **b == b'.')
            .count()
            + i;
        let octets: Vec<u16> = line[i..end]
            .split('.')
            .filter_map(|s| (!s.is_empty()).then(|| s.parse::<u16>().ok()).flatten())
            .collect();
        if octets.len() == 4 && octets.iter().all(|o| *o <= 255) {
            let (a, b) = (octets[0], octets[1]);
            if a == 10 || (a == 192 && b == 168) || (a == 172 && (16..=31).contains(&b)) {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::is_tracked_build_artifact_path;

    #[test]
    fn detects_build_artifacts_across_hosts_backends_packs_modules_and_core() {
        for bad in [
            "cxx/build/foo.o",
            "hosts/macos-shell/build/a.out",
            "packages/backends/flutter/.dart_tool/package_config.json",
            "packages/packs/standard-flutter/build/unit_test_assets/FontManifest.json",
            "packages/modules/camera/flutter/build/app.dill",
            "packages/modules/linking/android/.gradle/caches/foo",
            "packages/core/host-java/build/classes/A.class",
            "packages/core/host-swift/.build/debug/NativeViewHost",
        ] {
            assert!(is_tracked_build_artifact_path(bad), "expected build artifact to be flagged: {bad}");
        }
        for ok in [
            "packages/tools/cli/src/build/mod.rs",
            "packages/core/codegen/src/build/mod.rs",
            "packages/modules/camera/build.rs",
            "packages/modules/camera/flutter/lib/nativeview_camera_flutter.dart",
            "packages/packs/standard-android/build.gradle.kts",
        ] {
            assert!(!is_tracked_build_artifact_path(ok), "unexpected false positive for source path: {ok}");
        }
    }
}
