//! `[INV:no-duplicate-host-runtime]`: prevents backend packages and host shells from redeclaring
//! runtime types already defined in the canonical core host runtimes (`packages/core/host-swift/`,
//! `packages/core/host-java/` / `host-kotlin/`, `packages/core/host-dart/`).
//!
//! Existing duplicate declarations are baselined in the shrink-only
//! [`DUPLICATE_HOST_RUNTIME_ALLOWLIST`] table registered in `placement::growth::RATCHET_TABLES`,
//! with stale-entry enforcement so removed duplicates must be deleted immediately.

use std::collections::{BTreeMap, BTreeSet};

use crate::dup_functions::tokenize::{Kind, Tokens};
use crate::source_lexer::Lang;
use crate::{RepoIndex, Violation};

pub const DUPLICATE_HOST_RUNTIME_FILE: &str =
    "packages/tools/arch-invariants/src/host_runtimes/duplicates.rs";

/// Language families governed by `[INV:no-duplicate-host-runtime]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HostRuntimeFamily {
    Swift,
    Jvm,
    Dart,
}

impl HostRuntimeFamily {
    pub const fn of(lang: Lang) -> Option<Self> {
        match lang {
            Lang::Swift => Some(Self::Swift),
            Lang::Java | Lang::Kotlin => Some(Self::Jvm),
            Lang::Dart => Some(Self::Dart),
            _ => None,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Swift => "Swift",
            Self::Jvm => "JVM (Java/Kotlin)",
            Self::Dart => "Dart",
        }
    }
}

/// Canonical core host-runtime roots.
const CANONICAL_HOST_ROOTS: &[&str] = &[
    "packages/core/host-swift/",
    "packages/core/host-java/",
    "packages/core/host-kotlin/",
    "packages/core/host-dart/",
];

/// Backend and host roots checked for duplicate host-runtime type redeclarations.
const CONSUMER_ROOTS: &[&str] = &[
    "packages/backends/swiftui/",
    "packages/backends/apple/",
    "packages/backends/android/",
    "packages/backends/compose/",
    "packages/backends/flutter/",
    "hosts/",
];

/// Core host-runtime / wire-codec / transport / session abstraction names (normalized with any
/// leading `Nv` prefix stripped) that belong exclusively in `packages/core/host-*`, never
/// reimplemented inside a backend (`swiftui`, `apple`, `android`, `compose`, `flutter`) or host
/// shell (`hosts/*/`).
pub const CORE_HOST_RUNTIME_ABSTRACTIONS: &[&str] = &[
    "BinError",
    "BinReader",
    "BinTag",
    "BinValue",
    "BinValueError",
    "BinValueTag",
    "BinValueView",
    "BinWriter",
    "ChannelClient",
    "DirectArena",
    "DirectEncodable",
    "DirectFfiError",
    "DirectPropsBuilder",
    "DirectPropsWriter",
    "DirtyRect",
    "Event",
    "EventBridge",
    "EventKind",
    "EventPayload",
    "GestureDisposition",
    "InterfaceResolutionSource",
    "InterfaceResolver",
    "NodeStore",
    "ResolvedInterface",
    "RuntimeError",
    "RuntimeSession",
    "SceneReader",
    "StaticInterfaceTable",
    "SurfaceHost",
    "Transport",
];

/// Strips a leading `Nv` prefix when followed by an uppercase ASCII letter (`NvSceneReader` ->
/// `SceneReader`, `NvFontSettings` -> `FontSettings`) so backends cannot evade the duplicate check
/// simply by prefixing a copied host-runtime type with `Nv`.
pub fn normalize_runtime_type_name(name: &str) -> &str {
    if let Some(rest) = name.strip_prefix("Nv")
        && rest.bytes().next().is_some_and(|b| b.is_ascii_uppercase())
    {
        rest
    } else {
        name
    }
}

/// Shrink-only allowlist of `(relative_path, type_name)` duplicate runtime declarations in
/// backends/hosts, sorted alphabetically.
pub const DUPLICATE_HOST_RUNTIME_ALLOWLIST: &[(&str, &str)] = &[
    ("packages/backends/android/src/main/java/io/github/nativeview/android/internal/NvFontSettings.java", "NvFontSettings"),
    ("packages/backends/swiftui/Sources/NativeViewSwiftUI/Runtime/BinValue.swift", "NvBinValue"),
    ("packages/backends/swiftui/Sources/NativeViewSwiftUI/Runtime/BinValue.swift", "NvBinValueError"),
    ("packages/backends/swiftui/Sources/NativeViewSwiftUI/Runtime/BinValue.swift", "NvBinValueTag"),
    ("packages/backends/swiftui/Sources/NativeViewSwiftUI/Runtime/BinValue.swift", "NvBinValueView"),
    ("packages/backends/swiftui/Sources/NativeViewSwiftUI/Runtime/ChannelClient.swift", "NvChannelClient"),
    ("packages/backends/swiftui/Sources/NativeViewSwiftUI/Runtime/DirectArena.swift", "NvDirectArena"),
    ("packages/backends/swiftui/Sources/NativeViewSwiftUI/Runtime/DirectArena.swift", "NvDirectFfiError"),
    ("packages/backends/swiftui/Sources/NativeViewSwiftUI/Runtime/DirectValueEncoding.swift", "NvDirectEncodable"),
    ("packages/backends/swiftui/Sources/NativeViewSwiftUI/Runtime/DirectValueEncoding.swift", "NvDirectPropsBuilder"),
    ("packages/backends/swiftui/Sources/NativeViewSwiftUI/Runtime/DirectWriters.swift", "NvDirectPropsWriter"),
    ("packages/backends/swiftui/Sources/NativeViewSwiftUI/Runtime/EventTypes.swift", "NvEvent"),
    ("packages/backends/swiftui/Sources/NativeViewSwiftUI/Runtime/EventTypes.swift", "NvEventKind"),
    ("packages/backends/swiftui/Sources/NativeViewSwiftUI/Runtime/EventTypes.swift", "NvEventPayload"),
    ("packages/backends/swiftui/Sources/NativeViewSwiftUI/Runtime/EventTypes.swift", "NvGestureDisposition"),
    ("packages/backends/swiftui/Sources/NativeViewSwiftUI/Runtime/InterfaceResolver.swift", "NvInterfaceResolutionSource"),
    ("packages/backends/swiftui/Sources/NativeViewSwiftUI/Runtime/InterfaceResolver.swift", "NvInterfaceResolver"),
    ("packages/backends/swiftui/Sources/NativeViewSwiftUI/Runtime/InterfaceResolver.swift", "NvResolvedInterface"),
    ("packages/backends/swiftui/Sources/NativeViewSwiftUI/Runtime/InterfaceResolver.swift", "NvStaticInterfaceTable"),
    ("packages/backends/swiftui/Sources/NativeViewSwiftUI/Runtime/Session.swift", "NvRuntimeError"),
    ("packages/backends/swiftui/Sources/NativeViewSwiftUI/Runtime/Session.swift", "NvRuntimeSession"),
];

/// One extracted top-level type declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeDecl {
    pub name: String,
    pub line: usize,
    pub is_private: bool,
}

fn is_canonical_root(rel: &str) -> bool {
    CANONICAL_HOST_ROOTS.iter().any(|p| rel.starts_with(p))
}

fn is_consumer_root(rel: &str) -> bool {
    CONSUMER_ROOTS.iter().any(|p| rel.starts_with(p))
}

fn is_skipped_path(rel: &str) -> bool {
    rel == "Package.swift"
        || rel.ends_with("/Package.swift")
        || rel
            .split('/')
            .any(|seg| matches!(seg, "example" | "examples" | "fixtures" | "third_party"))
}

/// Extracts top-level (`brace_depth == 0`) type declarations (`class`, `struct`, `enum`, `actor`,
/// `interface`, `protocol`, `object`, `record`) using the shared lexer (ignoring comments, string
/// literals, and nested inner types).
pub fn extract_top_level_types(lang: Lang, text: &str) -> Vec<TypeDecl> {
    let Some(t) = Tokens::new(lang, text) else {
        return Vec::new();
    };
    let newlines: Vec<usize> = text
        .bytes()
        .enumerate()
        .filter_map(|(i, b)| (b == b'\n').then_some(i))
        .collect();
    let line_of = |offset: u32| newlines.partition_point(|&nl| nl < offset as usize) + 1;

    let mut out = Vec::new();
    let mut depth: usize = 0;
    let mut seen_private = false;
    let mut k = 0;
    while k < t.toks.len() {
        let tok = t.toks[k];
        if tok.kind == Kind::Punct {
            match tok.text {
                "{" => {
                    depth += 1;
                    seen_private = false;
                }
                "}" => {
                    depth = depth.saturating_sub(1);
                    seen_private = false;
                }
                ";" => {
                    seen_private = false;
                }
                // Skip annotations/attributes like `@MainActor`, `@SuppressWarnings(...)`.
                "@" if depth == 0 => {
                    if k + 1 < t.toks.len() && t.toks[k + 1].kind == Kind::Ident {
                        k += 2;
                        if k < t.toks.len()
                            && t.is(k, "(")
                            && let Some(close) = t.partner(k)
                        {
                            k = close + 1;
                        }
                        continue;
                    }
                }
                _ => {}
            }
            k += 1;
            continue;
        }

        if depth > 0 {
            k += 1;
            continue;
        }

        if tok.kind != Kind::Ident {
            k += 1;
            continue;
        }

        match tok.text {
            "private" | "fileprivate" => {
                seen_private = true;
                k += 1;
                continue;
            }
            "public" | "open" | "internal" | "package" | "protected" => {
                seen_private = false;
                k += 1;
                continue;
            }
            "final" | "abstract" | "sealed" | "data" | "value" | "indirect" | "annotation"
            | "base" | "nonisolated" | "static" | "strictfp" | "inner" | "expect" | "actual"
            | "inline" | "external" | "const" | "fun" => {
                k += 1;
                continue;
            }
            _ => {}
        }

        let is_member_ref = matches!(t.prev(k), "." | "::" | "?.");
        let is_type_kw = if is_member_ref {
            false
        } else {
            match lang {
                Lang::Swift => matches!(tok.text, "class" | "struct" | "enum" | "actor" | "protocol"),
                Lang::Java => matches!(tok.text, "class" | "interface" | "enum" | "record"),
                Lang::Kotlin => {
                    // `enum class Foo` — wait for `class` so `Foo` is recorded once.
                    if tok.text == "enum" && t.is(k + 1, "class") {
                        k += 1;
                        continue;
                    }
                    matches!(tok.text, "class" | "interface" | "object")
                }
                Lang::Dart => {
                    // `mixin class Foo` / `interface class Foo` — wait for `class`.
                    if matches!(tok.text, "mixin" | "interface") && t.is(k + 1, "class") {
                        k += 1;
                        continue;
                    }
                    matches!(tok.text, "class" | "enum" | "mixin")
                }
                _ => false,
            }
        };

        if is_type_kw && k + 1 < t.toks.len() && t.toks[k + 1].kind == Kind::Ident {
            let name_tok = t.toks[k + 1];
            // Skip Swift `class func/var/let/subscript/override` if ever seen at depth 0, or
            // Java `@interface` (handled above since `@` skips `@Ident`).
            let not_decl_name = matches!(
                name_tok.text,
                "func" | "var" | "let" | "subscript" | "override" | "class" | "interface"
            );
            if !not_decl_name {
                let is_priv = seen_private || (lang == Lang::Dart && name_tok.text.starts_with('_'));
                out.push(TypeDecl {
                    name: name_tok.text.to_string(),
                    line: line_of(name_tok.offset),
                    is_private: is_priv,
                });
                seen_private = false;
                k += 2;
                continue;
            }
        }

        // Any other top-level identifier (e.g. `val`, `func`, `let`, `import`) resets `seen_private`.
        seen_private = false;
        k += 1;
    }
    out
}

/// Pure `[INV:no-duplicate-host-runtime]` check over `(path, source)` files and a shrink-only
/// allowlist.
pub fn check_duplicate_host_runtime_in(
    sources: &[(String, String)],
    allowlist: &[(&str, &str)],
) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut allowed: BTreeSet<(&str, &str)> = BTreeSet::new();

    for pair in allowlist.windows(2) {
        if pair[0] > pair[1] {
            violations.push(Violation::new(
                DUPLICATE_HOST_RUNTIME_FILE,
                0,
                format!("({:?}, {:?}) > ({:?}, {:?})", pair[0].0, pair[0].1, pair[1].0, pair[1].1),
                "DUPLICATE_HOST_RUNTIME_ALLOWLIST must stay sorted alphabetically ([INV:no-duplicate-host-runtime])",
            ));
        }
    }
    for &row in allowlist {
        if !allowed.insert(row) {
            violations.push(Violation::new(
                DUPLICATE_HOST_RUNTIME_FILE,
                0,
                format!("{} {}", row.0, row.1),
                format!(
                    "duplicate DUPLICATE_HOST_RUNTIME_ALLOWLIST entry `({}, {})` ([INV:no-duplicate-host-runtime])",
                    row.0, row.1
                ),
            ));
        }
    }

    // 1. Collect canonical non-private runtime types per language family (normalized by stripping
    //    any leading `Nv` prefix).
    let mut canonical: BTreeMap<(HostRuntimeFamily, String), (String, String)> = BTreeMap::new();
    for (rel, text) in sources {
        if is_skipped_path(rel) || !is_canonical_root(rel) {
            continue;
        }
        let Some(lang) = Lang::of_path(rel) else {
            continue;
        };
        let Some(family) = HostRuntimeFamily::of(lang) else {
            continue;
        };
        for decl in extract_top_level_types(lang, text) {
            if !decl.is_private {
                let norm = normalize_runtime_type_name(&decl.name).to_string();
                canonical
                    .entry((family, norm))
                    .or_insert_with(|| (decl.name, rel.clone()));
            }
        }
    }

    // 2. Scan backend and host sources for same-named (or `Nv`-prefixed) redeclarations of
    //    canonical core host runtime types or core host runtime abstractions.
    let mut active_duplicates: BTreeSet<(String, String)> = BTreeSet::new();
    for (rel, text) in sources {
        if is_skipped_path(rel) || !is_consumer_root(rel) {
            continue;
        }
        let Some(lang) = Lang::of_path(rel) else {
            continue;
        };
        let Some(family) = HostRuntimeFamily::of(lang) else {
            continue;
        };
        for decl in extract_top_level_types(lang, text) {
            let norm = normalize_runtime_type_name(&decl.name);
            let reason = if let Some((canon_name, canon_path)) =
                canonical.get(&(family, norm.to_string()))
            {
                Some(format!(
                    "{} type `{}` redeclares canonical host runtime type `{canon_name}` defined in `{canon_path}`; import and reuse the shared host runtime instead of duplicating it ([INV:no-duplicate-host-runtime])",
                    family.label(),
                    decl.name
                ))
            } else if CORE_HOST_RUNTIME_ABSTRACTIONS.contains(&norm) {
                Some(format!(
                    "{} type `{}` reimplements core host runtime abstraction `{norm}` outside `packages/core/host-*`; move it into the shared host runtime and reuse it ([INV:no-duplicate-host-runtime])",
                    family.label(),
                    decl.name
                ))
            } else {
                None
            };
            let Some(reason) = reason else {
                continue;
            };
            active_duplicates.insert((rel.clone(), decl.name.clone()));
            if !allowed.contains(&(rel.as_str(), decl.name.as_str())) {
                violations.push(Violation::new(
                    rel.as_str(),
                    decl.line,
                    decl.name.as_str(),
                    reason,
                ));
            }
        }
    }

    // 3. Enforce stale allowlist removal.
    for &(path, ty) in allowlist {
        if !active_duplicates.contains(&(path.to_string(), ty.to_string())) {
            violations.push(Violation::new(
                DUPLICATE_HOST_RUNTIME_FILE,
                0,
                format!("({path:?}, {ty:?})"),
                format!(
                    "stale DUPLICATE_HOST_RUNTIME_ALLOWLIST entry `({path}, {ty})`: duplicate type no longer exists; delete this row ([INV:no-duplicate-host-runtime])"
                ),
            ));
        }
    }

    violations
}

/// Collects all canonical non-private runtime types defined under `packages/core/host-*`
/// (exposed for non-vacuous test coverage checks).
pub fn collect_canonical_host_types(idx: &RepoIndex) -> BTreeMap<(HostRuntimeFamily, String), String> {
    let mut canonical: BTreeMap<(HostRuntimeFamily, String), String> = BTreeMap::new();
    for rel in &idx.tracked {
        if !is_canonical_root(rel) || is_skipped_path(rel) || !idx.is_production_source(rel) {
            continue;
        }
        let Some(lang) = Lang::of_path(rel) else {
            continue;
        };
        let Some(family) = HostRuntimeFamily::of(lang) else {
            continue;
        };
        let Some(text) = idx.read_text(rel) else {
            continue;
        };
        for decl in extract_top_level_types(lang, &text) {
            if !decl.is_private {
                canonical
                    .entry((family, decl.name))
                    .or_insert_with(|| rel.clone());
            }
        }
    }
    canonical
}

/// Live `[INV:no-duplicate-host-runtime]` guard over `idx`.
pub fn check_no_duplicate_host_runtime(idx: &RepoIndex) -> Vec<Violation> {
    let sources: Vec<(String, String)> = idx
        .tracked
        .iter()
        .filter(|rel| {
            (is_canonical_root(rel) || is_consumer_root(rel))
                && !is_skipped_path(rel)
                && idx.is_production_source(rel)
                && Lang::of_path(rel).and_then(HostRuntimeFamily::of).is_some()
        })
        .filter_map(|rel| Some((rel.clone(), idx.read_text(rel)?)))
        .collect();
    check_duplicate_host_runtime_in(&sources, DUPLICATE_HOST_RUNTIME_ALLOWLIST)
}
