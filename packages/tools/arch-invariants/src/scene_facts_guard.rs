//! `[INV:scene-facts-registered]` over sources (so it also judges scaffold overlays): every scene
//! fact is declared once in the `scene_facts!` registry, the runtime derives each one in exactly
//! one arm of its `source` match (no wildcard), nothing else spells a fact identity (no
//! `"nve.fact.*"` string outside the registry, no fact-id literal in a hand-written host source),
//! `NveSceneView` grows no `_reserved` field, and every hand-written host `SceneReader` validates
//! the table through its generated resolver. The generated accessors themselves are checked
//! against `nve codegen abi` in `tests/scene_facts_invariants.rs`.

use std::collections::BTreeSet;

use proc_macro2::{TokenStream, TokenTree};
use syn::visit::{self, Visit};

use crate::{line_at, RepoIndex, Violation};

pub const REGISTRY: &str = "packages/core/abi/src/runtime/scene_facts.rs";
pub const PUBLISHER: &str = "packages/core/runtime/src/scene_facts.rs";
pub const SCENE_VIEW: &str = "packages/core/abi/src/runtime/scene_view.rs";

/// The hand-written reader of each host language and the generated resolver it must call.
pub const RESOLVER_CALLS: [(&str, &str); 5] = [
    ("packages/core/host-cxx/include/nve/host/scene_reader.hpp", "SceneFacts::resolve("),
    ("packages/core/host-swift/Sources/NveHost/SceneReader.swift", "SceneFacts.resolve("),
    ("packages/core/host-java/src/main/java/dev/nve/host/SceneReader.java", "facts.resolve("),
    ("packages/core/host-dart/lib/src/scene_reader.dart", "SceneFacts.resolve("),
    ("packages/core/host-ts/src/scene_reader.ts", "resolveSceneFacts("),
];

/// Trees that may spell `"nve.fact.*"`: the registry's docs and codegen's templates, and this guard.
const FACT_STRING_ALLOWED: [&str; 3] = ["docs/", "packages/core/codegen/templates/", "packages/tools/arch-invariants/"];

/// Host source trees whose hand-written files must never spell a fact id.
const HOST_TREES: [&str; 2] = ["hosts/", "packages/core/host-"];

/// Host-language source extensions.
const HOST_EXTS: [&str; 13] = ["rs", "c", "h", "hpp", "cpp", "cc", "m", "mm", "swift", "java", "kt", "dart", "ts"];

/// One registered fact: its `SceneFact` variant and snake-case name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct RegisteredFact {
    pub variant: String,
    pub name: String,
}

impl RegisteredFact {
    /// `const_id("nve.fact.<name>")`.
    pub fn id(&self) -> u64 {
        nve_hash::const_id(&format!("nve.fact.{}", self.name))
    }
}

/// The entries of the registry's `scene_facts!` invocation, in order (`Err`: no invocation).
pub fn registry_entries(ast: &syn::File) -> Result<Vec<RegisteredFact>, String> {
    let body = ast
        .items
        .iter()
        .find_map(|item| match item {
            syn::Item::Macro(m) if m.mac.path.is_ident("scene_facts") => Some(m.mac.tokens.clone()),
            _ => None,
        })
        .ok_or("the registry has no `scene_facts! { .. }` invocation")?;
    Ok(entries_of(body))
}

/// `Ident { .. name: "<lit>" .. }` pairs at the top level of a `scene_facts!` body.
fn entries_of(body: TokenStream) -> Vec<RegisteredFact> {
    let mut out = Vec::new();
    let mut last_ident = None;
    for tt in body {
        match tt {
            TokenTree::Ident(id) => last_ident = Some(id.to_string()),
            TokenTree::Group(g) if g.delimiter() == proc_macro2::Delimiter::Brace => {
                if let Some(variant) = last_ident.take() {
                    let fields: Vec<TokenTree> = g.stream().into_iter().collect();
                    let name = fields.windows(3).find_map(|w| match w {
                        [TokenTree::Ident(k), TokenTree::Punct(p), TokenTree::Literal(l)] if k == "name" && p.as_char() == ':' => {
                            Some(l.to_string().trim_matches('"').to_string())
                        }
                        _ => None,
                    });
                    out.push(RegisteredFact { variant, name: name.unwrap_or_default() });
                }
            }
            _ => last_ident = None,
        }
    }
    out
}

/// Duplicate or nameless registry entries.
pub fn registry_violations(entries: &[RegisteredFact]) -> Vec<String> {
    let mut v = Vec::new();
    let (mut variants, mut names) = (BTreeSet::new(), BTreeSet::new());
    for e in entries {
        if e.name.is_empty() {
            v.push(format!("`{}` declares no `name: \"..\"`", e.variant));
        }
        if !variants.insert(&e.variant) {
            v.push(format!("variant `{}` declared twice", e.variant));
        }
        if !e.name.is_empty() && !names.insert(&e.name) {
            v.push(format!("fact name `{}` declared twice", e.name));
        }
    }
    v
}

/// The publisher's `fn source` match: arms that are not exactly one `SceneFact::<Variant>` each,
/// and registered facts without an arm.
pub fn publisher_violations(ast: &syn::File, entries: &[RegisteredFact]) -> Vec<String> {
    struct Source(Option<Vec<syn::Arm>>);
    impl<'ast> Visit<'ast> for Source {
        fn visit_item_fn(&mut self, f: &'ast syn::ItemFn) {
            if f.sig.ident == "source" {
                struct FirstMatch(Option<Vec<syn::Arm>>);
                impl<'ast> Visit<'ast> for FirstMatch {
                    fn visit_expr_match(&mut self, m: &'ast syn::ExprMatch) {
                        self.0.get_or_insert_with(|| m.arms.clone());
                    }
                }
                let mut first = FirstMatch(None);
                first.visit_block(&f.block);
                self.0 = first.0;
            } else {
                visit::visit_item_fn(self, f);
            }
        }
    }
    let mut source = Source(None);
    source.visit_file(ast);
    let Some(arms) = source.0 else {
        return vec!["the publisher has no `fn source` deriving each fact through one `match`".into()];
    };
    let mut v = Vec::new();
    let mut covered = BTreeSet::new();
    for arm in &arms {
        let variant = match &arm.pat {
            syn::Pat::Path(p) if p.path.segments.len() == 2 && p.path.segments[0].ident == "SceneFact" => {
                Some(p.path.segments[1].ident.to_string())
            }
            _ => None,
        };
        match variant {
            Some(variant) if covered.insert(variant.clone()) => {}
            Some(variant) => v.push(format!("`SceneFact::{variant}` has two arms")),
            None => v.push(format!(
                "arm `{}` is not one `SceneFact::<Variant>`: a wildcard or or-pattern could skip a new fact",
                quote::quote!(#arm).to_string().split("=>").next().unwrap_or_default().trim()
            )),
        }
    }
    for e in entries.iter().filter(|e| !covered.contains(&e.variant)) {
        v.push(format!("`SceneFact::{}` has no arm: it would never be published", e.variant));
    }
    v
}

/// Literal spellings of a fact id a hand-written host could carry: the full id and its 32-bit
/// halves (Dart / JS split 64-bit ids), in hex and decimal.
pub fn id_spellings(id: u64) -> Vec<String> {
    let mut out = Vec::new();
    for value in [id, id & 0xFFFF_FFFF, id >> 32] {
        out.push(format!("0x{value:x}"));
        if value > 0xFFFF {
            out.push(value.to_string());
        }
    }
    out
}

/// Whether `text` holds the number literal `needle` (`0x…` hex or decimal, ASCII-lowercase) as a
/// whole number: not inside an identifier or a longer number, any type suffix (`ull`, `L`, `n`)
/// allowed.
fn holds_number(text: &str, needle: &str) -> bool {
    let (text, needle) = (text.as_bytes(), needle.as_bytes());
    let hex = needle.starts_with(b"0x");
    let continues = |b: u8| if hex { b.is_ascii_hexdigit() } else { b.is_ascii_digit() };
    text.windows(needle.len()).enumerate().any(|(start, window)| {
        let end = start + needle.len();
        window.eq_ignore_ascii_case(needle)
            && !(start > 0 && (text[start - 1].is_ascii_alphanumeric() || text[start - 1] == b'_'))
            && !(end < text.len() && continues(text[end]))
    })
}

/// A hand-written host source (`rel`) spelling a registered fact id.
pub fn host_fact_literal_violations(rel: &str, text: &str, entries: &[RegisteredFact]) -> Vec<Violation> {
    let mut v = Vec::new();
    for e in entries {
        for spelling in id_spellings(e.id()) {
            if holds_number(text, &spelling) {
                let line = text.lines().position(|l| holds_number(l, &spelling)).map_or(1, |i| i + 1);
                v.push(Violation::new(
                    rel,
                    line,
                    line_at(text, line),
                    format!(
                        "hand-written fact id `{spelling}` of `{}` ([INV:scene-facts-registered]): read facts only through the generated accessors",
                        e.name
                    ),
                ));
            }
        }
    }
    v
}

fn is_hand_written_host_source(rel: &str) -> bool {
    HOST_TREES.iter().any(|t| rel.starts_with(t))
        && rel.rsplit_once('.').is_some_and(|(_, ext)| HOST_EXTS.contains(&ext))
        && !rel.contains(".generated.")
        && !rel.contains("/generated/")
}

/// [INV:scene-facts-registered] over the repository's sources.
pub fn check_scene_facts_registered(idx: &RepoIndex) -> Vec<Violation> {
    let at = |rel: &str, reason: String| Violation::new(rel, 1, "", format!("[INV:scene-facts-registered] {reason}"));
    let Some(registry) = idx.parse_rust(REGISTRY) else {
        return vec![at(REGISTRY, "the scene-fact registry is missing".into())];
    };
    let entries = match registry_entries(&registry.ast) {
        Ok(entries) => entries,
        Err(e) => return vec![at(REGISTRY, e)],
    };
    let mut v: Vec<Violation> = registry_violations(&entries).into_iter().map(|r| at(REGISTRY, r)).collect();
    match idx.parse_rust(PUBLISHER) {
        Some(publisher) => v.extend(publisher_violations(&publisher.ast, &entries).into_iter().map(|r| at(PUBLISHER, r))),
        None => v.push(at(PUBLISHER, "the runtime fact publisher is missing".into())),
    }
    if idx.read_text(SCENE_VIEW).is_some_and(|t| t.contains("_reserved")) {
        v.push(at(SCENE_VIEW, "new per-frame host facts are `SceneFact`s, never `_reserved` view fields".into()));
    }
    for (reader, call) in RESOLVER_CALLS {
        if !idx.read_text(reader).is_some_and(|t| t.contains(call)) {
            v.push(at(reader, format!("the hand-written SceneReader must validate the fact table through `{call}`")));
        }
    }
    for rel in &idx.tracked {
        if rel == REGISTRY || FACT_STRING_ALLOWED.iter().any(|p| rel.starts_with(p)) {
            continue;
        }
        let Some(text) = idx.read_text(rel) else { continue };
        if text.contains("\"nve.fact.") {
            v.push(at(rel, format!("fact identity spelled outside {REGISTRY}")));
        }
        if is_hand_written_host_source(rel) {
            v.extend(host_fact_literal_violations(rel, &text, &entries));
        }
    }
    v
}
