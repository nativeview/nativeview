//! Attribute argument, `#[event(retained)]`, `#[repr(...)]`, `#[offset(N)]`, and `#[tag(N)]`
//! parsers for hybrid spec items.

use proc_macro2::Span;
use syn::spanned::Spanned;
use syn::{Attribute, Expr, Lit, LitInt, Meta};

use super::{find_member, outer};
use crate::error::SpecError;
use crate::frontend::types::{error_at, reject_expr_attrs, unsigned};

/// One attribute's `key = value` arguments, parsed once.
pub(in crate::frontend) struct Args {
    entries: Vec<(String, Expr)>,
}

impl Args {
    /// Parses a raw attribute argument token stream (`key = value, ...`); every key must be in
    /// `allowed` and carry a value, and no key may repeat.
    pub(in crate::frontend) fn parse_tokens(
        tokens: proc_macro2::TokenStream,
        allowed: &[&str],
    ) -> Result<Self, SpecError> {
        let mut entries: Vec<(String, Expr)> = Vec::new();
        let mut failure: Option<SpecError> = None;
        syn::parse::Parser::parse2(
            |input: syn::parse::ParseStream<'_>| {
                while !input.is_empty() {
                    if allowed.is_empty() {
                        failure = Some(error_at(input.span(), "this attribute takes no arguments"));
                        let _: proc_macro2::TokenStream = input.parse()?;
                        return Ok(());
                    }
                    if input.peek(syn::LitStr) {
                        let lit: syn::LitStr = input.parse()?;
                        let hint = match allowed {
                            [only] => format!(
                                "expected `{only} = {:?}`, not a bare string literal",
                                lit.value()
                            ),
                            _ => format!(
                                "expected `key = value` (one of: {}), not a bare string literal",
                                allowed.join(", ")
                            ),
                        };
                        failure = Some(error_at(lit.span(), hint));
                        let _: proc_macro2::TokenStream = input.parse()?;
                        return Ok(());
                    }
                    let key_ident: syn::Ident = match input.call(syn::ext::IdentExt::parse_any) {
                        Ok(id) => id,
                        Err(e) => {
                            failure = Some(error_at(e.span(), e.to_string()));
                            let _: proc_macro2::TokenStream = input.parse()?;
                            return Ok(());
                        }
                    };
                    let span = key_ident.span();
                    let key = key_ident.to_string();
                    if input.peek(syn::Token![::]) {
                        failure = Some(error_at(span, "attribute keys are plain identifiers"));
                    } else if !allowed.contains(&key.as_str()) {
                        failure = Some(error_at(
                            span,
                            format!(
                                "unknown key `{key}` (expected one of: {})",
                                allowed.join(", ")
                            ),
                        ));
                    } else if !input.peek(syn::Token![=]) {
                        failure = Some(error_at(
                            span,
                            format!("`{key}` needs a value: `{key} = ...`"),
                        ));
                    } else if entries.iter().any(|(k, _)| *k == key) {
                        failure = Some(error_at(span, format!("`{key}` is given twice")));
                    }
                    if failure.is_some() {
                        let _: proc_macro2::TokenStream = input.parse()?;
                        return Ok(());
                    }
                    let _: syn::Token![=] = input.parse()?;
                    let value: Expr = input.parse()?;
                    if let Err(err) = reject_expr_attrs(&value) {
                        failure = Some(err);
                        let _: proc_macro2::TokenStream = input.parse()?;
                        return Ok(());
                    }
                    entries.push((key, value));
                    if !input.is_empty() {
                        let _: syn::Token![,] = input.parse()?;
                    }
                }
                Ok(())
            },
            tokens,
        )
        .map_err(|e| error_at(e.span(), e.to_string()))?;
        if let Some(e) = failure {
            return Err(e);
        }
        Ok(Self { entries })
    }

    /// Parses `#[attr]` / `#[attr(key = value, ...)]`; every key must be in `allowed` and carry a
    /// value, and no key may repeat. `#[attr = value]` is rejected.
    pub(in crate::frontend) fn parse(attr: &Attribute, allowed: &[&str]) -> Result<Self, SpecError> {
        match &attr.meta {
            Meta::Path(_) => Ok(Self {
                entries: Vec::new(),
            }),
            Meta::NameValue(nv) if allowed.is_empty() => Err(error_at(
                nv.eq_token.span,
                "this attribute takes no arguments",
            )),
            Meta::NameValue(nv) => Err(error_at(
                nv.eq_token.span,
                "use `#[attr(key = value)]`, not `#[attr = value]`",
            )),
            Meta::List(list) => Self::parse_tokens(list.tokens.clone(), allowed),
        }
    }

    fn expr(&self, key: &str) -> Option<&Expr> {
        self.entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub(in crate::frontend) fn expr_span(&self, key: &str) -> Option<Span> {
        self.expr(key).map(Spanned::span)
    }

    pub(in crate::frontend) fn default(&self) -> Option<&Expr> {
        self.expr("default")
    }

    pub(in crate::frontend) fn string(&self, key: &str) -> Result<Option<String>, SpecError> {
        let Some(expr) = self.expr(key) else {
            return Ok(None);
        };
        reject_expr_attrs(expr)?;
        match expr {
            Expr::Lit(syn::ExprLit {
                lit: Lit::Str(s), ..
            }) => Ok(Some(s.value())),
            other => Err(error_at(
                other.span(),
                format!("expected a string for `{key}`"),
            )),
        }
    }

    pub(in crate::frontend) fn bool(&self, key: &str) -> Result<Option<bool>, SpecError> {
        let Some(expr) = self.expr(key) else {
            return Ok(None);
        };
        reject_expr_attrs(expr)?;
        match expr {
            Expr::Lit(syn::ExprLit {
                lit: Lit::Bool(b), ..
            }) => Ok(Some(b.value)),
            other => Err(error_at(
                other.span(),
                format!("expected a bool (`true` or `false`) for `{key}`"),
            )),
        }
    }

    pub(in crate::frontend) fn usize(&self, key: &str) -> Result<Option<usize>, SpecError> {
        self.expr(key)
            .map(|v| {
                let n = unsigned(v, key)?;
                usize::try_from(n)
                    .map_err(|_| error_at(v.span(), format!("`{key}` {n} exceeds usize::MAX")))
            })
            .transpose()
    }
}

/// Parses `#[event]` (`false`) or `#[event(retained)]` (`true`), rejecting unknown flags or `=`.
pub(in crate::frontend) fn parse_event_retained(attr: &Attribute) -> Result<bool, SpecError> {
    match &attr.meta {
        Meta::Path(_) => Ok(false),
        Meta::NameValue(nv) => Err(error_at(
            nv.eq_token.span,
            "use `#[event]` or `#[event(retained)]`, not `#[event = ...]`",
        )),
        Meta::List(list) => {
            let mut retained = false;
            let mut failure: Option<SpecError> = None;
            list.parse_args_with(|input: syn::parse::ParseStream<'_>| {
                while !input.is_empty() {
                    let flag: syn::Ident = input.call(syn::ext::IdentExt::parse_any)?;
                    if flag == "retained" && !input.peek(syn::Token![=]) {
                        if retained {
                            failure = Some(error_at(flag.span(), "`retained` is given twice"));
                            let _: proc_macro2::TokenStream = input.parse()?;
                            return Ok(());
                        }
                        retained = true;
                    } else {
                        failure = Some(error_at(
                            flag.span(),
                            format!("unknown `#[event(...)]` flag `{flag}` (only `retained` is supported)"),
                        ));
                        let _: proc_macro2::TokenStream = input.parse()?;
                        return Ok(());
                    }
                    if !input.is_empty() {
                        let _: syn::Token![,] = input.parse()?;
                    }
                }
                Ok(())
            })
            .map_err(|e| error_at(e.span(), e.to_string()))?;
            if let Some(e) = failure {
                return Err(e);
            }
            Ok(retained)
        }
    }
}

/// Everything every `#[repr(...)]` on an item says.
#[derive(Default)]
pub(in crate::frontend) struct Repr {
    /// Integer repr of an enum (`u8`, `u16`, `u32`, `i32`).
    pub(in crate::frontend) int: Option<String>,
    pub(in crate::frontend) align: Option<usize>,
}

/// Merges every outer `#[repr(...)]`: `C`, one integer repr, `align(N)`. `packed`,
/// `transparent`, and anything else is rejected.
pub(in crate::frontend) fn repr(attrs: &[Attribute]) -> Result<Repr, SpecError> {
    let mut out = Repr::default();
    for attr in outer(attrs).filter(|a| a.path().is_ident("repr")) {
        attr.parse_nested_meta(|meta| {
            let span = meta.path.span();
            let key = meta
                .path
                .get_ident()
                .map(ToString::to_string)
                .unwrap_or_default();
            match key.as_str() {
                "C" => Ok(()),
                "u8" | "u16" | "u32" | "i32" => match &out.int {
                    Some(prev) if *prev == key => {
                        Err(meta.error(format!("`repr({key})` is given twice")))
                    }
                    Some(prev) => {
                        Err(meta.error(format!("conflicting integer reprs `{prev}` and `{key}`")))
                    }
                    None => {
                        out.int = Some(key);
                        Ok(())
                    }
                },
                "align" => {
                    let content;
                    syn::parenthesized!(content in meta.input);
                    let n: LitInt = content
                        .parse()
                        .map_err(|_| meta.error("expected `align(N)` with an integer N"))?;
                    if !content.is_empty() {
                        return Err(meta.error("expected `align(N)` with an integer N"));
                    }
                    let n = n.base10_parse::<usize>()?;
                    if !n.is_power_of_two() {
                        return Err(meta.error("`align(N)` needs a power of two"));
                    }
                    if out.align.replace(n).is_some() {
                        return Err(meta.error("`align(N)` is given twice"));
                    }
                    Ok(())
                }
                "packed" => Err(syn::Error::new(
                    span,
                    "packed layouts are not supported in hybrid specs",
                )),
                _ => Err(syn::Error::new(
                    span,
                    format!("unsupported `#[repr({key})]` in hybrid spec"),
                )),
            }
        })
        .map_err(|e| error_at(e.span(), e.to_string()))?;
    }
    Ok(out)
}

/// `#[offset(N)]` / `#[offset64(N)]` on a record field.
pub(in crate::frontend) fn offset(attrs: &[Attribute], name: &str) -> Result<Option<usize>, SpecError> {
    let Some(attr) = find_member(attrs, name) else {
        return Ok(None);
    };
    let lit: LitInt = attr.parse_args().map_err(|e| {
        error_at(
            e.span(),
            format!("expected `#[{name}(N)]` with a non-negative integer N: {e}"),
        )
    })?;
    lit.base10_parse::<usize>().map(Some).map_err(|_| {
        error_at(
            lit.span(),
            format!("expected `#[{name}(N)]` with a non-negative integer N that fits usize"),
        )
    })
}

/// Optional `#[tag(N)]` (`0..=255`) on a `#[nv_hybrid_tagged_enum]` variant.
pub(in crate::frontend) fn variant_tag(attrs: &[Attribute]) -> Result<Option<u8>, SpecError> {
    let Some(attr) = find_member(attrs, "tag") else {
        return Ok(None);
    };
    let lit: LitInt = attr.parse_args().map_err(|e| {
        error_at(
            e.span(),
            format!("expected `#[tag(N)]` with a wire tag in 0..=255: {e}"),
        )
    })?;
    lit.base10_parse::<u8>().map(Some).map_err(|_| {
        error_at(
            lit.span(),
            "expected `#[tag(N)]` with an integer wire tag in 0..=255",
        )
    })
}

/// The span to report a whole attribute at.
pub(in crate::frontend) fn span(attr: &Attribute) -> Span {
    attr.span()
}
