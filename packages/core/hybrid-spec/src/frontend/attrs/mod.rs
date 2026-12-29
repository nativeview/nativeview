//! Hybrid spec attributes: outer-only lookup, docs, every `#[repr(...)]`, and each marker attribute
//! parsed once into typed arguments checked against a strict key allow-list.

mod parse;

use syn::spanned::Spanned;
use syn::{AttrStyle, Attribute, Expr, Lit, Meta};

pub(super) use parse::{Args, offset, parse_event_retained, repr, span, variant_tag};
use super::types::{error_at, reject_expr_attrs};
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
    ];
    pub const VIEW: &[&str] = &["name", "symbol"];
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
