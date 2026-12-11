//! Rust code references: the identifiers of a Rust snippet (code block, signature, inline code)
//! resolved to API items, members, crates, and standard-library docs, the way an editor's
//! go-to-definition would, plus [`overlay_code_refs`] to cut highlighted lines at those ranges.
//!
//! Resolution is lexical with light type inference: `use` trees, `crate::path::Item`,
//! `Type::member`, `name!`, `name(`, struct-literal fields, and `value.method()` where `value`
//! is bound by `let value = Type::new()`, `let value: Type`, a parameter `value: &Type`, or the
//! return type of the call that initialized it. Unknown receivers fall back to the page's
//! [`ApiScope`].

use std::ops::Range;

use crate::api::resolve::{IGNORED_IDENTIFIERS, Want};
use crate::api::{ApiCrate, ApiIndex, ApiItemKind, ApiMemberKind, ApiScope, ResolvedApiLink};
use crate::highlight::{HighlightLine, HighlightSpan};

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

/// Method names of `std` traits and common wrappers never linked on an unknown receiver.
const STD_METHODS: &[&str] = &[
    "clone",
    "into",
    "from",
    "ok",
    "err",
    "unwrap",
    "expect",
    "unwrap_or",
    "unwrap_or_default",
    "unwrap_or_else",
    "map",
    "map_err",
    "and_then",
    "or_else",
    "iter",
    "iter_mut",
    "into_iter",
    "len",
    "is_empty",
    "to_owned",
    "to_string",
    "as_ref",
    "as_mut",
    "as_str",
    "default",
    "push",
    "pop",
    "insert",
    "remove",
    "get",
    "get_mut",
    "contains",
    "collect",
    "filter",
    "find",
    "first",
    "last",
    "is_some",
    "is_none",
    "is_ok",
    "is_err",
    "take",
    "copied",
    "cloned",
    "borrow",
    "lock",
    "send",
    "recv",
    "fmt",
    "eq",
    "cmp",
    "hash",
    "with",
    "set",
    "update",
    "call",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tok {
    Ident,
    Punct(u8),
}

#[derive(Debug, Clone, Copy)]
struct Token {
    tok: Tok,
    start: usize,
    end: usize,
}

/// Rust lexer keeping identifiers and punctuation; comments, strings, chars, lifetimes, and
/// numbers are skipped.
fn lex(src: &str) -> Vec<Token> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        match c {
            _ if c.is_ascii_whitespace() => i += 1,
            b'/' if b.get(i + 1) == Some(&b'/') => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                let mut depth = 0usize;
                while i < b.len() {
                    if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
                        depth += 1;
                        i += 2;
                    } else if b[i] == b'*' && b.get(i + 1) == Some(&b'/') {
                        depth -= 1;
                        i += 2;
                        if depth == 0 {
                            break;
                        }
                    } else {
                        i += 1;
                    }
                }
            }
            b'"' => i = skip_string(b, i + 1),
            b'r' | b'b' if raw_or_byte_string(b, i).is_some() => {
                i = raw_or_byte_string(b, i).unwrap_or(b.len());
            }
            b'\'' => {
                // Char literal (`'a'`, `'\n'`) or lifetime (`'static`).
                if b.get(i + 1) == Some(&b'\\') {
                    i += 2;
                    while i < b.len() && b[i] != b'\'' {
                        i += 1;
                    }
                    i += 1;
                } else if b.get(i + 2) == Some(&b'\'') {
                    i += 3;
                } else {
                    let ch_len = src[i + 1..].chars().next().map_or(1, char::len_utf8);
                    if b.get(i + 1 + ch_len) == Some(&b'\'') {
                        i += 2 + ch_len;
                    } else {
                        i += 1;
                        while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                            i += 1;
                        }
                    }
                }
            }
            b'0'..=b'9' => {
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                    i += 1;
                }
            }
            _ if c.is_ascii_alphabetic() || c == b'_' => {
                let start = if c == b'r' && b.get(i + 1) == Some(&b'#') {
                    i + 2
                } else {
                    i
                };
                i = start;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                    i += 1;
                }
                out.push(Token {
                    tok: Tok::Ident,
                    start,
                    end: i,
                });
            }
            _ if c.is_ascii() => {
                out.push(Token {
                    tok: Tok::Punct(c),
                    start: i,
                    end: i + 1,
                });
                i += 1;
            }
            _ => i += src[i..].chars().next().map_or(1, char::len_utf8),
        }
    }
    out
}

fn skip_string(b: &[u8], mut i: usize) -> usize {
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'"' => return i + 1,
            _ => i += 1,
        }
    }
    b.len()
}

/// End offset of a raw (`r"…"`, `r#"…"#`), byte (`b"…"`), or raw byte string starting at `i`.
fn raw_or_byte_string(b: &[u8], i: usize) -> Option<usize> {
    let mut j = i;
    if b[j] == b'b' {
        j += 1;
    }
    if b.get(j) == Some(&b'"') && j > i {
        return Some(skip_string(b, j + 1));
    }
    if b.get(j) != Some(&b'r') {
        return None;
    }
    j += 1;
    let hashes = b[j..].iter().take_while(|&&c| c == b'#').count();
    j += hashes;
    if b.get(j) != Some(&b'"') {
        return None;
    }
    j += 1;
    while j < b.len() {
        if b[j] == b'"'
            && b[j + 1..]
                .iter()
                .take(hashes)
                .filter(|&&c| c == b'#')
                .count()
                == hashes
        {
            return Some(j + 1 + hashes);
        }
        j += 1;
    }
    Some(b.len())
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

struct Resolver<'a, 's> {
    index: &'a ApiIndex,
    scope: &'s ApiScope,
    src: &'s str,
    toks: Vec<Token>,
    refs: Vec<CodeRef<'a>>,
    /// `(name, item index)` local bindings, latest last.
    bindings: Vec<(&'s str, usize)>,
    /// `let` binding waiting for its type.
    pending_let: Option<&'s str>,
    /// Inside a `use` tree: the crate its path started with.
    use_crate: Option<Option<usize>>,
    /// `(brace depth, struct item index)` of open struct literals.
    struct_lits: Vec<(usize, usize)>,
    depth: usize,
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

    fn binding(&self, name: &str) -> Option<usize> {
        self.bindings
            .iter()
            .rev()
            .find(|(n, _)| *n == name)
            .map(|&(_, idx)| idx)
    }

    fn bind(&mut self, name: &'s str, item_idx: usize) {
        self.bindings.push((name, item_idx));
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

    /// Settles a pending `let` from the first typed expression of its initializer.
    fn settle_let(&mut self, item_idx: Option<usize>) {
        if let (Some(name), Some(idx)) = (self.pending_let, item_idx) {
            self.bind(name, idx);
            self.pending_let = None;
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
                    i += 1;
                }
                Tok::Punct(b'}') => {
                    self.struct_lits.retain(|&(d, _)| d < self.depth);
                    self.depth = self.depth.saturating_sub(1);
                    i += 1;
                }
                Tok::Punct(b';') => {
                    self.use_crate = None;
                    self.pending_let = None;
                    i += 1;
                }
                Tok::Punct(_) => i += 1,
                Tok::Ident => i = self.ident(i),
            }
        }
        self.refs
    }

    /// Handles the path starting at identifier token `i`; returns the next token index.
    fn ident(&mut self, i: usize) -> usize {
        let word = self.text(i);
        match word {
            "use" => {
                self.use_crate = Some(None);
                return i + 1;
            }
            "let" => {
                let mut j = i + 1;
                if self.is_ident(j) && self.text(j) == "mut" {
                    j += 1;
                }
                if self.is_ident(j) {
                    self.pending_let = Some(self.text(j));
                    if self.is_punct(j + 1, b':') && !self.is_path_sep(j + 1) {
                        let ty = self.annotated_type(j + 2);
                        self.settle_let(ty);
                    }
                    return j + 1;
                }
                return j;
            }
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

        if let Some(use_crate) = self.use_crate {
            self.use_path(&segs, use_crate);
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

    fn use_path(&mut self, segs: &[usize], use_crate: Option<usize>) {
        let mut krate = use_crate;
        for (n, &seg) in segs.iter().enumerate() {
            let name = self.text(seg);
            if n == 0 && krate.is_none() {
                if let Some((cidx, c)) = self.index.crate_by_name(name) {
                    krate = Some(cidx);
                    self.use_crate = Some(Some(cidx));
                    self.push(seg, CodeRefTarget::Crate(c));
                } else if name != "crate" && name != "self" && name != "super" {
                    // `use std::…` / foreign crates: nothing in this tree is indexed.
                    self.use_crate = Some(None);
                    return;
                }
                continue;
            }
            if let Some(cidx) = krate.or_else(|| {
                (self.text(segs[0]) == "crate")
                    .then(|| {
                        self.scope
                            .preferred_crate
                            .as_deref()
                            .and_then(|p| self.index.crate_by_name(p))
                    })
                    .flatten()
                    .map(|(c, _)| c)
            }) {
                let link = self.index.resolve_in_crate(cidx, name, Want::Any, None);
                self.link(seg, link);
            }
        }
    }

    fn member_access(&mut self, i: usize, is_call: bool) {
        let name = self.text(i);
        let receiver = (i >= 2 && self.is_ident(i - 2)).then(|| self.text(i - 2));
        let owner = receiver.and_then(|r| self.binding(r));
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
            // Parameter or field annotation (`client: &DirectCameraClient`).
            if let Some(ty) = self.annotated_type(next + 1) {
                self.bind(name, ty);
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
        let preferred = || {
            self.scope
                .preferred_crate
                .as_deref()
                .and_then(|p| self.index.crate_by_name(p))
                .map(|(c, _)| c)
        };
        // `crate_name::…` / `crate::…`
        let (crate_idx, rest) = if let Some((cidx, c)) = self.index.crate_by_name(first) {
            self.push(segs[0], CodeRefTarget::Crate(c));
            (Some(cidx), &segs[1..])
        } else if first == "crate" {
            (preferred(), &segs[1..])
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
            crate_idx.or_else(preferred).and_then(|c| {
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
            bindings: Vec::new(),
            pending_let: None,
            use_crate: None,
            struct_lits: Vec::new(),
            depth: 0,
        }
        .run();
        refs.sort_by_key(|r| r.range.start);
        refs.dedup_by(|b, a| b.range.start < a.range.end);
        refs
    }
}

/// Source text of highlighted `lines` (token texts joined with `\n`), the coordinate space of
/// [`overlay_code_refs`] ranges.
#[must_use]
pub fn highlighted_source(lines: &[HighlightLine]) -> String {
    let mut out = String::new();
    for (n, line) in lines.iter().enumerate() {
        if n > 0 {
            out.push('\n');
        }
        for span in &line.tokens {
            out.push_str(&span.text);
        }
    }
    out
}

/// One token piece of a highlighted line, linked to `ranges[link]` when covered by a range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedSpan {
    /// Syntax token piece.
    pub span: HighlightSpan,
    /// Index into the `ranges` passed to [`overlay_code_refs`].
    pub link: Option<usize>,
}

/// Cuts each line's tokens at the (sorted, non-overlapping) byte `ranges` of
/// [`highlighted_source`], so every range becomes its own pieces keeping its syntax kind.
#[must_use]
pub fn overlay_code_refs(lines: &[HighlightLine], ranges: &[Range<usize>]) -> Vec<Vec<LinkedSpan>> {
    let mut offset = 0usize;
    let mut r = 0usize;
    lines
        .iter()
        .map(|line| {
            let mut out = Vec::with_capacity(line.tokens.len());
            for token in &line.tokens {
                let (start, end) = (offset, offset + token.text.len());
                let mut pos = start;
                while pos < end {
                    while r < ranges.len() && ranges[r].end <= pos {
                        r += 1;
                    }
                    let (piece_end, link) = match ranges.get(r) {
                        Some(range) if range.start <= pos => (range.end.min(end), Some(r)),
                        Some(range) => (range.start.min(end), None),
                        None => (end, None),
                    };
                    let text = token
                        .text
                        .get(pos - start..piece_end - start)
                        .unwrap_or_default();
                    out.push(LinkedSpan {
                        span: HighlightSpan {
                            kind: token.kind,
                            text: text.to_owned(),
                        },
                        link,
                    });
                    pos = piece_end;
                }
                offset = end;
            }
            offset += 1; // '\n'
            out
        })
        .collect()
}

/// `doc.rust-lang.org/std` URL of a common Rust primitive or standard-library type.
#[must_use]
pub fn rust_std_doc_url(ident: &str) -> Option<&'static str> {
    Some(match ident {
        "bool" => "https://doc.rust-lang.org/std/primitive.bool.html",
        "char" => "https://doc.rust-lang.org/std/primitive.char.html",
        "str" => "https://doc.rust-lang.org/std/primitive.str.html",
        "u8" => "https://doc.rust-lang.org/std/primitive.u8.html",
        "u16" => "https://doc.rust-lang.org/std/primitive.u16.html",
        "u32" => "https://doc.rust-lang.org/std/primitive.u32.html",
        "u64" => "https://doc.rust-lang.org/std/primitive.u64.html",
        "u128" => "https://doc.rust-lang.org/std/primitive.u128.html",
        "usize" => "https://doc.rust-lang.org/std/primitive.usize.html",
        "i8" => "https://doc.rust-lang.org/std/primitive.i8.html",
        "i16" => "https://doc.rust-lang.org/std/primitive.i16.html",
        "i32" => "https://doc.rust-lang.org/std/primitive.i32.html",
        "i64" => "https://doc.rust-lang.org/std/primitive.i64.html",
        "i128" => "https://doc.rust-lang.org/std/primitive.i128.html",
        "isize" => "https://doc.rust-lang.org/std/primitive.isize.html",
        "f32" => "https://doc.rust-lang.org/std/primitive.f32.html",
        "f64" => "https://doc.rust-lang.org/std/primitive.f64.html",
        "Option" => "https://doc.rust-lang.org/std/option/enum.Option.html",
        "Result" => "https://doc.rust-lang.org/std/result/enum.Result.html",
        "Vec" => "https://doc.rust-lang.org/std/vec/struct.Vec.html",
        "String" => "https://doc.rust-lang.org/std/string/struct.String.html",
        "Arc" => "https://doc.rust-lang.org/std/sync/struct.Arc.html",
        "Rc" => "https://doc.rust-lang.org/std/rc/struct.Rc.html",
        "Box" => "https://doc.rust-lang.org/std/boxed/struct.Box.html",
        "Cow" => "https://doc.rust-lang.org/std/borrow/enum.Cow.html",
        "Path" => "https://doc.rust-lang.org/std/path/struct.Path.html",
        "PathBuf" => "https://doc.rust-lang.org/std/path/struct.PathBuf.html",
        "Duration" => "https://doc.rust-lang.org/std/time/struct.Duration.html",
        "BTreeMap" => "https://doc.rust-lang.org/std/collections/struct.BTreeMap.html",
        "BTreeSet" => "https://doc.rust-lang.org/std/collections/struct.BTreeSet.html",
        "HashMap" => "https://doc.rust-lang.org/std/collections/struct.HashMap.html",
        "HashSet" => "https://doc.rust-lang.org/std/collections/struct.HashSet.html",
        "Pin" => "https://doc.rust-lang.org/std/pin/struct.Pin.html",
        "Future" => "https://doc.rust-lang.org/std/future/trait.Future.html",
        "Send" => "https://doc.rust-lang.org/std/marker/trait.Send.html",
        "Sync" => "https://doc.rust-lang.org/std/marker/trait.Sync.html",
        "Clone" => "https://doc.rust-lang.org/std/clone/trait.Clone.html",
        "Copy" => "https://doc.rust-lang.org/std/marker/trait.Copy.html",
        "Debug" => "https://doc.rust-lang.org/std/fmt/trait.Debug.html",
        "Display" => "https://doc.rust-lang.org/std/fmt/trait.Display.html",
        "Default" => "https://doc.rust-lang.org/std/default/trait.Default.html",
        "Error" => "https://doc.rust-lang.org/std/error/trait.Error.html",
        "FnOnce" => "https://doc.rust-lang.org/std/ops/trait.FnOnce.html",
        "FnMut" => "https://doc.rust-lang.org/std/ops/trait.FnMut.html",
        "Fn" => "https://doc.rust-lang.org/std/ops/trait.Fn.html",
        _ => return None,
    })
}
