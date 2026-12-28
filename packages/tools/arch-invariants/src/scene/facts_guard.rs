//! `[INV:scene-facts-registered]` over sources (so it also judges scaffold overlays): every scene
//! fact is declared once in the `scene_facts!` registry, the runtime derives each one in exactly
//! one arm of its `source` match (no wildcard), nothing else spells a fact identity (no
//! `nv.fact.*` string literal outside the registry in any language, no fact-id literal in a
//! hand-written host source), `NvSceneView`'s field set is pinned (a new slab pointer needs a
//! reasoned row), and every hand-written host `SceneReader` validates
//! the table through its generated resolver. The generated accessors themselves are checked
//! against `nv codegen abi` in `tests/scene_facts.rs`.

use std::collections::BTreeSet;

use proc_macro2::{TokenStream, TokenTree};
use syn::visit::{self, Visit};

use crate::source_lexer::{self, Strip};
use crate::{line_at, RepoIndex, Violation};

pub const REGISTRY: &str = "packages/core/abi/src/runtime/scene_facts.rs";
pub const PUBLISHER: &str = "packages/core/runtime/src/scene_facts.rs";
pub const SCENE_VIEW: &str = "packages/core/abi/src/runtime/scene_view.rs";

/// The hand-written reader of each host language and the generated resolver it must call.
pub const RESOLVER_CALLS: [(&str, &str); 5] = [
    ("packages/core/host-cxx/include/nv/host/scene_reader.hpp", "SceneFacts::resolve("),
    ("packages/core/host-swift/Sources/NativeViewHost/scene/Reader.swift", "SceneFacts.resolve("),
    ("packages/core/host-java/src/main/java/io/github/nativeview/host/SceneReader.java", "facts.resolve("),
    ("packages/core/host-dart/lib/src/scene/reader.dart", "SceneFacts.resolve("),
    ("packages/core/host-ts/src/scene/reader.ts", "resolveSceneFacts("),
];

/// Trees that may spell `"nv.fact.*"`: the registry's docs and codegen's templates, and this guard.
const FACT_STRING_ALLOWED: [&str; 3] = ["docs/", "packages/core/codegen/templates/", "packages/tools/arch-invariants/"];

/// `NvSceneView`'s scalar fields (counts, lengths, identity, slab-version epochs): pinned, so the view cannot grow a
/// per-frame answer outside the fact table.
pub const SCENE_VIEW_SCALARS: [&str; 22] = [
    "schema_hash", "frame_id", "node_capacity", "dirty_count", "removed_count", "text_slab_len",
    "children_slab_len", "table_count", "scroll_count", "scene_epoch", "dirty_resource_count", "moved_count",
    "paragraph_count", "paragraph_run_count", "paragraph_text_len", "overlay_count", "text_slab_epoch",
    "paragraph_epoch", "fact_count", "compositor_animation_count", "anim_keyframe_count", "param_override_count",
];

/// `NvSceneView`'s borrowed slabs and why each is a view field rather than a [`SceneFact`]
/// (`nativeview_abi::SceneFact`): a new pointer needs a row here, a per-frame fact goes in the registry.
pub const SCENE_VIEW_POINTERS: [(&str, &str); 19] = [
    ("rows", "the node rows every reader walks (the scene itself)"),
    ("rects", "layout rects, one per node row"),
    ("text_slab", "text bytes the rows reference by offset"),
    ("children_slab", "child lists the rows reference by offset"),
    ("dirty_indices", "this frame's delta, variable length"),
    ("removed_ids", "this frame's delta, variable length"),
    ("tables", "per-table column views (module tables)"),
    ("scroll_offsets", "sparse scroll state, variable length"),
    ("dirty_resources", "this frame's resource delta, variable length"),
    ("moved_indices", "this frame's delta, variable length"),
    ("node_to_paragraph", "paragraph index per node slot, part of the paragraph slabs"),
    ("paragraphs", "paragraph spans, variable length"),
    ("paragraph_runs", "text runs, variable length"),
    ("paragraph_text", "paragraph bytes, variable length"),
    ("overlays", "one record per open overlay item, not per node slot"),
    ("facts", "the scene-fact table itself"),
    ("compositor_animations", "variable-length compositor-offloaded animation tracks, not per node slot"),
    ("anim_keyframes", "variable-length keyframe stops indexed by compositor_animations"),
    ("param_overrides", "variable-length per-node parameter overrides sorted by (node_id, key)"),
];

/// Host, backend, and pack source trees whose hand-written files must never spell a fact id.
const HOST_TREES: [&str; 4] = [
    "hosts/",
    "packages/core/host-",
    "packages/backends/",
    "packages/packs/",
];

/// Host-language source extensions.
const HOST_EXTS: [&str; 13] = ["rs", "c", "h", "hpp", "cpp", "cc", "m", "mm", "swift", "java", "kt", "dart", "ts"];

/// One registered fact: its `SceneFact` variant and snake-case name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct RegisteredFact {
    pub variant: String,
    pub name: String,
}

impl RegisteredFact {
    /// `const_id("nv.fact.<name>")`.
    pub fn id(&self) -> u64 {
        nativeview_hash::const_id(&format!("nv.fact.{}", self.name))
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

/// Lines of `rel` where a string literal (any language, any quote form the lexer knows: raw,
/// triple-quoted, template, backtick) spells `nv.fact.`; comments and docs are ignored.
pub fn fact_identity_literal_lines(rel: &str, text: &str) -> Vec<usize> {
    let (Some(code), Some(bare)) = (
        source_lexer::strip_path(rel, text, Strip::Comments),
        source_lexer::strip_path(rel, text, Strip::CommentsAndStrings),
    ) else {
        return Vec::new();
    };
    code.match_indices("nv.fact.")
        .filter(|&(at, _)| bare.as_bytes()[at] == b' ')
        .map(|(at, _)| code[..at].bytes().filter(|&b| b == b'\n').count() + 1)
        .collect()
}

/// `NvSceneView` fields outside the pinned [`SCENE_VIEW_SCALARS`] / [`SCENE_VIEW_POINTERS`]
/// sets, pointer fields without a reason row, and stale rows.
pub fn scene_view_violations(ast: &syn::File) -> Vec<String> {
    let Some(fields) = ast.items.iter().find_map(|item| match item {
        syn::Item::Struct(s) if s.ident == "NvSceneView" => Some(&s.fields),
        _ => None,
    }) else {
        return vec!["no `NvSceneView` struct".into()];
    };
    let mut v = Vec::new();
    let mut seen = BTreeSet::new();
    for field in fields {
        let Some(name) = field.ident.as_ref().map(ToString::to_string) else { continue };
        let pointer = matches!(field.ty, syn::Type::Ptr(_));
        let pinned = if pointer {
            SCENE_VIEW_POINTERS.iter().any(|(p, _)| *p == name)
        } else {
            SCENE_VIEW_SCALARS.contains(&name.as_str())
        };
        if !pinned {
            v.push(format!(
                "`NvSceneView::{name}` is not pinned: a per-frame host answer is a `SceneFact`; a new slab pointer needs a `SCENE_VIEW_POINTERS` row with its reason"
            ));
        }
        seen.insert(name);
    }
    for name in SCENE_VIEW_SCALARS.iter().copied().chain(SCENE_VIEW_POINTERS.iter().map(|(p, _)| *p)) {
        if !seen.contains(name) {
            v.push(format!("stale pinned `NvSceneView` field `{name}`: delete its row"));
        }
    }
    v
}

/// Whether `rel` is a hand-written host or backend source scanned for hardcoded fact ids.
pub fn is_hand_written_host_source(rel: &str) -> bool {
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
    match idx.parse_rust(SCENE_VIEW) {
        Some(view) => v.extend(scene_view_violations(&view.ast).into_iter().map(|r| at(SCENE_VIEW, r))),
        None => v.push(at(SCENE_VIEW, "`NvSceneView` is missing".into())),
    }
    for (reader, call) in RESOLVER_CALLS {
        if !idx.read_text(reader).is_some_and(|t| t.contains(call)) {
            v.push(at(reader, format!("the hand-written SceneReader must validate the fact table through `{call}`")));
        }
    }
    let registry_hash = nativeview_hash::xxh64(registry.raw.as_bytes(), 0);
    for rel in &idx.tracked {
        if rel == REGISTRY
            || FACT_STRING_ALLOWED.iter().any(|p| rel.starts_with(p))
            || crate::is_binary_ext(rel)
            || rel == "Cargo.lock"
        {
            continue;
        }
        let Some(text) = idx.read_text_arc(rel) else { continue };
        if text.contains("nv.fact.") {
            let hits = crate::source::memo::memo_file_scan("scene_fact_ident_str", rel, &text, |r, s| {
                fact_identity_literal_lines(r, s)
                    .into_iter()
                    .map(|line| {
                        Violation::new(
                            r,
                            line,
                            line_at(s, line),
                            format!("[INV:scene-facts-registered] fact identity spelled in a string outside {REGISTRY}"),
                        )
                    })
                    .collect()
            });
            v.extend(hits.iter().cloned());
        }
        if is_hand_written_host_source(rel) {
            type HostFactMemo = crate::source::memo::ContentMemo<(u64, u64, usize), std::sync::Arc<[Violation]>>;
            static HOST_FACT_MEMO: std::sync::LazyLock<HostFactMemo> = std::sync::LazyLock::new(HostFactMemo::new);
            let rb = rel.as_bytes();
            let key = (registry_hash, nativeview_hash::xxh64(rb, 0), rb.len());
            let hits = HOST_FACT_MEMO.get_or_insert(key, &text, || {
                host_fact_literal_violations(rel, &text, &entries).into()
            });
            v.extend(hits.iter().cloned());
        }
    }
    v
}
