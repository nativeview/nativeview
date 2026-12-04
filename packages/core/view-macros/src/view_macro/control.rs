//! Control-flow lowering (`if`, `if let`, `match`, `for ... key ...`) for `view!`.

use nativeview_view_syntax::{ForNode, IfCond, IfNode, MatchNode};
use proc_macro2::TokenStream;
use quote::quote;

use super::{lower_block, FlatTokens};

/// Lowers `if` / `else if` / `if let` / `else` into `Show` (for pure boolean chains) or
/// `MatchSwitch` (when any branch uses `if let`).
pub(crate) fn lower_if(node: &IfNode, flat: &FlatTokens) -> syn::Result<TokenStream> {
    let has_let = node
        .branches
        .iter()
        .any(|b| matches!(b.cond, IfCond::Let { .. }));
    if !has_let {
        return lower_bool_if_chain(node, 0, flat);
    }
    lower_if_let_switch(node, flat)
}

fn lower_bool_if_chain(
    node: &IfNode,
    idx: usize,
    flat: &FlatTokens,
) -> syn::Result<TokenStream> {
    let branch = &node.branches[idx];
    let cond_ts = match &branch.cond {
        IfCond::Expr(e) => flat.expr_tokens(e),
        IfCond::Let { .. } => unreachable!("handled by lower_if_let_switch"),
    };
    let then_body = lower_block(&branch.body, flat)?;

    if idx + 1 < node.branches.len() {
        let next = lower_bool_if_chain(node, idx + 1, flat)?;
        Ok(quote! {
            ::nativeview_view::Show::new(move || #cond_ts, move || #then_body)
                .fallback(move || #next)
        })
    } else if let Some(ref else_block) = node.else_branch {
        let else_body = lower_block(else_block, flat)?;
        Ok(quote! {
            ::nativeview_view::Show::new(move || #cond_ts, move || #then_body)
                .fallback(move || #else_body)
        })
    } else {
        Ok(quote! {
            ::nativeview_view::Show::new(move || #cond_ts, move || #then_body)
        })
    }
}

fn lower_if_let_switch(node: &IfNode, flat: &FlatTokens) -> syn::Result<TokenStream> {
    let mut chain = TokenStream::new();
    for (idx, branch) in node.branches.iter().enumerate() {
        let body = lower_block(&branch.body, flat)?;
        let prefix = if idx == 0 {
            quote! { if }
        } else {
            quote! { else if }
        };
        let (head, always_replace) = match &branch.cond {
            IfCond::Expr(e) => {
                let expr_ts = flat.expr_tokens(e);
                (quote! { #expr_ts }, false)
            }
            IfCond::Let { pat, expr } => {
                let pat_ts = flat.expr_tokens(pat);
                let expr_ts = flat.expr_tokens(expr);
                let has_bindings = pat_tokens_have_bindings(&pat_ts);
                (quote! { let #pat_ts = #expr_ts }, has_bindings)
            }
        };
        let arm_body = emit_switch_arm_body(idx, always_replace, body);
        chain.extend(quote! { #prefix #head { #arm_body } });
    }

    let else_idx = node.branches.len();
    let else_view = match node.else_branch.as_ref() {
        Some(block) => lower_block(block, flat)?,
        None => quote! { () },
    };
    let else_arm = emit_switch_arm_body(else_idx, false, else_view);
    chain.extend(quote! { else { #else_arm } });

    Ok(quote! {
        ::nativeview_view::MatchSwitch::new({
            let mut __nv_prev_arm: ::core::option::Option<usize> = ::core::option::Option::None;
            move || {
                #chain
            }
        })
    })
}

/// Lowers `match scrutinee { pat [if guard] => body, ... }` into a reactive `MatchSwitch`
/// supporting owned pattern bindings, guards, `#[cfg]` arm attrs, `()` empty arms, and arm-keyed
/// reuse on binding-free arms.
pub(crate) fn lower_match(node: &MatchNode, flat: &FlatTokens) -> syn::Result<TokenStream> {
    let scrutinee = flat.expr_tokens(&node.scrutinee);
    let mut arms_ts = Vec::with_capacity(node.arms.len());

    for (idx, arm) in node.arms.iter().enumerate() {
        let attrs = flat.attr_tokens(&arm.attrs);
        let pat = flat.expr_tokens(&arm.pat);
        let guard = arm.guard.as_ref().map(|g| {
            let g_ts = flat.expr_tokens(g);
            quote! { if #g_ts }
        });
        let always_replace = pat_tokens_have_bindings(&pat);
        let body = lower_block(&arm.body, flat)?;
        let arm_body = emit_switch_arm_body(idx, always_replace, body);
        arms_ts.push(quote! {
            #(#attrs)*
            #pat #guard => { #arm_body }
        });
    }

    Ok(quote! {
        ::nativeview_view::MatchSwitch::new({
            let mut __nv_prev_arm: ::core::option::Option<usize> = ::core::option::Option::None;
            move || {
                match #scrutinee {
                    #(#arms_ts)*
                }
            }
        })
    })
}

fn emit_switch_arm_body(idx: usize, always_replace: bool, body: TokenStream) -> TokenStream {
    if always_replace {
        quote! {
            __nv_prev_arm = ::core::option::Option::Some(#idx);
            ::nativeview_view::BranchUpdate::Replace(::nativeview_view::AnyView::new(#body))
        }
    } else {
        quote! {
            if __nv_prev_arm == ::core::option::Option::Some(#idx) {
                ::nativeview_view::BranchUpdate::Keep
            } else {
                __nv_prev_arm = ::core::option::Option::Some(#idx);
                ::nativeview_view::BranchUpdate::Replace(::nativeview_view::AnyView::new(#body))
            }
        }
    }
}

/// Lowers `for pat in iter [key key_expr] { body }`:
/// - Keyed (`key ...`): lowers to `nativeview_view::For::new(...)` with `IntoForVec` source
///   support (handling `Vec<T>`, `Signal<Vec<T>>`, `ReadSignal<Vec<T>>`, `Memo<Vec<T>>`, ranges)
///   and accepting either a closure key (`|x| x.id`) or an item expression (`item.id`).
/// - Unkeyed (no `key`): lowers to an eagerly collected `Vec<V>` (`impl View`).
pub(crate) fn lower_for(node: &ForNode, flat: &FlatTokens) -> syn::Result<TokenStream> {
    let pat_ts = flat.expr_tokens(&node.pat);
    let iter_ts = flat.expr_tokens(&node.iter);
    let body_ts = lower_block(&node.body, flat)?;

    if let Some(ref key_span) = node.key {
        let key_raw_ts = flat.expr_tokens(key_span);
        let key_fn = match syn::parse2::<syn::Expr>(key_raw_ts.clone()) {
            Ok(syn::Expr::Closure(_)) => key_raw_ts,
            _ => quote! { move |#pat_ts| #key_raw_ts },
        };

        let render_row = if is_simple_ident_pat(&pat_ts) {
            quote! { move |#pat_ts| #body_ts }
        } else {
            quote! {
                move |__nv_row| {
                    let #pat_ts = __nv_row.get();
                    #body_ts
                }
            }
        };

        Ok(quote! {
            ::nativeview_view::For::new(
                move || ::nativeview_view::__macro_support::IntoForVec::into_for_vec(#iter_ts),
                #key_fn,
                #render_row,
            )
        })
    } else {
        Ok(quote! {
            ::core::iter::IntoIterator::into_iter(#iter_ts)
                .map(|#pat_ts| #body_ts)
                .collect::<::std::vec::Vec<_>>()
        })
    }
}

fn is_simple_ident_pat(ts: &TokenStream) -> bool {
    matches!(
        syn::parse::Parser::parse2(syn::Pat::parse_multi_with_leading_vert, ts.clone()),
        Ok(syn::Pat::Ident(pi)) if pi.subpat.is_none() && pi.by_ref.is_none()
    )
}

/// Conservatively determines whether a Rust pattern binds any runtime variable whose value could
/// differ between two evaluations that select the same arm.
fn pat_tokens_have_bindings(ts: &TokenStream) -> bool {
    let Ok(pat) = syn::parse::Parser::parse2(syn::Pat::parse_multi_with_leading_vert, ts.clone())
    else {
        return true;
    };
    pat_has_bindings(&pat)
}

fn pat_has_bindings(pat: &syn::Pat) -> bool {
    match pat {
        syn::Pat::Wild(_)
        | syn::Pat::Lit(_)
        | syn::Pat::Range(_)
        | syn::Pat::Rest(_)
        | syn::Pat::Path(_)
        | syn::Pat::Const(_) => false,
        syn::Pat::Ident(pi) => {
            if pi.subpat.is_some() || pi.by_ref.is_some() || pi.mutability.is_some() {
                return true;
            }
            // Bare uppercase identifier like `None` is a unit enum variant / constant, not a local
            // binding; lowercase or `_name` identifiers bind values.
            let name = pi.ident.to_string();
            !name.starts_with(|c: char| c.is_ascii_uppercase())
        }
        syn::Pat::Or(po) => po.cases.iter().any(pat_has_bindings),
        syn::Pat::Tuple(pt) => pt.elems.iter().any(pat_has_bindings),
        syn::Pat::TupleStruct(pts) => pts.elems.iter().any(pat_has_bindings),
        syn::Pat::Struct(ps) => ps.fields.iter().any(|f| pat_has_bindings(&f.pat)),
        syn::Pat::Slice(ps) => ps.elems.iter().any(pat_has_bindings),
        syn::Pat::Reference(pr) => pat_has_bindings(&pr.pat),
        syn::Pat::Paren(pp) => pat_has_bindings(&pp.pat),
        syn::Pat::Type(pt) => pat_has_bindings(&pt.pat),
        _ => true,
    }
}
