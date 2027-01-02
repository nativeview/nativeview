//! Attribute parsing, validation, and partitioning for `#[component]` functions and parameters.

use proc_macro2::Span;
use syn::{Attribute, Expr, Token};

use super::props::PropKind;

/// Parsed `#[prop(...)]` options with spans for targeted diagnostics.
#[derive(Default)]
pub(crate) struct PropAttr {
    pub(crate) default: bool,
    pub(crate) default_span: Option<Span>,
    pub(crate) default_expr: Option<Expr>,
    pub(crate) optional: bool,
    pub(crate) optional_span: Option<Span>,
    pub(crate) into: bool,
    pub(crate) into_span: Option<Span>,
    pub(crate) strip_option: bool,
    pub(crate) strip_option_span: Option<Span>,
    pub(crate) required: bool,
    pub(crate) required_span: Option<Span>,
}

impl PropAttr {
    pub(crate) fn parse_from_attrs(attrs: &mut Vec<Attribute>) -> syn::Result<Self> {
        let mut out = Self::default();
        let mut kept = Vec::with_capacity(attrs.len());
        for attr in attrs.drain(..) {
            if !attr.path().is_ident("prop") {
                kept.push(attr);
                continue;
            }
            attr.parse_nested_meta(|meta| {
                let span = meta.path.get_ident().map_or_else(Span::call_site, |i| i.span());
                if meta.path.is_ident("default") {
                    out.default = true;
                    out.default_span = Some(span);
                    if meta.input.peek(Token![=]) {
                        let _eq: Token![=] = meta.input.parse()?;
                        out.default_expr = Some(meta.input.parse()?);
                    }
                    Ok(())
                } else if meta.path.is_ident("optional") {
                    out.optional = true;
                    out.optional_span = Some(span);
                    Ok(())
                } else if meta.path.is_ident("into") {
                    out.into = true;
                    out.into_span = Some(span);
                    Ok(())
                } else if meta.path.is_ident("strip_option") {
                    out.strip_option = true;
                    out.strip_option_span = Some(span);
                    Ok(())
                } else if meta.path.is_ident("required") {
                    out.required = true;
                    out.required_span = Some(span);
                    Ok(())
                } else {
                    Err(meta.error(
                        "unsupported `#[prop(...)]` option; expected `default`, `default = expr`, `optional`, `into`, `strip_option`, or `required`",
                    ))
                }
            })?;
        }
        *attrs = kept;
        Ok(out)
    }

    /// Rejects conflicting or no-op `#[prop(...)]` combinations with targeted spans.
    pub(crate) fn validate(&self, kind: &PropKind) -> syn::Result<()> {
        if self.required && self.optional {
            return Err(syn::Error::new(
                self.required_span
                    .or(self.optional_span)
                    .unwrap_or_else(Span::call_site),
                "`#[prop(required)]` and `#[prop(optional)]` are mutually exclusive",
            ));
        }
        if self.required && self.default {
            return Err(syn::Error::new(
                self.required_span
                    .or(self.default_span)
                    .unwrap_or_else(Span::call_site),
                "`#[prop(required)]` and `#[prop(default)]` are mutually exclusive",
            ));
        }
        if self.into
            && matches!(
                kind,
                PropKind::Prop(_)
                    | PropKind::OptProp(_)
                    | PropKind::TextProp
                    | PropKind::OptTextProp
                    | PropKind::AnyView
                    | PropKind::ChildrenFn
                    | PropKind::OptAnyView
                    | PropKind::OptChildrenFn
            )
        {
            return Err(syn::Error::new(
                self.into_span.unwrap_or_else(Span::call_site),
                "`#[prop(into)]` is not valid on `Prop`/`OptProp`/`TextProp`/`OptTextProp`/`AnyView`/`ChildrenFn` (they already perform reactive/view conversion)",
            ));
        }
        if self.strip_option
            && !matches!(
                kind,
                PropKind::OptAnyView | PropKind::OptChildrenFn | PropKind::OptionInner(_)
            )
        {
            return Err(syn::Error::new(
                self.strip_option_span.unwrap_or_else(Span::call_site),
                "`#[prop(strip_option)]` can only be used on `Option<T>` parameters",
            ));
        }
        Ok(())
    }
}

/// Partitioned function-level attributes from a `#[component]` item.
pub(crate) struct PartitionedFnAttrs {
    /// `#[cfg(...)]` and lint attrs (`allow`/`expect`/`warn`/`deny`/`forbid`) replicated onto
    /// `struct Foo`, `impl Foo`, `impl View for Foo`, `FooBuilder`, and its `impl`s.
    pub(crate) shared_item_attrs: Vec<Attribute>,
    /// Lint attrs (`allow`/`expect`/`warn`/`deny`/`forbid`) also applied to `__nv_render`.
    pub(crate) render_lint_attrs: Vec<Attribute>,
    /// `#[doc]` and remaining struct-level attributes (`deprecated`, `must_use`, etc.).
    pub(crate) struct_only_attrs: Vec<Attribute>,
    /// Function-only attributes (`inline`, `track_caller`, `cold`) routed strictly to
    /// `__nv_render` and `mount_body`.
    pub(crate) fn_only_attrs: Vec<Attribute>,
}

pub(crate) fn partition_fn_attrs(attrs: &[Attribute]) -> PartitionedFnAttrs {
    let mut shared_item_attrs = Vec::new();
    let mut render_lint_attrs = Vec::new();
    let mut struct_only_attrs = Vec::new();
    let mut fn_only_attrs = Vec::new();

    for attr in attrs {
        let p = attr.path();
        if p.is_ident("cfg") {
            shared_item_attrs.push(attr.clone());
        } else if is_lint_attr(attr) {
            shared_item_attrs.push(attr.clone());
            render_lint_attrs.push(attr.clone());
        } else if p.is_ident("doc") {
            struct_only_attrs.push(attr.clone());
        } else if p.is_ident("inline") || p.is_ident("track_caller") || p.is_ident("cold") {
            fn_only_attrs.push(attr.clone());
        } else {
            struct_only_attrs.push(attr.clone());
        }
    }

    PartitionedFnAttrs {
        shared_item_attrs,
        render_lint_attrs,
        struct_only_attrs,
        fn_only_attrs,
    }
}

/// Partitioned parameter-level attributes (after `#[prop(...)]` has been stripped).
pub(crate) struct ExtractedParamAttrs {
    pub(crate) lint_attrs: Vec<Attribute>,
    pub(crate) doc_attrs: Vec<Attribute>,
}

/// Validates and extracts parameter attributes (after `#[prop(...)]` has been stripped):
/// forwards lint attributes (`#[allow/expect/warn/deny/forbid(...)]`) onto `__nv_render` params,
/// preserves `#[doc]` attributes for generated struct fields and builder setters, and rejects
/// unsupported `#[cfg(...)]` / `#[cfg_attr(...)]` with a clear compile error.
pub(crate) fn extract_param_attrs(attrs: &[Attribute]) -> syn::Result<ExtractedParamAttrs> {
    let mut lint_attrs = Vec::new();
    let mut doc_attrs = Vec::new();
    for attr in attrs {
        if attr.path().is_ident("cfg") || attr.path().is_ident("cfg_attr") {
            return Err(syn::Error::new_spanned(
                attr,
                "`#[cfg]` / `#[cfg_attr]` on `#[component]` parameters is not supported",
            ));
        }
        if attr.path().is_ident("doc") {
            doc_attrs.push(attr.clone());
        } else if is_lint_attr(attr) {
            lint_attrs.push(attr.clone());
        } else {
            return Err(syn::Error::new_spanned(
                attr,
                "unsupported attribute on `#[component]` parameter; expected `#[prop(...)]`, doc comment, or a lint attribute (`#[allow(...)]`)",
            ));
        }
    }
    Ok(ExtractedParamAttrs {
        lint_attrs,
        doc_attrs,
    })
}

pub(crate) fn is_lint_attr(attr: &Attribute) -> bool {
    let p = attr.path();
    p.is_ident("allow")
        || p.is_ident("expect")
        || p.is_ident("warn")
        || p.is_ident("deny")
        || p.is_ident("forbid")
}
