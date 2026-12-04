//! String interpolation lowering for `view!` bare text literals and `Text("...")`.
//!
//! - `StringAnalysis::Static(s)` -> `&'static str` literal (`Cow::Borrowed`, 0 heap allocs).
//! - `StringAnalysis::Dynamic(interp)`:
//!   - Slots containing explicit reactive read calls (`.get()`, `.read()`, `.with(`, etc.) evaluate
//!     inside the reactive `TextProp::Derived` closure.
//!   - All other slots capture through `nativeview_view::__macro_support::InterpWrap(&expr)`
//!     autoref specialization:
//!     - Reactive handles (`Signal`, `LocalSignal`, `ReadSignal`, `Memo`, `FieldSignal`,
//!       `CopyProp`, `SharedAtomHandle`, `SharedSignalHandle`) copy their 8-byte handle and mark
//!       the string reactive so `TextProp::Derived` updates automatically on change!
//!     - Plain local values (`String`, `&str`, `i32`, `f64`, structs) borrow `&expr` and format
//!       eagerly at mount with their exact format specifier (zero `E0382` double-move, zero
//!       effect overhead when all slots are non-reactive!).

use nativeview_view_syntax::{InterpPart, InterpSlotKind, InterpolatedString, StringAnalysis};
use proc_macro2::{Ident, Span, TokenStream};
use quote::{format_ident, quote};

/// Lowers `analysis` into an expression implementing `IntoTextProp<_>` (either a bare
/// `&'static str` literal for static strings or a `TextProp` for interpolated strings).
pub(crate) fn lower_string_analysis(
    analysis: &StringAnalysis,
    span: Span,
) -> syn::Result<TokenStream> {
    match analysis {
        StringAnalysis::Static(s) => {
            let lit = syn::LitStr::new(s, span);
            Ok(quote! { #lit })
        }
        StringAnalysis::Dynamic(interp) => lower_interpolated(interp, span),
    }
}

fn lower_interpolated(interp: &InterpolatedString, span: Span) -> syn::Result<TokenStream> {
    let mut fmt_str = String::with_capacity(interp.unescaped.len());
    let mut captures: Vec<TokenStream> = Vec::new();
    let mut reactive_flags: Vec<Ident> = Vec::new();
    let mut format_args: Vec<TokenStream> = Vec::new();
    let mut always_reactive = false;
    let mut slot_idx = 0usize;

    for part in &interp.parts {
        match part {
            InterpPart::Literal(lit) => {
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
                let expr_ts = syn::parse_str::<TokenStream>(&slot.expr).map_err(|e| {
                    syn::Error::new(
                        span,
                        format!("invalid interpolation expression `{}`: {e}", slot.expr),
                    )
                })?;

                if slot.has_reactive_read_call() {
                    always_reactive = true;
                    fmt_str.push('{');
                    if let Some(ref spec) = slot.format_spec {
                        fmt_str.push(':');
                        fmt_str.push_str(spec);
                    }
                    fmt_str.push('}');
                    format_args.push(expr_ts);
                } else {
                    let r_ident = format_ident!("__nv_r{slot_idx}");
                    let s_ident = format_ident!("__nv_s{slot_idx}");
                    slot_idx += 1;

                    let single_fmt = match slot.format_spec {
                        Some(ref spec) => format!("{{:{spec}}}"),
                        None => "{}".to_owned(),
                    };
                    let single_fmt_lit = syn::LitStr::new(&single_fmt, span);

                    captures.push(quote! {
                        let (#r_ident, #s_ident) =
                            ::nativeview_view::__macro_support::InterpWrap(&(#expr_ts))
                                .capture_slot(|__nv_v, __nv_f| {
                                    ::core::write!(__nv_f, #single_fmt_lit, __nv_v)
                                });
                    });
                    reactive_flags.push(r_ident);
                    fmt_str.push_str("{}");
                    format_args.push(quote! { #s_ident });
                }
            }
        }
    }

    let fmt_lit = syn::LitStr::new(&fmt_str, span);

    if always_reactive {
        return Ok(quote! {
            {
                #[allow(unused_imports)]
                use ::nativeview_view::__macro_support::EagerInterpCapture as _;
                #(#captures)*
                #(let _ = #reactive_flags;)*
                ::nativeview_view::TextProp::Derived(::std::boxed::Box::new(move || {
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
            #[allow(unused_imports)]
            use ::nativeview_view::__macro_support::EagerInterpCapture as _;
            #(#captures)*
            if #any_reactive {
                ::nativeview_view::TextProp::Derived(::std::boxed::Box::new(move || {
                    ::std::borrow::Cow::Owned(::std::format!(#fmt_lit, #(#format_args),*))
                }))
            } else {
                ::nativeview_view::TextProp::Static(::std::borrow::Cow::Owned(
                    ::std::format!(#fmt_lit, #(#format_args),*),
                ))
            }
        }
    })
}
