//! Everything a program can name.
//!
//! `Type::name` is a constant, a variant, a function, or a method that takes the value first. All of
//! them are functions here, listed by type.

mod builders;
#[cfg(test)]
mod tests;
mod types;

use std::collections::HashMap;
use std::sync::LazyLock;

use nativeview_style::{StyleEnv, ThemeValues};

use super::value::{Args, Value};
use super::RunError;

/// What a style depends on besides its own code.
pub(super) struct Around<'a> {
    pub(super) theme: &'a ThemeValues,
    pub(super) env: &'a StyleEnv,
}

type Run = fn(&Around<'_>, &mut Args) -> Result<Value, RunError>;

struct Function {
    of: &'static str,
    name: &'static str,
    run: Run,
}

/// Lists functions by type. `const: A B;` are constants and variants without fields. `(_, _): a b;`
/// are functions with two arguments, whose types the compiler knows. It has to be told what a
/// generic one gets: `(_, String): font_family;`.
macro_rules! functions {
    ($($of:ident { $($args:tt: $($name:ident)+;)* })*) => {
        &[$($(&[$($crate::run::table::function!($of $args $name)),+],)*)*]
    };
}

macro_rules! function {
    ($of:ident const $name:ident) => {
        $crate::run::table::Function {
            of: stringify!($of),
            name: stringify!($name),
            run: |_, _| Ok($of::$name.into()),
        }
    };
    ($of:ident ($($arg:ty),*) $name:ident) => {
        $crate::run::table::Function {
            of: stringify!($of),
            name: stringify!($name),
            run: |_, _args| Ok($of::$name($(_args.next::<$arg>()?),*).into()),
        }
    };
}

use {function, functions};

type Names = HashMap<(&'static str, &'static str), Run>;

static FUNCTIONS: LazyLock<Names> = LazyLock::new(|| {
    let lists = [
        builders::OF_BOTH, builders::OF_ONE, builders::VALIDATED,
        types::CONSTANTS, types::FUNCTIONS, types::OTHERS,
    ];
    let listed = lists.into_iter().flatten().copied().flatten();
    listed.map(|f| ((f.of, f.name), f.run)).collect()
});

/// Other names of the same types: `pub type`, or `pub use .. as ..`.
const ALIASES: &[(&str, &str)] = &[
    ("AlignItems", "FlexAlign"),
    ("JustifyContent", "FlexJustify"),
    ("PositionMode", "Position"),
    ("Side", "SafeAreaEdge"),
    ("Style", "TypedStyle"),
];

/// Calls `of::name`.
pub(super) fn call(
    of: &str,
    name: &str,
    around: &Around<'_>,
    args: Vec<Value>,
) -> Result<Value, RunError> {
    let full = || if of.is_empty() { name.to_owned() } else { format!("{of}::{name}") };
    let listed = ALIASES.iter().find(|(alias, _)| *alias == of).map_or(of, |(_, listed)| listed);
    let run = FUNCTIONS.get(&(listed, name)).ok_or_else(|| RunError(format!("`{}` needs a build", full())))?;
    let mut args = Args::new(args);
    let result = run(around, &mut args).and_then(|value| args.end().map(|()| value));
    result.map_err(|RunError(why)| RunError(format!("`{}`: {why}", full())))
}

/// Makes `of { fields }`.
pub(super) fn record(of: &str, mut fields: Vec<(&str, Value)>) -> Result<Value, RunError> {
    let make = types::RECORDS.iter().find(|r| r.of == of);
    let make = make.ok_or_else(|| RunError(format!("`{of} {{ .. }}` needs a build")))?;
    let mut args = Vec::with_capacity(make.fields.len());
    for &name in make.fields {
        let at = fields.iter().position(|(n, _)| *n == name);
        let at = at.ok_or_else(|| RunError(format!("`{of}` needs `{name}`")))?;
        args.push(fields.swap_remove(at).1);
    }
    if let Some((extra, _)) = fields.first() {
        return Err(RunError(format!("`{of}` has no `{extra}`")));
    }
    (make.make)(&mut Args::new(args)).map_err(|RunError(why)| RunError(format!("`{of}`: {why}")))
}
