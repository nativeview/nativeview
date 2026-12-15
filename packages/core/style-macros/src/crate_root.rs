//! Resolves the expansion root for `nativeview-style` macros (`tw!`, `define_tokens!`,
//! `create_theme!`, `css_theme!`, `include_css_theme!`, `recipe!`) so consumers depending only
//! on `nativeview` or `nativeview-view` (including Cargo renames) never need a direct
//! `nativeview-style` dependency.

use proc_macro2::{Group, Ident, Spacing, Span, TokenStream, TokenTree};
use proc_macro_crate::{crate_name, FoundCrate};
use quote::quote;

fn ident_for(name: &str, span: Span) -> Ident {
    Ident::new(name, span)
}

/// Returns `Some(root_tokens)` only when the resolved `nativeview-style` root differs from the
/// default `::nativeview_style`. Returning `None` enables an O(1) pass-through fast path.
fn non_default_style_root() -> Option<TokenStream> {
    if let Ok(FoundCrate::Itself) = crate_name("nativeview") {
        return Some(quote! { ::nativeview::__macro_support::style });
    }
    if let Ok(found) = crate_name("nativeview-style") {
        return match found {
            FoundCrate::Itself => None,
            FoundCrate::Name(name) if name == "nativeview_style" => None,
            FoundCrate::Name(name) => {
                let ident = ident_for(&name, Span::call_site());
                Some(quote! { ::#ident })
            }
        };
    }
    if let Ok(found) = crate_name("nativeview-view") {
        return match found {
            FoundCrate::Itself => Some(quote! { ::nativeview_view::__macro_support::style }),
            FoundCrate::Name(name) => {
                let ident = ident_for(&name, Span::call_site());
                Some(quote! { ::#ident::__macro_support::style })
            }
        };
    }
    if let Ok(FoundCrate::Name(name)) = crate_name("nativeview") {
        let ident = ident_for(&name, Span::call_site());
        return Some(quote! { ::#ident::__macro_support::style });
    }
    None
}

/// Qualifies every generated `::nativeview_style` prefix in `ts` through the invoking crate's
/// resolved root (`nativeview-style`, `nativeview-view::__macro_support::style`, or
/// `<nativeview>::__macro_support::style`).
pub(crate) fn qualify_style_crate(ts: TokenStream) -> TokenStream {
    let Some(root) = non_default_style_root() else {
        return ts;
    };
    rewrite_crate_prefix(ts, "nativeview_style", &root)
}

fn respan_stream(ts: TokenStream, span: Span) -> TokenStream {
    ts.into_iter()
        .map(|mut tt| {
            tt.set_span(span);
            tt
        })
        .collect()
}

fn rewrite_crate_prefix(ts: TokenStream, target_crate: &str, replacement: &TokenStream) -> TokenStream {
    let tokens: Vec<TokenTree> = ts.into_iter().collect();
    let mut out = TokenStream::new();
    let mut i = 0;
    while i < tokens.len() {
        if i + 2 < tokens.len()
            && let TokenTree::Punct(p0) = &tokens[i]
            && p0.as_char() == ':'
            && p0.spacing() == Spacing::Joint
            && let TokenTree::Punct(p1) = &tokens[i + 1]
            && p1.as_char() == ':'
            && let TokenTree::Ident(id) = &tokens[i + 2]
            && id == target_crate
        {
            out.extend(respan_stream(replacement.clone(), id.span()));
            i += 3;
            continue;
        }
        match &tokens[i] {
            TokenTree::Group(g) => {
                let mut rebuilt = Group::new(
                    g.delimiter(),
                    rewrite_crate_prefix(g.stream(), target_crate, replacement),
                );
                rebuilt.set_span(g.span());
                out.extend([TokenTree::Group(rebuilt)]);
            }
            other => out.extend([other.clone()]),
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_nested_style_crate_prefixes() {
        let input = quote! {
            ::nativeview_style::StyleSpec::themed(1u64, |t: &::nativeview_style::ThemeValues| {
                let mut s = ::nativeview_style::TypedStyle::new();
                s.bg(t.color(::nativeview_style::SemanticColor::Primary))
            })
        };
        let replacement = quote! { ::nv_custom::__macro_support::style };
        let rewritten = rewrite_crate_prefix(input, "nativeview_style", &replacement).to_string();
        assert!(!rewritten.contains("nativeview_style"));
        assert_eq!(
            rewritten
                .matches(":: nv_custom :: __macro_support :: style")
                .count(),
            4
        );
    }
}
