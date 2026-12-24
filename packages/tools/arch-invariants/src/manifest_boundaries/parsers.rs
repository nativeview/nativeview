//! Lightweight multi-language manifest parsers for `[INV:module-and-host-boundaries]`:
//! Cargo (`Cargo.toml`), SwiftPM (`Package.swift`), CocoaPods (`*.podspec`), and Dart/Flutter
//! (`pubspec.yaml`); Gradle lives in [`super::gradle`] and CMake in [`super::cmake`].

use std::collections::BTreeSet;

use crate::line_at;
use crate::source_lexer::{lex_spans, strip, Lang, SpanKind, Strip};
pub(super) use crate::line_of_offset;

/// One cross-layer dependency or path reference extracted from a manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestRef {
    pub line: usize,
    /// Canonicalized target (e.g. `hosts/apple-common`, `packages/modules/svg`, `nv::svg_cxx`,
    /// `io.github.nativeview:compose-kit`).
    pub target: String,
    /// True when the reference is an explicitly `PRIVATE` CMake `target_link_libraries` edge.
    pub is_private: bool,
    pub snippet: String,
}

/// One library/SDK target declared in a `hosts/**` manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostLibraryTarget {
    pub line: usize,
    pub name: String,
    pub snippet: String,
}

/// Normalizes `raw` relative to `base_dir` (empty for repo root), collapsing `.` and `..`.
/// Returns `None` if `raw` escapes above the repository root.
pub fn normalize_rel_path(base_dir: &str, raw: &str) -> Option<String> {
    let cleaned = raw.trim().trim_matches(['"', '\'']).replace('\\', "/");
    if cleaned.is_empty() || cleaned.contains("://") {
        return None;
    }
    let mut parts: Vec<&str> = if cleaned.starts_with('/') {
        Vec::new()
    } else {
        base_dir.split('/').filter(|s| !s.is_empty()).collect()
    };
    for seg in cleaned.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p => parts.push(p),
        }
    }
    Some(parts.join("/"))
}

pub(super) fn manifest_dir(rel: &str) -> &str {
    rel.rsplit_once('/').map_or("", |(d, _)| d)
}

/// Canonicalizes a path pointing into `hosts/<dir>` (or bare `hosts`) or `packages/modules/<cap>`.
fn canonical_layer_target(normalized: &str) -> Option<String> {
    let trimmed = normalized.trim_end_matches('/');
    for (root, prefix, depth) in [
        ("hosts", "hosts/", 2usize),
        ("packages/modules", "packages/modules/", 3usize),
    ] {
        if trimmed == root {
            return Some(root.to_string());
        }
        if trimmed.starts_with(prefix) {
            let out: Vec<&str> = trimmed.split('/').take(depth).collect();
            return Some(out.join("/"));
        }
    }
    None
}

/// Finds `hosts` or `packages/modules` only at a leading path boundary (`/` or start-of-string)
/// and trailing path boundary (`/` or end-of-string), so `my-hosts/foo` never false-positives.
fn find_layer_at_boundary(cleaned: &str) -> Option<String> {
    let bytes = cleaned.as_bytes();
    for needle in ["packages/modules", "hosts"] {
        for (idx, _) in cleaned.match_indices(needle) {
            let leading_ok = idx == 0 || bytes[idx - 1] == b'/';
            let end = idx + needle.len();
            let trailing_ok = end == bytes.len() || bytes[end] == b'/';
            if leading_ok && trailing_ok {
                return canonical_layer_target(&cleaned[idx..]);
            }
        }
    }
    None
}

const KNOWN_PATH_VAR_PREFIXES: &[&str] = &[
    "${CMAKE_CURRENT_SOURCE_DIR}/",
    "${CMAKE_CURRENT_LIST_DIR}/",
    "${CMAKE_SOURCE_DIR}/",
    "${PROJECT_SOURCE_DIR}/",
    "$(PODS_TARGET_SRCROOT)/",
    "${PODS_TARGET_SRCROOT}/",
];

/// Resolves a single path literal that may be repo-root-prefixed (`${NV_REPO_ROOT}/hosts`,
/// `${NV_REPO_ROOT}/hosts/...`, `hosts/...`, `packages/modules/...`) or parent-relative
/// (`../...`, `${CMAKE_CURRENT_LIST_DIR}/../...`) from `base_dir`. Rejects URLs (`://`).
pub(super) fn resolve_manifest_path(base_dir: &str, raw: &str) -> Option<String> {
    let cleaned = raw.trim().trim_matches(['"', '\'']).replace('\\', "/");
    if cleaned.is_empty() || cleaned.contains("://") {
        return None;
    }
    let rel_raw = KNOWN_PATH_VAR_PREFIXES
        .iter()
        .find_map(|p| cleaned.strip_prefix(p))
        .unwrap_or(&cleaned);

    // Normalize relative `..` paths first so paths that traverse into and back out of a layer
    // (or climb from `packages/backends/<x>` into `../../modules/<cap>`) resolve accurately.
    if rel_raw.contains("..")
        && !rel_raw.starts_with('$')
        && let Some(norm) = normalize_rel_path(base_dir, rel_raw)
    {
        return canonical_layer_target(&norm);
    }
    find_layer_at_boundary(rel_raw)
}

/// Returns the substring inside a balanced `(...)` call starting right after the opening `(`.
/// Respects single/double quotes and backslash escapes so `)` inside a string never closes early.
pub(super) fn balanced_paren_slice(s: &str) -> &str {
    let bytes = s.as_bytes();
    let mut i = 0usize;
    let mut depth = 1usize;
    while i < bytes.len() && depth > 0 {
        match bytes[i] {
            b'"' | b'\'' => {
                let q = bytes[i];
                i += 1;
                while i < bytes.len() && bytes[i] != q {
                    if bytes[i] == b'\\' && i + 1 < bytes.len() {
                        i += 2;
                        continue;
                    }
                    i += 1;
                }
                if i < bytes.len() {
                    i += 1;
                }
            }
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return &s[..i];
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    s
}

/// Extracts quoted string literals `(line, content, byte_offset)` from comment-stripped code.
/// When `allow_single` is true, both `"..."` and `'...'` literals are extracted (Groovy/Ruby).
pub(super) fn quoted_strings(stripped: &str, allow_single: bool) -> Vec<(usize, String, usize)> {
    let mut out = Vec::new();
    let bytes = stripped.as_bytes();
    let mut i = 0;
    let mut line = 1usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\n' {
            line += 1;
            i += 1;
        } else if b == b'"' || (allow_single && b == b'\'') {
            let q = b;
            let start_line = line;
            let start_off = i;
            i += 1;
            let mut val = String::new();
            while i < bytes.len() && bytes[i] != q {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'\n' {
                    line += 1;
                }
                val.push(bytes[i] as char);
                i += 1;
            }
            if i < bytes.len() {
                i += 1;
            }
            out.push((start_line, val, start_off));
        } else {
            i += 1;
        }
    }
    out
}

fn strip_hash_comment(line: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    let bytes = line.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'\'' if !in_double => in_single = !in_single,
            b'"' if !in_single => in_double = !in_double,
            b'#' if !in_single && !in_double && (i == 0 || bytes[i - 1].is_ascii_whitespace()) => {
                return &line[..i];
            }
            _ => {}
        }
    }
    line
}

// --- Cargo.toml ---------------------------------------------------------------------------------

pub fn extract_cargo_path_refs(manifest: &str, raw: &str) -> Vec<ManifestRef> {
    let base = manifest_dir(manifest);
    let mut out = Vec::new();
    for (idx, line) in raw.lines().enumerate() {
        let code = line.split('#').next().unwrap_or("");
        let trimmed = code.trim_start();
        if ["description", "readme", "homepage", "repository", "documentation"]
            .iter()
            .any(|k| trimmed.starts_with(k))
        {
            continue;
        }
        let mut rest = code;
        while let Some(pos) = rest.find("path") {
            let before_ok = pos == 0
                || !rest.as_bytes()[pos - 1].is_ascii_alphanumeric()
                    && rest.as_bytes()[pos - 1] != b'_';
            let after = &rest[pos + 4..];
            let trimmed_after = after.trim_start();
            if before_ok
                && let Some(rhs) = trimmed_after.strip_prefix('=')
            {
                let rhs = rhs.trim_start();
                if let Some(quote) = rhs.chars().next().filter(|&c| c == '"' || c == '\'')
                    && let Some(end) = rhs[1..].find(quote)
                {
                    let val = &rhs[1..1 + end];
                    if let Some(target) = resolve_manifest_path(base, val) {
                        out.push(ManifestRef {
                            line: idx + 1,
                            target,
                            is_private: false,
                            snippet: line.trim().to_string(),
                        });
                    }
                }
            }
            rest = after;
        }
    }
    out
}

// --- Package.swift ------------------------------------------------------------------------------

fn unwrap_swift_string(tok: &str) -> Option<&str> {
    let hashes = tok.bytes().take_while(|&b| b == b'#').count();
    let inner = &tok[hashes..];
    if !inner.starts_with('"') {
        return None;
    }
    let end_hashes = inner.bytes().rev().take_while(|&b| b == b'#').count();
    if end_hashes < hashes || inner.len() < hashes + 2 {
        return None;
    }
    let quoted = &inner[..inner.len() - hashes];
    if let Some(body) = quoted.strip_prefix("\"\"\"").and_then(|s| s.strip_suffix("\"\"\"")) {
        Some(body)
    } else {
        quoted.strip_prefix('"').and_then(|s| s.strip_suffix('"'))
    }
}

/// Scans all non-comment string literals in `Package.swift` (normal, triple-quoted, and raw
/// `#"..."#`) across `.package(`, `.target(`, `.binaryTarget(`, `.headerSearchPath(`, etc.
pub fn extract_swift_path_refs(manifest: &str, raw: &str) -> Vec<ManifestRef> {
    let base = manifest_dir(manifest);
    let mut out = Vec::new();
    let mut cursor = 0usize;
    let mut line = 1usize;
    for span in lex_spans(Lang::Swift, raw).iter() {
        if span.kind != SpanKind::Literal {
            continue;
        }
        line += raw[cursor..span.start].bytes().filter(|&b| b == b'\n').count();
        cursor = span.start;
        let tok = &raw[span.start..span.end];
        if let Some(val) = unwrap_swift_string(tok)
            && let Some(target) = resolve_manifest_path(base, val)
        {
            out.push(ManifestRef {
                line,
                target,
                is_private: false,
                snippet: line_at(raw, line).trim().to_string(),
            });
        }
    }
    out
}

/// Extracts `.library(...)` product declarations, strictly bounded to each `.library(...)`'s
/// matching `)` so an unnamed `.library(...)` never scans into a subsequent `.target(name: ...)`.
pub fn extract_swift_library_targets(raw: &str) -> Vec<HostLibraryTarget> {
    let stripped = strip(Lang::Swift, raw, Strip::Comments);
    let mut out = Vec::new();
    let mut search = 0usize;
    while let Some(rel) = stripped[search..].find(".library(") {
        let start = search + rel;
        let line = line_of_offset(&stripped, start);
        let body = balanced_paren_slice(&stripped[start + ".library(".len()..]);
        let name = body
            .find("name:")
            .and_then(|pos| {
                let after = body[pos + 5..].trim_start();
                let hashes = after.bytes().take_while(|&b| b == b'#').count();
                let rest = after[hashes..].strip_prefix('"')?;
                let close = format!("\"{}", "#".repeat(hashes));
                let end = rest.find(&close)?;
                Some(rest[..end].to_string())
            })
            .unwrap_or_else(|| "<unnamed-swift-library>".to_string());
        out.push(HostLibraryTarget { line, name, snippet: line_at(raw, line).trim().to_string() });
        search = start + ".library(".len();
    }
    out
}

// --- CocoaPods (*.podspec) ----------------------------------------------------------------------

pub fn extract_podspec_path_refs(manifest: &str, raw: &str) -> Vec<ManifestRef> {
    let base = manifest_dir(manifest);
    let mut out = Vec::new();
    let mut seen: BTreeSet<(usize, String)> = BTreeSet::new();
    for (idx, line) in raw.lines().enumerate() {
        let code = strip_hash_comment(line);
        for (_, val, _) in quoted_strings(code, true) {
            for tok in val.split_whitespace() {
                if let Some(target) = resolve_manifest_path(base, tok)
                    && seen.insert((idx + 1, target.clone()))
                {
                    out.push(ManifestRef {
                        line: idx + 1,
                        target,
                        is_private: false,
                        snippet: line.trim().to_string(),
                    });
                }
            }
        }
    }
    out
}

// --- Dart / Flutter (pubspec.yaml) --------------------------------------------------------------

fn extract_yaml_path_values(trimmed: &str) -> Vec<&str> {
    let mut vals = Vec::new();
    if let Some(rest) = trimmed.strip_prefix("path:") {
        vals.push(rest.trim().trim_matches(['"', '\'']));
        return vals;
    }
    // Flow-style YAML mappings, e.g. `foo: { path: ../../modules/bar, version: ^1.0 }`.
    if let Some(brace_start) = trimmed.find('{') {
        let inner = &trimmed[brace_start + 1..];
        let flow = inner.split('}').next().unwrap_or(inner);
        for entry in flow.split(',') {
            let entry = entry.trim();
            if let Some(rest) = entry.strip_prefix("path:") {
                vals.push(rest.trim().trim_matches(['"', '\'']));
            }
        }
    }
    vals
}

pub fn extract_pubspec_path_refs(manifest: &str, raw: &str) -> Vec<ManifestRef> {
    let base = manifest_dir(manifest);
    let mut section = String::new();
    let mut out = Vec::new();
    for (idx, line) in raw.lines().enumerate() {
        let code = strip_hash_comment(line);
        let trimmed = code.trim();
        if trimmed.is_empty() {
            continue;
        }
        let indent = code.len() - code.trim_start().len();
        if indent == 0 {
            if let Some((key, _)) = trimmed.split_once(':') {
                section = key.trim().to_string();
            }
            continue;
        }
        if !matches!(section.as_str(), "dependencies" | "dev_dependencies" | "dependency_overrides") {
            continue;
        }
        for val in extract_yaml_path_values(trimmed) {
            if let Some(target) = resolve_manifest_path(base, val) {
                out.push(ManifestRef {
                    line: idx + 1,
                    target,
                    is_private: false,
                    snippet: line.trim().to_string(),
                });
            }
        }
    }
    out
}

pub fn extract_pubspec_library_target(
    raw: &str,
    has_non_main_lib_dart: bool,
) -> Option<HostLibraryTarget> {
    let mut pkg_name: Option<(usize, String, String)> = None;
    let mut has_plugin_decl = false;
    let mut in_flutter = false;
    for (idx, line) in raw.lines().enumerate() {
        let code = strip_hash_comment(line);
        let trimmed = code.trim();
        if trimmed.is_empty() {
            continue;
        }
        let indent = code.len() - code.trim_start().len();
        if indent == 0 {
            in_flutter = trimmed.starts_with("flutter:");
            if let Some(rest) = trimmed.strip_prefix("name:") {
                let name = rest.trim().trim_matches(['"', '\'']).to_string();
                if !name.is_empty() {
                    pkg_name = Some((idx + 1, name, line.trim().to_string()));
                }
            }
        } else if in_flutter && trimmed.starts_with("plugin:") {
            has_plugin_decl = true;
        }
    }
    if !has_plugin_decl && !has_non_main_lib_dart {
        return None;
    }
    let (line, name, snippet) = pkg_name?;
    Some(HostLibraryTarget { line, name, snippet })
}

/// Every `"…"` literal of `src`.
pub(super) fn quoted_strings(src: &str) -> Vec<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r#""([^"]+)""#).expect("quoted regex"));
    re.captures_iter(src).map(|c| c[1].to_string()).collect()
}

/// The text inside the `[…]` assigned after `marker`, and what follows it.
pub(super) fn extract_bracket_block_with_tail<'a>(src: &'a str, marker: &str) -> Option<(&'a str, &'a str)> {
    let rest = &src[src.find(marker)?..];
    let rest = &rest[rest.find('=')? + 1..];
    let open = rest.find('[')?;
    let mut depth = 0usize;
    for (idx, ch) in rest[open..].char_indices() {
        match ch {
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some((&rest[open + 1..open + idx], &rest[open + idx + 1..]));
                }
            }
            _ => {}
        }
    }
    None
}

/// The text inside the `[…]` assigned after `marker`.
pub(super) fn extract_bracket_block<'a>(src: &'a str, marker: &str) -> Option<&'a str> {
    extract_bracket_block_with_tail(src, marker).map(|(block, _)| block)
}
