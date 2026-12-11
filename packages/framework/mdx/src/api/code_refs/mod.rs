//! Rust code references: the identifiers of a Rust snippet (code block, signature, inline code)
//! resolved to API items, members, crates, and standard-library docs, the way an editor's
//! go-to-definition would, plus [`overlay_code_refs`] to cut highlighted lines at those ranges.
//!
//! Resolution is lexical with light type inference: `use` trees, `crate::path::Item`,
//! `Type::member`, `name!`, `name(`, struct-literal fields, and `value.method()` where `value`
//! is bound by `let value = Type::new()`, `let value: Type`, a parameter `value: &Type`, or the
//! return type of the call that initialized it. Bindings are block scoped and shadow outer ones.
//! Unknown receivers fall back to the page's [`ApiScope`].

mod bindings;
mod lex;
mod overlay;
mod std_urls;

use std::ops::Range;

pub use overlay::{LinkedRun, highlighted_source, overlay_code_refs};
pub use std_urls::rust_std_doc_url;

use crate::api::resolve::{IGNORED_IDENTIFIERS, Want};
use crate::api::{ApiCrate, ApiIndex, ApiItemKind, ApiMemberKind, ApiScope, ResolvedApiLink};
use bindings::Bindings;
use lex::{Tok, Token, lex};
use std_urls::STD_METHODS;

/// Target of one [`CodeRef`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodeRefTarget<'a> {
    /// A documented API item or member.
    Api(ResolvedApiLink<'a>),
    /// An indexed crate (`nativeview_camera` in `use nativeview_camera::…`).
    Crate(&'a ApiCrate),
    /// A Rust standard-library type or primitive (`doc.rust-lang.org/std` URL).
    Std(&'static str),
}

impl<'a> CodeRefTarget<'a> {
    /// The API link, if this target is an API item or member.
    #[must_use]
    pub fn into_api(self) -> Option<ResolvedApiLink<'a>> {
        match self {
            Self::Api(link) => Some(link),
            Self::Crate(_) | Self::Std(_) => None,
        }
    }
}

/// One resolved identifier in a Rust snippet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeRef<'a> {
    /// Byte range of the identifier in the snippet.
    pub range: Range<usize>,
    /// What the identifier refers to.
    pub target: CodeRefTarget<'a>,
}

const DEFINITION_KEYWORDS: &[&str] = &[
    "fn",
    "struct",
    "enum",
    "trait",
    "type",
    "mod",
    "const",
    "static",
    "union",
    "as",
    "macro_rules",
];

/// Crate the paths of the current `use` tree resolve in.
#[derive(Debug, Clone, Copy)]
enum UseTree {
    /// After `use`, before the first path segment.
    Start,
    /// An indexed crate (`use nativeview_camera::…`, `use crate::…` on the page's crate).
    Crate(usize),
    /// `std` or an unindexed crate: nothing in the tree links.
    Foreign,
}

/// A `let` statement whose binding takes effect at its `;`.
struct PendingLet<'s> {
    name: &'s str,
    /// Brace depth of the statement.
    depth: usize,
    /// Paren/bracket depth of the statement: only expressions at this level type the binding,
    /// never call arguments (`let id = open(Config { … })`).
    parens: usize,
    ty: Option<usize>,
    /// Typed by an annotation (`let x: T`): the initializer never retypes it.
    annotated: bool,
}

struct Resolver<'a, 's> {
    index: &'a ApiIndex,
    scope: &'s ApiScope,
    src: &'s str,
    toks: Vec<Token>,
    refs: Vec<CodeRef<'a>>,
    bindings: Bindings<'s>,
    lets: Vec<PendingLet<'s>>,
    use_tree: Option<UseTree>,
    /// `(brace depth, struct item index)` of open struct literals.
    struct_lits: Vec<(usize, usize)>,
    depth: usize,
    parens: usize,
}

impl<'a, 's> Resolver<'a, 's> {
    fn text(&self, i: usize) -> &'s str {
        let t = self.toks[i];
        &self.src[t.start..t.end]
    }

    fn is_ident(&self, i: usize) -> bool {
        self.toks.get(i).is_some_and(|t| t.tok == Tok::Ident)
    }

    fn is_punct(&self, i: usize, c: u8) -> bool {
        self.toks.get(i).is_some_and(|t| t.tok == Tok::Punct(c))
    }

    /// `::` at token `i` (two adjacent colons).
    fn is_path_sep(&self, i: usize) -> bool {
        self.is_punct(i, b':')
            && self.is_punct(i + 1, b':')
            && self.toks[i].end == self.toks[i + 1].start
    }

    fn preferred_crate(&self) -> Option<usize> {
        let name = self.scope.preferred_crate.as_deref()?;
        self.index.crate_by_name(name).map(|(c, _)| c)
    }

    fn push(&mut self, tok: usize, target: CodeRefTarget<'a>) {
        let t = self.toks[tok];
        self.refs.push(CodeRef {
            range: t.start..t.end,
            target,
        });
    }

    fn link(&mut self, tok: usize, link: Option<ResolvedApiLink<'a>>) -> Option<usize> {
        let link = link?;
        let idx = link.item_idx;
        self.push(tok, CodeRefTarget::Api(link));
        Some(idx)
    }

    /// Type an expression yields when it calls `link`: `Self`/the owner for constructors, else
    /// the first indexed non-std type named in the return type.
    fn returned_type(&self, link: &ResolvedApiLink<'a>) -> Option<usize> {
        let sig = link.signature;
        let ret = sig.rsplit_once("->").map(|(_, r)| r)?;
        let owner_name = link.item.name.as_str();
        lex(ret).iter().find_map(|t| {
            let name = &ret[t.start..t.end];
            if t.tok != Tok::Ident {
                return None;
            }
            if name == "Self" || (link.member.is_some() && name == owner_name) {
                return Some(link.item_idx);
            }
            self.index
                .resolve_type_reference(name, self.scope)
                .filter(|l| l.item.kind != ApiItemKind::Constant)
                .map(|l| l.item_idx)
        })
    }

    /// Types the innermost pending `let` from the first typed expression of its initializer at
    /// the statement's own nesting level.
    fn settle_let(&mut self, item_idx: Option<usize>) {
        let parens = self.parens;
        if let Some(pending) = self.lets.last_mut()
            && !pending.annotated
            && pending.ty.is_none()
            && pending.parens == parens
        {
            pending.ty = item_idx;
        }
    }

    /// Type annotation starting at token `i` (`&mut Type`, `impl Trait`, `crate::Type`): binds
    /// nothing itself, returns the annotated item when indexed.
    fn annotated_type(&self, mut i: usize) -> Option<usize> {
        while self.is_punct(i, b'&')
            || (self.is_ident(i) && matches!(self.text(i), "mut" | "dyn" | "impl"))
        {
            i += 1;
        }
        if self.is_punct(i, b'\'') {
            i += 1;
        }
        // Last segment of a path annotation.
        while self.is_ident(i) && self.is_path_sep(i + 1) && self.is_ident(i + 3) {
            i += 3;
        }
        if !self.is_ident(i) {
            return None;
        }
        self.index
            .resolve_type_reference(self.text(i), self.scope)
            .filter(|l| l.item.kind != ApiItemKind::Constant)
            .map(|l| l.item_idx)
    }

    fn run(mut self) -> Vec<CodeRef<'a>> {
        let mut i = 0;
        while i < self.toks.len() {
            match self.toks[i].tok {
                Tok::Punct(b'{') => {
                    self.depth += 1;
                    self.bindings.open();
                }
                Tok::Punct(b'}') => {
                    let depth = self.depth;
                    self.struct_lits.retain(|&(d, _)| d < depth);
                    self.lets.retain(|l| l.depth < depth);
                    self.bindings.close();
                    self.depth = depth.saturating_sub(1);
                }
                Tok::Punct(b'(' | b'[') => self.parens += 1,
                Tok::Punct(b')' | b']') => self.parens = self.parens.saturating_sub(1),
                Tok::Punct(b';') => self.end_statement(),
                Tok::Punct(_) => {}
                Tok::Ident => {
                    i = self.ident(i);
                    continue;
                }
            }
            i += 1;
        }
        self.refs
    }

    /// A `;`: ends the `use` tree and binds the `let` it terminates (`[x; 4]` ends neither).
    fn end_statement(&mut self) {
        self.use_tree = None;
        let (depth, parens) = (self.depth, self.parens);
        if self
            .lets
            .last()
            .is_some_and(|l| l.depth == depth && l.parens == parens)
            && let Some(done) = self.lets.pop()
        {
            self.bindings.bind(done.name, done.ty);
        }
        if parens == 0 {
            self.bindings.end_statement();
        }
    }

    /// `let name` (optionally `mut`) followed by `=`, `:`, or `;`; patterns bind nothing.
    fn let_statement(&mut self, i: usize) -> usize {
        let mut j = i + 1;
        if self.is_ident(j) && self.text(j) == "mut" {
            j += 1;
        }
        if !self.is_ident(j) {
            return j;
        }
        let annotated = self.is_punct(j + 1, b':') && !self.is_path_sep(j + 1);
        if annotated || self.is_punct(j + 1, b'=') || self.is_punct(j + 1, b';') {
            let ty = if annotated {
                self.annotated_type(j + 2)
            } else {
                None
            };
            self.lets.push(PendingLet {
                name: self.text(j),
                depth: self.depth,
                parens: self.parens,
                ty,
                annotated,
            });
            return j + 1;
        }
        j
    }

    /// Handles the path starting at identifier token `i`; returns the next token index.
    fn ident(&mut self, i: usize) -> usize {
        match self.text(i) {
            "use" => {
                self.use_tree = Some(UseTree::Start);
                return i + 1;
            }
            "let" => return self.let_statement(i),
            _ => {}
        }
        let prev_is_dot =
            i > 0 && self.is_punct(i - 1, b'.') && !(i > 1 && self.is_punct(i - 2, b'.'));
        if i > 0 && self.is_ident(i - 1) && DEFINITION_KEYWORDS.contains(&self.text(i - 1)) {
            return i + 1;
        }

        // Collect the path `a::b::c` (stopping before a turbofish `::<`).
        let mut segs = vec![i];
        let mut j = i + 1;
        while self.is_path_sep(j) && self.is_ident(j + 2) {
            segs.push(j + 2);
            j += 3;
        }
        let turbofish = self.is_path_sep(j) && self.is_punct(j + 2, b'<');
        let next_is = |c: u8| self.is_punct(j, c) && !self.is_path_sep(j);
        let is_call = next_is(b'(') || turbofish;
        let is_macro = next_is(b'!');
        let is_annotation = next_is(b':');

        if let Some(tree) = self.use_tree {
            self.use_path(&segs, tree);
            return j;
        }
        if prev_is_dot {
            self.member_access(i, is_call);
            return j;
        }
        if segs.len() == 1 {
            self.single(i, is_call, is_macro, is_annotation, j);
        } else {
            self.path(&segs, is_call, is_macro);
        }
        j
    }

    fn use_path(&mut self, segs: &[usize], tree: UseTree) {
        let (krate, rest) = match tree {
            UseTree::Foreign => return,
            UseTree::Crate(c) => (Some(c), segs),
            UseTree::Start => {
                let name = self.text(segs[0]);
                let krate = if let Some((cidx, c)) = self.index.crate_by_name(name) {
                    self.push(segs[0], CodeRefTarget::Crate(c));
                    Some(cidx)
                } else if matches!(name, "crate" | "self" | "super") {
                    self.preferred_crate()
                } else {
                    None
                };
                self.use_tree = Some(krate.map_or(UseTree::Foreign, UseTree::Crate));
                (krate, &segs[1..])
            }
        };
        let Some(cidx) = krate else {
            return;
        };
        for &seg in rest {
            let link = self
                .index
                .resolve_in_crate(cidx, self.text(seg), Want::Any, None);
            self.link(seg, link);
        }
    }

    fn member_access(&mut self, i: usize, is_call: bool) {
        let name = self.text(i);
        let receiver = (i >= 2 && self.is_ident(i - 2)).then(|| self.text(i - 2));
        let owner = receiver.and_then(|r| self.bindings.get(r));
        let link = match owner {
            Some(owner) => self.index.resolve_member(owner, name, Some(is_call)),
            None if is_call && !STD_METHODS.contains(&name) => {
                self.index.resolve_scoped_member(name, true, self.scope)
            }
            None => None,
        };
        if let Some(link) = link {
            let ty = if is_call {
                self.returned_type(&link)
            } else {
                None
            };
            self.push(i, CodeRefTarget::Api(link));
            self.settle_let(ty);
        }
    }

    fn single(
        &mut self,
        i: usize,
        is_call: bool,
        is_macro: bool,
        is_annotation: bool,
        next: usize,
    ) {
        let name = self.text(i);
        if IGNORED_IDENTIFIERS.contains(&name) && rust_std_doc_url(name).is_none() {
            return;
        }
        let upper = name.as_bytes()[0].is_ascii_uppercase();
        if is_macro {
            let link = self
                .index
                .resolve_item(name, Want::Macro, self.scope, false);
            self.link(i, link);
            return;
        }
        if is_annotation && !upper {
            // Struct-literal field (`device_id: …` inside `CameraSessionConfig { … }`).
            if let Some(&(depth, owner)) = self.struct_lits.last()
                && depth == self.depth
            {
                let link = self.index.resolve_member(owner, name, Some(false));
                self.link(i, link);
                return;
            }
            // Parameter or field annotation (`client: &DirectCameraClient`); an unknown type
            // still shadows outer bindings of `name`.
            let ty = self.annotated_type(next + 1);
            if self.parens > 0 {
                self.bindings.bind_param(name, ty);
            } else {
                self.bindings.bind(name, ty);
            }
            return;
        }
        if is_call && !upper {
            if let Some(link) = self
                .index
                .resolve_item(name, Want::Function, self.scope, true)
            {
                let ty = self.returned_type(&link);
                self.push(i, CodeRefTarget::Api(link));
                self.settle_let(ty);
            }
            return;
        }
        if upper || rust_std_doc_url(name).is_some() {
            let item = self
                .index
                .resolve_type_reference(name, self.scope)
                .and_then(|link| self.link(i, Some(link)));
            match item {
                Some(idx) => self.after_type(idx, i, next),
                None => {
                    if let Some(url) = rust_std_doc_url(name) {
                        self.push(i, CodeRefTarget::Std(url));
                    }
                }
            }
        }
    }

    /// A type was named by the path starting at token `start`: a following `{` opens a struct
    /// literal unless the type sits in a type position (`-> T {`, `impl T {`, `for T {`).
    fn after_type(&mut self, item_idx: usize, start: usize, next: usize) {
        let type_position = start > 0
            && (self.is_punct(start - 1, b'>')
                || (self.is_ident(start - 1)
                    && matches!(self.text(start - 1), "impl" | "for" | "dyn" | "where")));
        if !type_position
            && self.is_punct(next, b'{')
            && self.index.items[item_idx].kind == ApiItemKind::Struct
        {
            self.struct_lits.push((self.depth + 1, item_idx));
            self.settle_let(Some(item_idx));
        }
    }

    fn path(&mut self, segs: &[usize], is_call: bool, is_macro: bool) {
        let first = self.text(segs[0]);
        let next = segs[segs.len() - 1] + 1;
        // `crate_name::…` / `crate::…`
        let (crate_idx, rest) = if let Some((cidx, c)) = self.index.crate_by_name(first) {
            self.push(segs[0], CodeRefTarget::Crate(c));
            (Some(cidx), &segs[1..])
        } else if first == "crate" {
            (self.preferred_crate(), &segs[1..])
        } else if matches!(first, "std" | "core" | "alloc" | "self" | "super" | "Self") {
            return;
        } else {
            (None, segs)
        };
        if rest.is_empty() {
            return;
        }
        // Leading lowercase segments are modules (`negotiate::select_device`); the item is the
        // first capitalized segment or the last one, and the segment after it a member.
        let k = rest
            .iter()
            .position(|&s| self.text(s).as_bytes()[0].is_ascii_uppercase())
            .unwrap_or(rest.len() - 1);
        let (item_tok, members) = (rest[k], &rest[k + 1..]);
        let name = self.text(item_tok);
        let want = match (members.is_empty(), is_macro, is_call) {
            (false, _, _) => Want::Type,
            (true, true, _) => Want::Macro,
            (true, false, true) => Want::Function,
            (true, false, false) => Want::Any,
        };
        let link = if k > 0 {
            let module = rest[..k]
                .iter()
                .map(|&s| self.text(s))
                .collect::<Vec<_>>()
                .join("::");
            crate_idx.or_else(|| self.preferred_crate()).and_then(|c| {
                self.index
                    .resolve_in_crate(c, name, want, Some(&module))
                    .or_else(|| self.index.resolve_in_crate(c, name, want, None))
            })
        } else {
            match crate_idx {
                Some(c) => self.index.resolve_in_crate(c, name, want, None),
                None => self.index.resolve_item(name, want, self.scope, is_call),
            }
        };
        let Some(owner) = self.link(item_tok, link) else {
            return;
        };
        let Some(&member_tok) = members.first() else {
            if is_call {
                let ty = self.returned_type(&self.index.build_link(owner, None));
                self.settle_let(ty);
            } else {
                self.after_type(owner, segs[0], next);
            }
            return;
        };
        let Some(link) =
            self.index
                .resolve_member(owner, self.text(member_tok), is_call.then_some(true))
        else {
            return;
        };
        let ty = if is_call {
            self.returned_type(&link)
        } else if link
            .member
            .is_some_and(|m| m.kind == ApiMemberKind::Variant)
        {
            Some(owner)
        } else {
            None
        };
        self.push(member_tok, CodeRefTarget::Api(link));
        self.settle_let(ty);
    }
}

impl ApiIndex {
    /// Resolve every identifier of the Rust snippet `source` that names an indexed crate, item,
    /// or member, or a standard-library type, in source order.
    #[must_use]
    pub fn resolve_code_refs(&self, source: &str, scope: &ApiScope) -> Vec<CodeRef<'_>> {
        let mut refs = Resolver {
            index: self,
            scope,
            src: source,
            toks: lex(source),
            refs: Vec::new(),
            bindings: Bindings::new(),
            lets: Vec::new(),
            use_tree: None,
            struct_lits: Vec::new(),
            depth: 0,
            parens: 0,
        }
        .run();
        refs.sort_by_key(|r| r.range.start);
        refs.dedup_by(|b, a| b.range.start < a.range.end);
        refs
    }
}
