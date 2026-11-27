//! Structural `rsx! { ... }` scanner indexing every patchable value span (static text children and
//! native-element style attribute values) with its template coordinates.
//!
//! Templates mirror `dioxus-rsx` 0.7 (`CallBody::cascade_hotreload_info`): every `rsx!` call has
//! index 0 for its body and hands out the next DFS pre-order index to each component's children,
//! `for` body and `if` branch; nested `rsx!` invocations are separate calls. Each template is keyed
//! by the call's `line!()` / `column!()` plus that index. Dynamic children (components, control
//! flow, expressions) occupy one slot of their parent's child list; node paths are child indices
//! from the template roots.

use std::ops::Range;

use super::attrs::{AttrSpec, is_native_tag, is_test_id_attr, lookup_patchable_attr};
use super::heads::{find_body_brace, skip_token_or_group};
use super::lexer::{Lex, Tok};
use super::patch::TemplateCoord;
use super::strings::{
    has_interpolation_braces, string_lit_inner, unescape_format_braces, unescape_string_literal,
};

/// What a patchable span holds.
#[derive(Debug, Clone, Copy)]
pub(super) enum SpanKind {
    /// Native-element style attribute value (`padding: 8.0`).
    Attr(&'static AttrSpec),
    /// Static text child literal (exactly one string token).
    Text,
}

/// A patchable baseline token span `start..end`.
#[derive(Debug, Clone, Copy)]
pub(super) struct PatchSpan {
    pub(super) start: u32,
    pub(super) end: u32,
    /// Index into [`RsxIndex::nodes`]: the owning element (attrs) or the text node itself.
    pub(super) node: u32,
    pub(super) kind: SpanKind,
}

#[derive(Debug, Clone)]
pub(super) struct RsxNode {
    template: u32,
    /// Token index of the element's opening `{`, or of the text literal.
    pub(super) anchor_tok: u32,
    path: Range<u32>,
    /// [`RsxIndex::owners`] entry: the element itself (attrs) or the nearest native ancestor
    /// with a static `test_id` (text).
    pub(super) owner: Option<u32>,
}

/// A native element with a static `test_id`, spanning tokens `open..=close`.
#[derive(Debug, Clone, Copy)]
pub(super) struct OwnerElement {
    open: u32,
    close: u32,
    test_id_tok: u32,
}

#[derive(Debug, Clone, Copy)]
struct TemplateInfo {
    call: u32,
    index: u32,
}

/// Every patchable span of one source file plus the coordinates of the nodes owning them.
/// Coordinates are those of the source the index was built from (the built binary's source);
/// [`RsxIndex::shift`] keeps token indices valid across accepted saves.
#[derive(Debug, Default)]
pub(super) struct RsxIndex {
    /// Patchable spans, sorted by `start` and never overlapping.
    pub(super) spans: Vec<PatchSpan>,
    pub(super) nodes: Vec<RsxNode>,
    owners: Vec<OwnerElement>,
    templates: Vec<TemplateInfo>,
    /// `(line, column)` of each `rsx!` call.
    calls: Vec<(u32, u32)>,
    paths: Vec<u32>,
}

impl RsxIndex {
    pub(super) fn build(lex: Lex<'_>) -> Self {
        // One patchable span per ~24 tokens and ~3 path entries per node in dense RSX.
        let estimate = lex.len() / 24;
        let mut scanner = Scanner {
            lex,
            index: Self {
                spans: Vec::with_capacity(estimate),
                nodes: Vec::with_capacity(estimate),
                owners: Vec::with_capacity(estimate / 4),
                templates: Vec::with_capacity(estimate / 8),
                calls: Vec::with_capacity(estimate / 16),
                paths: Vec::with_capacity(estimate * 3),
            },
            path: Vec::with_capacity(16),
            path_base: 0,
            template: 0,
            call: 0,
            next_template_index: 0,
            cursor: (0, 1, 1),
        };
        scanner.scan_rust_range(0, lex.len());
        let index = scanner.index;
        debug_assert!(
            index.spans.windows(2).all(|w| w[0].end <= w[1].start),
            "patch spans must be sorted and disjoint"
        );
        index
    }

    pub(super) fn node_path(&self, node: &RsxNode) -> Vec<usize> {
        let range = node.path.start as usize..node.path.end as usize;
        self.paths[range].iter().map(|&i| i as usize).collect()
    }

    pub(super) fn coord(&self, node: &RsxNode) -> TemplateCoord {
        let template = self.templates[node.template as usize];
        let (line, column) = self.calls[template.call as usize];
        TemplateCoord {
            line,
            column,
            index: template.index,
        }
    }

    /// The owner's static `test_id` value.
    pub(super) fn test_id(&self, lex: Lex<'_>, owner: u32) -> Option<String> {
        static_test_id(lex, self.owners[owner as usize].test_id_tok as usize)
    }

    /// Whether no other element carries the same static `test_id` as `owner`.
    pub(super) fn test_id_unique(&self, lex: Lex<'_>, owner: u32) -> bool {
        let Some(value) = self.test_id(lex, owner) else {
            return false;
        };
        self.owners.iter().enumerate().all(|(i, o)| {
            i == owner as usize || !literal_equals(lex, o.test_id_tok as usize, &value)
        })
    }

    /// Whether `text` occurs exactly once among the static text children inside `owner`.
    pub(super) fn text_unique_in_owner(&self, lex: Lex<'_>, owner: u32, text: &str) -> bool {
        let OwnerElement { open, close, .. } = self.owners[owner as usize];
        let first = self.spans.partition_point(|s| s.start <= open);
        let matches = self.spans[first..]
            .iter()
            .take_while(|s| s.start < close)
            .filter(|s| matches!(s.kind, SpanKind::Text))
            .filter(|s| literal_equals(lex, s.start as usize, text))
            .count();
        matches == 1
    }

    /// Remaps token indices after an accepted save whose spans changed length: `shifts` holds
    /// `(old span end, length delta)` in source order. Only tokens at or after a changed span's
    /// end move; every indexed token lies outside value spans.
    pub(super) fn shift(&mut self, shifts: &[(u32, i32)]) {
        if shifts.is_empty() {
            return;
        }
        let map = |tok: u32| -> u32 {
            let delta: i64 = shifts
                .iter()
                .take_while(|(end, _)| *end <= tok)
                .map(|&(_, d)| i64::from(d))
                .sum();
            (i64::from(tok) + delta) as u32
        };
        for span in &mut self.spans {
            (span.start, span.end) = (map(span.start), map(span.end));
        }
        for node in &mut self.nodes {
            node.anchor_tok = map(node.anchor_tok);
        }
        for owner in &mut self.owners {
            (owner.open, owner.close) = (map(owner.open), map(owner.close));
            owner.test_id_tok = map(owner.test_id_tok);
        }
    }
}

/// Whether the string literal at `tok` renders exactly `value`, borrowing (no allocation) unless
/// the literal needs unescaping.
fn literal_equals(lex: Lex<'_>, tok: usize, value: &str) -> bool {
    let Some((raw, is_raw)) = lex.string_lit(tok) else {
        return false;
    };
    match string_lit_inner(raw, is_raw) {
        Some(inner) if has_interpolation_braces(inner) => false,
        Some(inner) if !inner.contains(['{', '}']) => inner == value,
        _ => static_text(lex, tok).as_deref() == Some(value),
    }
}

/// Value of a static, non-empty, interpolation-free string literal token.
fn static_test_id(lex: Lex<'_>, tok: usize) -> Option<String> {
    static_text(lex, tok).filter(|v| !v.is_empty())
}

/// Rendered value of an interpolation-free string literal token.
pub(super) fn static_text(lex: Lex<'_>, tok: usize) -> Option<String> {
    let (raw, is_raw) = lex.string_lit(tok)?;
    let value = unescape_string_literal(raw, is_raw).ok()?;
    (!has_interpolation_braces(&value)).then(|| unescape_format_braces(value))
}

fn is_rust_keyword(ident: &str) -> bool {
    matches!(
        ident,
        "if" | "else"
            | "for"
            | "match"
            | "while"
            | "loop"
            | "let"
            | "move"
            | "async"
            | "unsafe"
            | "return"
            | "fn"
            | "struct"
            | "enum"
            | "impl"
            | "mod"
            | "use"
            | "in"
            | "const"
            | "break"
    )
}

struct Scanner<'a> {
    lex: Lex<'a>,
    index: RsxIndex,
    /// Child-index stack; entries from `path_base` on form the current node path.
    path: Vec<u32>,
    path_base: usize,
    template: u32,
    call: u32,
    next_template_index: u32,
    /// `(byte offset, line, column)` cursor: calls are visited in source order.
    cursor: (usize, u32, u32),
}

impl Scanner<'_> {
    fn is_rsx_macro(&self, pos: usize, end: usize) -> bool {
        pos + 2 < end
            && self.lex.is_ident(pos, "rsx")
            && self.lex.is_punct(pos + 1, b'!')
            && self.lex.is_punct(pos + 2, b'{')
    }

    /// 1-based `(line, column)` of `offset`, advancing the forward cursor.
    fn line_col(&mut self, offset: usize) -> (u32, u32) {
        let (mut at, mut line, mut column) = self.cursor;
        if offset < at {
            (at, line, column) = (0, 1, 1);
        }
        for c in self.lex.src[at..offset].chars() {
            if c == '\n' {
                (line, column) = (line + 1, 1);
            } else {
                column += 1;
            }
        }
        self.cursor = (offset, line, column);
        (line, column)
    }

    fn push_node(&mut self, anchor_tok: usize, owner: Option<u32>) -> u32 {
        let start = self.index.paths.len() as u32;
        self.index
            .paths
            .extend_from_slice(&self.path[self.path_base..]);
        self.index.nodes.push(RsxNode {
            template: self.template,
            anchor_tok: anchor_tok as u32,
            path: start..self.index.paths.len() as u32,
            owner,
        });
        (self.index.nodes.len() - 1) as u32
    }

    /// Opens the next template of the current call (DFS pre-order index).
    fn enter_template(&mut self) -> (u32, usize) {
        let saved = (self.template, self.path_base);
        self.index.templates.push(TemplateInfo {
            call: self.call,
            index: self.next_template_index,
        });
        self.next_template_index += 1;
        self.template = (self.index.templates.len() - 1) as u32;
        self.path_base = self.path.len();
        saved
    }

    fn leave_template(&mut self, (template, path_base): (u32, usize)) {
        (self.template, self.path_base) = (template, path_base);
    }

    /// Scans `{ .. }` at `open` as a template body of the current call; returns the next index.
    fn scan_body(&mut self, open: usize, owner: Option<u32>) -> usize {
        let saved = self.enter_template();
        let close = self.lex.close(open);
        self.scan_rsx_children(open + 1, close, owner);
        self.leave_template(saved);
        close + 1
    }

    /// Scans the `rsx!` call at `macro_tok` (its own call site and template numbering).
    fn scan_call(&mut self, macro_tok: usize, owner: Option<u32>) -> usize {
        let at = self.line_col(self.lex.start(macro_tok));
        self.index.calls.push(at);
        let saved = (self.call, self.next_template_index);
        (self.call, self.next_template_index) = ((self.index.calls.len() - 1) as u32, 0);
        let next = self.scan_body(macro_tok + 2, owner);
        (self.call, self.next_template_index) = saved;
        next
    }

    /// Scans normal Rust tokens looking for `rsx! { ... }` macro invocations.
    fn scan_rust_range(&mut self, start: usize, end: usize) {
        let mut pos = start;
        while pos + 2 < end {
            if self.is_rsx_macro(pos, end) && self.lex.close(pos + 2) < end {
                pos = self.scan_call(pos, None);
                continue;
            }
            pos += 1;
        }
    }

    fn scan_rsx_children(&mut self, start: usize, end: usize, owner: Option<u32>) {
        let mut pos = start;
        let mut child_idx = 0u32;
        while pos < end {
            pos = self.scan_one_rsx_child(pos, end, owner, &mut child_idx);
        }
    }

    /// Scans `<head> { .. } (else if <head> { .. })* (else { .. })?` from `pos` (just past `if`).
    fn scan_if_chain(&mut self, mut pos: usize, end: usize, owner: Option<u32>) -> usize {
        loop {
            let Some(body) = find_body_brace(self.lex, pos, end, false) else {
                self.scan_rust_range(pos, end);
                return end;
            };
            self.scan_rust_range(pos, body);
            pos = self.scan_body(body, owner);
            if pos >= end || !self.lex.is_ident(pos, "else") {
                return pos;
            }
            pos += 1;
            if self.lex.is_ident(pos, "if") {
                pos += 1;
            } else if self.lex.is_punct(pos, b'{') {
                return self.scan_body(pos, owner);
            } else {
                return pos;
            }
        }
    }

    /// Scans one RSX child item starting at `pos` and returns the next token index.
    fn scan_one_rsx_child(
        &mut self,
        pos: usize,
        end: usize,
        owner: Option<u32>,
        child_idx: &mut u32,
    ) -> usize {
        let lex = self.lex;
        if lex.is_punct(pos, b',') || lex.is_punct(pos, b';') {
            return pos + 1;
        }
        let is_dynamic = self.is_rsx_macro(pos, end)
            || lex.is_ident(pos, "if")
            || lex.is_ident(pos, "for")
            || lex.is_ident(pos, "match")
            || lex.is_punct(pos, b'{');
        if is_dynamic {
            *child_idx += 1;
        }
        if self.is_rsx_macro(pos, end) {
            return self.scan_call(pos, owner);
        }
        if lex.is_ident(pos, "if") {
            return self.scan_if_chain(pos + 1, end, owner);
        }
        if lex.is_ident(pos, "for") || lex.is_ident(pos, "match") {
            let is_for = lex.is_ident(pos, "for");
            let Some(brace) = find_body_brace(lex, pos + 1, end, is_for) else {
                self.scan_rust_range(pos + 1, end);
                return end;
            };
            if is_for {
                self.scan_rust_range(pos + 1, brace);
                return self.scan_body(brace, owner);
            }
            let close = lex.close(brace);
            self.scan_rust_range(pos + 1, close);
            return close + 1;
        }
        if lex.is_punct(pos, b'{') {
            let close = lex.close(pos);
            self.scan_rust_range(pos + 1, close);
            return close + 1;
        }
        if let Some(tag) = lex.ident(pos)
            && !is_rust_keyword(tag)
            && pos + 1 < end
            && lex.is_punct(pos + 1, b'{')
        {
            // `ui::view { .. }` is a component even though its last segment is a native tag.
            let path_qualified = pos >= 1 && lex.is_punct(pos - 1, b':');
            let is_native = !path_qualified && is_native_tag(tag);
            self.path.push(*child_idx);
            *child_idx += 1;
            let close = self.scan_rsx_element(pos + 1, is_native, owner);
            self.path.pop();
            return close + 1;
        }
        if matches!(lex.kind(pos), Tok::Str | Tok::RawStr) && !lex.is_punct(pos + 1, b':') {
            self.path.push(*child_idx);
            *child_idx += 1;
            let node = self.push_node(pos, owner);
            self.path.pop();
            self.index.spans.push(PatchSpan {
                start: pos as u32,
                end: pos as u32 + 1,
                node,
                kind: SpanKind::Text,
            });
            return pos + 1;
        }
        if lex.is_punct(pos, b'(') || lex.is_punct(pos, b'[') {
            let close = lex.close(pos);
            self.scan_rust_range(pos + 1, close);
            return close + 1;
        }
        // Any other token (shorthand prop, path segment) is skipped safely.
        pos + 1
    }

    /// Scans an element or component body opened at `open`; returns its closing index. A
    /// component's children are their own template body.
    fn scan_rsx_element(&mut self, open: usize, is_native: bool, owner: Option<u32>) -> usize {
        let lex = self.lex;
        let close = lex.close(open);
        // Only native elements write `DebugId`; a component's `test_id` is just a prop.
        let own = is_native
            .then(|| find_element_static_test_id(lex, open + 1, close))
            .flatten()
            .map(|test_id_tok| {
                self.index.owners.push(OwnerElement {
                    open: open as u32,
                    close: close as u32,
                    test_id_tok,
                });
                (self.index.owners.len() - 1) as u32
            });
        let child_owner = own.or(owner);
        let saved = (!is_native).then(|| self.enter_template());
        let mut node = None;
        let mut pos = open + 1;
        let mut child_idx = 0u32;
        while pos < close {
            if let Some(attr) = parse_rsx_attribute(lex, pos, close) {
                match lookup_patchable_attr(attr.name, attr.quoted).filter(|_| is_native) {
                    Some(spec) => {
                        let node = match node {
                            Some(n) => n,
                            None => *node.insert(self.push_node(open, own)),
                        };
                        self.index.spans.push(PatchSpan {
                            start: attr.value.start as u32,
                            end: attr.value.end as u32,
                            node,
                            kind: SpanKind::Attr(spec),
                        });
                    }
                    None => self.scan_rust_range(attr.value.start, attr.value.end),
                }
                pos = attr.next;
                continue;
            }
            // Shorthand component prop (`accent,`).
            if lex.ident(pos).is_some_and(|id| !is_rust_keyword(id)) && lex.is_punct(pos + 1, b',')
            {
                pos += 2;
                continue;
            }
            pos = self.scan_one_rsx_child(pos, close, child_owner, &mut child_idx);
        }
        if let Some(saved) = saved {
            self.leave_template(saved);
        }
        close
    }
}

/// Token of the element's effective static `test_id`: the **last** `test_id` / `testID` /
/// `"data-testid"` attribute wins (as in `DebugId`), and only when it is a static, non-empty,
/// interpolation-free literal. A dynamic or empty last value yields `None`.
fn find_element_static_test_id(lex: Lex<'_>, start: usize, end: usize) -> Option<u32> {
    let mut last = None;
    let mut pos = start;
    while pos < end {
        if let Some(attr) = parse_rsx_attribute(lex, pos, end) {
            if is_test_id_attr(attr.name) {
                last = Some(attr.value);
            }
            pos = attr.next;
            continue;
        }
        pos = skip_token_or_group(lex, pos);
    }
    let value = last?;
    let tok = value.start;
    let (raw, is_raw) = lex.string_lit(tok).filter(|_| value.len() == 1)?;
    let valid = match string_lit_inner(raw, is_raw) {
        // Escape-free literal: validate in place (no allocation on the index hot path).
        Some(inner) => !inner.is_empty() && !has_interpolation_braces(inner),
        None => static_test_id(lex, tok).is_some(),
    };
    valid.then_some(tok as u32)
}

/// An RSX attribute `name: <value>` (or `"quoted-name": <value>`).
struct RsxAttr<'a> {
    /// Attribute name; empty for a quoted name that needs unescaping (never patchable).
    name: &'a str,
    quoted: bool,
    value: Range<usize>,
    /// Token index after the value and its `,` separator.
    next: usize,
}

/// Parses an RSX attribute at `pos` (bounded by the element's closing `end`).
fn parse_rsx_attribute<'a>(lex: Lex<'a>, pos: usize, end: usize) -> Option<RsxAttr<'a>> {
    // `name :` but not a `::` path.
    if pos + 2 >= end || !lex.is_punct(pos + 1, b':') || lex.is_punct(pos + 2, b':') {
        return None;
    }
    let (name, quoted) = match lex.kind(pos) {
        Tok::Ident if !is_rust_keyword(lex.text(pos)) => (lex.text(pos), false),
        Tok::Str | Tok::RawStr => (
            string_lit_inner(lex.text(pos), lex.kind(pos) == Tok::RawStr).unwrap_or(""),
            true,
        ),
        _ => return None,
    };
    let value_end = value_span_end(lex, pos + 2, end);
    let next = value_end + usize::from(value_end < end && lex.is_punct(value_end, b','));
    Some(RsxAttr {
        name,
        quoted,
        value: pos + 2..value_end,
        next,
    })
}

/// End of an attribute value starting at `start`: the first depth-0 `,` or closing delimiter
/// (or `limit`). Shared by the baseline index and the edited source, so both agree on spans.
pub(super) fn value_span_end(lex: Lex<'_>, start: usize, limit: usize) -> usize {
    let mut cur = start;
    while cur < limit {
        if lex.kind(cur) == Tok::Punct {
            match lex.src.as_bytes()[lex.start(cur)] {
                b',' | b'}' | b')' | b']' => return cur,
                b'{' | b'(' | b'[' => {
                    cur = lex.close(cur) + 1;
                    continue;
                }
                _ => {}
            }
        }
        cur += 1;
    }
    limit
}
