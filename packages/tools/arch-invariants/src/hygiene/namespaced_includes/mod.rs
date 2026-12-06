//! `[INV:namespaced-includes]`: every `#include` / `#import` / `__has_include` of a repository
//! header names it by a path that cannot collide with another module's header or a system header.
//!
//! A directive whose target resolves to a tracked file must either
//! 1. **resolve relative to the including file** (a quoted sibling or `../` path) to a file of the
//!    same module (`packages/<group>/<module>/`, `hosts/<module>/`, `examples/<module>/`, else the
//!    top-level directory), or
//! 2. **start with `nv/`** and name a tracked header below an `include/` directory
//!    (`<nv/linking/linux/host.hpp>` → `packages/modules/linking/linux/include/nv/linking/linux/host.hpp`).
//!
//! Anything else reaches the header by searching a module root or a bare platform directory on the
//! include path (`<linux/NvLinkingLinux.hpp>`, `<windows/core.h>`, `"apple/..."`): it only works while
//! every such root is an include directory and the names happen to be unique, and `<linux/…>` /
//! `<windows/…>` shadow system headers. The `include` / `header` values of a `Cargo.toml`
//! (`[package.metadata.nativeview.*]` catalog entries, rendered into generated `#include` lines)
//! follow rule 2 alone: their generated includer has no directory in the repository.
//!
//! Targets that resolve to no tracked file (system, SDK, third-party, generated headers) are ignored.

use std::collections::BTreeMap;

use crate::{RepoIndex, Violation};

/// Extensions of C, C++, Objective-C and Objective-C++ sources and headers (also as `.tmpl`).
const SOURCE_EXTS: &[&str] = &["c", "cc", "cpp", "cxx", "h", "hh", "hpp", "inl", "ipp", "m", "mm"];
/// Catalog keys of a `Cargo.toml` whose value is rendered as a generated `#include` target.
const MANIFEST_KEYS: &[&str] = &["include", "header"];

/// One include directive: its 1-based line, the directive as written, and its target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Include {
    pub line: usize,
    pub text: String,
    pub target: String,
    /// `"…"` (searched next to the includer first) rather than `<…>`.
    pub quoted: bool,
}

/// Enforces `[INV:namespaced-includes]` on every tracked file of `idx`.
pub fn check_namespaced_includes(idx: &RepoIndex) -> Vec<Violation> {
    let files: Vec<&str> = idx.tracked.iter().map(String::as_str).filter(|rel| idx.is_file(rel)).collect();
    scan_namespaced_includes(&files, |rel| idx.read_text(rel))
}

/// [`check_namespaced_includes`] over explicit repository-relative `files`, read through `read`.
pub fn scan_namespaced_includes(files: &[&str], read: impl Fn(&str) -> Option<String>) -> Vec<Violation> {
    let index = FileIndex::new(files);
    let mut out = Vec::new();
    for &path in files {
        let includes = if is_source(path) {
            read(path).map(|text| source_includes(&text)).unwrap_or_default()
        } else if path == "Cargo.toml" || path.ends_with("/Cargo.toml") {
            read(path).map(|text| manifest_includes(&text)).unwrap_or_default()
        } else {
            continue;
        };
        let from_dir = is_source(path).then(|| path.rsplit_once('/').map_or("", |(dir, _)| dir));
        for inc in includes {
            if let Some(reason) = judge(path, from_dir, &inc, &index) {
                out.push(Violation::new(path, inc.line, &inc.text, reason));
            }
        }
    }
    out
}

/// Why `inc` (in `path`, whose directory is `from_dir` for a source file) breaks the invariant.
fn judge(path: &str, from_dir: Option<&str>, inc: &Include, index: &FileIndex) -> Option<String> {
    if inc.target.contains("{{") {
        return None; // unrendered template placeholder
    }
    if let Some(dir) = from_dir.filter(|_| inc.quoted)
        && let Some(rel) = join(dir, &inc.target).filter(|rel| index.contains(rel))
    {
        return (module_of(&rel) != module_of(path)).then(|| {
            format!(
                "`{}` reaches `{rel}` of another module by a relative path ([INV:namespaced-includes]); include its public header as `nv/…` from an `include/` directory",
                inc.target
            )
        });
    }
    let target = join("", &inc.target)?;
    let hits = index.ending_with(&target);
    let first = hits.first()?;
    let namespaced = target.starts_with("nv/") && hits.iter().any(|hit| hit.ends_with(&format!("/include/{target}")));
    (!namespaced).then(|| {
        format!(
            "`{}` reaches `{first}` by searching a module root or platform directory on the include path ([INV:namespaced-includes]); move the header below `include/nv/<module>/<platform>/` and include it as `nv/…`, or include a same-module file by a path relative to the includer",
            inc.target
        )
    })
}

/// `#include` / `#import` directives and `__has_include(…)` probes of a C-family source.
pub fn source_includes(text: &str) -> Vec<Include> {
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let trimmed = line.trim_start();
        let directive = trimmed.strip_prefix('#').map(str::trim_start).and_then(|rest| {
            ["include", "import"].iter().find_map(|kw| rest.strip_prefix(kw))
        });
        if let Some(rest) = directive {
            out.extend(delimited(rest.trim_start()).map(|(target, quoted)| Include {
                line: i + 1,
                text: trimmed.to_owned(),
                target: target.to_owned(),
                quoted,
            }));
        }
        let mut rest = line;
        while let Some(at) = rest.find("__has_include") {
            rest = &rest[at + "__has_include".len()..];
            let Some(arg) = rest.trim_start().strip_prefix('(') else { continue };
            if let Some((target, quoted)) = delimited(arg.trim_start()) {
                out.push(Include { line: i + 1, text: trimmed.to_owned(), target: target.to_owned(), quoted });
            }
        }
    }
    out
}

/// `include = "…"` / `header = "…"` catalog values of a `Cargo.toml` naming a header (`"\"a.h\""`,
/// `"<nv/a.h>"`).
pub fn manifest_includes(text: &str) -> Vec<Include> {
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let Some((key, value)) = line.split_once('=') else { continue };
        if !MANIFEST_KEYS.contains(&key.trim()) {
            continue;
        }
        let Some(value) = value.trim().strip_prefix('"').and_then(|v| v.strip_suffix('"')) else { continue };
        let value = value.replace("\\\"", "\"");
        if let Some((target, quoted)) = delimited(&value) {
            out.push(Include { line: i + 1, text: line.trim().to_owned(), target: target.to_owned(), quoted });
        }
    }
    out
}

/// The target of a `"…"` or `<…>` operand at the start of `s`, and whether it is quoted.
fn delimited(s: &str) -> Option<(&str, bool)> {
    let (close, quoted) = match s.chars().next()? {
        '"' => ('"', true),
        '<' => ('>', false),
        _ => return None,
    };
    let inner = &s[1..];
    let target = &inner[..inner.find(close)?];
    (!target.is_empty()).then_some((target, quoted))
}

/// `dir/rel` with `.` and `..` resolved; `None` when it climbs above the repository root.
fn join(dir: &str, rel: &str) -> Option<String> {
    let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
    for part in rel.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// The module directory owning `path`: `packages/<group>/<module>`, `hosts/<module>`,
/// `examples/<module>`, else the top-level directory.
pub fn module_of(path: &str) -> &str {
    let depth = match path.split('/').next() {
        Some("packages") => 3,
        Some("hosts" | "examples") => 2,
        _ => 1,
    };
    let end = path.match_indices('/').nth(depth - 1).map_or(path.len(), |(at, _)| at);
    &path[..end]
}

fn is_source(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let name = name.strip_suffix(".tmpl").unwrap_or(name);
    name.rsplit_once('.').is_some_and(|(_, ext)| SOURCE_EXTS.contains(&ext))
}

/// Tracked files by file name, for suffix lookups of include targets.
struct FileIndex<'a> {
    by_name: BTreeMap<&'a str, Vec<&'a str>>,
}

impl<'a> FileIndex<'a> {
    fn new(files: &[&'a str]) -> Self {
        let mut by_name: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for &file in files {
            by_name.entry(file.rsplit('/').next().unwrap_or(file)).or_default().push(file);
        }
        Self { by_name }
    }

    fn contains(&self, rel: &str) -> bool {
        self.ending_with(rel).contains(&rel)
    }

    /// Tracked files whose path is `target` or ends with `/<target>`.
    fn ending_with(&self, target: &str) -> Vec<&'a str> {
        let name = target.rsplit('/').next().unwrap_or(target);
        self.by_name.get(name).into_iter().flatten().copied().filter(|file| {
            file.strip_suffix(target).is_some_and(|head| head.is_empty() || head.ends_with('/'))
        }).collect()
    }
}

#[cfg(test)]
mod tests;
