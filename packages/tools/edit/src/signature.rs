//! The inputs of a component, read from its `#[component]` function.

use nativeview_view_syntax::{ByteSpan, Lex, LexTables, Tok};

/// One parameter of a `#[component]` function.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Param {
    /// Name of the input.
    pub name: String,
    /// Its type, as it is written.
    pub ty: String,
    /// The documentation above it.
    pub doc: String,
    /// The input may be left out.
    pub optional: bool,
    /// What it is then, when the function says so. Otherwise it is the default of its type.
    pub default: Option<String>,
}

/// The parameters of the function whose name starts at `offset`. `None` when there is no function.
pub fn params(text: &str, offset: usize) -> Option<Vec<Param>> {
    let tables = LexTables::tokenize(text).ok()?;
    let lex = tables.lex(text);
    let name = lex.tokens.binary_search_by_key(&offset, |t| t.start).ok()?;
    if name == 0 || !lex.is_ident(name - 1, "fn") {
        return None;
    }
    let open = outside_angles(&lex, name + 1, lex.len(), b'(')?;
    let mut params = Vec::new();
    let mut start = open + 1;
    let close = lex.close(open);
    while start < close {
        let end = outside_angles(&lex, start, close, b',').unwrap_or(close);
        params.extend(param(&lex, start, end));
        start = end + 1;
    }
    Some(params)
}

/// Where the name of the `#[component]` function `name` starts in `text`.
///
/// ```rust
/// assert_eq!(nativeview_edit::component("#[component]\npub fn Card() {}", "Card"), Some(20));
/// assert_eq!(nativeview_edit::component("fn Card() {}", "Card"), None);
/// ```
pub fn component(text: &str, name: &str) -> Option<usize> {
    let tables = LexTables::tokenize(text).ok()?;
    let lex = tables.lex(text);
    let is_attribute = |at: usize| lex.is_punct(at, b'#') && lex.is_punct(at + 1, b'[');
    (0..lex.len()).filter(|&at| is_attribute(at) && lex.is_ident(at + 2, "component")).find_map(|mut at| {
        while is_attribute(at) {
            at = lex.close(at + 1) + 1;
        }
        // `pub`, `pub(crate)`
        if lex.is_ident(at, "pub") {
            at = if lex.is_punct(at + 1, b'(') { lex.close(at + 1) + 1 } else { at + 1 };
        }
        (lex.is_ident(at, "fn") && lex.is_ident(at + 1, name)).then(|| lex.tokens[at + 1].start)
    })
}

/// The first `wanted` from token `start` on that is not part of a type between angle brackets.
fn outside_angles(lex: &Lex<'_>, start: usize, end: usize, wanted: u8) -> Option<usize> {
    let mut at = start;
    let mut angles = 0usize;
    while at < end {
        match lex.punct_byte(at) {
            Some(b'<') => angles += 1,
            Some(b'>') if !lex.is_punct(at - 1, b'-') => angles = angles.saturating_sub(1),
            Some(found) if found == wanted && angles == 0 => return Some(at),
            _ => {}
        }
        at = lex.step_over(at);
    }
    None
}

/// The comma behind the option of `#[prop(..)]` that starts at token `start`, or `end`. In a value `<`
/// opens a type or compares, so what reads as an expression is one.
fn end_of_option(lex: &Lex<'_>, start: usize, end: usize) -> usize {
    let mut commas = core::iter::successors(Some(start), |&at| Some(lex.step_over(at)))
        .take_while(|&at| at < end)
        .filter(|&at| lex.is_punct(at, b','));
    if !lex.is_punct(start + 1, b'=') {
        return commas.next().unwrap_or(end);
    }
    let is_value = |&at: &usize| {
        at > start + 2 && syn::parse_str::<syn::Expr>(lex.range_span(start + 2, at).slice(lex.src)).is_ok()
    };
    commas.find(is_value).unwrap_or(end)
}

fn param(lex: &Lex<'_>, mut at: usize, end: usize) -> Option<Param> {
    let mut param = Param {
        name: String::new(),
        ty: String::new(),
        doc: doc_above(lex, at),
        optional: false,
        default: None,
    };
    let mut required = false;
    // `#` alone stands there while somebody is typing.
    while lex.is_punct(at, b'#') && lex.is_punct(at + 1, b'[') {
        let close = lex.close(at + 1);
        if lex.is_ident(at + 2, "prop") && lex.is_punct(at + 3, b'(') {
            let mut option = at + 4;
            while option < lex.close(at + 3) {
                let end = lex.close(at + 3);
                let next = end_of_option(lex, option, end);
                match lex.ident(option) {
                    Some("optional" | "strip_option") => param.optional = true,
                    Some("required") => required = true,
                    Some("default") => {
                        param.optional = true;
                        let value = lex.range_span(option + 2, next);
                        param.default = lex.is_punct(option + 1, b'=').then(|| slice(lex, value));
                    }
                    _ => {}
                }
                option = next + 1;
            }
        }
        at = close + 1;
    }
    at += usize::from(lex.is_ident(at, "mut"));
    param.name = lex.ident(at)?.to_owned();
    if !lex.is_punct(at + 1, b':') {
        return None;
    }
    param.ty = slice(lex, lex.range_span(at + 2, end));
    // Children may always be left out.
    param.optional |= param.name == "children" && (param.ty.contains("AnyView") || param.ty.contains("ChildrenFn"));
    param.optional &= !required;
    Some(param)
}

fn slice(lex: &Lex<'_>, span: ByteSpan) -> String {
    span.slice(lex.src).trim().to_owned()
}

/// The `///` lines right above token `at`, which the lexer leaves out as comments.
fn doc_above(lex: &Lex<'_>, at: usize) -> String {
    let behind = at.checked_sub(1).map_or(0, |i| lex.tokens[i].end);
    let gap = &lex.src[behind..lex.tokens[at].start];
    let lines = gap.lines().filter_map(|line| line.trim().strip_prefix("///"));
    lines.map(str::trim).collect::<Vec<_>>().join("\n")
}

/// Whether `value` is a literal, which a tool can show as a value and not only as code.
pub fn is_literal(value: &str) -> bool {
    let Ok(tables) = LexTables::tokenize(value) else { return false };
    let lex = tables.lex(value);
    let sign = usize::from(lex.is_punct(0, b'-'));
    match lex.len() - sign.min(lex.len()) {
        1 => match lex.kind(sign) {
            Tok::Number => true,
            Tok::Str | Tok::RawStr => sign == 0,
            Tok::Ident => sign == 0 && matches!(lex.text(0), "true" | "false"),
            Tok::OtherLit | Tok::Punct => false,
        },
        _ => false,
    }
}
