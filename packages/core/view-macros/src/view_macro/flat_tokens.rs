//! Span-preserving token stream flattener (`FlatTokens`) with O(log N) binary-search slicing
//! and diagnostic offset-to-span lookup.

use nativeview_view_syntax::{ByteSpan, ExprSpan};
use proc_macro2::{Delimiter, Ident, Spacing, Span, TokenStream, TokenTree};

/// Span-preserving mapping between flattened source bytes (fed to `nativeview-view-syntax`) and
/// the original `proc_macro2::TokenTree`s so Rust expressions, patterns, attributes, and nested
/// `view!` invocations preserve their exact source spans and hygiene.
pub(crate) struct FlatTokens {
    pub(crate) src: String,
    pub(crate) view_root: TokenStream,
    /// Everything the macro makes keeps its place in the source.
    pub(crate) records: bool,
    entries: Vec<FlatEntry>,
}

struct FlatEntry {
    start: usize,
    end: usize,
    /// For `TokenTree::Group`, index of the next sibling entry after all inner children.
    skip_to: usize,
    tree: TokenTree,
}

impl FlatTokens {
    pub(crate) fn new(stream: TokenStream, records: bool) -> Self {
        let mut flat = Self {
            src: String::new(),
            view_root: crate::crate_root::view_crate(),
            records,
            entries: Vec::new(),
        };
        flat.push_stream(stream);
        flat
    }

    fn push_stream(&mut self, stream: TokenStream) {
        let mut prev_joint = true;
        for tt in stream {
            if !prev_joint && !self.src.is_empty() && !self.src.ends_with(['(', '[', '{', ' ']) {
                self.src.push(' ');
            }
            match tt {
                TokenTree::Group(g) => {
                    let delim = g.delimiter();
                    let (open, close) = match delim {
                        Delimiter::Parenthesis => (Some('('), Some(')')),
                        Delimiter::Bracket => (Some('['), Some(']')),
                        Delimiter::Brace => (Some('{'), Some('}')),
                        Delimiter::None => (None, None),
                    };
                    let start = self.src.len();
                    let entry_idx = self.entries.len();
                    self.entries.push(FlatEntry {
                        start,
                        end: start,
                        skip_to: entry_idx + 1,
                        tree: TokenTree::Group(g.clone()),
                    });
                    if let Some(ch) = open {
                        self.src.push(ch);
                    }
                    self.push_stream(g.stream());
                    if let Some(ch) = close {
                        self.src.push(ch);
                    }
                    let end = self.src.len();
                    let skip_to = self.entries.len();
                    self.entries[entry_idx].end = end;
                    self.entries[entry_idx].skip_to = skip_to;
                    prev_joint = false;
                }
                TokenTree::Punct(p) => {
                    let start = self.src.len();
                    let ch = p.as_char();
                    let joint = p.spacing() == Spacing::Joint;
                    self.src.push(ch);
                    let end = self.src.len();
                    let next = self.entries.len() + 1;
                    self.entries.push(FlatEntry {
                        start,
                        end,
                        skip_to: next,
                        tree: TokenTree::Punct(p),
                    });
                    prev_joint = joint;
                }
                TokenTree::Ident(id) => {
                    let start = self.src.len();
                    self.src.push_str(&id.to_string());
                    let end = self.src.len();
                    let next = self.entries.len() + 1;
                    self.entries.push(FlatEntry {
                        start,
                        end,
                        skip_to: next,
                        tree: TokenTree::Ident(id),
                    });
                    prev_joint = false;
                }
                TokenTree::Literal(lit) => {
                    let start = self.src.len();
                    self.src.push_str(&lit.to_string());
                    let end = self.src.len();
                    let next = self.entries.len() + 1;
                    self.entries.push(FlatEntry {
                        start,
                        end,
                        skip_to: next,
                        tree: TokenTree::Literal(lit),
                    });
                    prev_joint = false;
                }
            }
        }
    }

    /// Reconstructs the exact original `TokenStream` (preserving spans and hygiene) covering
    /// `span` using O(log N + K) binary search over sorted `start` offsets.
    pub(crate) fn slice_tokens(&self, span: ByteSpan) -> TokenStream {
        let mut out = Vec::new();
        let mut i = self.entries.partition_point(|e| e.start < span.start);
        while i < self.entries.len() {
            let e = &self.entries[i];
            if e.start >= span.end {
                break;
            }
            if e.end <= span.end {
                out.push(e.tree.clone());
                i = e.skip_to;
            } else {
                // Partially overlapping group starting at/after `span.start`: descend into children.
                i += 1;
            }
        }
        out.into_iter().collect()
    }

    /// Returns the original `Span` of the first token inside `span` (O(log N)), or `Span::call_site()`.
    pub(crate) fn first_span(&self, span: ByteSpan) -> Span {
        let mut i = self.entries.partition_point(|e| e.start < span.start);
        while i < self.entries.len() {
            let e = &self.entries[i];
            if e.start >= span.end {
                break;
            }
            if e.end <= span.end {
                return e.tree.span();
            }
            i += 1;
        }
        Span::call_site()
    }

    /// Maps a byte offset from `parse_view_body` errors to the nearest/enclosing original token span.
    pub(crate) fn span_at_offset(&self, offset: usize) -> Span {
        if self.entries.is_empty() {
            return Span::call_site();
        }
        let idx = self.entries.partition_point(|e| e.start <= offset);
        for e in self.entries[..idx].iter().rev() {
            if offset < e.end {
                return e.tree.span();
            }
        }
        if let Some(e) = self.entries.get(idx) {
            return e.tree.span();
        }
        self.entries
            .last()
            .map_or_else(Span::call_site, |e| e.tree.span())
    }

    pub(crate) fn expr_tokens(&self, expr: &ExprSpan) -> TokenStream {
        let ts = self.slice_tokens(expr.span);
        if !ts.is_empty() {
            return ts;
        }
        expr.raw
            .parse::<TokenStream>()
            .unwrap_or_else(|_| TokenStream::new())
    }

    pub(crate) fn attr_tokens(&self, attrs: &[ByteSpan]) -> Vec<TokenStream> {
        attrs.iter().map(|s| self.slice_tokens(*s)).collect()
    }
}

pub(crate) fn make_ident(name: &str, span: Span) -> Ident {
    if let Some(raw) = name.strip_prefix("r#") {
        Ident::new_raw(raw, span)
    } else {
        Ident::new(name, span)
    }
}
