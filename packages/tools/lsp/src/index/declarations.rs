use super::{Call, Declaration, Index, Issue, Symbol, span};
use nativeview_view_syntax::{Lex, unescape_rust_string};

fn docs(lex: &Lex<'_>, i: usize) -> String {
    let start = i.checked_sub(1).map_or(0, |j| lex.span(j).end);
    let gap = &lex.src[start..lex.span(i).start];
    let mut lines = Vec::new();
    for line in gap.lines() {
        let line = line.trim_start();
        if let Some(doc) = line.strip_prefix("///").filter(|s| !s.starts_with('/')) {
            lines.push(doc.strip_prefix(' ').unwrap_or(doc));
        }
    }
    lines.join("\n")
}

fn attr_name(lex: &Lex<'_>, mut i: usize) -> usize {
    while lex.ident(i).is_some() && lex.is_punct(i + 1, b':') && lex.is_punct(i + 2, b':') {
        i += 3;
    }
    i
}

impl Index {
    pub(super) fn attribute(
        &mut self,
        lex: &Lex<'_>,
        start: usize,
        module: &str,
        limit: usize,
    ) -> usize {
        let mut i = start;
        let mut attr = None;
        let mut doc = Vec::new();
        while lex.is_punct(i, b'#') && lex.is_punct(i + 1, b'[') {
            let close = lex.close(i + 1);
            let name = attr_name(lex, i + 2);
            doc.push(docs(lex, i));
            if lex.is_ident(name, "doc")
                && lex.is_punct(name + 1, b'=')
                && lex.is_string_lit(name + 2)
            {
                let raw = lex.text(name + 2);
                if let Ok(value) = unescape_rust_string(raw, raw.starts_with('r')) {
                    doc.push(value);
                }
            } else if nativeview_edit::is_component_attr(lex, i + 2, close) {
                attr = Some((name, false));
            } else if lex.is_ident(name, "story") {
                attr = Some((name, true));
                let mut options = Call {
                    name: span(lex, name, limit),
                    ..Call::default()
                };
                if lex.is_punct(name + 1, b'(') {
                    self.story_options(lex, name + 1, &mut options, limit);
                }
                self.stories.push(options);
            }
            i = close + 1;
        }
        let Some((attribute, story)) = attr else {
            return i;
        };
        if i < lex.len() {
            doc.push(docs(lex, i));
        }
        let after = i;
        if lex.is_ident(i, "pub") {
            i += 1;
            if lex.is_punct(i, b'(') {
                i = lex.step_over(i);
            }
        }
        while matches!(lex.ident(i), Some("const" | "async" | "unsafe" | "extern")) {
            if story {
                self.issues.push(Issue::at(
                    "invalid-story",
                    span(lex, i, limit),
                    format!("A story cannot be {}", lex.text(i)),
                ));
            }
            i += 1;
            if lex.is_string_lit(i) {
                i += 1;
            }
        }
        if !lex.is_ident(i, "fn") || lex.ident(i + 1).is_none() {
            return after;
        }
        let name = i + 1;
        let mut open = name + 1;
        let mut depth = 0usize;
        while open < lex.len() {
            match lex.punct_byte(open) {
                Some(b'<') => depth += 1,
                Some(b'>') if !lex.is_punct(open - 1, b'-') => depth = depth.saturating_sub(1),
                Some(b'(') if depth == 0 => break,
                Some(b'{' | b';') if depth == 0 => return after,
                _ => {}
            }
            open = lex.step_over(open);
        }
        if open >= lex.len() {
            return after;
        }
        let close = lex.close(open);
        let fn_start = lex.span(i).start;
        let signature = &lex.src[fn_start..lex.span(close).end];
        let mut props = Vec::new();
        if story {
            if open != name + 1 {
                self.issues.push(Issue::at(
                    "invalid-story",
                    span(lex, name + 1, limit),
                    "Stories cannot be generic".to_owned(),
                ));
            }
            if open + 1 < close {
                self.issues.push(Issue::at(
                    "invalid-story",
                    span(lex, open + 1, limit),
                    "Stories take no arguments".to_owned(),
                ));
            }
            if !lex.is_punct(close + 1, b'-') || !lex.is_punct(close + 2, b'>') {
                self.issues.push(Issue::at(
                    "invalid-story",
                    span(lex, name, limit),
                    "Stories must return a view".to_owned(),
                ));
            }
        } else if let Some(params) =
            nativeview_edit::params(signature, lex.span(name).start - fn_start)
        {
            // The editor already knows Rust generics, #[prop] options, defaults and parameter docs.
            // Retain identifier locations alongside those facts for go-to-definition.
            let mut cursor = open + 1;
            for param in params {
                while cursor < close
                    && !(lex.is_ident(cursor, &param.name)
                        && lex.is_punct(cursor + 1, b':')
                        && !lex.is_punct(cursor + 2, b':'))
                {
                    cursor = lex.step_over(cursor);
                }
                if cursor >= close {
                    break;
                }
                let mut detail = format!("{}: {}", param.name, param.ty);
                if let Some(value) = param.default {
                    detail.push_str(&format!(" = {value}"));
                } else if param.optional {
                    detail.push_str(" (optional)");
                }
                props.push(Symbol {
                    name: param.name,
                    span: span(lex, cursor, limit),
                    detail,
                    doc: param.doc,
                });
                cursor += 2;
            }
        }
        let mut end = close + 1;
        while end < lex.len()
            && !matches!(lex.punct_byte(end), Some(b'{' | b';' | b'}'))
            && !lex.is_ident(end, "fn")
        {
            if story && lex.is_ident(end, "where") {
                self.issues.push(Issue::at(
                    "invalid-story",
                    span(lex, end, limit),
                    "Stories cannot have a where clause".to_owned(),
                ));
            }
            end = lex.step_over(end);
        }
        let detail = lex.range_span(i, end).slice(lex.src).to_owned();
        let symbol = Symbol {
            name: lex.text(name).to_owned(),
            span: span(lex, name, limit),
            detail,
            doc: doc
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("\n"),
        };
        self.declarations.push(Declaration {
            module: module.to_owned(),
            name: symbol,
            props,
            story,
            attr: span(lex, attribute, limit),
        });
        after
    }
}
