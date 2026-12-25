//! What an app can show of changed source without a build.
//!
//! Classes, calls on a style, texts, and the values of elements have places that the app knows. The two
//! sources are compared token by token. When they only differ in such places, the app is told what
//! stands there now. Any other difference needs a build.

use std::fmt;

use nativeview_style_live::{call_program, class_program, value_program, Code, Expr, Part};
use nativeview_view_syntax::{
    analyze_unescaped_template, is_macro_rules_at, unescape_rust_string, ByteSpan, InterpPart, LexTables,
    StringAnalysis, SyntaxError, ViewArg,
};

use crate::source::{first_line, Source};

/// Something else stands at a place of the build now.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveEdit {
    /// Line in the source of the build, from 1.
    pub line: u32,
    /// Column in that line, from 1, in characters as the compiler counts them.
    pub column: u32,
    /// The new code.
    pub code: Code,
}

/// Why a change cannot be shown without a build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NeedsBuild(String);

impl fmt::Display for NeedsBuild {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for NeedsBuild {}

/// What an input of an element takes. The app writes the new value without the compiler, so it has to
/// be one that the compiler accepts too.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Takes {
    /// `f32`.
    Number,
    /// `bool`.
    Switch,
    /// `i32`, or `None`.
    Index,
    /// A string, or `None`.
    Text,
    /// A value of this type.
    Type(&'static str),
    /// A value of this type, or `None`.
    Option(&'static str),
}

/// The inputs of `Node`, `LeafNode` and `Text` whose value the app can write again. All others are
/// handlers, or set up something once.
pub(crate) const VALUES: &[(&str, Takes)] = &[
    ("anchor_fill", Takes::Type("AnchorSizeMatch")),
    ("anchor_flip", Takes::Switch),
    ("anchor_name", Takes::Text),
    ("anchor_offset", Takes::Number),
    ("anchor_placement", Takes::Type("AnchorPlacement")),
    ("anchor_scope", Takes::Switch),
    ("anchor_shift", Takes::Switch),
    ("anchor_target", Takes::Text),
    ("bg", Takes::Type("ColorRgba")),
    ("border_color", Takes::Type("ColorRgba")),
    ("border_radius", Takes::Number),
    ("border_width", Takes::Number),
    ("color", Takes::Type("ColorRgba")),
    ("debug_id", Takes::Text),
    ("display", Takes::Type("Display")),
    ("font_size", Takes::Number),
    ("height", Takes::Type("Length")),
    ("is_group", Takes::Switch),
    ("opacity", Takes::Number),
    ("outline_color", Takes::Type("ColorRgba")),
    ("outline_offset", Takes::Number),
    ("outline_width", Takes::Number),
    ("show_on", Takes::Option("MediaQuery")),
    ("slot", Takes::Text),
    ("test_id", Takes::Text),
    ("transform", Takes::Type("Transform2D")),
    ("width", Takes::Type("Length")),
    ("z_index", Takes::Index),
];

impl Takes {
    fn accepts(self, value: &Expr) -> bool {
        match (self, value) {
            (Self::Number, Expr::Float(_)) | (Self::Switch, Expr::Bool(_)) | (Self::Text, Expr::Str(_)) => true,
            (Self::Index, Expr::Int(v)) => i32::try_from(*v).is_ok(),
            (Self::Index | Self::Text | Self::Option(_), Expr::Const(name)) if name == "Option::None" => true,
            (Self::Index, Expr::Call(name, args)) if name == "Option::Some" => {
                matches!(args.as_slice(), [value @ Expr::Int(_)] if self.accepts(value))
            }
            (Self::Option(of), Expr::Call(name, args)) if name == "Option::Some" => {
                matches!(args.as_slice(), [value] if Self::Type(of).accepts(value))
            }
            (Self::Type(of) | Self::Option(of), value) => type_of(value) == Some(of),
            _ => false,
        }
    }
}

/// The type that the name at the start of `value` belongs to. The builders of these types return the
/// type itself.
fn type_of(value: &Expr) -> Option<&str> {
    match value {
        Expr::Const(path) | Expr::Call(path, _) => path.split_once("::").map(|(of, _)| of),
        Expr::Chain(first, _) => type_of(first),
        _ => None,
    }
}

/// Everything that differs between the source an app was `built` from and that of `now`.
///
/// - A class string: `class: ".."`, `tw!("..")`, a string of `recipe!`.
/// - A call behind `TypedStyle::new()`, `TypedStyle::row()` and the like. A call that is new belongs to the call next to it, because the
///   app only knows the places it was built with.
/// - A text of `view!`. The expressions in it have to be those of the build, in any order.
/// - A value of an element, such as `Node(opacity: 0.5)`.
///
/// ```rust
/// use nativeview_edit::live_edits;
///
/// let built = r#"view! { Text("Plans", class: "p-4") }"#;
/// let edits = live_edits(built, r#"view! { Text("Prices", class: "p-6") } // moved"#)?;
/// assert_eq!(edits.iter().map(|e| (e.line, e.column)).collect::<Vec<_>>(), [(1, 9), (1, 30)]);
/// assert!(live_edits(built, r#"view! { Title("Plans", class: "p-4") }"#).is_err());
/// # Ok::<(), nativeview_edit::NeedsBuild>(())
/// ```
///
/// # Errors
/// When anything else is different, or when something new is calculated or not valid.
pub fn live_edits(built: &str, now: &str) -> Result<Vec<LiveEdit>, NeedsBuild> {
    if built == now {
        return Ok(Vec::new());
    }
    let tokenize = |text| LexTables::tokenize(text).map_err(|e| NeedsBuild(SyntaxError::from(e).to_string()));
    let (built_tables, now_tables) = (tokenize(built)?, tokenize(now)?);
    let built = Source::new(built_tables.lex(built));
    let now = Source::new(now_tables.lex(now));
    let (before, after) = (slots(&built), slots(&now));
    let mut edits = Vec::new();
    let (mut was, mut is) = (Items::new(&built, &before), Items::new(&now, &after));
    loop {
        match (was.next(), is.next()) {
            (None, None) => return Ok(edits),
            (Some(Item::Token(a)), Some(Item::Token(b))) if a == b => {}
            (Some(Item::Slot(a)), Some(Item::Slot(b))) if a.is_like(b) => {
                edit(&built, a, &now, b, &mut edits)?;
            }
            (_, Some(item)) => return Err(NeedsBuild(format!("`{}` is new here", item.code(&now)))),
            (Some(item), None) => return Err(NeedsBuild(format!("`{}` is gone", item.code(&built)))),
        }
    }
}

/// Something in a source that the app can show.
enum Slot {
    /// A string with classes.
    Class(ByteSpan),
    /// The calls behind `TypedStyle::new()`, which can be none.
    Calls { span: ByteSpan, calls: Vec<ByteSpan> },
    /// A text of `view!`, and where its element starts.
    Text { span: ByteSpan, place: usize },
    /// The value of the argument that starts at `place`.
    Value { span: ByteSpan, place: usize, takes: Takes },
}

impl Slot {
    fn span(&self) -> ByteSpan {
        match self {
            Self::Class(span) | Self::Calls { span, .. } | Self::Text { span, .. } | Self::Value { span, .. } => *span,
        }
    }

    fn is_like(&self, other: &Self) -> bool {
        core::mem::discriminant(self) == core::mem::discriminant(other)
    }
}

/// A source as its tokens, with each slot as one.
struct Items<'a> {
    source: &'a Source<'a>,
    slots: core::iter::Peekable<core::slice::Iter<'a, Slot>>,
    token: usize,
}

enum Item<'a> {
    Token(&'a str),
    Slot(&'a Slot),
}

impl<'a> Items<'a> {
    fn new(source: &'a Source<'a>, slots: &'a [Slot]) -> Self {
        Self { source, slots: slots.iter().peekable(), token: 0 }
    }
}

impl<'a> Iterator for Items<'a> {
    type Item = Item<'a>;

    fn next(&mut self) -> Option<Item<'a>> {
        let lex = &self.source.lex;
        if self.token >= lex.len() {
            return None;
        }
        let start = lex.tokens[self.token].start;
        if let Some(slot) = self.slots.next_if(|slot| slot.span().start <= start) {
            self.token = self.source.token_from(slot.span().end);
            return Some(Item::Slot(slot));
        }
        self.token += 1;
        Some(Item::Token(lex.text(self.token - 1)))
    }
}

impl Item<'_> {
    fn code(&self, source: &Source<'_>) -> String {
        match self {
            Self::Token(text) => (*text).to_owned(),
            Self::Slot(slot) => first_line(slot.span().slice(source.src())),
        }
    }
}

/// Finds out what is to be shown for `was`, where `is` stands now.
fn edit(
    built: &Source<'_>,
    was: &Slot,
    now: &Source<'_>,
    is: &Slot,
    edits: &mut Vec<LiveEdit>,
) -> Result<(), NeedsBuild> {
    let (old, new) = (was.span().slice(built.src()), is.span().slice(now.src()));
    if old == new {
        return Ok(());
    }
    let mut push = |offset: usize, code: Code| edits.push(at(built, offset, code));
    match (was, is) {
        (Slot::Class(place), _) => {
            let program = |literal| class_program(&string(literal)?).map_err(|e| NeedsBuild(e.to_string()));
            if string(old)? != string(new)? {
                // What set nothing left no place in the app.
                if program(old)? == Expr::Block(Vec::new()) {
                    return Err(NeedsBuild(format!("{old} was empty")));
                }
                push(place.start, Code::Style(program(new)?));
            }
        }
        (Slot::Calls { calls: was, .. }, Slot::Calls { calls: is, .. }) => calls(built, was, now, is, edits)?,
        (Slot::Text { place, .. }, _) => {
            if let Some(code) = text(&string(old)?, &string(new)?)? {
                push(*place, code);
            }
        }
        (Slot::Value { place, takes, .. }, _) => {
            let program = |value| value_program(value).map_err(|e| NeedsBuild(e.to_string()));
            let (was, is) = (program(old)?, program(new)?);
            if was != is {
                if !takes.accepts(&is) {
                    return Err(NeedsBuild(format!("`{new}` is of another type")));
                }
                push(*place, Code::Value(is));
            }
        }
        (Slot::Calls { .. }, _) => {}
    }
    Ok(())
}

fn at(source: &Source<'_>, offset: usize, code: Code) -> LiveEdit {
    let (line, column) = crate::change::display_position(source.src(), offset);
    LiveEdit { line, column, code }
}

/// The text of the string `literal`.
fn string(literal: &str) -> Result<String, NeedsBuild> {
    unescape_rust_string(literal, literal.starts_with('r')).map_err(|e| NeedsBuild(e.to_string()))
}

/// What shows `now` where a text of `view!` was built from `was`.
fn text(was: &str, now: &str) -> Result<Option<Code>, NeedsBuild> {
    let analyze = |text| analyze_unescaped_template(text).map_err(|e| NeedsBuild(e.to_string()));
    let (built, parts) = match (analyze(was)?, analyze(now)?) {
        (was, now) if was == now => return Ok(None),
        (StringAnalysis::Static(_), StringAnalysis::Static(now)) => return Ok(Some(Code::Value(Expr::Str(now)))),
        (StringAnalysis::Dynamic(was), StringAnalysis::Static(now)) => (was, vec![InterpPart::Literal(now)]),
        (StringAnalysis::Dynamic(was), StringAnalysis::Dynamic(now)) => (was, now.parts),
        (StringAnalysis::Static(_), StringAnalysis::Dynamic(_)) => {
            return Err(NeedsBuild(format!("\"{now}\" has an expression in it")));
        }
    };
    let holes = built.parts.iter().filter_map(|part| match part {
        InterpPart::Expr(hole) => Some((&hole.expr, &hole.format_spec)),
        InterpPart::Literal(_) => None,
    });
    let holes: Vec<_> = holes.collect();
    let mut taken = vec![false; holes.len()];
    let part = |part: InterpPart| match part {
        InterpPart::Literal(text) => Ok(Part::Str(text)),
        InterpPart::Expr(hole) => {
            let is_same = |n: &usize| holes[*n] == (&hole.expr, &hole.format_spec);
            // Reading a value twice shows it twice. Calling something twice can be something else.
            let can_repeat = !hole.expr.contains('(') || hole.has_reactive_read_call();
            let next = (0..holes.len()).find(|n| !taken[*n] && is_same(n));
            let n = next.or_else(|| (0..holes.len()).find(is_same).filter(|_| can_repeat));
            let n = n.ok_or_else(|| NeedsBuild(format!("`{{{}}}` is new here", hole.expr)))?;
            taken[n] = true;
            Ok(Part::Hole(n as u32))
        }
    };
    Ok(Some(Code::Text(parts.into_iter().map(part).collect::<Result<_, _>>()?)))
}

/// The strings of `source` that hold classes.
pub(crate) fn class_strings(source: &Source<'_>) -> Vec<ByteSpan> {
    let class = |slot| match slot {
        Slot::Class(span) => Some(span),
        _ => None,
    };
    slots(source).into_iter().filter_map(class).collect()
}

/// What the app can show of a file, in the order of the text. One inside of another is a part of that
/// one.
fn slots(source: &Source<'_>) -> Vec<Slot> {
    let lex = &source.lex;
    let mut found = Vec::new();
    for &span in source.texts() {
        found.push(Slot::Text { span, place: span.start });
    }
    for element in &source.elements {
        let mut positional = element.args.iter().flatten().filter(|arg| matches!(arg, ViewArg::Positional { .. }));
        // With `#[cfg]` on it, somebody else may be on screen.
        let has_one_text = matches!((positional.next(), positional.next()), (Some(only), None) if only.attrs().is_empty());
        for arg in element.args.iter().flatten() {
            let span = arg.value().span;
            match arg {
                // Only inside of `view!` is `class: ".."` a class.
                ViewArg::Named { name, .. } if name == "class" && source.string_in(span).is_ok() => {
                    found.push(Slot::Class(span));
                }
                ViewArg::Named { name, name_span, .. } if element.is_primitive() => {
                    if let Some((_, takes)) = VALUES.iter().find(|(listed, _)| listed == name) {
                        found.push(Slot::Value { span, place: name_span.start, takes: *takes });
                    }
                }
                ViewArg::Positional { .. }
                    if has_one_text
                        && element.is_primitive()
                        && element.tag_name() == "Text"
                        && source.string_in(span).is_ok() =>
                {
                    found.push(Slot::Text { span, place: element.tag_span.start });
                }
                _ => {}
            }
        }
    }
    let opens = |at| matches!(lex.punct_byte(at), Some(b'(' | b'[' | b'{'));
    let mut next = 0;
    while next < lex.len() {
        // The definition of a macro is no style yet.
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
                // `#[doc = "..."]` is none.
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
                .map(|m| ByteSpan::new(m.call.path_span.start, m.call.args_span.unwrap_or(m.call.path_span).end))
                .collect();
            let end = calls.last().map_or(start, |call| call.end);
            found.push(Slot::Calls { span: ByteSpan::new(start, end), calls });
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

/// `::new()`, or another way to make a style such as `::row()`, behind the token `at`.
fn is_new(source: &Source<'_>, at: usize) -> bool {
    let lex = &source.lex;
    lex.is_punct(at + 1, b':')
        && lex.is_punct(at + 2, b':')
        && lex.ident(at + 3).is_some()
        && lex.is_punct(at + 4, b'(')
        && lex.close(at + 4) == at + 5
}

/// Finds what each call `was` at the build, and which calls stand there now.
fn calls(
    built: &Source<'_>,
    was: &[ByteSpan],
    now: &Source<'_>,
    is: &[ByteSpan],
    edits: &mut Vec<LiveEdit>,
) -> Result<(), NeedsBuild> {
    let same = |i: usize, j: usize| tokens(built, was[i]).eq(tokens(now, is[j]));
    let name = |source: &Source<'_>, span: ByteSpan| source.token_from(span.start);
    let named = |i: usize, j: usize| {
        built.lex.text(name(built, was[i])) == now.lex.text(name(now, is[j]))
    };
    let run = |j: usize| call_program(is[j].slice(now.src())).map_err(|e| NeedsBuild(e.to_string()));

    // The calls that stand at the place of each built one. `None`: it is what it was.
    let mut stands: Vec<Option<Vec<usize>>> = vec![Some(Vec::new()); was.len()];
    let pairs = pairs(was.len(), is.len(), |i, j| if same(i, j) { 3 } else { 2 * usize::from(named(i, j)) });
    for &(i, j) in &pairs {
        stands[i] = if same(i, j) { None } else { Some(vec![j]) };
    }
    for j in 0..is.len() {
        if pairs.iter().any(|&(_, paired)| paired == j) {
            continue;
        }
        let before = pairs.iter().rev().find(|&&(_, paired)| paired < j).map(|&(i, paired)| (i, paired));
        let after = pairs.iter().find(|&&(_, paired)| paired > j).copied();
        // A call that is gone makes room. Otherwise a neighbor takes the new one, when its own code
        // can run here.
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
            return Err(NeedsBuild(format!("`{}` was added", is[j].slice(now.src()))));
        }
    }
    for (i, stands) in stands.into_iter().enumerate() {
        if let Some(stands) = stands {
            let mut code = stands.into_iter().map(run).collect::<Result<Vec<_>, _>>()?;
            let code = if code.len() == 1 { code.remove(0) } else { Expr::Block(code) };
            edits.push(at(built, was[i].start, Code::Style(code)));
        }
    }
    Ok(())
}

/// The code of `span` without spaces and comments.
fn tokens<'a>(source: &'a Source<'_>, span: ByteSpan) -> impl Iterator<Item = &'a str> {
    (source.token_from(span.start)..source.token_from(span.end)).map(|token| source.lex.text(token))
}

/// Pairs items of two lists in order, so that the `score` of all pairs is the highest. 0 is no pair.
fn pairs(a: usize, b: usize, score: impl Fn(usize, usize) -> usize) -> Vec<(usize, usize)> {
    // best[i][j]: for the items from i and from j on.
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
