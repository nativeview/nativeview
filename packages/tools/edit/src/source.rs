//! A source file as the edits see it: its tokens, the elements in its `view!`, and what changes when
//! an input is given or taken away.

use std::ops::Range;

use nativeview_view_syntax::{
    ByteSpan, CallNode, ElementNode, Lex, ViewArg, ViewBlock, ViewNode, is_rust_keyword, parse_arg,
    parse_call, scan_lex_view_sites,
};

use crate::change::{Change, join_touching};
use crate::edit::{EditError, Input};
use crate::literal;

/// A source file, and what of it is `view!` syntax.
pub(crate) struct Source<'a> {
    pub(crate) lex: Lex<'a>,
    pub(crate) elements: Vec<ElementNode>,
    /// Strings in which `{` starts an expression.
    interpolated: Vec<ByteSpan>,
    /// Those of them that stand among the children of an element.
    texts: Vec<ByteSpan>,
    /// Every `view!`, the outer ones first, and whether it could be read.
    views: Vec<(ByteSpan, bool)>,
}

/// A call `.name(..)` behind a constructor.
pub(crate) struct Method {
    dot: usize,
    pub(crate) call: CallNode,
}

impl<'a> Source<'a> {
    pub(crate) fn new(lex: Lex<'a>) -> Self {
        let mut source = Self {
            lex,
            elements: Vec::new(),
            interpolated: Vec::new(),
            texts: Vec::new(),
            views: Vec::new(),
        };
        let mut sites = Vec::new();
        scan_lex_view_sites(&source.lex, &mut sites);
        for site in sites {
            // A `view!` with an error does not keep the others from being edited.
            let block = site.parse(&source.lex);
            source.views.push((site.body_span, block.is_ok()));
            if let Ok(block) = block {
                source.collect(block);
            }
        }
        source
    }

    fn collect(&mut self, block: ViewBlock) {
        for node in block.children {
            match node {
                ViewNode::Element(mut element) => {
                    if element.is_primitive() && element.tag_name() == "Text" {
                        let texts = element
                            .args
                            .iter()
                            .flatten()
                            .filter(|arg| matches!(arg, ViewArg::Positional { .. }));
                        self.interpolated.extend(texts.map(|arg| arg.value().span));
                    }
                    if let Some(children) = element.children.take() {
                        // Whether there is a block matters, not what is in it.
                        element.children = Some(ViewBlock {
                            children: Vec::new(),
                            span: children.span,
                        });
                        self.collect(children);
                    }
                    self.elements.push(element);
                }
                ViewNode::TextLit(text) => {
                    self.interpolated.push(text.span);
                    self.texts.push(text.span);
                }
                ViewNode::Expr(_) => {}
                ViewNode::If(node) => {
                    for branch in node.branches {
                        self.collect(branch.body);
                    }
                    node.else_branch
                        .into_iter()
                        .for_each(|block| self.collect(block));
                }
                ViewNode::Match(node) => {
                    node.arms.into_iter().for_each(|arm| self.collect(arm.body))
                }
                ViewNode::For(node) => self.collect(node.body),
            }
        }
    }

    /// The strings among the children of the elements of `view!`.
    pub(crate) fn texts(&self) -> &[ByteSpan] {
        &self.texts
    }

    pub(crate) fn src(&self) -> &'a str {
        self.lex.src
    }

    /// The call or the element at token `at`.
    pub(crate) fn call(&self, at: usize) -> Result<CallNode, EditError> {
        let call = parse_call(&self.lex, at).map_err(|_| EditError::NoCode)?;
        let first = call.path_segments.first().map_or("", String::as_str);
        let is_keyword =
            is_rust_keyword(first) && !matches!(first, "Self" | "self" | "crate" | "super");
        // A name behind `fn` or `struct` is defined here, and one behind `::` belongs to the path
        // before it.
        let behind_path =
            at > 1 && self.lex.is_punct(at - 1, b':') && self.lex.is_punct(at - 2, b':');
        let is_defined = |word| at > 0 && self.lex.is_ident(at - 1, word);
        let is_part = behind_path || is_defined("fn") || is_defined("struct");
        let offset = self.lex.tokens[at].start;
        let view = self
            .views
            .iter()
            .rev()
            .find(|(span, _)| (span.start..span.end).contains(&offset));
        let is_readable = view.is_none_or(|&(_, readable)| readable);
        let is_call = call.args_span.is_some() || self.element(call.path_span).is_some();
        if is_call && is_readable && !is_keyword && !is_part {
            Ok(call)
        } else {
            Err(EditError::NoCode)
        }
    }

    /// The token that starts at `offset`, or the first one behind it.
    pub(crate) fn token_from(&self, offset: usize) -> usize {
        self.lex.tokens.partition_point(|t| t.start < offset)
    }

    /// The string that is `span`.
    pub(crate) fn string_in(&self, span: ByteSpan) -> Result<usize, EditError> {
        let token = self.token_from(span.start);
        if self.lex.is_string_lit(token) && self.lex.tokens[token].end == span.end {
            Ok(token)
        } else {
            Err(EditError::NotLiteral(first_line(span.slice(self.src()))))
        }
    }

    /// The string at token `at`: itself, the value of a named argument, or the first argument.
    pub(crate) fn string(&self, at: usize) -> Result<usize, EditError> {
        if self.lex.is_string_lit(at) {
            return Ok(at);
        }
        if let Ok(arg @ ViewArg::Named { .. }) = parse_arg(&self.lex, at) {
            return self.string_in(arg.value().span);
        }
        let first = self
            .call(at)?
            .args
            .into_iter()
            .flatten()
            .find(|a| matches!(a, ViewArg::Positional { .. }));
        self.string_in(first.ok_or(EditError::NoCode)?.value().span)
    }

    /// Lets the string `token` show `text`, whatever is in it.
    pub(crate) fn write_text(&self, token: usize, text: &str) -> Vec<Change> {
        if self.is_interpolated(self.lex.span(token)) {
            return self.write_string(token, &text.replace('{', "{{").replace('}', "}}"));
        }
        self.write_string(token, text)
    }

    /// Writes `text` into the string `token`. The literal keeps its first character, so the place is
    /// still one.
    pub(crate) fn write_string(&self, token: usize, text: &str) -> Vec<Change> {
        let span = self.lex.span(token);
        let code = self.lex.text(token);
        let new = literal::literal_like(code, text);
        let (old, now) = (literal::content(code), literal::content(&new));
        // What is around the text only changes for a raw string that needs more `#`.
        let parts = [
            (1..old.start, 1..now.start),
            (old.clone(), now.clone()),
            (old.end..code.len(), now.end..new.len()),
        ];
        let changed = parts
            .into_iter()
            .filter(|(old, now)| code[old.clone()] != new[now.clone()]);
        join_touching(
            changed
                .map(|(old, now)| {
                    Change::new(span.start + old.start..span.start + old.end, &new[now])
                })
                .collect(),
        )
    }

    /// The element of `view!` whose path is `path`.
    pub(crate) fn element(&self, path: ByteSpan) -> Option<&ElementNode> {
        self.elements.iter().find(|e| e.tag_span == path)
    }

    /// The calls chained behind the token that ends at `offset`.
    pub(crate) fn chain(&self, offset: usize) -> Vec<Method> {
        let mut methods = Vec::new();
        let mut dot = self.token_from(offset);
        while self.lex.is_punct(dot, b'.')
            && self.lex.ident(dot + 1).is_some()
            && let Ok(call) = parse_call(&self.lex, dot + 1)
        {
            let end = call.args_span.unwrap_or(call.path_span).end;
            methods.push(Method { dot, call });
            dot = self.token_from(end);
        }
        methods
    }

    pub(crate) fn set(
        &self,
        at: usize,
        input: &Input,
        value: &str,
        required: &[String],
    ) -> Result<Vec<Change>, EditError> {
        let replace = |span: ByteSpan| Ok(vec![Change::new(span.start..span.end, value)]);
        let name = match input {
            Input::Value => {
                let (_, value) = self
                    .named_at(self.lex.tokens[at].start)
                    .ok_or(EditError::NoCode)?;
                return replace(value);
            }
            Input::At(index) => {
                let args = self.call(at)?.args.unwrap_or_default();
                let mut args = args
                    .iter()
                    .filter(|a| matches!(a, ViewArg::Positional { .. }));
                let arg = args
                    .nth(*index)
                    .ok_or_else(|| EditError::NoInput(format!("argument {index}")))?;
                return replace(arg.value().span);
            }
            Input::Named(name) => name,
        };
        let call = self.call(at)?;
        if let Some(given) = self.given(&call, name, required)? {
            return replace(given);
        }
        if let Some(element) = self.element(call.path_span) {
            return Ok(self.add_named(element, name, value));
        }
        let methods = self.chain(self.end(&call));
        let end = self.end(&call);
        let gap = methods
            .first()
            .map_or("", |m| &self.src()[end..self.lex.tokens[m.dot].start]);
        // The next call stands on its own line, so this one does too.
        let gap = if gap.trim().is_empty() { gap } else { "" };
        Ok(vec![Change::new(
            end..end,
            format!("{gap}.{name}({value})"),
        )])
    }

    /// The value that `call` gives the input `name`. An error when it takes the input in a way that
    /// has not one value.
    pub(crate) fn given(
        &self,
        call: &CallNode,
        name: &str,
        required: &[String],
    ) -> Result<Option<ByteSpan>, EditError> {
        let missing = || EditError::NoInput(name.to_owned());
        let element = self.element(call.path_span);
        if let Some((arg, _)) = element.and_then(|element| self.named(element, name)) {
            return Ok(Some(arg.value().span));
        }
        if element.is_none() {
            let methods = self.chain(self.end(call));
            if let Some(method) = methods.iter().rev().find(|m| is_named(&m.call, name)) {
                let [arg] = method.call.args.as_deref().unwrap_or_default() else {
                    return Err(missing());
                };
                return Ok(Some(arg.value().span));
            }
            if call.path_segments.last().is_none_or(|last| last != "new") {
                return Ok(None);
            }
        }
        // `Card::new(title, body)` and `Card(title, body)` take what every card needs by position.
        let Some(index) = required.iter().position(|r| r == name) else {
            return Ok(None);
        };
        let mut args = call
            .args
            .iter()
            .flatten()
            .filter(|arg| matches!(arg, ViewArg::Positional { .. }));
        match args.nth(index) {
            Some(arg) => Ok(Some(arg.value().span)),
            None if element.is_some() => Ok(None),
            None => Err(missing()),
        }
    }

    /// Whether `{` starts an expression in the string `span`.
    pub(crate) fn is_interpolated(&self, span: ByteSpan) -> bool {
        self.interpolated.contains(&span)
    }

    pub(crate) fn end(&self, call: &CallNode) -> usize {
        call.args_span.unwrap_or(call.path_span).end
    }

    /// Name and value of the argument that starts at `offset` in an element. `name: Type` anywhere else
    /// is none.
    pub(crate) fn named_at(&self, offset: usize) -> Option<(&str, ByteSpan)> {
        self.elements
            .iter()
            .flat_map(|e| e.args.iter().flatten())
            .find_map(|arg| match arg {
                ViewArg::Named {
                    name,
                    name_span,
                    value,
                    ..
                } if name_span.start == offset => Some((name.as_str(), value.span)),
                _ => None,
            })
    }

    /// The argument `name` of `element`, and its number.
    pub(crate) fn named<'e>(
        &self,
        element: &'e ElementNode,
        name: &str,
    ) -> Option<(&'e ViewArg, usize)> {
        let args = element.args.as_deref().unwrap_or_default();
        let index = args
            .iter()
            .rposition(|a| matches!(a, ViewArg::Named { name: n, .. } if n == name))?;
        Some((&args[index], index))
    }

    fn add_named(&self, element: &ElementNode, name: &str, value: &str) -> Vec<Change> {
        let Some(list) = element.args_span else {
            let end = element.tag_span.end;
            return vec![Change::new(end..end, format!("({name}: {value})"))];
        };
        let src = self.src();
        let Some(last) = element.args.as_deref().and_then(<[_]>::last) else {
            // `()`, maybe with a comment inside.
            return vec![Change::new(
                list.start + 1..list.start + 1,
                format!("{name}: {value}"),
            )];
        };
        let end = last.value().span.end;
        let comma = self
            .lex
            .is_punct(self.token_from(end), b',')
            .then(|| self.lex.tokens[self.token_from(end)].end);
        let line = crate::structure::line_start(src, arg_start(last));
        let indent = &src[line..arg_start(last)];
        if !indent.trim().is_empty() || line < list.start {
            // The arguments stand in one line.
            return vec![match comma {
                Some(comma) => Change::new(comma..comma, format!(" {name}: {value}")),
                None => Change::new(end..end, format!(", {name}: {value}")),
            }];
        }
        // One argument per line. A comment behind the last one stays with it.
        let line_end = src[end..]
            .find('\n')
            .map_or(src.len(), |i| end + i)
            .min(list.end - 1);
        let line_end = if src[comma.unwrap_or(end)..line_end]
            .trim_start()
            .starts_with("//")
            || line_end < list.end - 1
        {
            src[..line_end].trim_end().len()
        } else {
            comma.unwrap_or(end)
        };
        // The new argument is written like the last one: with a comma behind it, or without.
        let (before, after) = if comma.is_some() {
            ("", ",")
        } else {
            (",", "")
        };
        let newline = if src[..line].ends_with("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let line = format!("{newline}{indent}{name}: {value}{after}");
        let mut changes = vec![
            Change::new(end..end, before),
            Change::new(line_end..line_end, line),
        ];
        changes.retain(|c| !c.with.is_empty());
        join_touching(changes)
    }

    pub(crate) fn unset(&self, at: usize, name: &str) -> Result<Vec<Change>, EditError> {
        let missing = || EditError::NoInput(name.to_owned());
        let call = self.call(at)?;
        if let Some(element) = self.element(call.path_span) {
            let (_, index) = self.named(element, name).ok_or_else(missing)?;
            return Ok(self
                .argument(element, index)
                .into_iter()
                .map(|bytes| Change::new(bytes, ""))
                .collect());
        }
        let gone: Vec<Change> = self
            .chain(self.end(&call))
            .iter()
            .filter(|m| is_named(&m.call, name))
            .map(|m| {
                let (dot, end) = (self.lex.tokens[m.dot].start, self.end(&m.call));
                let start = self.src()[..dot].trim_end().len();
                // The line break ends a comment in front of the call, so one of the two has to stay.
                let behind_comment = start > self.lex.tokens[m.dot - 1].end;
                let keeps_break = behind_comment && !self.src()[end..].starts_with(['\n', '\r']);
                Change::new(if keeps_break { dot } else { start }..end, "")
            })
            .collect();
        if gone.is_empty() {
            Err(missing())
        } else {
            Ok(join_touching(gone))
        }
    }

    /// The bytes of argument `index` of `element` with its comma, and its line when it has one. A
    /// comment between two arguments stays.
    fn argument(&self, element: &ElementNode, index: usize) -> Vec<Range<usize>> {
        let src = self.src();
        let args = element.args.as_deref().unwrap_or_default();
        let list = element.args_span.unwrap_or(element.tag_span);
        let (start, end) = (arg_start(&args[index]), args[index].value().span.end);
        let is_blank = |bytes: Range<usize>| src[bytes].trim().is_empty();
        let comma = |behind: usize| {
            let token = self.token_from(behind);
            self.lex
                .is_punct(token, b',')
                .then(|| self.lex.tokens[token].start..self.lex.tokens[token].end)
        };
        let own_comma = comma(end);
        let past_comma = own_comma.as_ref().map_or(end, |comma| comma.end);
        let one = |range: Range<usize>| -> Vec<Range<usize>> { std::iter::once(range).collect() };
        if args.len() == 1
            && element.children.is_some()
            && is_blank(list.start + 1..start)
            && is_blank(past_comma..list.end - 1)
            && is_blank(end..own_comma.as_ref().map_or(end, |comma| comma.start))
        {
            // `Card(title: "A") { .. }` is `Card { .. }` again.
            return one(list.start..list.end);
        }
        let line = crate::structure::line_start(src, start);
        let line_end = src[past_comma..]
            .find('\n')
            .map_or(src.len(), |i| past_comma + i + 1);
        let behind = src[past_comma..line_end].trim();
        if line > list.start
            && is_blank(line..start)
            && (behind.is_empty() || behind.starts_with("//"))
        {
            return one(line..line_end);
        }
        let Some(before) = index
            .checked_sub(1)
            .map(|before| args[before].value().span.end)
        else {
            let next = args.get(1).map_or(past_comma, arg_start);
            return match own_comma {
                Some(comma) if comma.start > end => vec![start..end, comma],
                Some(_) if is_blank(past_comma..next) => one(start..next),
                _ => one(start..past_comma),
            };
        };
        match comma(before) {
            Some(comma) if is_blank(comma.end..start) && comma.start == before => {
                one(before..end)
            }
            // The comma goes, and the comment that stands behind it stays.
            Some(comma) => vec![comma, start..end],
            None => one(start..end),
        }
    }
}

pub(crate) fn is_named(call: &CallNode, name: &str) -> bool {
    matches!(call.path_segments.as_slice(), [only] if only == name)
}

/// Where `arg` starts, with its attributes.
fn arg_start(arg: &ViewArg) -> usize {
    let own = match arg {
        ViewArg::Named { name_span, .. } => name_span.start,
        ViewArg::Positional { value, .. } => value.span.start,
    };
    arg.attrs().first().map_or(own, |a| a.start)
}

pub(crate) fn first_line(code: &str) -> String {
    code.lines().next().unwrap_or_default().to_owned()
}
