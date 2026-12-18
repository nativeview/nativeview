//! Errors, identifiers, types, and literals of the hybrid Rust spec frontend.

use proc_macro2::Span;
use syn::spanned::Spanned;
use syn::{
    Attribute, Expr, ExprLit, ExprUnary, GenericArgument, Ident, Lit, PathArguments, Type, UnOp,
};

use super::attrs;
use crate::error::SpecError;
use crate::schema::{HybridDefaultValue, HybridType};

/// Maximum type nesting (`Option<Vec<...>>`): lowered types and their recursive walks stay shallow.
const MAX_NESTING: usize = 128;

/// A parse error located at `span` (preserving both `Span` and 1-based line / column).
pub(super) fn error_at(span: Span, message: impl Into<String>) -> SpecError {
    SpecError::parse_at(span, message)
}

/// A `syn` error at its own location. `syn` reports "unexpected end of input" at the call site
/// (an empty span at offset 0), so that case is located at the end of `source` instead.
pub(super) fn syn_error(e: &syn::Error, source: &str) -> SpecError {
    let span = e.span();
    if !span.byte_range().is_empty() || span.byte_range().start > 0 {
        return error_at(span, e.to_string());
    }
    let line = source.lines().count().max(1);
    let column = source.lines().last().map_or(0, |l| l.chars().count()) + 1;
    SpecError::parse(line, column, e.to_string())
}

/// The identifier as written. Raw identifiers (`r#type`) are rejected: every target language
/// would need its own escaping for them.
pub(super) fn ident(i: &Ident) -> Result<String, SpecError> {
    let name = i.to_string();
    if name.starts_with("r#") {
        return Err(error_at(
            i.span(),
            format!("raw identifier `{name}` is not supported in hybrid specs"),
        ));
    }
    Ok(name)
}

/// Converts a Rust type from a hybrid spec into the hybrid IR.
pub(super) fn convert_type(ty: &Type) -> Result<HybridType, SpecError> {
    convert_at(ty, 0)
}

fn convert_at(ty: &Type, depth: usize) -> Result<HybridType, SpecError> {
    if depth >= MAX_NESTING {
        return Err(error_at(ty.span(), "maximum type nesting depth exceeded"));
    }
    let inner = |t: &Type| convert_at(t, depth + 1);
    match ty {
        Type::Tuple(t) if t.elems.is_empty() => Ok(HybridType::Void),
        Type::Paren(p) => inner(&p.elem),
        Type::Ptr(p) if p.mutability.is_some() => Ok(HybridType::MutPtr(Box::new(inner(&p.elem)?))),
        Type::Ptr(p) => Ok(HybridType::ConstPtr(Box::new(inner(&p.elem)?))),
        Type::Array(a) => Ok(HybridType::FixedArray {
            elem: Box::new(inner(&a.elem)?),
            len: array_len(&a.len)?,
        }),
        Type::Reference(r) => match r.elem.as_ref() {
            Type::Slice(s) => Ok(sequence(inner(&s.elem)?)),
            other => inner(other),
        },
        Type::Path(p) if p.qself.is_none() => {
            let segments = &p.path.segments;
            let Some(last) = segments.last() else {
                return Err(error_at(ty.span(), "empty type path"));
            };
            if let Some(s) = segments
                .iter()
                .rev()
                .skip(1)
                .find(|s| !s.arguments.is_none())
            {
                return Err(error_at(
                    s.arguments.span(),
                    "generic arguments are only supported on the last path segment",
                ));
            }
            let name = ident(&last.ident)?;
            let args = generic_types(&last.arguments)?;
            match (name.as_str(), args.as_slice()) {
                ("Option" | "Vec" | "Result" | "Box", []) => Err(error_at(
                    last.span(),
                    format!("`{name}` needs its type arguments"),
                )),
                (_, []) => Ok(scalar(&name)),
                ("Option", [t]) => Ok(HybridType::Optional(Box::new(inner(t)?))),
                ("Vec", [t]) => Ok(sequence(inner(t)?)),
                ("Box", [t]) => Ok(HybridType::Box(Box::new(inner(t)?))),
                ("Result", [ok, err]) => Ok(HybridType::Result {
                    ok: Box::new(inner(ok)?),
                    err: Box::new(inner(err)?),
                }),
                _ => Err(error_at(
                    last.span(),
                    format!("unsupported generic type '{name}<...>' in hybrid spec"),
                )),
            }
        }
        _ => Err(error_at(ty.span(), "unsupported type in hybrid spec")),
    }
}

/// `[u8]` / `Vec<u8>` are byte buffers; any other element is a sequence.
fn sequence(elem: HybridType) -> HybridType {
    match elem {
        HybridType::U8 => HybridType::Bytes,
        other => HybridType::Vec(Box::new(other)),
    }
}

fn scalar(name: &str) -> HybridType {
    match name {
        "c_void" => HybridType::Void,
        "bool" => HybridType::Bool,
        "u8" => HybridType::U8,
        "u16" => HybridType::U16,
        "usize" => HybridType::Usize,
        "i32" => HybridType::I32,
        "u32" => HybridType::U32,
        "i64" => HybridType::I64,
        "u64" => HybridType::U64,
        "f32" => HybridType::F32,
        "f64" => HybridType::F64,
        "String" | "str" => HybridType::String,
        "NvValue" => HybridType::Value,
        "NvModStatus" => HybridType::ModStatus,
        // Enums and handle aliases are resolved once every declaration is known.
        other => HybridType::Struct(other.to_owned()),
    }
}

/// The type arguments of `<...>`; `None` for a plain segment. Empty `<>` is an error.
fn generic_types(args: &PathArguments) -> Result<Vec<&Type>, SpecError> {
    match args {
        PathArguments::None => Ok(Vec::new()),
        PathArguments::AngleBracketed(a) if a.args.is_empty() => Err(error_at(
            a.span(),
            "empty `<>` is not a valid hybrid spec type",
        )),
        PathArguments::AngleBracketed(a) => a
            .args
            .iter()
            .map(|g| match g {
                GenericArgument::Type(t) => Ok(t),
                other => Err(error_at(
                    other.span(),
                    "only type arguments are supported in hybrid specs",
                )),
            })
            .collect(),
        PathArguments::Parenthesized(p) => Err(error_at(
            p.span(),
            "function-style type arguments are not supported",
        )),
    }
}

/// Rejects any attribute attached to an expression (especially `#[cfg]` / `#[cfg_attr]`),
/// recursing through unary/parenthesized/grouped wrappers so operands are checked too.
pub(super) fn reject_expr_attrs(expr: &Expr) -> Result<(), SpecError> {
    let expr_attrs: &[Attribute] = match expr {
        Expr::Array(e) => &e.attrs,
        Expr::Assign(e) => &e.attrs,
        Expr::Async(e) => &e.attrs,
        Expr::Await(e) => &e.attrs,
        Expr::Binary(e) => &e.attrs,
        Expr::Block(e) => &e.attrs,
        Expr::Break(e) => &e.attrs,
        Expr::Call(e) => &e.attrs,
        Expr::Cast(e) => &e.attrs,
        Expr::Closure(e) => &e.attrs,
        Expr::Const(e) => &e.attrs,
        Expr::Continue(e) => &e.attrs,
        Expr::Field(e) => &e.attrs,
        Expr::ForLoop(e) => &e.attrs,
        Expr::Group(e) => &e.attrs,
        Expr::If(e) => &e.attrs,
        Expr::Index(e) => &e.attrs,
        Expr::Infer(e) => &e.attrs,
        Expr::Let(e) => &e.attrs,
        Expr::Lit(e) => &e.attrs,
        Expr::Loop(e) => &e.attrs,
        Expr::Macro(e) => &e.attrs,
        Expr::Match(e) => &e.attrs,
        Expr::MethodCall(e) => &e.attrs,
        Expr::Paren(e) => &e.attrs,
        Expr::Path(e) => &e.attrs,
        Expr::Range(e) => &e.attrs,
        Expr::RawAddr(e) => &e.attrs,
        Expr::Reference(e) => &e.attrs,
        Expr::Repeat(e) => &e.attrs,
        Expr::Return(e) => &e.attrs,
        Expr::Struct(e) => &e.attrs,
        Expr::Try(e) => &e.attrs,
        Expr::TryBlock(e) => &e.attrs,
        Expr::Tuple(e) => &e.attrs,
        Expr::Unary(e) => &e.attrs,
        Expr::Unsafe(e) => &e.attrs,
        Expr::While(e) => &e.attrs,
        Expr::Yield(e) => &e.attrs,
        _ => &[],
    };
    if let Some(a) = expr_attrs.first() {
        attrs::reject_cfg(a)?;
        return Err(error_at(
            a.span(),
            "attributes on expressions are not supported in hybrid specs",
        ));
    }
    match expr {
        Expr::Unary(u) => reject_expr_attrs(&u.expr)?,
        Expr::Paren(p) => reject_expr_attrs(&p.expr)?,
        Expr::Group(g) => reject_expr_attrs(&g.expr)?,
        _ => {}
    }
    Ok(())
}

fn array_len(len: &Expr) -> Result<usize, SpecError> {
    reject_expr_attrs(len)?;
    match len {
        Expr::Lit(ExprLit {
            lit: Lit::Int(i), ..
        }) => i
            .base10_parse::<usize>()
            .map_err(|_| error_at(i.span(), "fixed array length exceeds usize::MAX")),
        other => Err(error_at(
            other.span(),
            "expected an integer literal fixed array length",
        )),
    }
}

/// An unsigned integer literal (`u64`; suffixes ignored), else a located error.
pub(super) fn unsigned(expr: &Expr, what: &str) -> Result<u64, SpecError> {
    reject_expr_attrs(expr)?;
    match expr {
        Expr::Lit(ExprLit {
            lit: Lit::Int(i), ..
        }) => i
            .base10_parse::<u64>()
            .map_err(|_| error_at(i.span(), format!("{what} is out of u64 range"))),
        other => Err(error_at(
            other.span(),
            format!("expected an unsigned integer for {what}"),
        )),
    }
}

/// An unsigned integer literal that must fit `u32`, located at the literal.
pub(super) fn unsigned_u32(expr: &Expr, what: &str) -> Result<u32, SpecError> {
    let value = unsigned(expr, what)?;
    u32::try_from(value)
        .map_err(|_| error_at(expr.span(), format!("{what} {value} exceeds u32::MAX")))
}

/// A signed integer literal (`i32` range, including negative `-N`), located at the expression.
pub(super) fn signed_i32(expr: &Expr, what: &str) -> Result<i64, SpecError> {
    reject_expr_attrs(expr)?;
    match expr {
        Expr::Lit(ExprLit {
            lit: Lit::Int(i), ..
        }) => {
            let v = i
                .base10_parse::<i64>()
                .map_err(|_| error_at(i.span(), format!("{what} is out of i32 range")))?;
            if v < i64::from(i32::MIN) || v > i64::from(i32::MAX) {
                return Err(error_at(
                    i.span(),
                    format!("{what} {v} does not fit `#[repr(i32)]`"),
                ));
            }
            Ok(v)
        }
        Expr::Unary(ExprUnary {
            op: UnOp::Neg(_),
            expr: operand,
            ..
        }) => match operand.as_ref() {
            Expr::Lit(ExprLit {
                lit: Lit::Int(i), ..
            }) => {
                let mag = i
                    .base10_parse::<u64>()
                    .map_err(|_| error_at(i.span(), format!("{what} is out of i32 range")))?;
                let v = if mag == i32::MIN.unsigned_abs() as u64 {
                    i64::from(i32::MIN)
                } else if mag <= i32::MAX as u64 {
                    -(mag as i64)
                } else {
                    return Err(error_at(
                        expr.span(),
                        format!("{what} -{mag} does not fit `#[repr(i32)]`"),
                    ));
                };
                Ok(v)
            }
            _ => Err(error_at(
                expr.span(),
                format!("expected a signed integer for {what}"),
            )),
        },
        other => Err(error_at(
            other.span(),
            format!("expected a signed integer for {what}"),
        )),
    }
}

/// `true` when the integer literal was written in hexadecimal (`0x...`), kept for emitted consts.
pub(super) fn is_hex(expr: &Expr) -> bool {
    matches!(expr, Expr::Lit(ExprLit { lit: Lit::Int(i), .. }) if i.to_string().starts_with("0x"))
}

/// A `#[prop(default = ...)]` value: bool, (negative) integer or finite float, string, `None`, or
/// `Enum::Variant`.
pub(super) fn default_value(expr: &Expr) -> Result<HybridDefaultValue, SpecError> {
    reject_expr_attrs(expr)?;
    let unsupported = || error_at(expr.span(), "unsupported #[prop(default = ...)] value");
    match expr {
        Expr::Lit(ExprLit { lit, .. }) => match lit {
            Lit::Bool(b) => Ok(HybridDefaultValue::Bool(b.value)),
            Lit::Str(s) => Ok(HybridDefaultValue::String(s.value())),
            Lit::Int(_) => unsigned(expr, "default").map(HybridDefaultValue::UInt),
            Lit::Float(f) => finite(f, 1.0),
            _ => Err(unsupported()),
        },
        Expr::Unary(ExprUnary {
            op: UnOp::Neg(_),
            expr: operand,
            ..
        }) => match operand.as_ref() {
            Expr::Lit(ExprLit {
                lit: Lit::Float(f), ..
            }) => finite(f, -1.0),
            Expr::Lit(ExprLit {
                lit: Lit::Int(i), ..
            }) => {
                let out_of_range = || error_at(i.span(), "integer literal out of i64 range");
                let magnitude = i.base10_parse::<u64>().map_err(|_| out_of_range())?;
                let value = if magnitude == i64::MIN.unsigned_abs() {
                    i64::MIN
                } else {
                    i64::try_from(magnitude)
                        .ok()
                        .and_then(i64::checked_neg)
                        .ok_or_else(out_of_range)?
                };
                Ok(HybridDefaultValue::Int(value))
            }
            _ => Err(unsupported()),
        },
        Expr::Path(p) if p.qself.is_none() => {
            if p.path.leading_colon.is_some()
                || p.path.segments.iter().any(|s| !s.arguments.is_none())
            {
                return Err(error_at(
                    p.span(),
                    "default paths are `None` or `Enum::Variant`, without `::` prefix or generics",
                ));
            }
            let segments = p
                .path
                .segments
                .iter()
                .map(|s| ident(&s.ident))
                .collect::<Result<Vec<_>, _>>()?;
            match <[String; 1]>::try_from(segments) {
                Ok([none]) if none == "None" => Ok(HybridDefaultValue::None),
                Ok(_) => Err(unsupported()),
                Err(segments) => match <[String; 2]>::try_from(segments) {
                    Ok([enum_name, variant]) => {
                        Ok(HybridDefaultValue::EnumVariant { enum_name, variant })
                    }
                    Err(_) => Err(unsupported()),
                },
            }
        }
        _ => Err(unsupported()),
    }
}

/// `sign * f` when finite (`1e400` parses to infinity, which no target can spell).
fn finite(f: &syn::LitFloat, sign: f64) -> Result<HybridDefaultValue, SpecError> {
    let value = f
        .base10_parse::<f64>()
        .map_err(|e| error_at(f.span(), e.to_string()))?;
    if !value.is_finite() {
        return Err(error_at(f.span(), "float default must be finite"));
    }
    Ok(HybridDefaultValue::Float(sign * value))
}
