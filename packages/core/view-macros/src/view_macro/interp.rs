//! String interpolation lowering for `view!` bare text literals and `Text("...")`.
//!
//! - `StringAnalysis::Static(s)` -> `&'static str` literal (`Cow::Borrowed`, 0 heap allocs).
//! - `StringAnalysis::Dynamic(interp)`:
//!   - Slots containing explicit reactive read calls (`.get()`, `.try_get()`, `.read()`,
//!     `.try_read()`, `.with(`, `.with_view(`, `.len()`, `.is_empty()`, `.generation()`, `.borrow()`)
//!     evaluate inside the reactive `TextProp::Derived` closure.
//!   - All other slots capture through `nativeview_view::__macro_support::InterpWrap(&expr)`
//!     autoref specialization:
//!     - Reactive handles & handle refs (`Signal`, `LocalSignal`, `ReadSignal`, `Memo`,
//!       `FieldSignal`, `CopyProp`, `SharedAtomHandle`, `SharedSignalHandle`, and `&H`/`&mut H`)
//!       clone their handle, read `&H::Value` with tracking inside `ReactiveSlot::fmt`, and
//!       support every Rust format specifier (`{}`, `{:?}`, `{:x}`, `{:.prec$}`, etc.).
//!     - Plain local values (`String`, `&str`, `i32`, `f64`, structs) borrow `&expr` and format
//!       eagerly at mount with their exact format specifier (zero `E0382` double-move, zero
//!       effect overhead when all slots are non-reactive).

use nativeview_view_syntax::{InterpPart, InterpSlotKind, InterpolatedString, StringAnalysis};
use proc_macro2::{Group, Ident, Span, TokenStream, TokenTree};
use quote::{format_ident, quote};

use super::{FlatTokens, HoistCtx};

/// Lowers `analysis` into an expression implementing `IntoTextProp<_>` (either a bare
/// `&'static str` literal for static strings or a `TextProp` for interpolated strings).
pub(crate) fn lower_string_analysis(
    analysis: &StringAnalysis,
    span: Span,
    hoist: Option<&mut HoistCtx>,
    flat: &FlatTokens,
) -> syn::Result<TokenStream> {
    match analysis {
        StringAnalysis::Static(s) => {
            let lit = syn::LitStr::new(s, span);
            Ok(quote! { #lit })
        }
        StringAnalysis::Dynamic(interp) => lower_interpolated(interp, span, hoist, flat),
    }
}

fn respan_stream(ts: TokenStream, span: Span) -> TokenStream {
    ts.into_iter()
        .map(|mut tt| {
            match &mut tt {
                TokenTree::Group(g) => {
                    let mut ng = Group::new(g.delimiter(), respan_stream(g.stream(), span));
                    ng.set_span(span);
                    *g = ng;
                }
                other => other.set_span(span),
            }
            tt
        })
        .collect()
}

fn lower_interpolated(
    interp: &InterpolatedString,
    span: Span,
    mut hoist: Option<&mut HoistCtx>,
    flat: &FlatTokens,
) -> syn::Result<TokenStream> {
    let view = &flat.view_root;
    let mut fmt_str = String::with_capacity(interp.unescaped.len());
    let mut inline_captures: Vec<TokenStream> = Vec::new();
    let mut hoisted_slots: Vec<Ident> = Vec::new();
    let mut reactive_flags: Vec<Ident> = Vec::new();
    let mut format_args: Vec<TokenStream> = Vec::new();
    // The text as parts, and what writes each hole.
    let mut parts: Vec<TokenStream> = Vec::new();
    let mut holes: Vec<TokenStream> = Vec::new();
    let mut always_reactive = false;
    let mut local_slot_idx = 0usize;

    for part in &interp.parts {
        match part {
            InterpPart::Literal(lit) => {
                let text = syn::LitStr::new(lit, span);
                parts.push(quote! { #view::origins::TextPart::Str(#text) });
                for ch in lit.chars() {
                    match ch {
                        '{' => fmt_str.push_str("{{"),
                        '}' => fmt_str.push_str("}}"),
                        other => fmt_str.push(other),
                    }
                }
            }
            InterpPart::Expr(slot) => {
                if slot.kind == InterpSlotKind::Positional {
                    return Err(syn::Error::new(
                        span,
                        "positional `{}` placeholders are not supported in `view!` string interpolation; use `{expr}`",
                    ));
                }
                let raw_ts = syn::parse_str::<TokenStream>(&slot.expr).map_err(|e| {
                    syn::Error::new(
                        span,
                        format!("invalid interpolation expression `{}`: {e}", slot.expr),
                    )
                })?;
                let expr_ts = respan_stream(raw_ts, span);
                let hole = holes.len() as u32;
                parts.push(quote! { #view::origins::TextPart::Hole(#hole) });
                let single_fmt = match slot.format_spec {
                    Some(ref spec) => format!("{{:{spec}}}"),
                    None => "{}".to_owned(),
                };
                let single_fmt_lit = syn::LitStr::new(&single_fmt, span);

                if slot.has_reactive_read_call() {
                    always_reactive = true;
                    fmt_str.push_str(&single_fmt);
                    holes.push(quote! { #hole => ::core::write!(__nv_f, #single_fmt_lit, #expr_ts) });
                    format_args.push(expr_ts);
                } else {
                    let (r_ident, s_ident) = if let Some(ctx) = hoist.as_deref_mut() {
                        let idx = ctx.next_slot;
                        ctx.next_slot += 1;
                        let r = format_ident!("__nv_hr{}", idx, span = span);
                        let s = format_ident!("__nv_hs{}", idx, span = span);
                        ctx.captures.push(quote! {
                            let (#r, #s) =
                                #view::__macro_support::InterpWrap(&(#expr_ts))
                                    .capture_slot(move |__nv_v, __nv_f| {
                                        ::core::write!(__nv_f, #single_fmt_lit, __nv_v)
                                    });
                        });
                        hoisted_slots.push(s.clone());
                        (r, s)
                    } else {
                        let idx = local_slot_idx;
                        local_slot_idx += 1;
                        let r = format_ident!("__nv_r{}", idx, span = span);
                        let s = format_ident!("__nv_s{}", idx, span = span);
                        inline_captures.push(quote! {
                            let (#r, #s) =
                                #view::__macro_support::InterpWrap(&(#expr_ts))
                                    .capture_slot(move |__nv_v, __nv_f| {
                                        ::core::write!(__nv_f, #single_fmt_lit, __nv_v)
                                    });
                        });
                        (r, s)
                    };

                    reactive_flags.push(r_ident);
                    fmt_str.push_str("{}");
                    holes.push(quote! { #hole => ::core::write!(__nv_f, "{}", #s_ident) });
                    format_args.push(quote! { #s_ident });
                }
            }
        }
    }

    let fmt_lit = syn::LitStr::new(&fmt_str, span);
    let clone_hoisted: Vec<TokenStream> = hoisted_slots
        .iter()
        .map(|s| quote! { let #s = ::core::clone::Clone::clone(&#s); })
        .collect();
    let eager_import = (!inline_captures.is_empty()).then(|| {
        quote! {
            #[allow(unused_imports)]
            use #view::__macro_support::EagerInterpCapture as _;
        }
    });

    if flat.records {
        // In development builds the text around the expressions can change while the app runs.
        let is_reactive = if always_reactive {
            quote! { { let _ = (#(#reactive_flags,)*); true } }
        } else {
            quote! { false #(|| #reactive_flags)* }
        };
        return Ok(quote! {
            {
                #eager_import
                #(#inline_captures)*
                #(#clone_hoisted)*
                #view::origins::Interpolated::new(#is_reactive, move || {
                    #view::origins::interpolated(
                        &[#(#parts),*],
                        &|__nv_hole, __nv_f| match __nv_hole {
                            #(#holes,)*
                            _ => ::core::result::Result::Ok(()),
                        },
                    )
                })
            }
        });
    }

    if always_reactive {
        return Ok(quote! {
            {
                #eager_import
                #(#inline_captures)*
                #(#clone_hoisted)*
                #(let _ = #reactive_flags;)*
                #view::TextProp::Derived(::std::boxed::Box::new(move || {
                    ::std::borrow::Cow::Owned(::std::format!(#fmt_lit, #(#format_args),*))
                }))
            }
        });
    }

    let any_reactive = if reactive_flags.is_empty() {
        quote! { false }
    } else {
        quote! { #(#reactive_flags)||* }
    };

    Ok(quote! {
        {
            #eager_import
            #(#inline_captures)*
            if #any_reactive {
                #(#clone_hoisted)*
                #view::TextProp::Derived(::std::boxed::Box::new(move || {
                    ::std::borrow::Cow::Owned(::std::format!(#fmt_lit, #(#format_args),*))
                }))
            } else {
                #view::TextProp::Static(::std::borrow::Cow::Owned(
                    ::std::format!(#fmt_lit, #(#format_args),*),
                ))
            }
        }
    })
}
