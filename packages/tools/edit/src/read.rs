//! What stands at a place, for tools that show it and let somebody type over it.

use nativeview_view_syntax::{
    analyze_unescaped_template, parse_arg, unescape_rust_string, ByteSpan, LexTables, StringAnalysis, ViewArg,
};

use crate::live::class_strings;
use crate::source::{is_named, Source};

/// What stands at a place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Code {
    /// The source text: a string, a call with its arguments, or a named argument with its value.
    pub text: String,
    /// The value in it that can be typed over ([`Edit::Type`](crate::Edit::Type)). `None` when it is
    /// calculated, or when there is more than one.
    pub value: Option<Value>,
}

/// A value that stands in the source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Value {
    /// What it is: `class`, `text`, or the name of the input or the builder that gets it.
    pub name: String,
    /// The value. A string is given as the program reads it, without quotes. A text that has
    /// expressions in it is given with them: `{count} items`.
    pub text: String,
    /// When this value sits inside a `recipe!` variant arm, the name of that variant
    /// (e.g. `"Default"` or `"Compact"`). `None` for component base or non-recipe values.
    pub variant: Option<String>,
}

/// A place that is asked for.
#[derive(Debug, Clone, Copy)]
pub struct Asked<'a> {
    /// Where it starts.
    pub offset: usize,
    /// An input of the component there, instead of what stands there itself.
    pub input: Option<&'a str>,
    /// The inputs that the component takes by position.
    pub required: &'a [String],
}

/// Reads what stands at each of the `places` in `text`. `None`: nothing starts there.
///
/// ```rust
/// use nativeview_edit::{read, Asked};
///
/// let source = "view! { Text(\"Plans\", class: \"p-4\") }";
/// let at = |code: &str| Asked { offset: source.find(code).unwrap(), input: None, required: &[] };
/// let found = read(source, &[at("Text"), at("\"p-4")]);
/// let values = found.into_iter().map(|code| code.unwrap().value.unwrap());
/// assert_eq!(values.map(|v| (v.name, v.text)).collect::<Vec<_>>(), [
///     ("text".into(), "Plans".into()),
///     ("class".into(), "p-4".into()),
/// ]);
/// ```
pub fn read(text: &str, places: &[Asked<'_>]) -> Vec<Option<Code>> {
    let Ok(tables) = LexTables::tokenize(text) else { return vec![None; places.len()] };
    let source = Source::new(tables.lex(text));
    let classes = class_strings(&source);
    let read = |asked: &Asked<'_>| {
        let at = source.lex.tokens.binary_search_by_key(&asked.offset, |t| t.start).ok()?;
        let value = source.value(at, asked.input, asked.required).and_then(|(name, span)| {
            let is_class = asked.input.is_none() && classes.contains(&span);
            let text = source.shown(span)?;
            let variant = is_class.then(|| crate::variant::recipe_arm_at(&source.lex, span.start)).flatten();
            Some(Value { name: if is_class { "class".into() } else { name }, text, variant })
        });
        Some(Code { text: source.expression(at).slice(text).to_owned(), value })
    };
    places.iter().map(read).collect()
}

/// One number, name, or constant such as `Overflow::Hidden`, which can be typed over without knowing
/// the code around it.
fn is_plain(code: &str) -> bool {
    !code.is_empty() && code.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | ':' | '-'))
}

impl Source<'_> {
    /// The value that can be typed over at token `at`, and what it is called.
    pub(crate) fn value(&self, at: usize, input: Option<&str>, required: &[String]) -> Option<(String, ByteSpan)> {
        let span = match input {
            Some(input) => return Some((input.to_owned(), self.input(at, input, required)?)),
            None if self.lex.is_string_lit(at) => return Some(("text".to_owned(), self.lex.span(at))),
            None => self.lex.span(at),
        };
        if let Some((name, value)) = self.named_at(span.start) {
            return Some((name.to_owned(), value));
        }
        let call = self.call(at).ok()?;
        let mut args = call.args.iter().flatten().filter_map(|arg| match arg {
            ViewArg::Positional { value, .. } => Some(value.span),
            ViewArg::Named { .. } => None,
        });
        // `Text("..", class: "..")`: only the string is the text.
        if call.path_segments.last().is_some_and(|name| name == "Text") {
            return Some(("text".to_owned(), args.next()?));
        }
        // `Card("Plans")` in `view!` is a component, and `gap(2.0)` a builder.
        match (call.path_segments.as_slice(), args.next(), args.next()) {
            ([name], Some(only), None) if self.element(call.path_span).is_none() => Some((name.clone(), only)),
            _ => None,
        }
    }

    /// Where the component at token `at`, or the argument or builder there, gives `input`.
    fn input(&self, at: usize, input: &str, required: &[String]) -> Option<ByteSpan> {
        if let Some((_, value)) = self.named_at(self.lex.tokens[at].start).filter(|(name, _)| *name == input) {
            return Some(value);
        }
        let call = self.call(at).ok()?;
        let only = |args: Option<&[ViewArg]>| match args {
            Some([arg]) => Some(arg.value().span),
            _ => None,
        };
        if is_named(&call, input) {
            return only(call.args.as_deref());
        }
        self.given(&call, input, required).ok()?
    }

    /// How a tool shows the value `span`. `None` when it is calculated.
    pub(crate) fn shown(&self, span: ByteSpan) -> Option<String> {
        let code = span.slice(self.src());
        if self.string_in(span).is_err() {
            return is_plain(code).then(|| code.to_owned());
        }
        let text = unescape_rust_string(code, code.starts_with('r')).ok()?;
        if !self.is_interpolated(span) {
            return Some(text);
        }
        match analyze_unescaped_template(&text).ok()? {
            StringAnalysis::Static(text) => Some(text),
            StringAnalysis::Dynamic(_) => Some(text),
        }
    }

    /// Whether the string `span` has expressions in it.
    pub(crate) fn has_expressions(&self, span: ByteSpan) -> bool {
        let code = span.slice(self.src());
        let text = unescape_rust_string(code, code.starts_with('r')).ok().filter(|_| self.is_interpolated(span));
        text.is_some_and(|text| matches!(analyze_unescaped_template(&text), Ok(StringAnalysis::Dynamic(_))))
    }

    /// The code that starts at token `at`: a string, a call, a named argument with its value, or what
    /// comes before the next `,` or `;`.
    fn expression(&self, at: usize) -> ByteSpan {
        let start = self.lex.span(at);
        if self.lex.is_string_lit(at) {
            return start;
        }
        if let Ok(arg @ ViewArg::Named { .. }) = parse_arg(&self.lex, at) {
            return ByteSpan::new(start.start, arg.value().span.end);
        }
        if let Ok(call) = self.call(at) {
            return ByteSpan::new(start.start, self.end(&call));
        }
        let ends = |token: usize| {
            matches!(self.lex.punct_byte(token), Some(b',' | b';' | b')' | b']' | b'}')) || self.lex.is_punct(token, b'{')
        };
        let mut last = at;
        while last + 1 < self.lex.len() && !ends(last + 1) {
            last = self.lex.step_over(last + 1) - 1;
        }
        ByteSpan::new(start.start, self.lex.span(last).end)
    }
}
