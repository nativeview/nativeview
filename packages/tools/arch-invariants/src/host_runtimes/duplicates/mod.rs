//! `[INV:no-duplicate-host-runtime]`: backends, host shells and packs never redeclare a type of the
//! canonical host runtimes (`packages/core/host-{swift,java,dart,cxx,ts}`): they import it.
//!
//! Every type declaration counts ([`decls`]): nested in a type, extension or namespace, private,
//! in backticks, behind an `Nv` / `NV` prefix or a leading `_`. Per language family, a consumer
//! declaration is a duplicate when
//! - it has the name of a public top-level canonical type, or of one of
//!   [`CORE_HOST_RUNTIME_ABSTRACTIONS`] (which only the host runtimes may define);
//! - it is `Outer.Inner` like a public nested canonical type;
//! - it is a top-level copy of a public nested canonical type (`HybridRuntime.HybridStatus` moved
//!   out as `HybridStatus`), unless that name is a single word: a nested `State` or `Source` means
//!   nothing without its owner.
//!
//! Extending or implementing the canonical type (`LaunchOptions : nv::host::LaunchOptions`) uses
//! it and is no duplicate.
//!
//! Existing duplicates are the shrink-only [`DUPLICATE_HOST_RUNTIME_ALLOWLIST`].

pub mod baseline;
pub mod decls;

use std::collections::{BTreeMap, BTreeSet};

use crate::placement::identifier_words;
use crate::ratchet::Baseline;
use crate::source::parallel;
use crate::source_lexer::Lang;
use crate::{RepoIndex, Violation};

pub use baseline::{DUPLICATE_HOST_RUNTIME_ALLOWLIST, DUPLICATE_HOST_RUNTIME_FILE};
use decls::{type_decls, TypeDecl};

const TABLE: Baseline = Baseline {
    file: DUPLICATE_HOST_RUNTIME_FILE,
    constant: "DUPLICATE_HOST_RUNTIME_ALLOWLIST",
    invariant: "[INV:no-duplicate-host-runtime]",
};

/// Languages that can import each other's types.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HostRuntimeFamily {
    Swift,
    /// Java and Kotlin.
    Jvm,
    Dart,
    /// C, C++ and Objective-C(++).
    Cxx,
    /// TypeScript and JavaScript.
    Script,
}

impl HostRuntimeFamily {
    pub fn of_path(rel: &str) -> Option<(Self, Lang)> {
        let lang = Lang::of_path(rel)?;
        let family = match lang {
            Lang::Swift => Self::Swift,
            Lang::Java | Lang::Kotlin => Self::Jvm,
            Lang::Dart => Self::Dart,
            Lang::C | Lang::Cpp => Self::Cxx,
            Lang::Script => Self::Script,
            Lang::Rust | Lang::CSharp => return None,
        };
        Some((family, lang))
    }
}

/// The host runtime of each family.
pub const CANONICAL_HOST_ROOTS: &[&str] = &[
    "packages/core/host-cxx/",
    "packages/core/host-dart/",
    "packages/core/host-java/",
    "packages/core/host-swift/",
    "packages/core/host-ts/",
];

/// Everything built on the host runtimes.
pub const CONSUMER_ROOTS: &[&str] = &["hosts/", "packages/backends/", "packages/packs/"];

/// Wire-codec, transport and session abstractions that belong in `packages/core/host-*` alone,
/// even where a family's host runtime has no type of that name yet.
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

/// `name` without the prefixes a copy hides behind: leading `_`s and `Nv` / `NV`.
pub fn normalize_runtime_type_name(name: &str) -> &str {
    let bare = name.trim_start_matches('_');
    ["Nv", "NV"]
        .iter()
        .filter_map(|prefix| bare.strip_prefix(prefix))
        .find(|rest| rest.starts_with(|c: char| c.is_ascii_uppercase()))
        .unwrap_or(bare)
}

fn is_under(roots: &[&str], rel: &str) -> bool {
    roots.iter().any(|root| rel.starts_with(root))
}

/// Neither a SwiftPM manifest nor example, fixture or vendored code.
fn is_scanned_path(rel: &str) -> bool {
    let mut parts = rel.split('/').rev();
    parts.next() != Some("Package.swift") && !parts.any(|dir| matches!(dir, "example" | "examples" | "fixtures" | "third_party"))
}

type Named = BTreeMap<(HostRuntimeFamily, String), String>;

/// The public types of the host runtimes: normalized name to `declared name (file)`.
#[derive(Debug, Default)]
pub struct CanonicalTypes {
    pub top_level: Named,
    /// Keyed `Outer.Inner` (the innermost owner).
    nested: Named,
    /// Nested types by their own name.
    nested_names: Named,
}

/// `Outer.Inner` of a nested declaration, normalized.
fn qualified(decl: &TypeDecl) -> Option<String> {
    let outer = decl.owner.rsplit('.').next().filter(|outer| !outer.is_empty())?;
    Some(format!("{}.{}", normalize_runtime_type_name(outer), normalize_runtime_type_name(&decl.name)))
}

impl CanonicalTypes {
    fn collect(files: &[FileDecls<'_>]) -> Self {
        let mut types = Self::default();
        for FileDecls { rel, family, decls } in files.iter().filter(|file| is_under(CANONICAL_HOST_ROOTS, file.rel)) {
            for decl in decls.iter().filter(|decl| !decl.is_private) {
                let name = normalize_runtime_type_name(&decl.name).to_string();
                let origin = format!("`{}` ({rel}:{})", join_owner(decl), decl.line);
                let insert = |map: &mut Named, key: String| {
                    map.entry((*family, key)).or_insert_with(|| origin.clone());
                };
                match qualified(decl) {
                    Some(path) => {
                        insert(&mut types.nested, path);
                        insert(&mut types.nested_names, name);
                    }
                    None => insert(&mut types.top_level, name),
                }
            }
        }
        types
    }

    /// What `decl` duplicates.
    fn origin_of(&self, family: HostRuntimeFamily, decl: &TypeDecl) -> Option<String> {
        let name = normalize_runtime_type_name(&decl.name);
        if decl.header.iter().any(|supertype| normalize_runtime_type_name(supertype) == name) {
            return None;
        }
        let key = (family, name.to_string());
        let origin = self.top_level.get(&key).or_else(|| match qualified(decl) {
            Some(path) => self.nested.get(&(family, path)),
            None => self.nested_names.get(&key).filter(|_| identifier_words(name).len() > 1),
        });
        match origin {
            Some(origin) => Some(format!("redeclares the host runtime's {origin}: import it")),
            None => CORE_HOST_RUNTIME_ABSTRACTIONS
                .contains(&name)
                .then(|| format!("reimplements the host runtime abstraction `{name}`: define it once in `packages/core/host-*`")),
        }
    }
}

fn join_owner(decl: &TypeDecl) -> String {
    if decl.owner.is_empty() { decl.name.clone() } else { format!("{}.{}", decl.owner, decl.name) }
}

/// The declarations of one scanned file.
struct FileDecls<'a> {
    rel: &'a str,
    family: HostRuntimeFamily,
    decls: Vec<TypeDecl>,
}

/// The declarations of every scanned file, sorted by path.
fn declarations(sources: &[(String, String)]) -> Vec<FileDecls<'_>> {
    let mut files = parallel::flat_map(sources, |(rel, text), _| {
        let scanned = HostRuntimeFamily::of_path(rel).filter(|_| is_scanned_path(rel));
        scanned.map(|(family, lang)| FileDecls { rel, family, decls: type_decls(lang, text) }).into_iter().collect()
    });
    files.sort_by_key(|file| file.rel);
    files
}

/// The check over `(path, source)` files and a shrink-only allowlist.
pub fn check_duplicate_host_runtime_in(sources: &[(String, String)], allowlist: &[(&str, &str)]) -> Vec<Violation> {
    let files = declarations(sources);
    let canonical = CanonicalTypes::collect(&files);
    let mut live: BTreeMap<(&str, String), (usize, String)> = BTreeMap::new();
    for FileDecls { rel, family, decls } in files.iter().filter(|file| is_under(CONSUMER_ROOTS, file.rel)) {
        for decl in decls {
            if let Some(what) = canonical.origin_of(*family, decl) {
                live.entry((*rel, join_owner(decl))).or_insert((decl.line, what));
            }
        }
    }
    let rows: BTreeSet<(&str, &str)> = live.keys().map(|(rel, name)| (*rel, name.as_str())).collect();
    let allowed: BTreeSet<(&str, &str)> = allowlist.iter().copied().collect();
    let mut violations = TABLE.check(allowlist, |row| rows.contains(row));
    for ((rel, name), (line, what)) in &live {
        if !allowed.contains(&(*rel, name.as_str())) {
            violations.push(Violation::new(*rel, *line, name, format!("type `{name}` {what} ([INV:no-duplicate-host-runtime])")));
        }
    }
    violations
}

/// The production sources of the host runtimes and their consumers.
fn sources(idx: &RepoIndex) -> Vec<(String, String)> {
    idx.tracked
        .iter()
        .filter(|rel| is_under(CANONICAL_HOST_ROOTS, rel) || is_under(CONSUMER_ROOTS, rel))
        .filter(|rel| is_scanned_path(rel) && HostRuntimeFamily::of_path(rel).is_some() && idx.is_production_source(rel))
        .filter_map(|rel| Some((rel.clone(), idx.read_text(rel)?)))
        .collect()
}

/// The canonical types of the live host runtimes.
pub fn canonical_host_types(idx: &RepoIndex) -> CanonicalTypes {
    CanonicalTypes::collect(&declarations(&sources(idx)))
}

/// Live `[INV:no-duplicate-host-runtime]` guard over `idx`.
pub fn check_no_duplicate_host_runtime(idx: &RepoIndex) -> Vec<Violation> {
    check_duplicate_host_runtime_in(&sources(idx), DUPLICATE_HOST_RUNTIME_ALLOWLIST)
}
