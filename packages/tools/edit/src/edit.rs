//! What can be changed at a place, and which bytes that changes.

use std::fmt;
use std::ops::Range;
use std::path::PathBuf;

use nativeview_view_syntax::{
    InterpPart, InterpSlotKind, LexTables, StringAnalysis, SyntaxError, ViewArg,
    analyze_unescaped_template, parse_arg,
};

use crate::change::{Change, Patch, join_touching};
use crate::literal;
use crate::source::{Source, first_line, is_named};

/// A change of the thing at a place in the source.
///
/// A place is where something starts, the way the compiler reports it: an element or component, a
/// builder or modifier call, a named argument, or a string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Edit {
    /// Changes the classes of a class string. The first removed class makes room for the first added
    /// one, and so on, so a class that only changes its value stays where it is. The others are taken
    /// out, or added at the end.
    Classes {
        /// Classes that are in the string.
        remove: Vec<String>,
        /// Classes to add.
        add: Vec<String>,
    },
    /// Shows another text: the string at the place, or the first argument of `Text(..)`.
    Text(String),
    /// Types `text` over the value that [`read`](crate::read) shows. It is written the way the value
    /// is: inside of the quotes of a string, and otherwise as a Rust expression. In a text that has
    /// expressions in it, `{count}` is one.
    Type {
        /// The input of the component at the place, or `None` for what stands there itself.
        input: Option<String>,
        /// What was typed.
        text: String,
    },
    /// Gives an input. An input that is not given yet is added the way the others are written.
    Set {
        /// Which input.
        input: Input,
        /// A Rust expression.
        value: String,
    },
    /// Takes an input away, so it has its default again.
    Unset(String),
}

/// An input of a call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// `title` in `Card(title: "A")` and in `Card::builder().title("A")`.
    Named(String),
    /// By position, from 0: the number in `padding(4.0)`.
    At(usize),
    /// The value of the named argument at the place.
    Value,
}

/// Why an edit was not made. The source is unchanged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    /// The source is not Rust, for example in the middle of typing.
    Syntax(String),
    /// Nothing that can be edited starts at the place.
    NoCode,
    /// The place holds a calculation instead of a text that can be replaced.
    NotLiteral(String),
    /// The class is not in the string.
    NoClass(String),
    /// The class has a character that cannot be in a class.
    BadClass(String),
    /// The call has no such input.
    NoInput(String),
    /// The value is not one Rust expression.
    BadValue(String),
    /// The targeted file is not tracked in the project.
    MissingFile(PathBuf),
    /// A file being created already exists in the project.
    FileExists(PathBuf),
    /// A patch's byte ranges do not fit the current file contents.
    InvalidPatch(PathBuf),
    /// A variant could not be derived or added for the target component.
    Variant(String),
    /// A structural view edit (`Insert`, `Remove`, `Move`, `Wrap`, `Unwrap`, `ExtractComponent`)
    /// could not be performed cleanly.
    Structure(String),
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Syntax(why) => write!(f, "the file cannot be read: {why}"),
            Self::NoCode => f.write_str("there is nothing to edit at this place"),
            Self::NotLiteral(code) => write!(
                f,
                "`{code}` is calculated, so it has to be changed in the code"
            ),
            Self::NoClass(class) => write!(f, "there is no class `{class}` at this place"),
            Self::BadClass(class) => write!(f, "`{class}` is not one class"),
            Self::NoInput(name) => write!(f, "`{name}` is not given at this place"),
            Self::BadValue(value) => write!(f, "`{value}` is not one value"),
            Self::MissingFile(path) => write!(f, "`{}` is not in the project", path.display()),
            Self::FileExists(path) => {
                write!(f, "`{}` already exists in the project", path.display())
            }
            Self::InvalidPatch(path) => write!(f, "the patch does not fit `{}`", path.display()),
            Self::Variant(why) => f.write_str(why),
            Self::Structure(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for EditError {}

/// The bytes that `edit` changes at `offset` of `text`.
///
/// `required` names the inputs of the component at the place that `new` takes by position.
pub(crate) fn patch(
    text: &str,
    offset: usize,
    required: &[String],
    edit: &Edit,
) -> Result<Patch, EditError> {
    let tables = LexTables::tokenize(text)
        .map_err(|e| EditError::Syntax(SyntaxError::from(e).to_string()))?;
    let source = Source::new(tables.lex(text));
    let at = source
        .lex
        .tokens
        .binary_search_by_key(&offset, |t| t.start)
        .map_err(|_| EditError::NoCode)?;
    let mut changes = match edit {
        Edit::Classes { remove, add } => classes(&source, source.string(at)?, remove, add)?,
        Edit::Text(text) => source.write_text(source.string(at)?, text),
        Edit::Type { input, text } => {
            let (_, span) = source
                .value(at, input.as_deref(), required)
                .ok_or(EditError::NoCode)?;
            source
                .shown(span)
                .ok_or_else(|| EditError::NotLiteral(first_line(span.slice(source.src()))))?;
            match source.string_in(span) {
                Ok(token) if source.has_expressions(span) => {
                    check_template(text)?;
                    source.write_string(token, text)
                }
                Ok(token) => source.write_text(token, text),
                Err(_) => {
                    check_value(text)?;
                    vec![Change::new(span.start..span.end, text)]
                }
            }
        }
        Edit::Set { input, value } => {
            check_value(value)?;
            source.set(at, input, value, required)?
        }
        Edit::Unset(name) => source.unset(at, name)?,
    };
    changes.retain(|c| text[c.range.clone()] != c.with);
    Ok(Patch::new(changes))
}

/// The name of what is made at `offset`, when some of its inputs are given by position there and
/// `input` is not given by name: it may be one of them.
///
/// ```rust
/// assert_eq!(nativeview_edit::made_by_position("Card::new(\"Plans\")", 0, "title").as_deref(), Some("Card"));
/// assert_eq!(nativeview_edit::made_by_position("Card::new(\"Plans\").wide(true)", 0, "wide"), None);
/// ```
pub fn made_by_position(text: &str, offset: usize, input: &str) -> Option<String> {
    let tables = LexTables::tokenize(text).ok()?;
    let source = Source::new(tables.lex(text));
    let at = source
        .lex
        .tokens
        .binary_search_by_key(&offset, |t| t.start)
        .ok()?;
    let call = source.call(at).ok()?;
    let is_positional = |arg: &ViewArg| matches!(arg, ViewArg::Positional { .. });
    if !call.args.iter().flatten().any(is_positional) {
        return None;
    }
    let name = match source.element(call.path_span) {
        Some(element) if source.named(element, input).is_some() => return None,
        Some(_) => call.path_segments.last(),
        None if source
            .chain(source.end(&call))
            .iter()
            .any(|m| is_named(&m.call, input)) =>
        {
            return None;
        }
        None => match call.path_segments.as_slice() {
            [.., name, new] if new == "new" => Some(name),
            _ => None,
        },
    };
    name.cloned()
}

fn is_expression(code: &str) -> bool {
    // `let` is only one in a condition.
    syn::parse_str::<syn::Expr>(code).is_ok_and(|expr| !matches!(expr, syn::Expr::Let(_)))
}

/// `value` has to be one expression, whatever stands behind it.
pub(crate) fn check_value(value: &str) -> Result<(), EditError> {
    let is_one = || {
        if !is_expression(value) {
            return None;
        }
        let tables = LexTables::tokenize(value).ok()?;
        let lex = tables.lex(value);
        // A comment could swallow what follows.
        let mut end = 0;
        for token in lex.tokens {
            if !value[end..token.start].trim().is_empty() {
                return None;
            }
            end = token.end;
        }
        // `view!` has to find the same end.
        let arg = parse_arg(&lex, 0).ok()?;
        let is_whole =
            arg.attrs().is_empty() && arg.value().span.end == end && value[end..].trim().is_empty();
        (is_whole && matches!(arg, ViewArg::Positional { .. })).then_some(())
    };
    is_one().ok_or_else(|| EditError::BadValue(value.to_owned()))
}

/// `text` has to be one that `view!` takes, with an expression in each pair of braces.
fn check_template(text: &str) -> Result<(), EditError> {
    let is_valid = |part: &InterpPart| match part {
        InterpPart::Literal(_) => true,
        InterpPart::Expr(slot) => {
            slot.kind != InterpSlotKind::Positional && is_expression(&slot.expr)
        }
    };
    match analyze_unescaped_template(text) {
        Ok(StringAnalysis::Static(_)) => Ok(()),
        Ok(StringAnalysis::Dynamic(text)) if text.parts.iter().all(is_valid) => Ok(()),
        _ => Err(EditError::BadValue(text.to_owned())),
    }
}

/// Swaps, removes and adds classes in the string `token`.
fn classes(
    source: &Source<'_>,
    token: usize,
    remove: &[String],
    add: &[String],
) -> Result<Vec<Change>, EditError> {
    for class in add {
        if class.is_empty()
            || class.contains(|c: char| {
                c.is_whitespace() || c.is_control() || matches!(c, '"' | '\\' | '{' | '}')
            })
        {
            return Err(EditError::BadClass(class.clone()));
        }
    }
    let literal = source.lex.text(token);
    let words = literal::words(literal).ok_or_else(|| EditError::NotLiteral(literal.to_owned()))?;
    if words.iter().any(|word| word.text.contains(['{', '}'])) {
        return Err(EditError::NotLiteral(literal.to_owned()));
    }
    let start = source.lex.tokens[token].start;
    let at = |range: Range<usize>| start + range.start..start + range.end;
    let mut found: Vec<usize> = Vec::new();
    for class in remove {
        // A class that is there twice counts where it wins: the last time.
        let word = (0..words.len())
            .rev()
            .find(|i| words[*i].text == *class && !found.contains(i));
        found.push(word.ok_or_else(|| EditError::NoClass(class.clone()))?);
    }
    let mut changes: Vec<Change> = found
        .iter()
        .zip(add)
        .map(|(&word, class)| Change::new(at(words[word].range.clone()), class))
        .collect();
    let mut gone = found.split_off(add.len().min(found.len()));
    gone.sort_unstable();
    let inside = literal::content(literal);
    for run in gone.chunk_by(|a, b| a + 1 == *b) {
        let (first, last) = (run[0], run[run.len() - 1]);
        // With the space in front of them, or behind them when nothing is in front.
        let range = match (first.checked_sub(1), words.get(last + 1)) {
            (Some(before), _) => words[before].range.end..words[last].range.end,
            (None, Some(next)) => words[first].range.start..next.range.start,
            (None, None) => words[first].range.start..inside.end,
        };
        changes.push(Change::new(at(range), ""));
    }
    let new = add[remove.len().min(add.len())..].join(" ");
    if !new.is_empty() {
        let (end, gap) = words
            .last()
            .map_or((inside.start, ""), |last| (last.range.end, " "));
        changes.push(Change::new(at(end..end), format!("{gap}{new}")));
    }
    Ok(join_touching(changes))
}
