//! Deterministic enclosing-function binding & type resolution and strict `syn::Type`
//! extractability validation for `ExtractComponent`.

use std::collections::{BTreeMap, BTreeSet};

use nativeview_view_syntax::Lex;
use syn::{
    Expr, FnArg, GenericArgument, GenericParam, ItemFn, Lit, Pat, PathArguments, Stmt, Type, UnOp,
};

use crate::signature::params;

use super::super::free_vars::collect_syn_pat_idents;
use super::super::locate::EnclosingFn;

#[derive(Debug, Clone)]
pub(super) enum ResolvedType {
    Known(String),
    Unknown(String),
}

/// Collects generic type & const parameter names declared on the enclosing function signature.
pub(super) fn enclosing_generic_params(lex: &Lex<'_>, efn: &EnclosingFn) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let fn_end = lex.tokens[efn.body_close].end;
    let fn_src = &lex.src[efn.item_start..fn_end];
    if let Ok(item_fn) = syn::parse_str::<ItemFn>(fn_src) {
        for gp in &item_fn.sig.generics.params {
            match gp {
                GenericParam::Type(tp) => {
                    out.insert(tp.ident.to_string());
                }
                GenericParam::Const(cp) => {
                    out.insert(cp.ident.to_string());
                }
                GenericParam::Lifetime(_) => {}
            }
        }
    }
    out
}

pub(super) fn collect_enclosing_bindings(
    lex: &Lex<'_>,
    efn: &EnclosingFn,
    view_start: usize,
) -> BTreeMap<String, ResolvedType> {
    let mut map: BTreeMap<String, ResolvedType> = BTreeMap::new();

    if let Some(ps) = params(lex.src, efn.name_offset) {
        for p in ps {
            map.insert(p.name, ResolvedType::Known(p.ty));
        }
    }

    let fn_end = lex.tokens[efn.body_close].end;
    let fn_src = &lex.src[efn.item_start..fn_end];
    if let Ok(item_fn) = syn::parse_str::<ItemFn>(fn_src) {
        for input in &item_fn.sig.inputs {
            match input {
                FnArg::Receiver(_) => {
                    map.insert(
                        "self".to_owned(),
                        ResolvedType::Unknown("receiver `self` cannot be extracted".into()),
                    );
                }
                FnArg::Typed(pt) => {
                    if let Pat::Ident(pi) = &*pt.pat {
                        let name = pi.ident.to_string();
                        map.entry(name)
                            .or_insert_with(|| match type_to_string(&pt.ty) {
                                Some(s) => ResolvedType::Known(s),
                                None => ResolvedType::Unknown(
                                    "parameter type cannot be extracted cleanly".into(),
                                ),
                            });
                    } else {
                        let mut idents = BTreeSet::new();
                        collect_syn_pat_idents(&pt.pat, &mut idents);
                        for id in idents {
                            map.entry(id).or_insert_with(|| {
                                ResolvedType::Unknown("destructured parameter pattern".into())
                            });
                        }
                    }
                }
            }
        }
    }

    collect_let_bindings_lexical(lex, efn.body_open + 1, view_start, &mut map);
    map
}

fn collect_let_bindings_lexical(
    lex: &Lex<'_>,
    mut i: usize,
    view_start: usize,
    map: &mut BTreeMap<String, ResolvedType>,
) {
    while i < lex.len() && lex.tokens[i].start < view_start {
        if matches!(lex.punct_byte(i), Some(b'{')) {
            let close = lex.close(i);
            if lex.tokens[close].end <= view_start {
                i = close + 1;
                continue;
            }
            i += 1;
            continue;
        }
        // Never treat `if let` or `while let` as a `let ...;` statement (which would jump over
        // `{ ... }` and skip subsequent `let` bindings!).
        if lex.is_ident(i, "if") || lex.is_ident(i, "while") {
            i += 1;
            while i < lex.len() && lex.tokens[i].start < view_start && !lex.is_punct(i, b'{') {
                i = lex.step_over(i);
            }
            continue;
        }
        if lex.is_ident(i, "let") {
            let mut semi = i + 1;
            while semi < lex.len() && !lex.is_punct(semi, b';') {
                semi = lex.step_over(semi);
            }
            if semi < lex.len() && lex.tokens[semi].end <= view_start {
                let stmt_src = &lex.src[lex.tokens[i].start..lex.tokens[semi].end];
                if let Ok(Stmt::Local(local)) = syn::parse_str::<Stmt>(stmt_src) {
                    let verbatim_ty = extract_verbatim_let_type(lex, i + 1, semi);
                    for (var, ty) in resolve_local_binding(&local, verbatim_ty) {
                        map.insert(var, ty);
                    }
                }
                i = semi + 1;
                continue;
            }
        }
        i += 1;
    }
}

fn extract_verbatim_let_type<'a>(lex: &'a Lex<'a>, start: usize, semi: usize) -> Option<&'a str> {
    let mut cur = start;
    while cur < semi {
        if lex.is_punct(cur, b'=') {
            return None;
        }
        if lex.is_punct(cur, b':') && !(cur + 1 < semi && lex.is_punct(cur + 1, b':')) {
            let ty_start = cur + 1;
            let mut ty_end = ty_start;
            while ty_end < semi && !lex.is_punct(ty_end, b'=') {
                ty_end = lex.step_over(ty_end);
            }
            if ty_start < ty_end {
                return Some(
                    lex.src[lex.tokens[ty_start].start..lex.tokens[ty_end - 1].end].trim(),
                );
            }
            return None;
        }
        cur = lex.step_over(cur);
    }
    None
}

fn resolve_local_binding(
    local: &syn::Local,
    verbatim_ty: Option<&str>,
) -> Vec<(String, ResolvedType)> {
    if let Pat::Type(pt) = &local.pat {
        if let Pat::Ident(pi) = &*pt.pat {
            let Some(ty_str) = verbatim_ty
                .map(str::to_owned)
                .or_else(|| type_to_string(&pt.ty))
            else {
                return vec![(
                    pi.ident.to_string(),
                    ResolvedType::Unknown("type annotation cannot be extracted cleanly".into()),
                )];
            };
            let res = if type_has_infer(&pt.ty) {
                ResolvedType::Unknown(format!("type annotation `{ty_str}` contains `_`"))
            } else {
                ResolvedType::Known(ty_str)
            };
            return vec![(pi.ident.to_string(), res)];
        }
        let mut idents = BTreeSet::new();
        collect_syn_pat_idents(&pt.pat, &mut idents);
        return idents
            .into_iter()
            .map(|id| {
                (
                    id,
                    ResolvedType::Unknown("destructured `let` binding cannot be split".into()),
                )
            })
            .collect();
    }

    let mut idents = BTreeSet::new();
    collect_syn_pat_idents(&local.pat, &mut idents);
    if idents.len() != 1 {
        return idents
            .into_iter()
            .map(|id| {
                (
                    id,
                    ResolvedType::Unknown("untyped destructured `let` binding".into()),
                )
            })
            .collect();
    }
    let Some(var) = idents.into_iter().next() else {
        return Vec::new();
    };
    let Some(ref init) = local.init else {
        return vec![(
            var,
            ResolvedType::Unknown("uninitialized `let` without type annotation".into()),
        )];
    };

    match infer_unambiguous_expr_type(&init.expr) {
        Some(ty) => vec![(var, ResolvedType::Known(ty))],
        None => vec![(
            var,
            ResolvedType::Unknown("inferred initializer has no explicit type annotation".into()),
        )],
    }
}

fn infer_unambiguous_expr_type(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Paren(p) => infer_unambiguous_expr_type(&p.expr),
        Expr::Group(g) => infer_unambiguous_expr_type(&g.expr),
        Expr::Lit(el) => match &el.lit {
            Lit::Bool(_) => Some("bool".to_owned()),
            Lit::Char(_) => Some("char".to_owned()),
            Lit::Str(_) => Some("&'static str".to_owned()),
            Lit::Int(v) if !v.suffix().is_empty() => Some(v.suffix().to_owned()),
            Lit::Float(v) if !v.suffix().is_empty() => Some(v.suffix().to_owned()),
            _ => None,
        },
        Expr::Unary(u) if matches!(u.op, UnOp::Neg(_)) => match &*u.expr {
            Expr::Lit(el) => match &el.lit {
                Lit::Int(v) if !v.suffix().is_empty() => Some(v.suffix().to_owned()),
                Lit::Float(v) if !v.suffix().is_empty() => Some(v.suffix().to_owned()),
                _ => None,
            },
            _ => None,
        },
        Expr::MethodCall(mc) => {
            let m = mc.method.to_string();
            if matches!(m.as_str(), "to_string" | "to_owned")
                && mc.args.is_empty()
                && matches!(&*mc.receiver, Expr::Lit(el) if matches!(el.lit, Lit::Str(_)))
            {
                return Some("String".to_owned());
            }
            None
        }
        Expr::Call(call) => {
            let Expr::Path(ep) = &*call.func else {
                return None;
            };
            let segs: Vec<&syn::PathSegment> = ep.path.segments.iter().collect();
            if segs.len() < 2 {
                return None;
            }
            let type_seg = segs[segs.len() - 2];
            let fn_seg = segs[segs.len() - 1];
            let type_name = type_seg.ident.to_string();
            let fn_name = fn_seg.ident.to_string();

            if type_name == "String" && matches!(fn_name.as_str(), "new" | "from") {
                return Some("String".to_owned());
            }

            if matches!(
                type_name.as_str(),
                "Signal" | "RwSignal" | "LocalSignal" | "ReadSignal" | "WriteSignal"
            ) && fn_name == "new"
            {
                if let PathArguments::AngleBracketed(ab) = &type_seg.arguments
                    && ab.args.len() == 1
                    && let GenericArgument::Type(inner_ty) = &ab.args[0]
                    && !type_has_infer(inner_ty)
                {
                    let inner_str = type_to_string(inner_ty)?;
                    return Some(format!("{type_name}<{inner_str}>"));
                }
                if call.args.len() == 1
                    && let Some(inner) = infer_unambiguous_expr_type(&call.args[0])
                {
                    return Some(format!("{type_name}<{inner}>"));
                }
            }
            None
        }
        _ => None,
    }
}

/// Validates that `ty_str` parses as a concrete, self-contained Rust type suitable for a
/// standalone `#[component]` parameter: rejects `&mut`, any non-`'static` lifetime anywhere
/// (including nested `Option<&str>`, `Vec<&'a str>`, `Cow<'a, str>`, `(&str, i32)`), `_`,
/// `impl Trait`, `Self`, and generic parameters declared on the enclosing function.
pub(super) fn validate_extractable_type(
    ty_str: &str,
    generic_params: &BTreeSet<String>,
) -> Result<(), String> {
    let ty = syn::parse_str::<Type>(ty_str)
        .map_err(|_| format!("type `{ty_str}` cannot be parsed as a standalone Rust type"))?;
    validate_syn_type(&ty, generic_params)
}

fn validate_syn_type(ty: &Type, generic_params: &BTreeSet<String>) -> Result<(), String> {
    match ty {
        Type::Infer(_) => Err("contains inferred `_` placeholder".to_owned()),
        Type::ImplTrait(_) => Err("contains `impl Trait` which cannot be extracted".to_owned()),
        Type::Macro(_) => Err("contains macro type which cannot be validated".to_owned()),
        Type::Reference(r) => {
            if r.mutability.is_some() {
                return Err("contains mutable `&mut` reference".to_owned());
            }
            let is_static = r.lifetime.as_ref().is_some_and(|lt| lt.ident == "static");
            if !is_static {
                return Err("contains non-`'static` reference lifetime".to_owned());
            }
            validate_syn_type(&r.elem, generic_params)
        }
        Type::Path(tp) => {
            if let Some(ref q) = tp.qself {
                validate_syn_type(&q.ty, generic_params)?;
            }
            validate_syn_path(&tp.path, tp.qself.is_none(), generic_params)
        }
        Type::Tuple(t) => {
            for e in &t.elems {
                validate_syn_type(e, generic_params)?;
            }
            Ok(())
        }
        Type::Slice(s) => validate_syn_type(&s.elem, generic_params),
        Type::Array(a) => {
            if let Expr::Path(ep) = &a.len
                && ep.path.segments.len() == 1
                && generic_params.contains(&ep.path.segments[0].ident.to_string())
            {
                return Err(format!(
                    "array length references enclosing const generic `{}`",
                    ep.path.segments[0].ident
                ));
            }
            validate_syn_type(&a.elem, generic_params)
        }
        Type::Paren(p) => validate_syn_type(&p.elem, generic_params),
        Type::Group(g) => validate_syn_type(&g.elem, generic_params),
        Type::Ptr(p) => validate_syn_type(&p.elem, generic_params),
        Type::BareFn(bf) => {
            for inp in &bf.inputs {
                validate_syn_type(&inp.ty, generic_params)?;
            }
            if let syn::ReturnType::Type(_, ret) = &bf.output {
                validate_syn_type(ret, generic_params)?;
            }
            Ok(())
        }
        Type::TraitObject(to) => {
            for bound in &to.bounds {
                match bound {
                    syn::TypeParamBound::Lifetime(lt) => {
                        if lt.ident != "static" {
                            return Err(format!("contains non-`'static` lifetime `{lt}`"));
                        }
                    }
                    syn::TypeParamBound::Trait(tb) => {
                        validate_syn_path(&tb.path, true, generic_params)?;
                    }
                    _ => {
                        return Err("unsupported trait object bound for extraction".to_owned());
                    }
                }
            }
            Ok(())
        }
        Type::Never(_) => Ok(()),
        _ => Err("unsupported type syntax for component extraction".to_owned()),
    }
}

fn validate_syn_path(
    path: &syn::Path,
    no_qself: bool,
    generic_params: &BTreeSet<String>,
) -> Result<(), String> {
    if no_qself
        && path.leading_colon.is_none()
        && let Some(first) = path.segments.first()
    {
        let id = first.ident.to_string();
        if id == "Self" {
            return Err("references `Self`".to_owned());
        }
        if generic_params.contains(&id) {
            return Err(format!("references enclosing generic parameter `{id}`"));
        }
    }
    for seg in &path.segments {
        match &seg.arguments {
            PathArguments::None => {}
            PathArguments::AngleBracketed(ab) => {
                for arg in &ab.args {
                    match arg {
                        GenericArgument::Lifetime(lt) => {
                            if lt.ident != "static" {
                                return Err(format!("contains non-`'static` lifetime `{lt}`"));
                            }
                        }
                        GenericArgument::Type(inner) => {
                            validate_syn_type(inner, generic_params)?;
                        }
                        GenericArgument::AssocType(assoc) => {
                            validate_syn_type(&assoc.ty, generic_params)?;
                        }
                        GenericArgument::Const(expr) => {
                            if let Expr::Path(ep) = expr
                                && ep.path.segments.len() == 1
                                && generic_params.contains(&ep.path.segments[0].ident.to_string())
                            {
                                return Err(format!(
                                    "references enclosing const generic `{}`",
                                    ep.path.segments[0].ident
                                ));
                            }
                        }
                        _ => {
                            return Err("contains unsupported generic argument syntax".to_owned());
                        }
                    }
                }
            }
            PathArguments::Parenthesized(p) => {
                for inp in &p.inputs {
                    validate_syn_type(inp, generic_params)?;
                }
                if let syn::ReturnType::Type(_, ret) = &p.output {
                    validate_syn_type(ret, generic_params)?;
                }
            }
        }
    }
    Ok(())
}

fn type_has_infer(ty: &Type) -> bool {
    match ty {
        Type::Infer(_) => true,
        Type::Path(tp) => tp.path.segments.iter().any(|seg| match &seg.arguments {
            PathArguments::AngleBracketed(ab) => ab.args.iter().any(|arg| match arg {
                GenericArgument::Type(t) => type_has_infer(t),
                _ => false,
            }),
            _ => false,
        }),
        Type::Reference(r) => type_has_infer(&r.elem),
        Type::Slice(s) => type_has_infer(&s.elem),
        Type::Array(a) => type_has_infer(&a.elem),
        Type::Tuple(t) => t.elems.iter().any(type_has_infer),
        Type::Paren(p) => type_has_infer(&p.elem),
        _ => false,
    }
}

/// Renders a concrete `syn::Type` to valid Rust source syntax, returning `None` for any syntax
/// that cannot be emitted verbatim (never emits `Debug` `{:?}` or `[T; _]`).
fn type_to_string(ty: &Type) -> Option<String> {
    match ty {
        Type::Path(tp) if tp.qself.is_none() => {
            let mut s = String::new();
            if tp.path.leading_colon.is_some() {
                s.push_str("::");
            }
            for (idx, seg) in tp.path.segments.iter().enumerate() {
                if idx > 0 {
                    s.push_str("::");
                }
                s.push_str(&seg.ident.to_string());
                match &seg.arguments {
                    PathArguments::None => {}
                    PathArguments::AngleBracketed(ab) => {
                        s.push('<');
                        for (ai, arg) in ab.args.iter().enumerate() {
                            if ai > 0 {
                                s.push_str(", ");
                            }
                            match arg {
                                GenericArgument::Type(t) => s.push_str(&type_to_string(t)?),
                                GenericArgument::Lifetime(lt) => s.push_str(&lt.to_string()),
                                _ => return None,
                            }
                        }
                        s.push('>');
                    }
                    PathArguments::Parenthesized(_) => return None,
                }
            }
            Some(s)
        }
        Type::Reference(r) => {
            let mut s = String::from("&");
            if let Some(ref lt) = r.lifetime {
                s.push_str(&lt.to_string());
                s.push(' ');
            }
            if r.mutability.is_some() {
                s.push_str("mut ");
            }
            s.push_str(&type_to_string(&r.elem)?);
            Some(s)
        }
        Type::Tuple(t) => {
            let mut elems = Vec::with_capacity(t.elems.len());
            for e in &t.elems {
                elems.push(type_to_string(e)?);
            }
            if elems.len() == 1 {
                Some(format!("({},)", elems[0]))
            } else {
                Some(format!("({})", elems.join(", ")))
            }
        }
        Type::Array(arr) => {
            let len_src = match &arr.len {
                Expr::Lit(el) => match &el.lit {
                    Lit::Int(i) => i.to_string(),
                    _ => return None,
                },
                _ => return None,
            };
            Some(format!("[{}; {len_src}]", type_to_string(&arr.elem)?))
        }
        Type::Slice(sl) => Some(format!("[{}]", type_to_string(&sl.elem)?)),
        Type::Paren(p) => Some(format!("({})", type_to_string(&p.elem)?)),
        _ => None,
    }
}

pub(super) fn is_safe_to_clone_type(ty: &str) -> bool {
    let t = ty.trim();
    if t.starts_with("impl ") || t.contains("dyn ") || t.starts_with("&mut") {
        return false;
    }
    let head = t.split('<').next().unwrap_or(t).trim();
    let leaf = head.rsplit("::").next().unwrap_or(head).trim();
    !matches!(leaf, "AnyView" | "ChildrenFn" | "Children")
}
