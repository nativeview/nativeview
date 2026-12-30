use super::{
    Call, Declaration, Issue, PRIMITIVES, Span, Symbol, is_repeatable_modifier, story::OPTIONS,
};
use crate::server::{Document, Server};
use nativeview_style_syntax::closest_match;
use nativeview_view_syntax::LexTables;
use serde_json::{Value, json};
use std::collections::BTreeSet;

// Shared view setters on the engine's primitives. Components supply their own signatures.
const MODIFIERS: &[(&str, &str)] = &[
    ("class", "Style utilities or a StyleSpec expression."),
    ("style", "A TypedStyle expression."),
    ("with", "A view modifier."),
    ("aria", "Accessibility properties (AriaProps)."),
    ("test_id", "An identifier for tests and inspection."),
    ("on_press", "A callback for press events."),
];

fn primitive<'a>(doc: &'a Document, call: &Call) -> Option<&'a str> {
    let name = doc.text.source.get(call.name.clone())?;
    (call.module.is_none() && PRIMITIVES.contains(&name)).then_some(name)
}

impl Symbol {
    fn markdown(&self) -> String {
        format!("```rust\n{}\n```\n\n{}", self.detail, self.doc)
    }
}

struct Target<'a> {
    source: Span,
    owner: &'a Document,
    symbol: &'a Symbol,
}

impl Server {
    fn resolve<'a>(
        &'a self,
        doc: &'a Document,
        name: &str,
        module: Option<&str>,
        story: bool,
    ) -> Option<(&'a Document, &'a Declaration)> {
        let matches = move |d: &&Declaration| {
            d.name.name == name && d.story == story && module.is_none_or(|m| m == d.module)
        };
        let mut local = doc.index.declarations.iter().filter(matches);
        if let Some(first) = local.next() {
            return local.next().is_none().then_some((doc, first));
        }
        let mut other = self.docs.values().flat_map(|owner| {
            owner
                .index
                .declarations
                .iter()
                .filter(matches)
                .map(move |d| (owner, d))
        });
        let first = other.next()?;
        other.next().is_none().then_some(first)
    }

    fn component<'a>(
        &'a self,
        doc: &'a Document,
        call: &Call,
    ) -> Option<(&'a Document, &'a Declaration)> {
        let name = doc.text.source.get(call.name.clone())?;
        self.resolve(doc, name, call.module.as_deref(), false)
    }

    pub(crate) fn prop_issues(&self, doc: &Document) -> Vec<Issue> {
        let mut issues = Vec::new();
        for call in &doc.index.calls {
            if call.fields.is_empty() {
                continue;
            }
            let Some((_, component)) = self.component(doc, call) else {
                continue;
            };
            let names = component
                .props
                .iter()
                .map(|p| p.name.as_str())
                .collect::<Vec<_>>();
            for field in &call.fields {
                let Some(name) = doc.text.source.get(field.span.clone()) else {
                    continue;
                };
                if names.contains(&name)
                    || matches!(
                        name,
                        "key" | "ref" | "class" | "style" | "with" | "nv_style" | "children"
                    )
                {
                    continue;
                }
                let mut issue = Issue::at(
                    "unknown-prop",
                    field.span.clone(),
                    format!("Unknown property {name} on {}", component.name.name),
                );
                issue.error.replacement = closest_match(name, &names)
                    .filter(|&candidate| {
                        !call.fields.iter().any(|f| {
                            !f.cfg_gated && doc.text.source.get(f.span.clone()) == Some(candidate)
                        })
                    })
                    .map(str::to_owned);
                issues.push(issue);
            }
        }
        issues
    }

    fn target<'a>(&'a self, doc: &'a Document, at: usize) -> Option<Target<'a>> {
        let text = &doc.text.source;
        for decl in &doc.index.declarations {
            if decl.attr.contains(&at) {
                return Some(Target {
                    source: decl.attr.clone(),
                    owner: doc,
                    symbol: &decl.name,
                });
            }
            for symbol in std::iter::once(&decl.name).chain(&decl.props) {
                if symbol.span.contains(&at) {
                    return Some(Target {
                        source: symbol.span.clone(),
                        owner: doc,
                        symbol,
                    });
                }
            }
        }
        if let Some(range) = doc.index.story_uses.iter().find(|r| r.contains(&at)) {
            let name = text.get(range.clone())?.strip_suffix("_story")?;
            let (owner, decl) = self.resolve(doc, name, None, true)?;
            return Some(Target {
                source: range.clone(),
                owner,
                symbol: &decl.name,
            });
        }
        for call in &doc.index.calls {
            if call.name.contains(&at) {
                let (owner, decl) = self.component(doc, call)?;
                return Some(Target {
                    source: call.name.clone(),
                    owner,
                    symbol: &decl.name,
                });
            }
            if let Some(field) = call.fields.iter().find(|f| f.span.contains(&at)) {
                let (owner, decl) = self.component(doc, call)?;
                let name = text.get(field.span.clone())?;
                let symbol = decl.props.iter().find(|prop| prop.name == name)?;
                return Some(Target {
                    source: field.span.clone(),
                    owner,
                    symbol,
                });
            }
        }
        None
    }

    pub(crate) fn definition(&self, doc: &Document, at: usize) -> Option<Value> {
        let target = self.target(doc, at)?;
        Some(json!({"uri":target.owner.uri,"range":target.owner.text.range(&target.symbol.span)}))
    }

    pub(crate) fn hover(&self, doc: &Document, at: usize) -> Option<Value> {
        let hover = |span: &Span, value: String| json!({"contents":{"kind":"markdown","value":value},"range":doc.text.range(span)});
        if let Some(target) = self.target(doc, at) {
            return Some(hover(&target.source, target.symbol.markdown()));
        }
        let text = &doc.text.source;
        for options in &doc.index.stories {
            if let Some(field) = options.fields.iter().find(|f| f.span.contains(&at)) {
                let name = text.get(field.span.clone())?;
                let (_, detail) = OPTIONS.iter().find(|(key, _)| *key == name)?;
                return Some(hover(&field.span, format!("`{name}` — {detail}")));
            }
            if options.name.contains(&at) {
                return Some(hover(
                    &options.name,
                    "`#[story]` registers a zero-argument view function for preview.".to_owned(),
                ));
            }
        }
        for call in &doc.index.calls {
            if let Some(tag) = primitive(doc, call) {
                if call.name.contains(&at) {
                    return Some(hover(&call.name, format!("`{tag}` — NativeView primitive")));
                }
                if let Some(field) = call.fields.iter().find(|f| f.span.contains(&at)) {
                    let name = text.get(field.span.clone())?;
                    let (_, detail) = MODIFIERS.iter().find(|(key, _)| *key == name)?;
                    return Some(hover(&field.span, format!("`{name}` — {detail}")));
                }
            }
        }
        let range = doc.index.macros.iter().find(|r| r.contains(&at))?;
        let description = match text
            .get(range.clone())?
            .split_whitespace()
            .next()?
            .trim_end_matches('!')
        {
            "view" => "`view!` builds a view tree from elements, named properties and children.",
            "tw" => "`tw!` compiles a whitespace-separated list of style utilities and variants.",
            "recipe" => "`recipe!` defines slot styles and variants.",
            _ => return None,
        };
        Some(hover(range, description.to_owned()))
    }

    pub(crate) fn complete(&self, doc: &Document, at: usize) -> Value {
        let text = &doc.text.source;
        if doc.index.excluded.iter().any(|e| e.contains(at)) {
            return json!([]);
        }
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let start = text[..at].trim_end_matches(is_word).len();
        let end = text.len() - text[at..].trim_start_matches(is_word).len();
        let prefix = &text[start..at];
        let mut before_end = start;
        loop {
            before_end = text[..before_end].trim_end().len();
            if let Some(comment) = doc
                .index
                .excluded
                .iter()
                .find(|e| e.is_comment && e.range.start < e.range.end && e.range.end == before_end)
            {
                before_end = comment.range.start;
            } else {
                break;
            }
        }
        let before = &text[..before_end];
        let mut after_start = end;
        loop {
            let trimmed = text[after_start..].trim_start();
            after_start = text.len() - trimmed.len();
            if let Some(comment) = doc.index.excluded.iter().find(|e| {
                e.is_comment && e.range.start < e.range.end && e.range.start == after_start
            }) {
                after_start = comment.range.end;
            } else {
                break;
            }
        }
        let after = &text[after_start..];
        let range = doc.text.range(&(start..end));
        let item = |label: &str, kind: u8, detail: &str, doc: &str, suffix: &str| {
            json!({"label":label,"kind":kind,"detail":detail,
            "documentation":{"kind":"markdown","value":doc},
            "textEdit":{"range":range,"newText":format!("{label}{suffix}")}})
        };
        let within = |call: &&Call| {
            call.args
                .as_ref()
                .is_some_and(|r| r.start <= at && at <= r.end)
        };
        let available = |call: &Call, label: &str, repeatable: bool| {
            label.starts_with(prefix)
                && (repeatable
                    || !call.fields.iter().any(|f| {
                        !f.cfg_gated
                            && f.span.start != start
                            && text.get(f.span.clone()) == Some(label)
                    }))
        };
        let mut items = Vec::new();
        if let Some(call) = doc.index.stories.iter().find(within) {
            if before.ends_with(['(', ',']) {
                for &(label, detail) in OPTIONS {
                    if available(call, label, false) {
                        items.push(item(
                            label,
                            10,
                            detail,
                            detail,
                            if after.starts_with('=') { "" } else { " = " },
                        ));
                    }
                }
            }
        } else if let Some(call) = doc.index.calls.iter().rev().find(within) {
            if at_arg_start(text, before, call.args.as_ref()) {
                let mut offer = |label: &str, detail: &str, description: &str, repeatable: bool| {
                    if available(call, label, repeatable) {
                        items.push(item(
                            label,
                            10,
                            detail,
                            description,
                            if after.starts_with(':') { "" } else { ": " },
                        ));
                    }
                };
                if let Some((_, decl)) = self.component(doc, call) {
                    for prop in &decl.props {
                        offer(&prop.name, &prop.detail, &prop.doc, false);
                    }
                } else if primitive(doc, call).is_some() {
                    for &(label, detail) in MODIFIERS {
                        offer(label, detail, detail, is_repeatable_modifier(label));
                    }
                }
            }
        } else if doc.index.views.iter().any(|r| r.start <= at && at <= r.end) {
            let module = before
                .strip_suffix("::")
                .and_then(|s| s.rsplit(|c| !is_word(c)).next());
            let mut seen = BTreeSet::new();
            for decl in self.docs.values().flat_map(|d| &d.index.declarations) {
                let symbol = &decl.name;
                if !decl.story
                    && symbol.name.starts_with(prefix)
                    && module.is_none_or(|m| m == decl.module)
                    && seen.insert(&symbol.name)
                {
                    items.push(item(&symbol.name, 3, &symbol.detail, &symbol.doc, ""));
                }
            }
            for &tag in PRIMITIVES {
                if module.is_none()
                    && tag.starts_with(prefix)
                    && !seen.iter().any(|n| n.as_str() == tag)
                {
                    items.push(item(tag, 3, "View primitive", "", ""));
                }
            }
        }
        Value::Array(items)
    }
}

fn at_arg_start(text: &str, before: &str, args: Option<&Span>) -> bool {
    if before.ends_with(['(', ',']) {
        return true;
    }
    if !before.ends_with(']') {
        return false;
    }
    let Some(args) = args else {
        return false;
    };
    let Some(slice) = text.get(args.start..before.len()) else {
        return false;
    };
    let Ok(tables) = LexTables::tokenize(slice) else {
        return false;
    };
    let lex = tables.lex(slice);
    let mut end = lex.len();
    while end >= 3 && lex.is_punct(end - 1, b']') {
        let Some(open) = (0..end - 1).find(|&idx| lex.is_punct(idx, b'[') && lex.close(idx) == end - 1)
        else {
            break;
        };
        if open > 0 && lex.is_punct(open - 1, b'#') {
            end = open - 1;
        } else {
            break;
        }
    }
    end == 0 || lex.is_punct(end - 1, b',')
}
