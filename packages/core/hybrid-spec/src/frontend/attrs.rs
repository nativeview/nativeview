//! Hybrid spec attributes: outer-only lookup, docs, every `#[repr(...)]`, and each marker attribute
//! parsed once into typed arguments checked against a strict key allow-list.

use proc_macro2::Span;
use syn::spanned::Spanned;
use syn::{AttrStyle, Attribute, Expr, Lit, LitInt, Meta};

use super::types::{error_at, reject_expr_attrs, unsigned};
use crate::error::SpecError;

/// Standard Rust attributes safe to accept and forward onto a `#[nativeview_hybrid_spec]` module.
pub const SAFE_MODULE_ATTRS: &[&str] = &[
    "doc",
    "allow",
    "warn",
    "deny",
    "forbid",
    "expect",
    "deprecated",
];

/// The markers this frontend understands: `#[nativeview_hybrid_spec]` plus the `nv_hybrid_*`
/// item markers; any other `nv_hybrid_*` is a typo.
const MARKERS: &[&str] = &[
    super::SPEC_ATTR,
    "nv_hybrid_enum",
    "nv_hybrid_tagged_enum",
    "nv_hybrid_struct",
    "nv_hybrid_union",
    "nv_hybrid_module",
    "nv_hybrid_view",
    "nv_hybrid_const",
    "nv_hybrid_alias",
    "nv_hybrid_handle",
    "nv_hybrid_c_fn",
];

/// Value-taking keys accepted by each attribute (`key = value`).
pub(super) mod keys {
    pub const SPEC: &[&str] = &["namespace"];
    pub const ENUM: &[&str] = &["c_prefix", "dart_fallback"];
    pub const ALIAS: &[&str] = &["close"];
    pub const HANDLE: &[&str] = &["close"];
    pub const RECORD: &[&str] = &["size", "size_64", "align", "default"];
    pub const MODULE: &[&str] = &[
        "name",
        "binding",
        "impl",
        "wire",
        "stateless",
        "surface_scoped",
        "web_config",
        "contract",
        "c_name",
    ];
    pub const VIEW: &[&str] = &["name", "binding", "symbol"];
    pub const PROP: &[&str] = &["default"];
    pub const NONE: &[&str] = &[];
}

fn outer(attrs: &[Attribute]) -> impl Iterator<Item = &Attribute> {
    attrs.iter().filter(|a| matches!(a.style, AttrStyle::Outer))
}

pub(super) fn is_named(a: &Attribute, name: &str) -> bool {
    a.path().segments.last().is_some_and(|s| s.ident == name)
}

/// Outer attribute whose last path segment is `name` (`nv_hybrid_module`, `nv::nv_hybrid_module`).
pub(super) fn find<'a>(attrs: &'a [Attribute], name: &str) -> Option<&'a Attribute> {
    outer(attrs).find(|a| is_named(a, name))
}

/// Outer member / field attribute spelled exactly `#[name]` (`#[a::prop]` is not `#[prop]`).
pub(super) fn find_member<'a>(attrs: &'a [Attribute], name: &str) -> Option<&'a Attribute> {
    outer(attrs).find(|a| a.path().is_ident(name))
}

pub(super) fn has_member(attrs: &[Attribute], name: &str) -> bool {
    find_member(attrs, name).is_some()
}

/// `#[cfg]` / `#[cfg_attr]` would silently keep or drop declarations: the frontend never
/// evaluates them, so they are rejected everywhere.
pub(super) fn reject_cfg(a: &Attribute) -> Result<(), SpecError> {
    match a.path().get_ident() {
        Some(i) if i == "cfg" || i == "cfg_attr" => Err(error_at(
            a.span(),
            format!("`#[{i}]` is not evaluated in hybrid specs; remove it"),
        )),
        _ => Ok(()),
    }
}

/// Human-readable attribute path (`allow` or `foo::bar`) for diagnostics.
pub(super) fn attr_name(a: &Attribute) -> String {
    a.path()
        .get_ident()
        .map(ToString::to_string)
        .unwrap_or_else(|| quote_path(a.path()))
}

/// Rejects any `#[cfg]` / `#[cfg_attr]` attribute in `attrs`.
pub(super) fn reject_cfg_attrs(attrs: &[Attribute]) -> Result<(), SpecError> {
    for a in attrs {
        reject_cfg(a)?;
    }
    Ok(())
}

/// The `nv_hybrid_*` markers in `attrs` are known, valid on this item kind (`allowed`,
/// described as `what`), outer, and each given at most once. `cfg` is rejected.
pub(super) fn check_markers(
    attrs: &[Attribute],
    allowed: &[&str],
    what: &str,
) -> Result<(), SpecError> {
    let mut seen: Vec<String> = Vec::new();
    for a in attrs {
        reject_cfg(a)?;
        let Some(seg) = a.path().segments.last() else {
            continue;
        };
        if a.path().is_ident("doc") || a.path().is_ident("repr") {
            if let Meta::NameValue(nv) = &a.meta {
                reject_expr_attrs(&nv.value)?;
            }
            continue;
        }
        let name = seg.ident.to_string();
        if name == "batchable" {
            if !allowed.contains(&"batchable") {
                return Err(error_at(
                    seg.span(),
                    "#[batchable] is only valid on #[nv_hybrid_module] traits and methods",
                ));
            }
            if matches!(a.style, AttrStyle::Inner(_)) {
                return Err(error_at(
                    a.span(),
                    "`#![batchable]` must be an outer attribute: `#[batchable]`",
                ));
            }
            if seen.contains(&name) {
                return Err(error_at(seg.span(), "`#[batchable]` is given twice"));
            }
            Args::parse(a, keys::NONE)?;
            seen.push(name);
            continue;
        }
        // The spec attribute does not share the `nv_hybrid_` prefix: match it by name so a
        // misplaced `#[nativeview_hybrid_spec]` is rejected instead of silently skipped.
        if !name.starts_with("nv_hybrid_") && name != super::SPEC_ATTR {
            continue;
        }
        if !MARKERS.contains(&name.as_str()) {
            return Err(error_at(
                seg.span(),
                format!("unknown hybrid spec attribute `#[{name}]`"),
            ));
        }
        if !allowed.contains(&name.as_str()) {
            return Err(error_at(
                seg.span(),
                format!("`#[{name}]` is not valid on {what}"),
            ));
        }
        if matches!(a.style, AttrStyle::Inner(_)) {
            return Err(error_at(
                a.span(),
                format!("`#![{name}]` must be an outer attribute: `#[{name}]`"),
            ));
        }
        if seen.contains(&name) {
            return Err(error_at(seg.span(), format!("`#[{name}]` is given twice")));
        }
        seen.push(name);
    }
    Ok(())
}

/// Standard single-identifier Rust attributes that are harmless on any spec member or field.
const STANDARD_ATTRS: &[&str] = &[
    "doc",
    "allow",
    "warn",
    "deny",
    "forbid",
    "expect",
    "deprecated",
    "must_use",
];

/// Tool namespaces whose attributes (`#[rustfmt::skip]`, `#[clippy::...]`) are harmless.
const TOOL_NAMESPACES: &[&str] = &["rustfmt", "clippy"];

/// The attributes on a trait member / record field / variant / parameter: standard Rust
/// attributes, plus each of `allowed` (single identifiers) at most once. `misplaced` names
/// attributes valid elsewhere, with the message explaining where. Anything else (`#[porp]`, a
/// misplaced `#[offset]`, `#[clippy::prop]`) is an error; the first offending attribute in source
/// order is the one reported.
pub(super) fn check_member_attrs(
    attrs: &[Attribute],
    allowed: &[&str],
    misplaced: &[(&str, &str)],
    what: &str,
) -> Result<(), SpecError> {
    let mut seen: Vec<String> = Vec::new();
    for a in attrs {
        reject_cfg(a)?;
        let path = a.path();
        let last = path
            .segments
            .last()
            .map(|s| s.ident.to_string())
            .unwrap_or_default();
        // A tool attribute is harmless, unless it is spelled like a member attribute.
        let member_like =
            allowed.contains(&last.as_str()) || misplaced.iter().any(|(m, _)| *m == last);
        let tool = path.segments.len() > 1
            && !member_like
            && path
                .segments
                .first()
                .is_some_and(|s| TOOL_NAMESPACES.iter().any(|t| s.ident == *t));
        if tool
            || path
                .get_ident()
                .is_some_and(|i| STANDARD_ATTRS.iter().any(|s| i == *s))
        {
            if let Meta::NameValue(nv) = &a.meta {
                reject_expr_attrs(&nv.value)?;
            }
            continue;
        }
        if let Some((_, message)) = misplaced.iter().find(|(m, _)| path.is_ident(m)) {
            return Err(error_at(a.span(), *message));
        }
        // Member attributes are single identifiers: `#[doc::prop]` is not `#[prop]`.
        let name = path
            .get_ident()
            .map(ToString::to_string)
            .unwrap_or_else(|| quote_path(path));
        if !allowed.contains(&name.as_str()) {
            return Err(error_at(
                a.span(),
                format!("unexpected attribute `#[{name}]` on {what}"),
            ));
        }
        if seen.contains(&name) {
            return Err(error_at(a.span(), format!("`#[{name}]` is given twice")));
        }
        seen.push(name);
    }
    Ok(())
}

/// Outer `///` and `/** */` doc lines (each trimmed), joined with `\n`. Inner `//!` docs are ignored.
pub(super) fn docs(attrs: &[Attribute]) -> Option<String> {
    let lines: Vec<String> = outer(attrs)
        .filter(|a| a.path().is_ident("doc"))
        .filter_map(|a| match &a.meta {
            Meta::NameValue(nv) => match &nv.value {
                Expr::Lit(syn::ExprLit {
                    lit: Lit::Str(s), ..
                }) => Some(doc_text(&s.value())),
                _ => None,
            },
            _ => None,
        })
        .collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// One doc attribute's text, trimmed. A `///` line is kept verbatim (`* bullet`, `**bold**`); in a
/// multi-line `/** ... */` comment each line's leading ` * ` / ` *` decoration is removed, and only
/// it, so Markdown and code-block indentation after it survive.
fn doc_text(raw: &str) -> String {
    if !raw.contains('\n') {
        return raw.strip_prefix(' ').unwrap_or(raw).trim_end().to_owned();
    }
    let lines: Vec<&str> = raw
        .lines()
        .map(|l| {
            let t = l.trim_start();
            match t.strip_prefix("* ") {
                Some(rest) => rest.trim_end(),
                None if t.trim_end() == "*" => "",
                None => t.trim_end(),
            }
        })
        .collect();
    lines.join("\n").trim_matches('\n').to_owned()
}

/// `a::b` for an attribute path in an error message.
fn quote_path(path: &syn::Path) -> String {
    let segments: Vec<String> = path.segments.iter().map(|s| s.ident.to_string()).collect();
    segments.join("::")
}

/// One attribute's `key = value` arguments, parsed once.
pub(super) struct Args {
    entries: Vec<(String, Expr)>,
}

impl Args {
    /// Parses a raw attribute argument token stream (`key = value, ...`); every key must be in
    /// `allowed` and carry a value, and no key may repeat.
    pub(super) fn parse_tokens(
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
    pub(super) fn parse(attr: &Attribute, allowed: &[&str]) -> Result<Self, SpecError> {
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

    pub(super) fn expr_span(&self, key: &str) -> Option<Span> {
        self.expr(key).map(Spanned::span)
    }

    pub(super) fn default(&self) -> Option<&Expr> {
        self.expr("default")
    }

    pub(super) fn string(&self, key: &str) -> Result<Option<String>, SpecError> {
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

    pub(super) fn bool(&self, key: &str) -> Result<Option<bool>, SpecError> {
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

    pub(super) fn usize(&self, key: &str) -> Result<Option<usize>, SpecError> {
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
pub(super) fn parse_event_retained(attr: &Attribute) -> Result<bool, SpecError> {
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
pub(super) struct Repr {
    /// Integer repr of an enum (`u8`, `u16`, `u32`, `i32`).
    pub(super) int: Option<String>,
    pub(super) align: Option<usize>,
}

/// Merges every outer `#[repr(...)]`: `C`, one integer repr, `align(N)`. `packed`,
/// `transparent`, and anything else is rejected.
pub(super) fn repr(attrs: &[Attribute]) -> Result<Repr, SpecError> {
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
pub(super) fn offset(attrs: &[Attribute], name: &str) -> Result<Option<usize>, SpecError> {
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
pub(super) fn variant_tag(attrs: &[Attribute]) -> Result<Option<u8>, SpecError> {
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
pub(super) fn span(attr: &Attribute) -> Span {
    attr.span()
}
