//! Value-slot discovery (`class:`, `tw!`, `recipe!`, `TypedStyle::new()`, `Text`, `VALUES`),
//! ranged token+slot iteration, and `TypedStyle` builder-chain diffing.

use nativeview_style_live::{Code, Expr, call_program};
use nativeview_view_syntax::{ByteSpan, ViewArg, is_macro_rules_at};

use crate::source::{Source, first_line};

use super::{LiveEdit, NeedsBuild, Takes, VALUES, at};

/// Something in a source that the app can show without a build.
pub(crate) enum Slot {
    /// A string with classes.
    Class(ByteSpan),
    /// The calls behind `TypedStyle::new()`, which can be none.
    Calls {
        span: ByteSpan,
        calls: Vec<ByteSpan>,
    },
    /// A text of `view!`, and where its element starts.
    Text { span: ByteSpan, place: usize },
    /// The value of the argument that starts at `place`.
    Value {
        span: ByteSpan,
        place: usize,
        takes: Takes,
    },
}

impl Slot {
    pub(crate) fn span(&self) -> ByteSpan {
        match self {
            Self::Class(span)
            | Self::Calls { span, .. }
            | Self::Text { span, .. }
            | Self::Value { span, .. } => *span,
        }
    }

    pub(crate) fn is_like(&self, other: &Self) -> bool {
        core::mem::discriminant(self) == core::mem::discriminant(other)
    }
}

/// A byte range of `source` as its tokens, with each enclosed slot as one item.
pub(crate) struct RangeItems<'a> {
    source: &'a Source<'a>,
    slots: &'a [Slot],
    slot_idx: usize,
    token: usize,
    end_token: usize,
    range_end: usize,
}

pub(crate) enum Item<'a> {
    Token(&'a str),
    Slot(&'a Slot),
}

impl<'a> RangeItems<'a> {
    pub(crate) fn new(source: &'a Source<'a>, slots: &'a [Slot], range: ByteSpan) -> Self {
        let token = source.token_from(range.start);
        let end_token = source.token_from(range.end);
        let slot_idx = slots.partition_point(|s| s.span().start < range.start);
        Self {
            source,
            slots,
            slot_idx,
            token,
            end_token,
            range_end: range.end,
        }
    }
}

impl<'a> Iterator for RangeItems<'a> {
    type Item = Item<'a>;

    fn next(&mut self) -> Option<Item<'a>> {
        let lex = &self.source.lex;
        if self.token >= self.end_token || self.token >= lex.len() {
            return None;
        }
        let start = lex.tokens[self.token].start;
        if self.slot_idx < self.slots.len() {
            let slot = &self.slots[self.slot_idx];
            if slot.span().start <= start && slot.span().end <= self.range_end {
                self.slot_idx += 1;
                self.token = self.source.token_from(slot.span().end).min(self.end_token);
                return Some(Item::Slot(slot));
            }
        }
        self.token += 1;
        Some(Item::Token(lex.text(self.token - 1)))
    }
}

impl Item<'_> {
    pub(crate) fn code(&self, source: &Source<'_>) -> String {
        match self {
            Self::Token(text) => (*text).to_owned(),
            Self::Slot(slot) => first_line(slot.span().slice(source.src())),
        }
    }
}

/// The strings of `source` that hold classes.
pub(crate) fn class_strings(source: &Source<'_>) -> Vec<ByteSpan> {
    slots(source)
        .into_iter()
        .filter_map(|slot| match slot {
            Slot::Class(span) => Some(span),
            _ => None,
        })
        .collect()
}

pub(crate) fn slots(source: &Source<'_>) -> Vec<Slot> {
    let lex = &source.lex;
    let mut found = Vec::new();
    for &span in source.texts() {
        found.push(Slot::Text {
            span,
            place: span.start,
        });
    }
    for element in &source.elements {
        let mut positional = element
            .args
            .iter()
            .flatten()
            .filter(|arg| matches!(arg, ViewArg::Positional { .. }));
        let has_one_text = matches!((positional.next(), positional.next()), (Some(only), None) if only.attrs().is_empty());
        for arg in element.args.iter().flatten() {
            let span = arg.value().span;
            match arg {
                ViewArg::Named { name, .. }
                    if name == "class" && source.string_in(span).is_ok() =>
                {
                    found.push(Slot::Class(span));
                }
                ViewArg::Named {
                    name, name_span, ..
                } if element.is_primitive() => {
                    if let Some((_, takes)) = VALUES.iter().find(|(listed, _)| listed == name) {
                        found.push(Slot::Value {
                            span,
                            place: name_span.start,
                            takes: *takes,
                        });
                    }
                }
                ViewArg::Positional { .. }
                    if has_one_text
                        && element.is_primitive()
                        && element.tag_name() == "Text"
                        && source.string_in(span).is_ok() =>
                {
                    found.push(Slot::Text {
                        span,
                        place: element.tag_span.start,
                    });
                }
                _ => {}
            }
        }
    }
    let opens = |at| matches!(lex.punct_byte(at), Some(b'(' | b'[' | b'{'));
    let mut next = 0;
    while next < lex.len() {
        if let Some(behind) = is_macro_rules_at(lex, next, lex.len()) {
            next = behind;
            continue;
        }
        let at = next;
        next += 1;
        let is_macro = lex.is_punct(at + 1, b'!') && opens(at + 2);
        if is_macro && lex.is_ident(at, "tw") {
            if lex.is_string_lit(at + 3) && lex.close(at + 2) == at + 4 {
                found.push(Slot::Class(lex.span(at + 3)));
            }
        } else if is_macro && lex.is_ident(at, "recipe") {
            let mut token = at + 3;
            while token < lex.close(at + 2) {
                if lex.is_punct(token, b'#') && lex.is_punct(token + 1, b'[') {
                    token = lex.close(token + 1);
                } else if lex.is_string_lit(token) {
                    found.push(Slot::Class(lex.span(token)));
                }
                token += 1;
            }
        } else if lex.is_ident(at, "TypedStyle") && is_new(source, at) {
            let start = lex.span(at + 5).end;
            let calls: Vec<ByteSpan> = source
                .chain(start)
                .iter()
                .map(|m| {
                    ByteSpan::new(
                        m.call.path_span.start,
                        m.call.args_span.unwrap_or(m.call.path_span).end,
                    )
                })
                .collect();
            let end = calls.last().map_or(start, |call| call.end);
            found.push(Slot::Calls {
                span: ByteSpan::new(start, end),
                calls,
            });
        }
    }
    found.sort_by_key(|slot| slot.span().start);
    let mut end = 0;
    found.retain(|slot| {
        let outside = slot.span().start >= end;
        if outside {
            end = slot.span().end;
        }
        outside
    });
    found
}

fn is_new(source: &Source<'_>, at: usize) -> bool {
    let lex = &source.lex;
    lex.is_punct(at + 1, b':')
        && lex.is_punct(at + 2, b':')
        && lex.ident(at + 3).is_some()
        && lex.is_punct(at + 4, b'(')
        && lex.close(at + 4) == at + 5
}

pub(crate) fn calls(
    built: &Source<'_>,
    was: &[ByteSpan],
    now: &Source<'_>,
    is: &[ByteSpan],
    edits: &mut Vec<LiveEdit>,
) -> Result<(), NeedsBuild> {
    let same = |i: usize, j: usize| tokens(built, was[i]).eq(tokens(now, is[j]));
    let name = |source: &Source<'_>, span: ByteSpan| source.token_from(span.start);
    let named =
        |i: usize, j: usize| built.lex.text(name(built, was[i])) == now.lex.text(name(now, is[j]));
    let run =
        |j: usize| call_program(is[j].slice(now.src())).map_err(|e| NeedsBuild(e.to_string()));

    let mut stands: Vec<Option<Vec<usize>>> = vec![Some(Vec::new()); was.len()];
    let pairs = pairs(was.len(), is.len(), |i, j| {
        if same(i, j) {
            3
        } else {
            2 * usize::from(named(i, j))
        }
    });
    for &(i, j) in &pairs {
        stands[i] = if same(i, j) { None } else { Some(vec![j]) };
    }
    for (j, span) in is.iter().enumerate() {
        if pairs.iter().any(|&(_, paired)| paired == j) {
            continue;
        }
        let before = pairs
            .iter()
            .rev()
            .find(|&&(_, paired)| paired < j)
            .map(|&(i, paired)| (i, paired));
        let after = pairs.iter().find(|&&(_, paired)| paired > j).copied();
        let from = before.map_or(0, |(i, _)| i + 1);
        let gone = (from..after.map_or(was.len(), |(i, _)| i)).next();
        if let Some(i) = gone {
            stands[i].get_or_insert_default().push(j);
        } else if let Some((i, own)) = before.filter(|&(_, own)| run(own).is_ok()) {
            stands[i].get_or_insert_with(|| vec![own]).push(j);
        } else if let Some((i, own)) = after.filter(|&(_, own)| run(own).is_ok()) {
            let stands = stands[i].get_or_insert_with(|| vec![own]);
            stands.insert(stands.len() - 1, j);
        } else {
            return Err(NeedsBuild::new(format!(
                "`{}` was added",
                span.slice(now.src())
            )));
        }
    }
    for (i, stands) in stands.into_iter().enumerate() {
        if let Some(stands) = stands {
            let mut code = stands.into_iter().map(run).collect::<Result<Vec<_>, _>>()?;
            let code = if code.len() == 1 {
                code.remove(0)
            } else {
                Expr::Block(code)
            };
            edits.push(at(built, was[i].start, Code::Style(code)));
        }
    }
    Ok(())
}

fn tokens<'a>(source: &'a Source<'_>, span: ByteSpan) -> impl Iterator<Item = &'a str> {
    (source.token_from(span.start)..source.token_from(span.end)).map(|token| source.lex.text(token))
}

fn pairs(a: usize, b: usize, score: impl Fn(usize, usize) -> usize) -> Vec<(usize, usize)> {
    let mut best = vec![vec![0usize; b + 1]; a + 1];
    for i in (0..a).rev() {
        for j in (0..b).rev() {
            let paired = match score(i, j) {
                0 => 0,
                score => score + best[i + 1][j + 1],
            };
            best[i][j] = paired.max(best[i + 1][j]).max(best[i][j + 1]);
        }
    }
    let (mut i, mut j, mut pairs) = (0, 0, Vec::new());
    while i < a && j < b {
        let score = score(i, j);
        if score > 0 && best[i][j] == score + best[i + 1][j + 1] {
            pairs.push((i, j));
            (i, j) = (i + 1, j + 1);
        } else if best[i][j] == best[i + 1][j] {
            i += 1;
        } else {
            j += 1;
        }
    }
    pairs
}
