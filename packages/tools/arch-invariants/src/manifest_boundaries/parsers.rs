//! Lightweight multi-language manifest parsers for `[INV:module-and-host-boundaries]`:
//! Cargo (`Cargo.toml`), SwiftPM (`Package.swift`), Gradle (`build.gradle.kts`,
//! `settings.gradle.kts`), and Dart/Flutter (`pubspec.yaml`); CMake lives in [`super::cmake`].

use crate::source_lexer::{strip, Lang, Strip};

/// One cross-layer dependency or path reference extracted from a manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestRef {
    pub line: usize,
    /// Canonicalized target (e.g. `hosts/apple-common`, `packages/modules/svg`, `nve::svg_cxx`,
    /// `dev.nve:compose-kit`).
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

/// Canonicalizes a path pointing into `hosts/<dir>` or `packages/modules/<cap>`.
fn canonical_layer_target(normalized: &str) -> Option<String> {
    for (prefix, depth) in [("hosts/", 2usize), ("packages/modules/", 3usize)] {
        if normalized == prefix.trim_end_matches('/') {
            return Some(normalized.to_string());
        }
        if normalized.starts_with(prefix) {
            let mut segs = normalized.split('/');
            let mut out = Vec::with_capacity(depth);
            for _ in 0..depth {
                if let Some(s) = segs.next() {
                    out.push(s);
                }
            }
            return Some(out.join("/"));
        }
    }
    None
}

/// Resolves a path literal that may be repo-root-prefixed (`${NVE_REPO_ROOT}/hosts/...`,
/// `hosts/...`, `packages/modules/...`) or parent-relative (`../...`) from `base_dir`.
pub(super) fn resolve_manifest_path(base_dir: &str, raw: &str) -> Option<String> {
    let cleaned = raw.trim().trim_matches(['"', '\'']).replace('\\', "/");
    if let Some(idx) = cleaned.find("hosts/") {
        return canonical_layer_target(&cleaned[idx..]);
    }
    if let Some(idx) = cleaned.find("packages/modules/") {
        return canonical_layer_target(&cleaned[idx..]);
    }
    // Strip leading `${CMAKE_CURRENT_SOURCE_DIR}/` or `${CMAKE_SOURCE_DIR}/` before normalizing.
    let rel_raw = cleaned
        .strip_prefix("${CMAKE_CURRENT_SOURCE_DIR}/")
        .or_else(|| cleaned.strip_prefix("${CMAKE_SOURCE_DIR}/"))
        .unwrap_or(&cleaned);
    // Only normalize paths that actually traverse `..` (bare coordinates like `dev.nve:foo` or
    // local subdirs inside a module must not be mistaken for cross-layer paths).
    if !rel_raw.contains("..") || rel_raw.starts_with("${") || rel_raw.starts_with('$') {
        return None;
    }
    let norm = normalize_rel_path(base_dir, rel_raw)?;
    canonical_layer_target(&norm)
}

/// Extracts quoted string literals `(line, content)` from comment-stripped code.
fn quoted_strings(stripped: &str) -> Vec<(usize, String, usize)> {
    let mut out = Vec::new();
    let bytes = stripped.as_bytes();
    let mut i = 0;
    let mut line = 1usize;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            line += 1;
            i += 1;
        } else if bytes[i] == b'"' {
            let start_line = line;
            let start_off = i;
            i += 1;
            let mut val = String::new();
            while i < bytes.len() && bytes[i] != b'"' {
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

pub(super) fn line_text(raw: &str, line_1based: usize) -> String {
    raw.lines().nth(line_1based.saturating_sub(1)).unwrap_or("").trim().to_string()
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
                || !rest.as_bytes()[pos - 1].is_ascii_alphanumeric() && rest.as_bytes()[pos - 1] != b'_';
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

pub fn extract_swift_path_refs(manifest: &str, raw: &str) -> Vec<ManifestRef> {
    let base = manifest_dir(manifest);
    let stripped = strip(Lang::Swift, raw, Strip::Comments);
    let mut out = Vec::new();
    for (line, val, offset) in quoted_strings(&stripped) {
        let before = stripped[..offset].trim_end();
        if !before.ends_with("path:") {
            continue;
        }
        // Only dependency `.package(path: ...)` references (ignore target-local `path: "Sources/..."`).
        let window_start = before.len().saturating_sub(64);
        let window = &before[window_start..];
        if !window.contains(".package(") {
            continue;
        }
        if let Some(target) = resolve_manifest_path(base, &val) {
            out.push(ManifestRef {
                line,
                target,
                is_private: false,
                snippet: line_text(raw, line),
            });
        }
    }
    out
}

pub fn extract_swift_library_targets(raw: &str) -> Vec<HostLibraryTarget> {
    let stripped = strip(Lang::Swift, raw, Strip::Comments);
    let mut out = Vec::new();
    let mut search = 0usize;
    while let Some(rel) = stripped[search..].find(".library(") {
        let start = search + rel;
        let line = stripped[..start].bytes().filter(|&b| b == b'\n').count() + 1;
        let tail = &stripped[start + ".library(".len()..];
        let name = tail
            .find("name:")
            .and_then(|pos| {
                let after = tail[pos + 5..].trim_start();
                let rest = after.strip_prefix('"')?;
                let end = rest.find('"')?;
                Some(rest[..end].to_string())
            })
            .unwrap_or_else(|| "<unnamed-swift-library>".to_string());
        out.push(HostLibraryTarget { line, name, snippet: line_text(raw, line) });
        search = start + ".library(".len();
    }
    out
}

// --- Gradle (build.gradle.kts / settings.gradle.kts) --------------------------------------------

const HOST_GRADLE_ARTIFACTS: &[&str] = &[
    "dev.nve:compose-kit",
    "dev.nve:nve-compose-kit",
    "dev.nve:android-shell",
];

pub fn extract_gradle_refs(manifest: &str, raw: &str) -> Vec<ManifestRef> {
    let base = manifest_dir(manifest);
    let stripped = strip(Lang::Kotlin, raw, Strip::Comments);
    let mut out = Vec::new();
    for (line, val, offset) in quoted_strings(&stripped) {
        let before = stripped[..offset].trim_end();
        let is_dep_call = [
            "compileOnly(",
            "implementation(",
            "api(",
            "runtimeOnly(",
            "testImplementation(",
            "testCompileOnly(",
        ]
        .iter()
        .any(|c| before.ends_with(c));
        if is_dep_call {
            if HOST_GRADLE_ARTIFACTS.iter().any(|&a| val == a || val.starts_with(&format!("{a}:"))) {
                let coord = val.split(':').take(2).collect::<Vec<_>>().join(":");
                out.push(ManifestRef {
                    line,
                    target: coord,
                    is_private: false,
                    snippet: line_text(raw, line),
                });
                continue;
            }
            if val.starts_with("dev.nve:nve-module-") || val.starts_with("dev.nve:module-") {
                let coord = val.split(':').take(2).collect::<Vec<_>>().join(":");
                out.push(ManifestRef {
                    line,
                    target: format!("packages/modules/{coord}"),
                    is_private: false,
                    snippet: line_text(raw, line),
                });
                continue;
            }
        }
        if let Some(target) = resolve_manifest_path(base, &val) {
            out.push(ManifestRef {
                line,
                target,
                is_private: false,
                snippet: line_text(raw, line),
            });
        }
    }
    out
}

pub fn extract_gradle_library_targets(raw: &str) -> Vec<HostLibraryTarget> {
    let stripped = strip(Lang::Kotlin, raw, Strip::Comments);
    let mut out = Vec::new();
    for (line, val, offset) in quoted_strings(&stripped) {
        let before = stripped[..offset].trim_end();
        let is_lib_plugin = (before.ends_with("id(")
            && matches!(val.as_str(), "com.android.library" | "java-library" | "org.jetbrains.kotlin.jvm"))
            || (before.ends_with("kotlin(") && val == "jvm");
        if is_lib_plugin {
            let name = if before.ends_with("kotlin(") {
                "org.jetbrains.kotlin.jvm".to_string()
            } else {
                val
            };
            out.push(HostLibraryTarget { line, name, snippet: line_text(raw, line) });
        }
    }
    out
}

// --- Dart / Flutter (pubspec.yaml) --------------------------------------------------------------

fn strip_yaml_comment(line: &str) -> &str {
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

pub fn extract_pubspec_path_refs(manifest: &str, raw: &str) -> Vec<ManifestRef> {
    let base = manifest_dir(manifest);
    let mut section = String::new();
    let mut out = Vec::new();
    for (idx, line) in raw.lines().enumerate() {
        let code = strip_yaml_comment(line);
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
        if let Some(rest) = trimmed.strip_prefix("path:") {
            let val = rest.trim().trim_matches(['"', '\'']);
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

pub fn extract_pubspec_library_target(raw: &str, has_lib_dart: bool) -> Option<HostLibraryTarget> {
    let mut pkg_name: Option<(usize, String, String)> = None;
    let mut has_plugin_decl = false;
    let mut in_flutter = false;
    for (idx, line) in raw.lines().enumerate() {
        let code = strip_yaml_comment(line);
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
    if !has_plugin_decl && !has_lib_dart {
        return None;
    }
    let (line, name, snippet) = pkg_name?;
    Some(HostLibraryTarget { line, name, snippet })
}
