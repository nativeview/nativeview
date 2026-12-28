//! Control-flow lowering (`if`, `if let`, `if` let-chains, `match`, `for ... key ...`) for `view!`.

use nativeview_view_syntax::{ForNode, IfCond, IfNode, MatchNode, expr_has_reactive_read_call};
use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};

use super::{FlatTokens, lower_block};

/// Lowers `if` / `else if` / `if let` / `else`:
/// - Single-branch boolean `if cond { body }` -> `Show::new` (zero boxing / static short-circuit).
/// - Multi-branch (`else` / `else if`) or any `if let` / Rust 2024 `&& let` chain -> single-closure
///   `MatchSwitch` (avoids `E0382` when non-`Copy` locals appear in multiple branches and supports
///   let-chains + arm-keyed reuse).
pub(crate) fn lower_if(node: &IfNode, flat: &FlatTokens) -> syn::Result<TokenStream> {
    let has_let = node
        .branches
        .iter()
        .any(|b| matches!(b.cond, IfCond::Let { .. } | IfCond::LetChain(_)));
    let is_multi_branch = node.branches.len() > 1 || node.else_branch.is_some();
    if !has_let && !is_multi_branch {
        let branch = &node.branches[0];
        let cond_ts = match &branch.cond {
            IfCond::Expr(e) => flat.expr_tokens(e),
            IfCond::Let { .. } | IfCond::LetChain(_) => unreachable!(),
        };
        let then_body = lower_block(&branch.body, flat, None)?;
        let view = &flat.view_root;
        let at = flat.first_span(node.span);
        return Ok(quote_spanned! { at =>
            {
                use #view::Show as __NvShow;
                __NvShow::new(move || #cond_ts, move || #then_body)
            }
        });
    }
    lower_if_switch(node, flat)
}

fn lower_if_switch(node: &IfNode, flat: &FlatTokens) -> syn::Result<TokenStream> {
    let mut chain = TokenStream::new();
    for (idx, branch) in node.branches.iter().enumerate() {
        let body = lower_block(&branch.body, flat, None)?;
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
            IfCond::LetChain(e) => {
                let expr_ts = flat.expr_tokens(e);
                (quote! { #expr_ts }, true)
            }
        };
        let arm_body = emit_switch_arm_body(idx, always_replace, body, &flat.view_root);
        chain.extend(quote! { #prefix #head { #arm_body } });
    }

    let else_idx = node.branches.len();
    let else_view = match node.else_branch.as_ref() {
        Some(block) => lower_block(block, flat, None)?,
        None => quote! { () },
    };
    let else_arm = emit_switch_arm_body(else_idx, false, else_view, &flat.view_root);
    chain.extend(quote! { else { #else_arm } });

    let view = &flat.view_root;
    let at = flat.first_span(node.span);
    Ok(quote_spanned! { at =>
        {
            use #view::MatchSwitch as __NvMatchSwitch;
            __NvMatchSwitch::new({
                let mut __nv_prev_arm: ::core::option::Option<usize> = ::core::option::Option::None;
                move || {
                    #chain
                }
            })
        }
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
        let body = lower_block(&arm.body, flat, None)?;
        let arm_body = emit_switch_arm_body(idx, always_replace, body, &flat.view_root);
        arms_ts.push(quote! {
            #(#attrs)*
            #pat #guard => { #arm_body }
        });
    }

    let view = &flat.view_root;
    let at = flat.first_span(node.span);
    Ok(quote_spanned! { at =>
        {
            use #view::MatchSwitch as __NvMatchSwitch;
            __NvMatchSwitch::new({
                let mut __nv_prev_arm: ::core::option::Option<usize> = ::core::option::Option::None;
                move || {
                    match #scrutinee {
                        #(#arms_ts)*
                    }
                }
            })
        }
    })
}

fn emit_switch_arm_body(
    idx: usize,
    always_replace: bool,
    body: TokenStream,
    view: &TokenStream,
) -> TokenStream {
    // Wrap view construction strictly inside `untrack(...)` AFTER scrutinee matching & guards
    // have run tracked, so reading an unrelated signal inside an arm body never re-triggers the
    // outer `MatchSwitch`.
    if always_replace {
        quote! {
            __nv_prev_arm = ::core::option::Option::Some(#idx);
            #view::BranchUpdate::Replace(
                #view::__macro_support::reactive::untrack(|| #view::AnyView::new(#body))
            )
        }
    } else {
        quote! {
            if __nv_prev_arm == ::core::option::Option::Some(#idx) {
                #view::BranchUpdate::Keep
            } else {
                __nv_prev_arm = ::core::option::Option::Some(#idx);
                #view::BranchUpdate::Replace(
                    #view::__macro_support::reactive::untrack(|| #view::AnyView::new(#body))
                )
            }
        }
    }
}

/// Lowers `for pat in iter [key key_expr] { body }`:
/// - Keyed (`key ...`): lowers to `nativeview_view::For::new(...)` with direct `Prop<Vec<T>>`
///   specialization (`Prop::Static` for local `Vec<T>` / ranges / slices, reactive `Prop` for
///   signals / memos / shared handles / reactive expressions), owned-or-borrowed key normalization,
///   and reactive row updates for both simple-ident (`ReadSignal<T>`) and destructured patterns.
/// - Unkeyed (no `key`): lowers to an eagerly collected `Vec<V>` (`impl View`).
pub(crate) fn lower_for(node: &ForNode, flat: &FlatTokens) -> syn::Result<TokenStream> {
    let pat_ts = flat.expr_tokens(&node.pat);
    let iter_ts = flat.expr_tokens(&node.iter);
    let body_ts = lower_block(&node.body, flat, None)?;

    if let Some(ref key_span) = node.key {
        let view = &flat.view_root;
        let key_raw_ts = flat.expr_tokens(key_span);
        let key_fn = match syn::parse2::<syn::Expr>(key_raw_ts.clone()) {
            Ok(syn::Expr::Closure(_)) => key_raw_ts,
            _ => quote! {
                #[allow(unused_variables)]
                move |#pat_ts| {
                    #[allow(unused_imports)]
                    use #view::__macro_support::OwnedForKey as _;
                    #view::__macro_support::ForKeyWrap(#key_raw_ts).into_for_key()
                }
            },
        };

        let is_closure_iter = matches!(
            syn::parse2::<syn::Expr>(iter_ts.clone()),
            Ok(syn::Expr::Closure(_))
        );
        let each_expr = if is_closure_iter {
            quote! {
                #view::Prop::Derived(::std::boxed::Box::new({
                    let __nv_iter_fn = #iter_ts;
                    move || #view::__macro_support::IntoForVec::into_for_vec(
                        (__nv_iter_fn)()
                    )
                }))
            }
        } else if expr_has_reactive_read_call(&node.iter.raw) {
            quote! {
                #view::Prop::Derived(::std::boxed::Box::new(move || {
                    #view::__macro_support::IntoForVec::into_for_vec(#iter_ts)
                }))
            }
        } else {
            quote! {
                #view::__macro_support::IntoForVec::into_for_prop(#iter_ts)
            }
        };

        let at = flat.first_span(node.span);
        let render_row = if is_simple_ident_pat(&pat_ts) {
            quote! { move |#pat_ts| #body_ts }
        } else {
            quote_spanned! { at =>
                move |__nv_row| {
                    use #view::MatchSwitch as __NvMatchSwitch;
                    __NvMatchSwitch::new(move || {
                        let #pat_ts = __nv_row.get();
                        #view::BranchUpdate::Replace(
                            #view::__macro_support::reactive::untrack(|| #view::AnyView::new(#body_ts))
                        )
                    })
                }
            }
        };

        Ok(quote_spanned! { at =>
            {
                use #view::For as __NvFor;
                __NvFor::new(#each_expr, #key_fn, #render_row)
            }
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
    pat_has_bindings(&pat, false)
}

fn pat_has_bindings(pat: &syn::Pat, in_payload: bool) -> bool {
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
            let name = pi.ident.to_string();
            if in_payload {
                // Inside TupleStruct/Tuple/Struct/Slice payloads, conservatively treat single-ident
                // patterns as bindings unless they are prelude unit/known markers (`None`/`Ok`/`Err`).
                !matches!(name.as_str(), "None" | "Ok" | "Err")
            } else {
                !name.starts_with(|c: char| c.is_ascii_uppercase())
            }
        }
        syn::Pat::Or(po) => po.cases.iter().any(|p| pat_has_bindings(p, in_payload)),
        syn::Pat::Tuple(pt) => pt.elems.iter().any(|p| pat_has_bindings(p, true)),
        syn::Pat::TupleStruct(pts) => pts.elems.iter().any(|p| pat_has_bindings(p, true)),
        syn::Pat::Struct(ps) => ps.fields.iter().any(|f| pat_has_bindings(&f.pat, true)),
        syn::Pat::Slice(ps) => ps.elems.iter().any(|p| pat_has_bindings(p, true)),
        syn::Pat::Reference(pr) => pat_has_bindings(&pr.pat, in_payload),
        syn::Pat::Paren(pp) => pat_has_bindings(&pp.pat, in_payload),
        syn::Pat::Type(pt) => pat_has_bindings(&pt.pat, in_payload),
        _ => true,
    }
}
