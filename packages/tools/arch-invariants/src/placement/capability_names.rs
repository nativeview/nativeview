//! `[INV:backend-no-capability-names]`: no directory, file, inline `mod`, or `pub` struct / enum /
//! trait name under `packages/backends/*/src` contains a capability token (a `mod x;` declaration
//! is checked as its file).
//!
//! Tokens are every `packages/modules/*` directory name (so each new module extends the ban on its
//! own) plus [`STATIC_TOKENS`]. A token matches whole words of the name (`ImageCacheState` holds
//! `image_cache`; `retained` does not hold `tv`). Hits inside a `Pending` allowlist entry are
//! accepted until their slice moves them; every other accepted hit is a central
//! [`CAPABILITY_NAME_EXCEPTIONS`] entry with a reason (and the slice that retires it, if any), and
//! stale exceptions fail.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use super::backend_allowlist::{pending_entry_for, BackendSubmodule};
use super::{identifier_words, Slice, MIN_WHY_CHARS};
use crate::{is_cfg_test_attr, is_test_or_bench_rs, RepoIndex, Violation};

/// Capability tokens that are not (yet) module directory names.
pub const STATIC_TOKENS: &[&str] = &[
    "image_cache", "golden", "deep_link", "inspector", "drag_state", "lru", "gamepad", "tv",
];

/// A reviewed name hit: rendering that only shares a word with a capability (`retired_by: None`),
/// or a capability piece the plan moves out in `retired_by`.
#[derive(Clone, Copy, Debug)]
pub struct CapabilityException {
    /// Repository-relative file, or directory with a trailing `/`.
    pub path: &'static str,
    /// The offending name as written.
    pub name: &'static str,
    pub retired_by: Option<Slice>,
    pub why: &'static str,
}

pub const CAPABILITY_NAME_EXCEPTIONS: &[CapabilityException] = &[
    CapabilityException {
        path: "packages/backends/skia/src/gpu/skia_inspector.rs",
        name: "skia_inspector",
        retired_by: Some(Slice::S10),
        why: "GPU inspector overlay moves to packages/modules/inspector/skia behind PaintLayer",
    },
    CapabilityException {
        path: "packages/backends/skia/src/gpu/skia_renderer.rs",
        name: "SkiaCanvasRenderer",
        retired_by: None,
        why: "renders the scene onto an SkCanvas; not the nve.canvas drawing capability",
    },
    CapabilityException {
        path: "packages/backends/skia/src/table_system.rs",
        name: "PluginCanvas",
        retired_by: None,
        why: "the SkCanvas handle SkiaTableSystem leaves paint into; the paint seam itself",
    },
    CapabilityException {
        path: "packages/backends/web/src/snapshot.rs",
        name: "BrowserLocalStorage",
        retired_by: None,
        why: "instant-snapshot persistence through window.localStorage, not the nve.storage capability",
    },
    CapabilityException {
        path: "packages/backends/web/src/snapshot.rs",
        name: "MemorySnapshotStorage",
        retired_by: None,
        why: "in-memory instant-snapshot store for native tests, not the nve.storage capability",
    },
    CapabilityException {
        path: "packages/backends/web/src/snapshot.rs",
        name: "SnapshotStorage",
        retired_by: None,
        why: "the instant-snapshot persistence seam, not the nve.storage key-value capability",
    },
];

/// One capability-named directory, file or item.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct NameHit {
    pub path: String,
    pub name: String,
    pub token: String,
}

/// Word sequences of every capability token: module directories plus [`STATIC_TOKENS`].
pub fn capability_tokens(module_dirs: &[String]) -> Vec<Vec<String>> {
    let mut tokens: BTreeSet<Vec<String>> = module_dirs.iter().map(|d| identifier_words(d)).collect();
    tokens.extend(STATIC_TOKENS.iter().map(|t| identifier_words(t)));
    tokens.into_iter().filter(|t| !t.is_empty()).collect()
}

/// Directory names under `packages/modules/`.
pub fn module_dirs(root: &Path) -> Vec<String> {
    let Ok(dir) = fs::read_dir(root.join("packages/modules")) else { return Vec::new() };
    let mut out: Vec<String> = dir
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    out.sort();
    out
}

fn matching_token(tokens: &[Vec<String>], name: &str) -> Option<String> {
    let words = identifier_words(name);
    tokens
        .iter()
        .find(|t| words.windows(t.len()).any(|w| w == t.as_slice()))
        .map(|t| t.join("_"))
}

/// Capability-named path components and items of one backend source file.
pub fn file_hits(tokens: &[Vec<String>], rel: &str, ast: &syn::File) -> Vec<NameHit> {
    let mut hits = Vec::new();
    let mut push = |path: String, name: &str| {
        if let Some(token) = matching_token(tokens, name) {
            hits.push(NameHit { path, name: name.to_string(), token });
        }
    };
    if let Some(src_at) = rel.find("/src/") {
        let base = &rel[..src_at + 5];
        let mut prefix = base.to_string();
        let parts: Vec<&str> = rel[src_at + 5..].split('/').collect();
        for (i, part) in parts.iter().enumerate() {
            if i + 1 == parts.len() {
                push(rel.to_string(), part.trim_end_matches(".rs"));
            } else {
                prefix.push_str(part);
                prefix.push('/');
                push(prefix.clone(), part);
            }
        }
    }
    let mut names = Vec::new();
    collect_item_names(&ast.items, &mut names);
    for name in names {
        push(rel.to_string(), &name);
    }
    hits
}

fn collect_item_names(items: &[syn::Item], out: &mut Vec<String>) {
    for item in items {
        let (attrs, name, public) = match item {
            syn::Item::Mod(m) => (&m.attrs, m.ident.to_string(), m.content.is_some()),
            syn::Item::Struct(s) => (&s.attrs, s.ident.to_string(), is_pub(&s.vis)),
            syn::Item::Enum(e) => (&e.attrs, e.ident.to_string(), is_pub(&e.vis)),
            syn::Item::Trait(t) => (&t.attrs, t.ident.to_string(), is_pub(&t.vis)),
            _ => continue,
        };
        if is_cfg_test_attr(attrs) {
            continue;
        }
        if public {
            out.push(name);
        }
        if let syn::Item::Mod(m) = item
            && let Some((_, sub)) = &m.content
        {
            collect_item_names(sub, out);
        }
    }
}

fn is_pub(vis: &syn::Visibility) -> bool {
    !matches!(vis, syn::Visibility::Inherited)
}

/// Every capability-named hit in the live backends (test files excluded).
pub fn scan_backend_name_hits(idx: &RepoIndex, tokens: &[Vec<String>]) -> BTreeSet<NameHit> {
    let mut hits = BTreeSet::new();
    for rel in idx.rs_files_under("packages/backends") {
        if !rel.contains("/src/") || is_test_or_bench_rs(&rel) {
            continue;
        }
        let Some(file) = idx.parse_rust(&rel) else { continue };
        hits.extend(file_hits(tokens, &rel, &file.ast));
    }
    hits
}

/// Rejects every hit not covered by a `Pending` allowlist entry or a reviewed exception.
pub fn check_capability_names(
    hits: &BTreeSet<NameHit>,
    allowlist: &[BackendSubmodule],
    exceptions: &[CapabilityException],
) -> Vec<Violation> {
    let mut v = Vec::new();
    let mut used = BTreeSet::new();
    for hit in hits {
        if pending_entry_for(allowlist, &hit.path).is_some() {
            continue;
        }
        if let Some(i) = exceptions.iter().position(|e| e.path == hit.path && e.name == hit.name) {
            used.insert(i);
            continue;
        }
        v.push(Violation::new(
            &hit.path,
            0,
            &hit.name,
            format!(
                "backend name contains capability token `{}`: put the capability in packages/modules/<cap> behind an extension point",
                hit.token
            ),
        ));
    }
    for (i, e) in exceptions.iter().enumerate() {
        if e.why.trim().chars().count() < MIN_WHY_CHARS {
            v.push(Violation::new(e.path, 0, e.name, "exception `why` must be >= 24 characters"));
        }
        if !used.contains(&i) {
            v.push(Violation::new(e.path, 0, e.name, "stale CAPABILITY_NAME_EXCEPTIONS entry: the name is gone, delete it"));
        }
    }
    v
}
