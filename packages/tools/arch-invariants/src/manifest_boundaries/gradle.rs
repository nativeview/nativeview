//! Gradle (`build.gradle`, `build.gradle.kts`, `settings.gradle`, `settings.gradle.kts`)
//! boundary extractors for `[INV:module-and-host-boundaries]`.

use std::collections::BTreeSet;

use crate::line_at;
use crate::source_lexer::{strip, Lang, Strip};

use super::parsers::{
    balanced_paren_slice, line_of_offset, manifest_dir, quoted_strings, resolve_manifest_path,
    HostLibraryTarget, ManifestRef,
};

const HOST_GRADLE_ARTIFACTS: &[&str] = &[
    "io.github.nativeview:compose-kit",
    "io.github.nativeview:nv-compose-kit",
    "io.github.nativeview:android-shell",
];

const HOST_GRADLE_SUBPROJECTS: &[&str] = &[
    "compose-kit",
    "nv-compose-kit",
    "android-shell",
];

const GRADLE_LIB_PLUGIN_IDS: &[&str] = &[
    "com.android.library",
    "com.android.dynamic-feature",
    "java",
    "java-library",
    "org.jetbrains.kotlin.jvm",
    "org.jetbrains.kotlin.multiplatform",
    "kotlin-multiplatform",
];

const CATALOG_LIB_SUFFIXES: &[&str] = &[
    "androidlibrary",
    "androiddynamicfeature",
    "javalibrary",
    "kotlinjvm",
    "kotlinmultiplatform",
];

/// Extracts `rootProject.name = "..."` (or `'...'`) from a Gradle `settings.gradle{.kts}` file.
pub fn extract_gradle_root_project_name(raw: &str) -> Option<String> {
    let stripped = strip(Lang::Kotlin, raw, Strip::Comments);
    for (_, val, offset) in quoted_strings(&stripped, true) {
        let before = stripped[..offset].trim_end();
        if let Some(lhs) = before.strip_suffix('=')
            && lhs.trim_end().ends_with("rootProject.name")
            && !val.is_empty()
        {
            return Some(val);
        }
    }
    None
}

fn trailing_ident(s: &str) -> &str {
    let bytes = s.as_bytes();
    let mut start = bytes.len();
    while start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_') {
        start -= 1;
    }
    &s[start..]
}

fn is_gradle_dep_config(ident: &str) -> bool {
    matches!(ident, "implementation" | "compileOnly" | "api" | "runtimeOnly")
        || ident.ends_with("Implementation")
        || ident.ends_with("CompileOnly")
        || ident.ends_with("Api")
        || ident.ends_with("RuntimeOnly")
}

/// True when `before` immediately precedes a Gradle dependency coordinate string (Kotlin DSL
/// `cfg("...")` / `cfg(testFixtures("..."))` / `substitute(module("..."))` or Groovy `cfg '...'`).
fn is_gradle_dep_context(before: &str) -> bool {
    let mut s = before.trim_end();
    loop {
        if let Some(inner) = s.strip_suffix('(') {
            let ident = trailing_ident(inner.trim_end());
            if is_gradle_dep_config(ident) || ident == "module" {
                return true;
            }
            if matches!(ident, "testFixtures" | "platform" | "enforcedPlatform") {
                s = inner.trim_end()[..inner.trim_end().len() - ident.len()].trim_end();
                continue;
            }
            return false;
        }
        let ident = trailing_ident(s);
        return is_gradle_dep_config(ident);
    }
}

fn classify_dev_nv_artifact(
    artifact: &str,
    known_module_artifacts: &BTreeSet<String>,
) -> Option<String> {
    let coord = format!("io.github.nativeview:{artifact}");
    if HOST_GRADLE_ARTIFACTS.contains(&coord.as_str()) {
        return Some(coord);
    }
    if known_module_artifacts.contains(artifact)
        || artifact.starts_with("nativeview-module-")
        || artifact.starts_with("module-")
    {
        return Some(format!("packages/modules/{coord}"));
    }
    None
}

fn named_arg_value(slice: &str, key: &str) -> Option<String> {
    for (_, val, offset) in quoted_strings(slice, true) {
        let before = slice[..offset].trim_end();
        let Some(lhs) = before.strip_suffix('=').or_else(|| before.strip_suffix(':')) else {
            continue;
        };
        let lhs = lhs.trim_end();
        if trailing_ident(lhs) == key {
            return Some(val);
        }
    }
    None
}

fn classify_gradle_subproject(
    proj: &str,
    known_module_artifacts: &BTreeSet<String>,
    known_module_caps: &BTreeSet<String>,
) -> Option<String> {
    let segs: Vec<&str> = proj.split(':').filter(|s| !s.is_empty()).collect();
    if segs.is_empty() {
        return None;
    }
    if let Some(pos) = segs.iter().position(|&s| s == "hosts") {
        return Some(match segs.get(pos + 1) {
            Some(next) => format!("hosts/{next}"),
            None => "hosts".to_string(),
        });
    }
    if let Some(&host_sub) = segs.iter().find(|&&s| HOST_GRADLE_SUBPROJECTS.contains(&s)) {
        return Some(format!("hosts/{host_sub}"));
    }
    let is_module = segs.contains(&"modules")
        || segs.iter().any(|&s| {
            known_module_artifacts.contains(s)
                || known_module_caps.contains(s)
                || s.starts_with("nativeview-module-")
                || s.starts_with("module-")
        });
    if is_module {
        return Some(format!("packages/modules/project({proj})"));
    }
    None
}

fn push_unique(
    out: &mut Vec<ManifestRef>,
    seen: &mut BTreeSet<(usize, String)>,
    raw: &str,
    line: usize,
    target: String,
) {
    if seen.insert((line, target.clone())) {
        out.push(ManifestRef {
            line,
            target,
            is_private: false,
            snippet: line_at(raw, line).trim().to_string(),
        });
    }
}

/// Scans Kotlin (`.gradle.kts`) and Groovy (`.gradle`) build/settings scripts for host/module
/// coordinates, named-arg `group = "io.github.nativeview", name = "..."`, `project(":...")`, and path refs.
pub fn extract_gradle_refs(
    manifest: &str,
    raw: &str,
    known_module_artifacts: &BTreeSet<String>,
    known_module_caps: &BTreeSet<String>,
) -> Vec<ManifestRef> {
    let base = manifest_dir(manifest);
    let stripped = strip(Lang::Kotlin, raw, Strip::Comments);
    let mut out = Vec::new();
    let mut seen: BTreeSet<(usize, String)> = BTreeSet::new();

    // 1. Direct coordinate strings and path literals.
    for (line, val, offset) in quoted_strings(&stripped, true) {
        let before = stripped[..offset].trim_end();
        if is_gradle_dep_context(before)
            && let Some(rest) = val.strip_prefix("io.github.nativeview:")
        {
            let artifact = rest.split(':').next().unwrap_or(rest);
            if let Some(target) = classify_dev_nv_artifact(artifact, known_module_artifacts) {
                push_unique(&mut out, &mut seen, raw, line, target);
                continue;
            }
        }
        if let Some(target) = resolve_manifest_path(base, &val) {
            push_unique(&mut out, &mut seen, raw, line, target);
        }
    }

    // 2. Named-arg dependencies (`group = "io.github.nativeview", name = "..."` / Groovy `group: 'io.github.nativeview', name: '...'`).
    let bytes = stripped.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let ident = &stripped[start..i];
            let prev_ok = start == 0
                || (!bytes[start - 1].is_ascii_alphanumeric()
                    && bytes[start - 1] != b'_'
                    && bytes[start - 1] != b'.');
            if !prev_ok {
                continue;
            }
            let after = &stripped[i..];
            let ws = after.len() - after.trim_start_matches([' ', '\t']).len();
            let rest = &after[ws..];
            if ident == "project" && let Some(inner_start) = rest.strip_prefix('(') {
                let body = balanced_paren_slice(inner_start);
                if let Some((_, proj, _)) = quoted_strings(body, true).into_iter().next()
                    && let Some(target) =
                        classify_gradle_subproject(&proj, known_module_artifacts, known_module_caps)
                {
                    let line = line_of_offset(&stripped, start);
                    push_unique(&mut out, &mut seen, raw, line, target);
                }
            } else if is_gradle_dep_config(ident) {
                let slice = if let Some(inner_start) = rest.strip_prefix('(') {
                    balanced_paren_slice(inner_start)
                } else {
                    rest.split('\n').next().unwrap_or("")
                };
                if slice.contains("io.github.nativeview")
                    && named_arg_value(slice, "group").as_deref() == Some("io.github.nativeview")
                    && let Some(artifact) = named_arg_value(slice, "name")
                    && let Some(target) =
                        classify_dev_nv_artifact(&artifact, known_module_artifacts)
                {
                    let line = line_of_offset(&stripped, start);
                    push_unique(&mut out, &mut seen, raw, line, target);
                }
            }
        } else {
            i += 1;
        }
    }

    out
}

fn is_apply_plugin_context(before: &str) -> bool {
    let Some(lhs) = before.strip_suffix('=').or_else(|| before.strip_suffix(':')) else {
        return false;
    };
    let lhs = lhs.trim_end();
    if trailing_ident(lhs) != "plugin" {
        return false;
    }
    let prefix = lhs[..lhs.len() - "plugin".len()].trim_end();
    let prefix = prefix.strip_suffix('(').map_or(prefix, str::trim_end);
    trailing_ident(prefix) == "apply"
}

fn is_id_call_context(before: &str) -> bool {
    let s = before.strip_suffix('(').map_or(before, str::trim_end);
    if trailing_ident(s) != "id" {
        return false;
    }
    let lead = &s[..s.len() - "id".len()];
    lead.is_empty() || !lead.ends_with('.')
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn starts_with_keyword(s: &str, kw: &str) -> bool {
    s.strip_prefix(kw)
        .is_some_and(|rest| rest.is_empty() || !is_ident_byte(rest.as_bytes()[0]))
}

/// Scans a Gradle plugin declaration tail from `offset`, continuing across line breaks whenever
/// inside parentheses or when the next non-whitespace token chains onto the declaration with
/// `.`, `version`, or `apply`.
fn gradle_plugin_statement_tail(stripped: &str, offset: usize) -> &str {
    let tail = &stripped[offset..];
    let bytes = tail.as_bytes();
    let mut i = 0usize;
    let mut paren_depth = 0usize;
    let mut quote: Option<u8> = None;

    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => {
                quote = Some(b);
                i += 1;
            }
            b'(' => {
                paren_depth += 1;
                i += 1;
            }
            b')' => {
                paren_depth = paren_depth.saturating_sub(1);
                i += 1;
            }
            b';' | b'}' if paren_depth == 0 => break,
            b'\n' if paren_depth == 0 => {
                let rest = tail[i + 1..].trim_start();
                if rest.starts_with('.')
                    || starts_with_keyword(rest, "version")
                    || starts_with_keyword(rest, "apply")
                {
                    i += 1;
                } else {
                    break;
                }
            }
            _ => i += 1,
        }
    }
    tail[..i].trim_end()
}

/// True when a Gradle `plugins { ... }` statement declares a plugin version without applying it
/// (`... apply false`, `... apply(false)`, or multiline chained `.version(...)\n.apply(false)`).
fn is_gradle_plugin_apply_false(stripped: &str, offset: usize) -> bool {
    let stmt = gradle_plugin_statement_tail(stripped, offset);
    if let Some(before_false) = stmt.strip_suffix("false") {
        let trimmed = before_false.trim_end();
        let separated = trimmed.len() < before_false.len() || trimmed.ends_with('.');
        let before_sep = trimmed.strip_suffix('.').unwrap_or(trimmed).trim_end();
        if separated
            && let Some(before_apply) = before_sep.strip_suffix("apply")
            && (before_apply.is_empty()
                || !is_ident_byte(before_apply.as_bytes()[before_apply.len() - 1]))
        {
            return true;
        }
    }
    if let Some(prefix) = stmt.strip_suffix(')') {
        let prefix = prefix.trim_end();
        if let Some(prefix) = prefix.strip_suffix("false") {
            let prefix = prefix.trim_end();
            if let Some(prefix) = prefix.strip_suffix('(') {
                let prefix = prefix.trim_end();
                if let Some(before_apply) = prefix.strip_suffix("apply") {
                    return before_apply.is_empty()
                        || !is_ident_byte(before_apply.as_bytes()[before_apply.len() - 1]);
                }
            }
        }
    }
    false
}

/// Detects library plugin declarations in Kotlin (`.gradle.kts`) and Groovy (`.gradle`) build
/// scripts: `id(...)`, `kotlin(...)`, `apply(plugin = ...)` / `apply plugin: ...`, and
/// recognizable version-catalog `alias(...)` library plugins. Skips root plugin version
/// declarations marked `apply false` / `apply(false)`.
pub fn extract_gradle_library_targets(raw: &str) -> Vec<HostLibraryTarget> {
    let stripped = strip(Lang::Kotlin, raw, Strip::Comments);
    let mut out = Vec::new();
    let mut seen: BTreeSet<(usize, String)> = BTreeSet::new();

    for (line, val, offset) in quoted_strings(&stripped, true) {
        let before = stripped[..offset].trim_end();
        let detected = if is_id_call_context(before)
            && GRADLE_LIB_PLUGIN_IDS.contains(&val.as_str())
            && !is_gradle_plugin_apply_false(&stripped, offset)
        {
            Some(val)
        } else if before.ends_with("kotlin(")
            && matches!(val.as_str(), "jvm" | "multiplatform")
            && !is_gradle_plugin_apply_false(&stripped, offset)
        {
            Some(format!("org.jetbrains.kotlin.{val}"))
        } else if is_apply_plugin_context(before)
            && (GRADLE_LIB_PLUGIN_IDS.contains(&val.as_str()) || val == "kotlin")
        {
            Some(if val == "kotlin" {
                "org.jetbrains.kotlin.jvm".to_string()
            } else {
                val
            })
        } else {
            None
        };
        if let Some(name) = detected
            && seen.insert((line, name.clone()))
        {
            out.push(HostLibraryTarget {
                line,
                name,
                snippet: line_at(raw, line).trim().to_string(),
            });
        }
    }

    // Version-catalog library plugin aliases: `alias(libs.plugins.android.library)`, etc.
    let mut search = 0usize;
    while let Some(rel) = stripped[search..].find("alias") {
        let start = search + rel;
        let prev_ok = start == 0
            || (!stripped.as_bytes()[start - 1].is_ascii_alphanumeric()
                && stripped.as_bytes()[start - 1] != b'_'
                && stripped.as_bytes()[start - 1] != b'.');
        let after = &stripped[start + "alias".len()..];
        let trimmed = after.trim_start_matches([' ', '\t']);
        if prev_ok
            && let Some(inner) = trimmed.strip_prefix('(')
            && !is_gradle_plugin_apply_false(&stripped, start)
        {
            let arg = balanced_paren_slice(inner).trim();
            let norm: String = arg
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .map(|c| c.to_ascii_lowercase())
                .collect();
            if !arg.is_empty()
                && !norm.contains("application")
                && CATALOG_LIB_SUFFIXES.iter().any(|s| norm.ends_with(s))
            {
                let line = line_of_offset(&stripped, start);
                let name = arg.to_string();
                if seen.insert((line, name.clone())) {
                    out.push(HostLibraryTarget {
                        line,
                        name,
                        snippet: line_at(raw, line).trim().to_string(),
                    });
                }
            }
        }
        search = start + "alias".len();
    }

    out
}
