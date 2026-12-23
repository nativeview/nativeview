//! Rust code references: the identifiers of a Rust snippet (code block, signature, inline code)
//! resolved to API items, members, crates, and standard-library docs, the way an editor's
//! go-to-definition would, plus [`overlay_code_refs`] to cut highlighted lines at those ranges.
//!
//! Resolution is lexical with light type inference: `use` trees, `crate::path::Item`,
//! `Type::member`, `name!`, `name(`, struct-literal fields (named and shorthand), chained
//! field/method accesses, closure parameter types, `if let` / `match` / `for` pattern bindings,
//! and `let` / parameter annotations. Bindings are block scoped and shadow outer ones. Unknown
//! receivers fall back to the page's [`ApiScope`].

#[cfg(feature = "compile")]
mod bindings;
#[cfg(feature = "compile")]
mod infer;
#[cfg(feature = "compile")]
mod lex;
mod overlay;
#[cfg(feature = "compile")]
mod paths;
#[cfg(feature = "compile")]
mod std_urls;

#[cfg(feature = "compile")]
use std::ops::Range;

pub use overlay::{LinkedRun, highlighted_source, overlay_code_refs};
#[cfg(feature = "compile")]
pub use std_urls::rust_std_doc_url;

#[cfg(feature = "compile")]
use crate::api::{ApiCrate, ApiIndex, ApiItemKind, ApiScope, ResolvedApiLink};
#[cfg(feature = "compile")]
use bindings::Bindings;
#[cfg(feature = "compile")]
use infer::scan_closure_header;
#[cfg(feature = "compile")]
use lex::{Tok, Token, lex};

/// Target of one [`CodeRef`].
#[cfg(feature = "compile")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodeRefTarget<'a> {
    /// A documented API item or member.
    Api(ResolvedApiLink<'a>),
    /// An indexed crate (`nativeview_camera` in `use nativeview_camera::…`).
    Crate(&'a ApiCrate),
    /// A Rust standard-library type or primitive (`doc.rust-lang.org/std` URL).
    Std(&'static str),
}

#[cfg(feature = "compile")]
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
#[cfg(feature = "compile")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeRef<'a> {
    /// Byte range of the identifier in the snippet.
    pub range: Range<usize>,
    /// What the identifier refers to.
    pub target: CodeRefTarget<'a>,
}

#[cfg(feature = "compile")]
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
#[cfg(feature = "compile")]
#[derive(Debug, Clone, Copy)]
enum UseTree {
    /// After `use`, before the first path segment.
    Start,
    /// An indexed crate (`use nativeview_camera::…`, `use crate::…` on the page's crate).
    Crate(usize),
    /// `std` or an unindexed crate: nothing in the tree links.
    Foreign,
}

/// A `let` or `for` statement whose binding takes effect at `;` (or `{` for `if`/`while let`/`for`).
#[cfg(feature = "compile")]
struct PendingLet<'s> {
    name: &'s str,
    depth: usize,
    parens: usize,
    ty: Option<usize>,
    annotated: bool,
    is_cond: bool,
    in_init: bool,
}

/// Pending call metadata staged between a callee identifier and its opening `(`.
#[cfg(feature = "compile")]
struct StagedCall {
    ret_ty: Option<usize>,
    closure_params: Vec<Option<usize>>,
}

/// Enclosing call that may supply callback closure parameter types to its direct argument closures.
#[cfg(feature = "compile")]
struct ActiveCall {
    depth: usize,
    parens: usize,
    /// Highest paren depth directly wrapping an argument of this call via a transparent wrapper
    /// (`Box::new`, `Arc::new`, `Rc::new`, `Some`).
    arg_parens: usize,
    closure_params: Vec<Option<usize>>,
}

/// Active closure parameter header `|p0, p1: T|` while the scanner traverses its tokens.
#[cfg(feature = "compile")]
struct ClosureHeader {
    end_tok: usize,
    param_idx: usize,
    in_type: bool,
    is_block: bool,
    angles: usize,
    /// Callback parameter types inherited only when this closure is a direct argument of the
    /// innermost enclosing [`ActiveCall`].
    param_types: Vec<Option<usize>>,
}

/// Scrutinee expression of a `match` before its `{` opens.
#[cfg(feature = "compile")]
struct PendingMatch {
    depth: usize,
    parens: usize,
    ty: Option<usize>,
}

/// Open `match scrutinee { ... }` block tracking pattern vs. body side of each arm's `=>`.
#[cfg(feature = "compile")]
struct ActiveMatch {
    depth: usize,
    parens: usize,
    ty: Option<usize>,
    in_pattern: bool,
    block_body: bool,
}

#[cfg(feature = "compile")]
struct Resolver<'a, 's> {
    index: &'a ApiIndex,
    scope: &'s ApiScope,
    src: &'s str,
    toks: Vec<Token>,
    refs: Vec<CodeRef<'a>>,
    bindings: Bindings<'s>,
    lets: Vec<PendingLet<'s>>,
    use_tree: Option<UseTree>,
    /// `(brace depth, paren depth, struct item index)` of open struct literals.
    struct_lits: Vec<(usize, usize, usize)>,
    /// `(end token index, resolved item index)` of the most recent expression.
    last_expr: Option<(usize, Option<usize>)>,
    /// Staged return type & closure param types for the next `(`.
    staged_call: Option<StagedCall>,
    /// Next `(` belongs to a transparent closure wrapper (`Box::new`, `Arc::new`, `Rc::new`, `Some`).
    staged_wrapper: bool,
    /// `(paren depth, return type)` of active call `(...)` pairs.
    paren_exprs: Vec<(usize, Option<usize>)>,
    /// `(paren depth, element/receiver type)` of active `[...]` index pairs.
    bracket_exprs: Vec<(usize, Option<usize>)>,
    /// Active enclosing calls carrying callback closure parameter types.
    active_calls: Vec<ActiveCall>,
    /// Open expression-body closures or match arms (`(depth, parens)`).
    expr_scopes: Vec<(usize, usize)>,
    /// Active closure parameter list `|...|`.
    closure: Option<ClosureHeader>,
    pending_matches: Vec<PendingMatch>,
    /// Active `match { ... }` blocks.
    active_matches: Vec<ActiveMatch>,
    depth: usize,
    parens: usize,
}

#[cfg(feature = "compile")]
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

    fn is_adjacent(&self, i: usize) -> bool {
        self.toks
            .get(i)
            .zip(self.toks.get(i + 1))
            .is_some_and(|(a, b)| a.end == b.start)
    }

    /// `::` at token `i` (two adjacent colons).
    fn is_path_sep(&self, i: usize) -> bool {
        self.is_punct(i, b':') && self.is_punct(i + 1, b':') && self.is_adjacent(i)
    }

    /// `->` at token `i`.
    fn is_thin_arrow(&self, i: usize) -> bool {
        self.is_punct(i, b'-') && self.is_punct(i + 1, b'>') && self.is_adjacent(i)
    }

    /// `=>` at token `i`.
    fn is_fat_arrow(&self, i: usize) -> bool {
        self.is_punct(i, b'=') && self.is_punct(i + 1, b'>') && self.is_adjacent(i)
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

    /// Records the type of the expression ending at token `end_tok` and propagates it to any
    /// enclosing `let` initializer or `match` scrutinee at the current nesting level.
    fn set_expr_ty(&mut self, end_tok: usize, item_idx: Option<usize>) {
        self.last_expr = Some((end_tok, item_idx));
        let (depth, parens) = (self.depth, self.parens);
        if let Some(pending) = self.lets.last_mut()
            && pending.in_init
            && !pending.annotated
            && pending.depth == depth
            && pending.parens == parens
        {
            pending.ty = item_idx;
        }
        if let Some(pm) = self.pending_matches.last_mut()
            && pm.depth == depth
            && pm.parens == parens
        {
            pm.ty = item_idx;
        }
    }

    /// Type annotation starting at token `i` (`&mut Type`, `impl Trait`, `crate::Type`).
    fn annotated_type(&self, mut i: usize) -> Option<usize> {
        while self.is_punct(i, b'&')
            || (self.is_ident(i) && matches!(self.text(i), "mut" | "dyn" | "impl"))
        {
            i += 1;
        }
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

    fn close_expr_scopes_at(&mut self, depth: usize, parens: usize) {
        while self
            .expr_scopes
            .last()
            .is_some_and(|&(d, p)| d > depth || (d == depth && p >= parens))
        {
            self.expr_scopes.pop();
            self.bindings.close();
        }
    }

    fn run(mut self) -> Vec<CodeRef<'a>> {
        let mut i = 0;
        while i < self.toks.len() {
            match self.toks[i].tok {
                Tok::Punct(b'{') => self.open_brace(),
                Tok::Punct(b'}') => self.close_brace(i),
                Tok::Punct(b'(') => self.open_paren(),
                Tok::Punct(b'[') => self.open_bracket(i),
                Tok::Punct(b')') => self.close_paren(i),
                Tok::Punct(b']') => self.close_bracket(i),
                Tok::Punct(b';') => self.end_statement(),
                Tok::Punct(b',') => self.comma(),
                Tok::Punct(b'|') => self.pipe(i),
                Tok::Punct(b'?') => {
                    if let Some((end, ty)) = self.last_expr
                        && end + 1 == i
                    {
                        self.set_expr_ty(i, ty);
                    }
                }
                Tok::Punct(b'=') => {
                    if self.is_fat_arrow(i) {
                        let block_body = self.is_punct(i + 2, b'{');
                        if let Some(m) = self.active_matches.last_mut()
                            && m.depth == self.depth
                            && m.parens == self.parens
                            && m.in_pattern
                        {
                            m.in_pattern = false;
                            m.block_body = block_body;
                        }
                        i += 2;
                        continue;
                    }
                    if !self.is_punct(i + 1, b'=')
                        && !(i > 0
                            && matches!(
                                self.toks[i - 1].tok,
                                Tok::Punct(b'=' | b'!' | b'<' | b'>')
                            )
                            && self.is_adjacent(i - 1))
                        && let Some(l) = self.lets.last_mut()
                        && l.depth == self.depth
                        && l.parens == self.parens
                    {
                        l.in_init = true;
                    }
                }
                Tok::Punct(b'<') => {
                    if let Some(c) = self.closure.as_mut() {
                        c.angles += 1;
                    }
                }
                Tok::Punct(b'>') => {
                    if let Some(c) = self.closure.as_mut() {
                        c.angles = c.angles.saturating_sub(1);
                    }
                }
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

    fn open_brace(&mut self) {
        self.staged_call = None;
        self.staged_wrapper = false;
        if self
            .lets
            .last()
            .is_some_and(|l| l.is_cond && l.depth == self.depth && l.parens == self.parens)
            && let Some(done) = self.lets.pop()
        {
            self.bindings.bind_param(done.name, done.ty);
        }
        let match_ty = self
            .pending_matches
            .last()
            .is_some_and(|m| m.depth == self.depth && m.parens == self.parens)
            .then(|| self.pending_matches.pop().and_then(|m| m.ty));
        self.depth += 1;
        self.bindings.open();
        if let Some(ty) = match_ty {
            self.active_matches.push(ActiveMatch {
                depth: self.depth,
                parens: self.parens,
                ty,
                in_pattern: true,
                block_body: false,
            });
        }
    }

    fn close_brace(&mut self, i: usize) {
        let depth = self.depth;
        self.close_expr_scopes_at(depth, 0);
        let closed_struct = self
            .struct_lits
            .last()
            .filter(|&&(d, _, _)| d == depth)
            .map(|&(_, _, idx)| idx);
        self.struct_lits.retain(|&(d, _, _)| d < depth);
        self.active_calls.retain(|c| c.depth < depth);
        self.active_matches.retain(|m| m.depth < depth);
        self.pending_matches.retain(|m| m.depth < depth);
        self.lets.retain(|l| l.depth < depth);
        self.bindings.close();
        self.depth = depth.saturating_sub(1);
        if let Some(m) = self.active_matches.last_mut()
            && m.depth == self.depth
            && m.parens == self.parens
            && !m.in_pattern
            && m.block_body
        {
            m.in_pattern = true;
            m.block_body = false;
        }
        if let Some(idx) = closed_struct {
            self.set_expr_ty(i, Some(idx));
        }
    }

    fn open_paren(&mut self) {
        self.parens += 1;
        let is_wrapper = std::mem::take(&mut self.staged_wrapper);
        if let Some(call) = self.staged_call.take() {
            self.paren_exprs.push((self.parens, call.ret_ty));
            self.active_calls.push(ActiveCall {
                depth: self.depth,
                parens: self.parens,
                arg_parens: self.parens,
                closure_params: call.closure_params,
            });
        } else if is_wrapper
            && let Some(top) = self.active_calls.last_mut()
            && top.depth == self.depth
            && top.arg_parens + 1 == self.parens
        {
            top.arg_parens = self.parens;
        }
    }

    fn open_bracket(&mut self, i: usize) {
        self.staged_call = None;
        self.staged_wrapper = false;
        let prev_ty = self
            .last_expr
            .filter(|&(end, _)| end + 1 == i)
            .and_then(|(_, ty)| ty);
        self.parens += 1;
        if let Some(ty) = prev_ty {
            self.bracket_exprs.push((self.parens, Some(ty)));
        }
    }

    fn pop_active_calls_at_or_above(&mut self, parens: usize) {
        while self
            .active_calls
            .last()
            .is_some_and(|c| c.parens >= parens)
        {
            self.active_calls.pop();
        }
        if let Some(top) = self.active_calls.last_mut()
            && top.arg_parens >= parens
            && top.arg_parens > top.parens
        {
            top.arg_parens = parens.saturating_sub(1).max(top.parens);
        }
    }

    fn close_paren(&mut self, i: usize) {
        let p = self.parens;
        self.close_expr_scopes_at(self.depth, p);
        self.pop_active_calls_at_or_above(p);
        while self.bracket_exprs.last().is_some_and(|&(bp, _)| bp >= p) {
            self.bracket_exprs.pop();
        }
        let mut call_ret = None;
        while self.paren_exprs.last().is_some_and(|&(pp, _)| pp >= p) {
            if let Some((pp, ty)) = self.paren_exprs.pop()
                && pp == p
            {
                call_ret = Some(ty);
            }
        }
        let group_ty = call_ret.or_else(|| {
            self.last_expr
                .filter(|&(end, _)| end + 1 == i)
                .map(|(_, ty)| ty)
        });
        self.parens = p.saturating_sub(1);
        if let Some(ty) = group_ty {
            self.set_expr_ty(i, ty);
        }
    }

    fn close_bracket(&mut self, i: usize) {
        let p = self.parens;
        self.close_expr_scopes_at(self.depth, p);
        self.pop_active_calls_at_or_above(p);
        while self.paren_exprs.last().is_some_and(|&(pp, _)| pp >= p) {
            self.paren_exprs.pop();
        }
        let mut elem_ty = None;
        while self.bracket_exprs.last().is_some_and(|&(bp, _)| bp >= p) {
            if let Some((bp, ty)) = self.bracket_exprs.pop()
                && bp == p
            {
                elem_ty = Some(ty);
            }
        }
        self.parens = p.saturating_sub(1);
        if let Some(ty) = elem_ty {
            self.set_expr_ty(i, ty);
        }
    }

    fn comma(&mut self) {
        self.staged_call = None;
        self.staged_wrapper = false;
        if let Some(c) = self.closure.as_mut() {
            if c.angles == 0 {
                c.param_idx += 1;
                c.in_type = false;
            }
            return;
        }
        self.close_expr_scopes_at(self.depth, self.parens);
        if let Some(m) = self.active_matches.last_mut()
            && m.depth == self.depth
            && m.parens == self.parens
        {
            m.in_pattern = true;
            m.block_body = false;
        }
    }

    fn pipe(&mut self, i: usize) {
        if let Some(c) = self.closure.as_ref()
            && c.end_tok == i
        {
            self.closure = None;
            return;
        }
        if self.closure.is_some() {
            return;
        }
        if let Some((end_tok, is_block)) = scan_closure_header(self.src, &self.toks, i) {
            let param_types = self
                .active_calls
                .last()
                .filter(|call| {
                    call.depth == self.depth
                        && self.parens == call.arg_parens
                        && !self.expr_scopes.last().is_some_and(|&(d, p)| {
                            d > call.depth || (d == call.depth && p >= call.parens)
                        })
                })
                .map(|call| call.closure_params.clone())
                .unwrap_or_default();
            if !is_block {
                self.bindings.open();
                self.expr_scopes.push((self.depth, self.parens));
            }
            self.closure = Some(ClosureHeader {
                end_tok,
                param_idx: 0,
                in_type: false,
                is_block,
                angles: 0,
                param_types,
            });
        }
    }

    /// A `;`: ends the `use` tree and binds the `let` it terminates (`[x; 4]` ends neither).
    fn end_statement(&mut self) {
        self.use_tree = None;
        self.staged_call = None;
        self.staged_wrapper = false;
        self.close_expr_scopes_at(self.depth, self.parens);
        let (depth, parens) = (self.depth, self.parens);
        if self
            .lets
            .last()
            .is_some_and(|l| !l.is_cond && l.depth == depth && l.parens == parens)
            && let Some(done) = self.lets.pop()
        {
            self.bindings.bind(done.name, done.ty);
        }
        if parens == 0 {
            self.bindings.end_statement();
        }
    }
}

#[cfg(feature = "compile")]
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
            last_expr: None,
            staged_call: None,
            staged_wrapper: false,
            paren_exprs: Vec::new(),
            bracket_exprs: Vec::new(),
            active_calls: Vec::new(),
            expr_scopes: Vec::new(),
            closure: None,
            pending_matches: Vec::new(),
            active_matches: Vec::new(),
            depth: 0,
            parens: 0,
        }
        .run();
        refs.sort_by_key(|r| r.range.start);
        refs.dedup_by(|b, a| b.range.start < a.range.end);
        refs
    }
}
