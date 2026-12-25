//! Rust source to [`Expr`].

use core::fmt;

use proc_macro2::{TokenStream, TokenTree};

use crate::program::{Expr, Field, Step, ENV, STYLE, THEME};

/// Why something has no [`Expr`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompileError {
    /// It does not mean anything: an unknown class, or no Rust.
    Invalid(String),
    /// It is valid, but only the compiler can carry it out.
    NeedsBuild(String),
}

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(why) => f.write_str(why),
            Self::NeedsBuild(what) => write!(f, "`{what}` needs a build"),
        }
    }
}

impl std::error::Error for CompileError {}

/// The program that sets `classes`, as `tw!`, `class: ".."` and `recipe!` do.
///
/// ```rust
/// use nativeview_style_live::{class_program, CompileError};
///
/// assert!(class_program("p-4 hover:bg-primary").is_ok());
/// assert!(matches!(class_program("p-four"), Err(CompileError::Invalid(_))));
/// ```
pub fn class_program(classes: &str) -> Result<Expr, CompileError> {
    let code = nativeview_style_lower::class_statements(classes).map_err(invalid)?;
    let block: syn::Block = syn::parse2(quote::quote! { { #code } }).map_err(invalid)?;
    statements(&block)
}

/// The program that runs one builder on the style: `call` is what stands behind the dot, such as
/// `padding(8.0)`.
///
/// ```rust
/// use nativeview_style_live::{call_program, CompileError};
///
/// assert!(call_program("padding(8.0)").is_ok());
/// assert!(matches!(call_program("padding(width * 2.0)"), Err(CompileError::NeedsBuild(_))));
/// ```
pub fn call_program(call: &str) -> Result<Expr, CompileError> {
    without_suffix(call)?;
    let call = syn::parse_str::<syn::Expr>(&format!("{STYLE}.{call}")).map_err(invalid)?;
    let syn::Expr::MethodCall(_) = call else {
        return Err(CompileError::Invalid(format!("`{}` is no call", source_of(&call))));
    };
    without_unknown(Expr::Set(STYLE.into(), Box::new(expr(&call)?)), &[STYLE, THEME, ENV])
}

/// The program that calculates `value`, such as `12.0` or `Length::percent(50.0)`.
///
/// ```rust
/// use nativeview_style_live::{value_program, CompileError, Expr};
///
/// assert_eq!(value_program("12.0"), Ok(Expr::Float(12.0)));
/// assert!(matches!(value_program("width * 2.0"), Err(CompileError::NeedsBuild(_))));
/// ```
pub fn value_program(value: &str) -> Result<Expr, CompileError> {
    without_suffix(value)?;
    without_unknown(expr(&syn::parse_str(value).map_err(invalid)?)?, &[])
}

/// A number has the type of the place it stands in. `2u8` names another one, and only the compiler
/// can say whether it fits.
fn without_suffix(source: &str) -> Result<(), CompileError> {
    fn has_suffix(tokens: TokenStream) -> bool {
        tokens.into_iter().any(|token| match token {
            TokenTree::Group(group) => has_suffix(group.stream()),
            TokenTree::Literal(literal) => match syn::Lit::new(literal) {
                syn::Lit::Int(v) => !matches!(v.suffix(), "" | "f32"),
                syn::Lit::Float(v) => !matches!(v.suffix(), "" | "f32"),
                _ => false,
            },
            _ => false,
        })
    }
    // What is no Rust is found by the parser.
    let has_suffix = source.parse().is_ok_and(has_suffix);
    if has_suffix { Err(CompileError::NeedsBuild(source.into())) } else { Ok(()) }
}

/// `program`, when it uses no variable besides the `known` ones and its own.
fn without_unknown(program: Expr, known: &[&str]) -> Result<Expr, CompileError> {
    let unknown = unknown_variable(&program, &mut known.to_vec()).map(str::to_owned);
    unknown.map_or(Ok(program), |name| Err(CompileError::NeedsBuild(name)))
}

/// A variable of the code around, which only the compiler knows. `known` are those of the program.
fn unknown_variable<'a>(program: &'a Expr, known: &mut Vec<&'a str>) -> Option<&'a str> {
    let outside = known.len();
    let parts: Vec<&Expr> = match program {
        Expr::Bool(_) | Expr::Int(_) | Expr::Float(_) | Expr::Str(_) | Expr::Const(_) | Expr::Var(_) => Vec::new(),
        Expr::Call(_, parts) | Expr::List(parts) | Expr::Block(parts) => parts.iter().collect(),
        Expr::Chain(on, steps) => {
            core::iter::once(&**on).chain(steps.iter().flat_map(|step| &step.args)).collect()
        }
        Expr::Record(_, fields) => fields.iter().map(|field| &field.value).collect(),
        Expr::If(condition, then, otherwise) => vec![&**condition, &**then, &**otherwise],
        Expr::Let(_, value) | Expr::Set(_, value) => vec![&**value],
    };
    let unknown = parts.into_iter().find_map(|part| unknown_variable(part, known));
    match program {
        Expr::Var(name) | Expr::Set(name, _) if unknown.is_none() => {
            return (!known.contains(&name.as_str())).then_some(name.as_str());
        }
        Expr::Let(name, _) => known.push(name),
        // What a block declares ends with it.
        Expr::Block(_) => known.truncate(outside),
        _ => {}
    }
    unknown
}

fn invalid(error: syn::Error) -> CompileError {
    CompileError::Invalid(error.to_string())
}

/// `node` as it stands in the source, or as tokens when it has none.
fn source_of(node: &(impl syn::spanned::Spanned + quote::ToTokens)) -> String {
    node.span().source_text().unwrap_or_else(|| node.to_token_stream().to_string())
}

fn needs_build<T>(node: &(impl syn::spanned::Spanned + quote::ToTokens)) -> Result<T, CompileError> {
    Err(CompileError::NeedsBuild(source_of(node)))
}

fn boxed(e: &syn::Expr) -> Result<Box<Expr>, CompileError> {
    expr(e).map(Box::new)
}

fn all<'a>(exprs: impl IntoIterator<Item = &'a syn::Expr>) -> Result<Vec<Expr>, CompileError> {
    exprs.into_iter().map(expr).collect()
}

/// Type and item (`Overflow::Hidden`), or only the type of a record. A function outside of a type
/// keeps its module. `<T as Default>::default` is `T::default`, and `Some` is `Option::Some`.
fn name_of(path: &syn::ExprPath) -> Result<String, CompileError> {
    let mut names: Vec<String> = path.path.segments.iter().map(|s| s.ident.to_string()).collect();
    if let Some(of) = &path.qself {
        let syn::Type::Path(of) = &*of.ty else {
            return needs_build(path);
        };
        let of = of.path.segments.last().map(|s| s.ident.to_string());
        names = of.into_iter().chain(names.pop()).collect();
    }
    let mut names = names.split_off(names.len().saturating_sub(2));
    let is_module = |name: &str| !name.starts_with(char::is_uppercase);
    match &*names {
        [name] if name == "Some" || name == "None" => names.insert(0, "Option".into()),
        [module, item] if is_module(module) && !is_module(item) => drop(names.remove(0)),
        _ => {}
    }
    Ok(names.join("::"))
}

fn ident_of(pattern: &syn::Pat) -> Result<String, CompileError> {
    match pattern {
        syn::Pat::Ident(p) if p.subpat.is_none() && p.by_ref.is_none() => Ok(p.ident.to_string()),
        syn::Pat::Type(p) => ident_of(&p.pat),
        other => needs_build(other),
    }
}

fn literal(lit: &syn::Lit) -> Result<Expr, CompileError> {
    Ok(match lit {
        syn::Lit::Bool(v) => Expr::Bool(v.value),
        syn::Lit::Str(v) => Expr::Str(v.value()),
        syn::Lit::Float(v) => Expr::Float(v.base10_parse().map_err(invalid)?),
        // `4f32` is an integer to the lexer.
        syn::Lit::Int(v) if v.suffix().starts_with('f') => Expr::Float(v.base10_parse().map_err(invalid)?),
        syn::Lit::Int(v) => Expr::Int(v.base10_parse().map_err(invalid)?),
        other => return needs_build(other),
    })
}

/// `on.name(args)`, in the chain that `on` is already.
fn step(on: Expr, name: &str, args: Vec<Expr>) -> Expr {
    let step = Step { name: name.into(), args };
    match on {
        Expr::Chain(first, mut steps) => {
            steps.push(step);
            Expr::Chain(first, steps)
        }
        first => Expr::Chain(Box::new(first), vec![step]),
    }
}

fn expr(e: &syn::Expr) -> Result<Expr, CompileError> {
    match e {
        syn::Expr::Lit(e) => literal(&e.lit),
        syn::Expr::Path(e) => {
            let variable = e.qself.is_none() && e.path.get_ident().is_some_and(|name| {
                name.to_string().starts_with(|c: char| c == '_' || c.is_lowercase())
            });
            name_of(e).map(if variable { Expr::Var } else { Expr::Const })
        }
        syn::Expr::Paren(e) => expr(&e.expr),
        syn::Expr::Group(e) => expr(&e.expr),
        // A value here is never moved out of its variable, so a borrow of it is the value.
        syn::Expr::Reference(e) if e.mutability.is_none() => expr(&e.expr),
        syn::Expr::Call(e) => match &*e.func {
            syn::Expr::Path(function) => Ok(Expr::Call(name_of(function)?, all(&e.args)?)),
            _ => needs_build(e),
        },
        syn::Expr::MethodCall(_) | syn::Expr::Field(_) => chain(e),
        syn::Expr::Struct(e) if e.rest.is_none() => {
            let name = name_of(&syn::ExprPath { attrs: Vec::new(), qself: e.qself.clone(), path: e.path.clone() })?;
            let fields = e.fields.iter().map(|f| match &f.member {
                syn::Member::Named(name) => Ok(Field { name: name.to_string(), value: expr(&f.expr)? }),
                syn::Member::Unnamed(_) => needs_build(e),
            });
            Ok(Expr::Record(name, fields.collect::<Result<_, _>>()?))
        }
        syn::Expr::Array(e) => all(&e.elems).map(Expr::List),
        syn::Expr::Unary(e) => match e.op {
            syn::UnOp::Neg(_) => Ok(match expr(&e.expr)? {
                Expr::Float(v) => Expr::Float(-v),
                Expr::Int(v) => Expr::Int(-v),
                other => step(other, "neg", Vec::new()),
            }),
            syn::UnOp::Not(_) => Ok(step(expr(&e.expr)?, "not", Vec::new())),
            _ => needs_build(e),
        },
        syn::Expr::Binary(e) => {
            let operator = match e.op {
                syn::BinOp::And(_) => {
                    return Ok(Expr::If(boxed(&e.left)?, boxed(&e.right)?, Box::new(Expr::Bool(false))));
                }
                syn::BinOp::BitOr(_) => "bitor",
                syn::BinOp::Add(_) => "add",
                syn::BinOp::Mul(_) => "mul",
                syn::BinOp::Div(_) => "div",
                _ => return needs_build(e),
            };
            Ok(step(expr(&e.left)?, operator, vec![expr(&e.right)?]))
        }
        syn::Expr::Macro(e) if e.mac.path.segments.last().is_some_and(|s| s.ident == "matches") => {
            let parse = |input: syn::parse::ParseStream<'_>| {
                let value: syn::Expr = input.parse()?;
                input.parse::<syn::Token![,]>()?;
                Ok((value, input.parse::<syn::ExprPath>()?))
            };
            let (value, variant) = e.mac.parse_body_with(parse).map_err(invalid)?;
            Ok(step(expr(&value)?, "eq", vec![Expr::Const(name_of(&variant)?)]))
        }
        syn::Expr::Macro(e) if e.mac.path.is_ident("vec") => {
            let items = syn::punctuated::Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated;
            Ok(Expr::List(all(&e.mac.parse_body_with(items).map_err(invalid)?)?))
        }
        syn::Expr::If(e) => {
            let otherwise = match &e.else_branch {
                Some((_, otherwise)) => boxed(otherwise)?,
                None => Box::new(Expr::Block(Vec::new())),
            };
            Ok(Expr::If(boxed(&e.cond)?, Box::new(statements(&e.then_branch)?), otherwise))
        }
        syn::Expr::Block(e) if e.label.is_none() => statements(&e.block),
        // Nothing here has a side effect, so `unwrap_or_else(|| a)` may as well know `a` at once.
        syn::Expr::Closure(e) if e.inputs.is_empty() => expr(&e.body),
        syn::Expr::Assign(e) => match expr(&e.left)? {
            Expr::Var(name) => Ok(Expr::Set(name, boxed(&e.right)?)),
            _ => needs_build(e),
        },
        other => needs_build(other),
    }
}

/// `a.b(c).d`. Walks down the chain without recursion: a style can have a hundred calls.
fn chain(e: &syn::Expr) -> Result<Expr, CompileError> {
    let (mut steps, mut on) = (Vec::new(), e);
    loop {
        on = match on {
            syn::Expr::MethodCall(e) if e.turbofish.is_none() => {
                steps.push(call(e)?);
                &e.receiver
            }
            syn::Expr::Field(syn::ExprField { base, member, .. }) => {
                let name = match member {
                    syn::Member::Named(name) => name.to_string(),
                    syn::Member::Unnamed(index) => index.index.to_string(),
                };
                steps.push(Step { name, args: Vec::new() });
                base
            }
            syn::Expr::MethodCall(_) => return needs_build(on),
            first => {
                let first = expr(first)?;
                return Ok(steps.into_iter().rev().fold(first, |on, s| step(on, &s.name, s.args)));
            }
        };
    }
}

/// `when_with(on, |patch| ..)` is `when(on, ..)` with what the closure makes of an empty patch. All
/// builders that take a closure are named like this.
fn call(e: &syn::ExprMethodCall) -> Result<Step, CompileError> {
    let name = e.method.to_string();
    let Some((syn::Expr::Closure(build), without)) = e.args.last().zip(name.strip_suffix("_with")) else {
        return Ok(Step { args: all(&e.args)?, name });
    };
    if build.inputs.len() != 1 {
        return needs_build(e);
    }
    let mut args = all(e.args.iter().take(e.args.len() - 1))?;
    let empty = Expr::Call("PendingStylePatch::new".into(), Vec::new());
    let body = expr(&build.body)?;
    args.push(Expr::Block(vec![Expr::Let(ident_of(&build.inputs[0])?, Box::new(empty)), body]));
    Ok(Step { name: without.into(), args })
}

fn statements(block: &syn::Block) -> Result<Expr, CompileError> {
    let mut out = Vec::with_capacity(block.stmts.len());
    for (i, statement) in block.stmts.iter().enumerate() {
        match statement {
            syn::Stmt::Local(l) => match &l.init {
                Some(init) if init.diverge.is_none() => {
                    out.push(Expr::Let(ident_of(&l.pat)?, boxed(&init.expr)?));
                }
                _ => return needs_build(l),
            },
            syn::Stmt::Expr(e, semicolon) => {
                out.push(expr(e)?);
                // `a;` has no value, unlike a block that ends with `a`.
                if semicolon.is_some() && i + 1 == block.stmts.len() {
                    out.push(Expr::Block(Vec::new()));
                }
            }
            // `use` in generated code brings in traits, which names here do not need.
            syn::Stmt::Item(syn::Item::Use(_)) => {}
            other => return needs_build(other),
        }
    }
    // A block of one expression is that expression.
    match out.as_slice() {
        [only] if !matches!(only, Expr::Let(..)) => Ok(out.remove(0)),
        _ => Ok(Expr::Block(out)),
    }
}
