//! A document owns both declarations and references. All source ranges are UTF-8 bytes.
mod declarations;
mod lookup;
mod story;

use crate::{Analysis, Diagnostic, source};
use nativeview_view_syntax::{
    ByteSpan, Lex, LexError, LexTables, ViewArg, parse_call, scan_lex_view_sites,
};
use std::{borrow::Cow, collections::HashSet, ops::Range};

type Span = Range<usize>;

pub(super) const PRIMITIVES: &[&str] = &["Node", "LeafNode", "Text"];

pub(super) fn is_repeatable_modifier(name: &str) -> bool {
    name.starts_with("on_")
        || matches!(
            name,
            "class"
                | "with"
                | "with_fn"
                | "when"
                | "when_table"
                | "data_attr"
                | "data_flag"
                | "node_ref"
                | "child"
                | "child_any"
                | "children"
        )
}

#[derive(PartialEq, Eq)]
pub struct Issue {
    pub code: &'static str,
    pub error: Diagnostic,
}

impl Issue {
    pub fn new(code: &'static str, error: Diagnostic) -> Self {
        Self { code, error }
    }
    fn at(code: &'static str, range: Span, message: String) -> Self {
        Self::new(
            code,
            Diagnostic {
                range,
                message,
                replacement: None,
            },
        )
    }
}

struct Symbol {
    name: String,
    span: Span,
    detail: String,
    doc: String,
}

pub struct Declaration {
    module: String,
    name: Symbol,
    props: Vec<Symbol>,
    story: bool,
    attr: Span,
}

pub(super) struct Field {
    pub(super) span: Span,
    pub(super) cfg_gated: bool,
}

#[derive(Default)]
pub struct Call {
    name: Span,
    module: Option<String>,
    args: Option<Span>,
    fields: Vec<Field>,
}

pub(super) struct Excluded {
    pub(super) range: Span,
    pub(super) inclusive_end: bool,
    pub(super) is_comment: bool,
}

impl Excluded {
    pub(super) fn contains(&self, at: usize) -> bool {
        self.range.start < at
            && (at < self.range.end || (self.inclusive_end && at == self.range.end))
    }
}

#[derive(Default)]
pub struct Index {
    pub issues: Vec<Issue>,
    pub declarations: Vec<Declaration>,
    pub calls: Vec<Call>,
    stories: Vec<Call>,
    views: Vec<Span>,
    macros: Vec<Span>,
    story_uses: Vec<Span>,
    excluded: Vec<Excluded>,
}

fn clamp(range: Span, limit: usize) -> Span {
    range.start.min(limit)..range.end.min(limit)
}

fn span(lex: &Lex<'_>, i: usize, limit: usize) -> Span {
    let token = lex.span(i);
    clamp(token.start..token.end, limit)
}

fn push_comments(trivia: &str, base: usize, limit: usize, out: &mut Vec<Excluded>) {
    let bytes = trivia.as_bytes();
    let mut j = 0;
    while j + 1 < bytes.len() {
        if bytes[j] != b'/' {
            j += 1;
            continue;
        }
        if bytes[j + 1] == b'/' {
            let start = base + j;
            let mut k = j + 2;
            while k < bytes.len() && !matches!(bytes[k], b'\n' | b'\r') {
                k += 1;
            }
            let range = clamp(start..base + k, limit);
            if range.start < range.end {
                out.push(Excluded {
                    range,
                    inclusive_end: true,
                    is_comment: true,
                });
            }
            j = k;
        } else if bytes[j + 1] == b'*' {
            let start = base + j;
            let mut k = j + 2;
            let mut depth = 1usize;
            while k + 1 < bytes.len() && depth > 0 {
                if bytes[k] == b'/' && bytes[k + 1] == b'*' {
                    depth += 1;
                    k += 2;
                } else if bytes[k] == b'*' && bytes[k + 1] == b'/' {
                    depth -= 1;
                    k += 2;
                } else {
                    k += 1;
                }
            }
            if depth > 0 {
                k = bytes.len();
            }
            let range = clamp(start..base + k, limit);
            if range.start < range.end {
                out.push(Excluded {
                    range,
                    inclusive_end: depth > 0 || base + k > limit,
                    is_comment: true,
                });
            }
            j = k;
        } else {
            j += 1;
        }
    }
}

fn cfg_attr_signature(src: &str, attrs: &[ByteSpan]) -> Option<String> {
    let mut sig = String::new();
    for attr in attrs {
        let Some(inner) = src
            .get(attr.start..attr.end)
            .and_then(|s| s.strip_prefix('#'))
            .map(str::trim_start)
            .and_then(|s| s.strip_prefix('['))
            .map(str::trim_start)
            .and_then(|s| s.strip_suffix(']'))
            .map(str::trim_end)
        else {
            continue;
        };
        let mut rest = inner.strip_prefix("::").map_or(inner, str::trim_start);
        let mut head;
        loop {
            let end = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(rest.len());
            head = &rest[..end];
            rest = rest[end..].trim_start();
            let Some(after) = rest.strip_prefix("::") else {
                break;
            };
            rest = after.trim_start();
        }
        if head == "cfg" && rest.starts_with('(') {
            if !sig.is_empty() {
                sig.push('\0');
            }
            let mut in_str = false;
            let mut escaped = false;
            for ch in rest.chars() {
                if in_str {
                    sig.push(ch);
                    if escaped {
                        escaped = false;
                    } else if ch == '\\' {
                        escaped = true;
                    } else if ch == '"' {
                        in_str = false;
                    }
                } else if ch == '"' {
                    in_str = true;
                    sig.push(ch);
                } else if !ch.is_ascii_whitespace() {
                    sig.push(ch);
                }
            }
        }
    }
    (!sig.is_empty()).then_some(sig)
}

/// Complete only the missing suffix for an editor buffer. Keep the command-line scanner strict.
/// The retry budget bounds work for a paste containing thousands of unmatched delimiters.
fn recover(src: &str) -> Option<(Cow<'_, str>, LexTables)> {
    let mut text = if src
        .match_indices('\r')
        .any(|(i, _)| src.as_bytes().get(i + 1) != Some(&b'\n'))
    {
        let mut bytes = src.as_bytes().to_vec();
        for i in 0..bytes.len() {
            if bytes[i] == b'\r' && bytes.get(i + 1) != Some(&b'\n') {
                bytes[i] = b'\n';
            }
        }
        Cow::Owned(String::from_utf8(bytes).ok()?)
    } else {
        Cow::Borrowed(src)
    };
    let mut tables = LexTables::default();
    for _ in 0..16 {
        match tables.tokenize_into(&text) {
            Ok(()) => return Some((text, tables)),
            Err(LexError::UnclosedDelimiter { open, .. }) => {
                let close = match open {
                    '(' => ')',
                    '[' => ']',
                    _ => '}',
                };
                if text.rsplit('\n').next()?.contains("//") {
                    text.to_mut().push('\n');
                }
                text.to_mut().push(close);
            }
            Err(LexError::UnterminatedString { offset }) => {
                let prefix = text.get(offset..)?.split_once('"')?.0;
                let hashes = prefix.bytes().filter(|&b| b == b'#').count();
                if prefix.is_empty()
                    && text.bytes().rev().take_while(|&b| b == b'\\').count() % 2 == 1
                {
                    text.to_mut().push('\\');
                }
                text.to_mut().push('"');
                text.to_mut().extend(std::iter::repeat_n('#', hashes));
            }
            Err(
                LexError::UnterminatedComment { offset } | LexError::UnterminatedChar { offset },
            ) => {
                text.to_mut().truncate(offset);
            }
            Err(LexError::UnmatchedClose { offset, .. }) => {
                text.to_mut().replace_range(offset..offset + 1, " ");
            }
        }
    }
    None
}

impl Index {
    pub fn build(key: &str, src: &str) -> (Analysis, Self) {
        let mut index = Self::default();
        let Some((text, tables)) = recover(src) else {
            return (Analysis::default(), index);
        };
        let lex = tables.lex(&text);
        // Keep recursive view parsing and signature parsing off the stack for deep pastes.
        let mut depth = 0usize;
        let shallow = (0..lex.len()).all(|i| {
            match lex.punct_byte(i) {
                Some(b'(' | b'[' | b'{') => depth += 1,
                Some(b')' | b']' | b'}') => depth = depth.saturating_sub(1),
                _ => {}
            }
            depth <= 32
        });
        let limit = src.len();
        let mut view_end = 0;
        let mut modules = Vec::new();
        let mut next_attr = 0;
        let analysis = source::scan(&lex, limit, |lex, i| {
            if !shallow {
                return;
            }
            // The lexer drops comments. Only trivia between tokens can contain one.
            let previous = i.checked_sub(1).map_or(0, |j| lex.span(j).end);
            push_comments(
                &lex.src[previous..lex.span(i).start],
                previous,
                limit,
                &mut index.excluded,
            );
            if lex.is_string_lit(i) {
                let raw = lex.span(i);
                let range = clamp(raw.start..raw.end, limit);
                if range.start < range.end {
                    index.excluded.push(Excluded {
                        range,
                        inclusive_end: raw.end > limit,
                        is_comment: false,
                    });
                }
            }
            if lex.is_ident(i, "mod") && lex.ident(i + 1).is_some() && lex.is_punct(i + 2, b'{') {
                modules.push((lex.close(i + 2), i + 1));
            }
            while modules.last().is_some_and(|&(end, _)| end <= i) {
                modules.pop();
            }
            if i >= next_attr && lex.is_punct(i, b'#') && lex.is_punct(i + 1, b'[') {
                let module = modules
                    .last()
                    .map(|&(_, name)| lex.text(name))
                    .unwrap_or_else(|| module_name(key));
                next_attr = index.attribute(lex, i, module, limit);
            }
            if matches!(lex.ident(i), Some("view" | "tw" | "recipe"))
                && lex.is_punct(i + 1, b'!')
                && matches!(lex.punct_byte(i + 2), Some(b'(' | b'[' | b'{'))
            {
                index
                    .macros
                    .push(clamp(lex.span(i).start..lex.span(i + 1).end, limit));
                if lex.is_ident(i, "view") {
                    let close = lex.close(i + 2);
                    index
                        .views
                        .push(clamp(lex.span(i + 2).end..lex.span(close).start, limit));
                    view_end = view_end.max(close);
                }
            }
            if lex.ident(i).is_some_and(|name| name.ends_with("_story"))
                && lex.is_punct(i + 1, b'(')
            {
                index.story_uses.push(span(lex, i, limit));
            }
            if i < view_end
                && lex
                    .ident(i)
                    .is_some_and(|s| !nativeview_view_syntax::is_rust_keyword(s))
                && (matches!(lex.punct_byte(i + 1), Some(b'(' | b'{'))
                    || (lex.is_punct(i + 1, b':')
                        && lex.is_punct(i + 2, b':')
                        && lex.is_punct(i + 3, b'<')))
            {
                index.call(lex, i, limit);
            }
        });
        if shallow {
            let tail_start = lex.tokens.last().map_or(0, |t| t.end);
            if tail_start < lex.src.len() {
                push_comments(
                    &lex.src[tail_start..],
                    tail_start,
                    limit,
                    &mut index.excluded,
                );
            }
            let mut sites = Vec::new();
            scan_lex_view_sites(&lex, &mut sites);
            for site in sites {
                if let Err(e) = site.parse(&lex) {
                    let at = src.floor_char_boundary(e.offset);
                    let end = src[at..].chars().next().map_or(at, |ch| at + ch.len_utf8());
                    index
                        .issues
                        .push(Issue::at("view-syntax", at..end, e.message));
                }
            }
        }
        (analysis, index)
    }

    fn call(&mut self, lex: &Lex<'_>, i: usize, limit: usize) {
        let mut call = Call {
            name: span(lex, i, limit),
            module: qualifier(lex, i),
            ..Call::default()
        };
        let is_qualified = i >= 2 && lex.is_punct(i - 1, b':') && lex.is_punct(i - 2, b':');
        let is_primitive_name = !is_qualified && PRIMITIVES.contains(&lex.text(i));
        if let Ok(parsed) = parse_call(lex, i) {
            let is_primitive = is_primitive_name && parsed.generics.is_none();
            call.args = parsed
                .args_span
                .map(|s| clamp(s.start + 1..s.end.saturating_sub(1), limit));
            let mut seen = HashSet::new();
            for arg in parsed.args.into_iter().flatten() {
                if let ViewArg::Named {
                    attrs,
                    name,
                    name_span,
                    ..
                } = arg
                {
                    let range = clamp(name_span.start..name_span.end, limit);
                    let cfg_sig = cfg_attr_signature(lex.src, &attrs);
                    let cfg_gated = cfg_sig.is_some();
                    if !(is_primitive && is_repeatable_modifier(&name))
                        && !seen.insert((name.clone(), cfg_sig))
                    {
                        self.issues.push(Issue::at(
                            "duplicate-prop",
                            range.clone(),
                            format!("Duplicate property {name}"),
                        ));
                    }
                    call.fields.push(Field {
                        span: range,
                        cfg_gated,
                    });
                }
            }
        } else if lex.is_punct(i + 1, b'(') {
            let close = lex.close(i + 1);
            call.args = Some(clamp(lex.span(i + 1).end..lex.span(close).start, limit));
            // Recover named argument locations even before the expression after ':' exists.
            let mut field = i + 2;
            while field < close {
                let mut cfg_gated = false;
                while field + 1 < close
                    && lex.is_punct(field, b'#')
                    && lex.is_punct(field + 1, b'[')
                {
                    let attr_close = lex.close(field + 1);
                    if attr_close >= close {
                        break;
                    }
                    let attr_span =
                        ByteSpan::new(lex.span(field).start, lex.span(attr_close).end);
                    if cfg_attr_signature(lex.src, &[attr_span]).is_some() {
                        cfg_gated = true;
                    }
                    field = attr_close + 1;
                }
                if field < close
                    && lex.ident(field).is_some()
                    && lex.is_punct(field + 1, b':')
                    && !lex.is_punct(field + 2, b':')
                {
                    call.fields.push(Field {
                        span: span(lex, field, limit),
                        cfg_gated,
                    });
                }
                field = argument_end(lex, field, close) + 1;
            }
        }
        self.calls.push(call);
    }
}

fn argument_end(lex: &Lex<'_>, mut i: usize, close: usize) -> usize {
    while i < close && !lex.is_punct(i, b',') {
        i = lex.step_over(i);
    }
    i
}

fn qualifier(lex: &Lex<'_>, i: usize) -> Option<String> {
    (i >= 3 && lex.is_punct(i - 1, b':') && lex.is_punct(i - 2, b':'))
        .then(|| lex.ident(i - 3))
        .flatten()
        .map(str::to_owned)
}

fn module_name(key: &str) -> &str {
    let mut path = key.rsplit('/');
    let stem = path
        .next()
        .and_then(|name| name.strip_suffix(".rs"))
        .unwrap_or("");
    if stem == "mod" {
        path.next().unwrap_or("")
    } else {
        stem
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_in_bounds(src: &str, span: &Span, label: &str) {
        assert!(
            span.start <= span.end
                && span.end <= src.len()
                && src.is_char_boundary(span.start)
                && src.is_char_boundary(span.end),
            "{label} out of bounds: {span:?} for len {} in {src:?}",
            src.len()
        );
    }

    #[test]
    fn recovered_trailing_backslash_strings_clamp_all_stored_spans() {
        for src in [
            r#"tw!("flex\"#,
            r#"tw!("\"#,
            r#"tw!("flex \"#,
            r#"tw!("\u{69}tem-ce\"#,
            r#"#[story(widths = ["\"#,
            r#"#[story(name = ""#,
            r#"view! { Node(class: "flex\"#,
            r#"view! { // No"#,
            r#"view! { Node( // ,cl"#,
        ] {
            let (analysis, index) = Index::build("file:///test.rs", src);
            for r in &analysis.literals {
                assert_in_bounds(src, r, "analysis.literals");
            }
            for c in &analysis.classes {
                assert_in_bounds(src, &c.range, "analysis.classes");
                if let Some(d) = c.diagnostic(src) {
                    assert_in_bounds(src, &d.range, "class.diagnostic");
                }
            }
            for issue in &index.issues {
                assert_in_bounds(src, &issue.error.range, "index.issues");
            }
            for r in &index.views {
                assert_in_bounds(src, r, "index.views");
            }
            for r in &index.macros {
                assert_in_bounds(src, r, "index.macros");
            }
            for r in &index.story_uses {
                assert_in_bounds(src, r, "index.story_uses");
            }
            for r in &index.excluded {
                assert_in_bounds(src, &r.range, "index.excluded");
            }
            for call in index.calls.iter().chain(&index.stories) {
                assert_in_bounds(src, &call.name, "call.name");
                if let Some(args) = &call.args {
                    assert_in_bounds(src, args, "call.args");
                }
                for f in &call.fields {
                    assert_in_bounds(src, &f.span, "call.fields");
                }
            }
            for decl in &index.declarations {
                assert_in_bounds(src, &decl.attr, "decl.attr");
                assert_in_bounds(src, &decl.name.span, "decl.name");
                for p in &decl.props {
                    assert_in_bounds(src, &p.span, "decl.prop");
                }
            }
        }
    }
}
