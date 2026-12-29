//! A document owns both declarations and references. All source ranges are UTF-8 bytes.
mod declarations;
mod lookup;
mod story;

use crate::{Analysis, Diagnostic, source};
use nativeview_view_syntax::{Lex, LexError, LexTables, ViewArg, parse_call, scan_lex_view_sites};
use std::{borrow::Cow, collections::HashSet, ops::Range};

type Span = Range<usize>;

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

#[derive(Default)]
pub struct Call {
    name: Span,
    module: Option<String>,
    args: Option<Span>,
    fields: Vec<Span>,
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
    excluded: Vec<Span>,
}

fn span(lex: &Lex<'_>, i: usize) -> Span {
    let token = lex.span(i);
    token.start..token.end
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
        let mut view_end = 0;
        let mut modules = Vec::new();
        let mut next_attr = 0;
        let analysis = source::scan(&lex, |lex, i| {
            if !shallow {
                return;
            }
            if lex.is_string_lit(i) {
                index.excluded.push(span(lex, i));
            }
            // The lexer drops comments. Only trivia between tokens can contain one.
            let previous = i.checked_sub(1).map_or(0, |j| lex.span(j).end);
            let trivia = &lex.src[previous..lex.span(i).start];
            if let Some(first) = trivia.find('/') {
                index
                    .excluded
                    .push(previous + first..previous + trivia.trim_end().len());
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
                next_attr = index.attribute(lex, i, module);
            }
            if matches!(lex.ident(i), Some("view" | "tw" | "recipe"))
                && lex.is_punct(i + 1, b'!')
                && matches!(lex.punct_byte(i + 2), Some(b'(' | b'[' | b'{'))
            {
                index.macros.push(lex.span(i).start..lex.span(i + 1).end);
                if lex.is_ident(i, "view") {
                    let close = lex.close(i + 2);
                    index.views.push(lex.span(i + 2).end..lex.span(close).start);
                    view_end = view_end.max(close);
                }
            }
            if lex.ident(i).is_some_and(|name| name.ends_with("_story"))
                && lex.is_punct(i + 1, b'(')
            {
                index.story_uses.push(span(lex, i));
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
                index.call(lex, i);
            }
        });
        if shallow {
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

    fn call(&mut self, lex: &Lex<'_>, i: usize) {
        let mut call = Call {
            name: span(lex, i),
            module: qualifier(lex, i),
            ..Call::default()
        };
        if let Ok(parsed) = parse_call(lex, i) {
            call.args = parsed.args_span.map(|s| s.start + 1..s.end - 1);
            let mut seen = HashSet::new();
            for arg in parsed.args.into_iter().flatten() {
                if let ViewArg::Named {
                    name, name_span, ..
                } = arg
                {
                    let range = name_span.start..name_span.end;
                    if !seen.insert(name.clone()) {
                        self.issues.push(Issue::at(
                            "duplicate-prop",
                            range.clone(),
                            format!("Duplicate property {name}"),
                        ));
                    }
                    call.fields.push(range);
                }
            }
        } else if lex.is_punct(i + 1, b'(') {
            let close = lex.close(i + 1);
            call.args = Some(lex.span(i + 1).end..lex.span(close).start);
            // Recover named argument locations even before the expression after ':' exists.
            let mut field = i + 2;
            while field < close {
                if lex.ident(field).is_some()
                    && lex.is_punct(field + 1, b':')
                    && !lex.is_punct(field + 2, b':')
                {
                    call.fields.push(span(lex, field));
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
