//! Carries out an [`Expr`].

mod table;
mod value;

use core::fmt;
use std::sync::LazyLock;

use nativeview_style::{StyleEnv, ThemeValues, TypedStyle};

use crate::program::{Code, Expr, Step, ENV, STYLE, THEME};
use table::Around;
use value::{Args, Value};

/// Why a program cannot be carried out: it names something this build does not have, or calls it
/// with something else than it takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunError(String);

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RunError {}

impl Expr {
    /// `style` after this program ran on it.
    pub fn apply(
        &self,
        style: TypedStyle,
        theme: &ThemeValues,
        env: &StyleEnv,
    ) -> Result<TypedStyle, RunError> {
        self.run(style, theme, env, false)
    }

    /// Whether this program can be carried out here, whatever the theme, the platform and the
    /// direction are: every branch is tried, also the one that is not taken now.
    pub fn check(&self) -> Result<(), RunError> {
        self.run(TypedStyle::new(), &ThemeValues::light(), &StyleEnv::default(), true).map(drop)
    }

    fn run(
        &self,
        style: TypedStyle,
        theme: &ThemeValues,
        env: &StyleEnv,
        every_branch: bool,
    ) -> Result<TypedStyle, RunError> {
        let mut run = Run {
            around: Around { theme, env },
            variables: vec![(THEME, Value::Theme), (ENV, Value::Env), (STYLE, style.into())],
            every_branch,
        };
        run.value(self)?;
        Args::new(vec![run.take(STYLE)?]).next()
    }

    /// The value of this program as a `T`: a number, a text, or one of the types that a style can
    /// name, also as an `Option`.
    pub fn value<T: 'static>(&self) -> Result<T, RunError> {
        value::into_type(self.calculate(false)?)
    }

    fn calculate(&self, every_branch: bool) -> Result<Value, RunError> {
        static NOWHERE: LazyLock<(ThemeValues, StyleEnv)> = LazyLock::new(Default::default);
        let around = Around { theme: &NOWHERE.0, env: &NOWHERE.1 };
        Run { around, variables: Vec::new(), every_branch }.value(self)
    }
}

impl Code {
    /// Whether this can be carried out here. An app that cannot is built again.
    pub fn check(&self) -> Result<(), RunError> {
        match self {
            Self::Style(program) => program.check(),
            Self::Value(program) => program.calculate(true).map(drop),
            Self::Text(_) => Ok(()),
            Self::Template(tpl) => {
                tpl.check_structure()
                    .map_err(|err| RunError(err.to_string()))?;
                for style in &tpl.styles {
                    style.check()?;
                }
                for (_, expr) in &tpl.props {
                    expr.calculate(true)?;
                }
                Ok(())
            }
        }
    }
}

struct Run<'a> {
    around: Around<'a>,
    /// Innermost last.
    variables: Vec<(&'a str, Value)>,
    /// Runs both branches of a condition, to see whether they can be carried out.
    every_branch: bool,
}

impl<'a> Run<'a> {
    fn value(&mut self, expr: &'a Expr) -> Result<Value, RunError> {
        Ok(match expr {
            Expr::Bool(v) => Value::Bool(*v),
            Expr::Int(v) => Value::Int(*v),
            Expr::Float(v) => Value::Float(*v),
            Expr::Str(v) => Value::Str(v.clone()),
            Expr::Var(name) => self.take(name)?,
            Expr::Const(path) => self.call(path, Vec::new())?,
            Expr::Call(path, args) => {
                let args = self.values(args)?;
                self.call(path, args)?
            }
            Expr::Chain(first, steps) => {
                let mut value = self.value(first)?;
                for Step { name, args } in steps {
                    // Every value here can be cloned, and a name reads a copy of it already.
                    if name == "clone" {
                        continue;
                    }
                    let mut all = Vec::with_capacity(args.len() + 1);
                    let kind = value.kind();
                    all.push(value);
                    for arg in args {
                        all.push(self.value(arg)?);
                    }
                    value = table::call(kind, name, &self.around, all)?;
                }
                value
            }
            Expr::Record(name, fields) => {
                let fields = fields.iter().map(|f| Ok((f.name.as_str(), self.value(&f.value)?)));
                let fields = fields.collect::<Result<Vec<_>, RunError>>()?;
                table::record(name, fields)?
            }
            Expr::List(items) => Value::List(self.values(items)?),
            Expr::If(condition, then, otherwise) => {
                let (taken, other) = match self.value(condition)? {
                    Value::Bool(true) => (then, otherwise),
                    Value::Bool(false) => (otherwise, then),
                    other => return Err(value::unexpected("bool", &other)),
                };
                if self.every_branch {
                    let before = self.variables.clone();
                    self.value(other)?;
                    self.variables = before;
                }
                self.value(taken)?
            }
            Expr::Block(steps) => {
                let outside = self.variables.len();
                let mut last = Value::Unit;
                for step in steps {
                    last = self.value(step)?;
                }
                self.variables.truncate(outside);
                last
            }
            Expr::Let(name, value) => {
                let value = self.value(value)?;
                self.variables.push((name, value));
                Value::Unit
            }
            Expr::Set(name, value) => {
                let value = self.value(value)?;
                *self.variable(name)? = value;
                Value::Unit
            }
        })
    }

    fn values(&mut self, exprs: &'a [Expr]) -> Result<Vec<Value>, RunError> {
        exprs.iter().map(|e| self.value(e)).collect()
    }

    /// `Type::name` with `args`.
    fn call(&self, path: &str, args: Vec<Value>) -> Result<Value, RunError> {
        let (owner, name) = path.split_once("::").unwrap_or(("", path));
        table::call(owner, name, &self.around, args)
    }

    fn variable(&mut self, name: &str) -> Result<&mut Value, RunError> {
        let found = self.variables.iter_mut().rev().find(|(n, _)| *n == name);
        found.map(|(_, value)| value).ok_or_else(|| RunError(format!("there is no variable `{name}`")))
    }

    /// The value of a variable. A style is moved, as in Rust: nothing reads it again before it is
    /// set, and it is large.
    fn take(&mut self, name: &str) -> Result<Value, RunError> {
        let value = self.variable(name)?;
        Ok(match value {
            Value::TypedStyle(_) | Value::PendingStylePatch(_) => core::mem::replace(value, Value::Unit),
            _ => value.clone(),
        })
    }
}
