//! Token-stream emission for runtime guards (`__nv_theme` / `__nv_env`) and unified
//! `RulePredicate` builders in `tw!` / `recipe!`.

use nativeview_style_syntax::{AnchoredFallback, ColorSchemeVariant, PlatformVariant};
use proc_macro2::TokenStream;
use quote::quote;

use super::analyze::{
    AttrAtomSpec, ClassifiedVariants, ContainerAtomSpec, ContrastKind, OrientationKind,
};
use super::state_flag::StateFlag;

impl ClassifiedVariants {
    /// Builds an optional `if <guard>` boolean expression against `__nv_theme` and `__nv_env`.
    pub(crate) fn guard_expr(&self) -> Option<TokenStream> {
        let mut conds: Vec<TokenStream> = Vec::new();
        for p in &self.platforms {
            let pk = quote! { ::nativeview_style::PlatformKind };
            let c = match p {
                PlatformVariant::Ios => quote! { ::core::matches!(__nv_env.platform, #pk::Ios) },
                PlatformVariant::Android => {
                    quote! { ::core::matches!(__nv_env.platform, #pk::Android) }
                }
                PlatformVariant::Macos => {
                    quote! { ::core::matches!(__nv_env.platform, #pk::Macos) }
                }
                PlatformVariant::Windows => {
                    quote! { ::core::matches!(__nv_env.platform, #pk::Windows) }
                }
                PlatformVariant::Linux => {
                    quote! { ::core::matches!(__nv_env.platform, #pk::Linux) }
                }
                PlatformVariant::Web => quote! { ::core::matches!(__nv_env.platform, #pk::Web) },
                PlatformVariant::Tv => quote! { ::core::matches!(__nv_env.platform, #pk::Tv) },
                PlatformVariant::Desktop => quote! { __nv_env.platform.is_desktop() },
                PlatformVariant::Mobile => quote! { __nv_env.platform.is_mobile() },
            };
            conds.push(c);
        }
        for cs in &self.color_schemes {
            let c = match cs {
                ColorSchemeVariant::Dark => quote! { __nv_theme.is_dark },
                ColorSchemeVariant::Light => quote! { !__nv_theme.is_dark },
                ColorSchemeVariant::HighContrast => quote! { __nv_theme.high_contrast },
            };
            conds.push(c);
        }
        if let Some(is_rtl) = self.rtl {
            conds.push(if is_rtl {
                quote! { __nv_env.is_rtl }
            } else {
                quote! { !__nv_env.is_rtl }
            });
        }
        if let Some(rm) = self.env_reduced_motion {
            conds.push(if rm {
                quote! { __nv_env.reduced_motion }
            } else {
                quote! { !__nv_env.reduced_motion }
            });
        }
        if let Some(cp) = self.env_pointer_coarse {
            conds.push(if cp {
                quote! { __nv_env.coarse_pointer }
            } else {
                quote! { !__nv_env.coarse_pointer }
            });
        }
        if conds.is_empty() {
            None
        } else {
            Some(quote! { #(#conds)&&* })
        }
    }

    /// Builds a `MediaQuery` token expression from all media features.
    pub(crate) fn media_query_tokens(&self) -> TokenStream {
        let ms = quote! { ::nativeview_style::__macro_support };
        let mut expr = quote! { #ms::MediaQuery::EMPTY };
        if let Some(min) = self.media_min_px {
            expr = quote! { #expr.and_min_width(#min) };
        }
        if let Some(max) = self.media_max_px {
            expr = quote! { #expr.and_max_width(#max) };
        }
        if let Some(rm) = self.media_reduced_motion {
            expr = quote! { #expr.and_reduced_motion(#rm) };
        }
        if let Some(coarse) = self.media_pointer_coarse {
            let ptr = if coarse {
                quote! { #ms::MediaPointer::Coarse }
            } else {
                quote! { #ms::MediaPointer::Fine }
            };
            expr = quote! { #expr.and_pointer(#ptr) };
        }
        if let Some(is_print) = self.media_print {
            expr = if is_print {
                quote! { #expr.and_print() }
            } else {
                quote! { #expr.and_not_print() }
            };
        }
        if let Some(orient) = self.media_orientation {
            let o = match orient {
                OrientationKind::Portrait => quote! { #ms::MediaOrientation::Portrait },
                OrientationKind::Landscape => quote! { #ms::MediaOrientation::Landscape },
            };
            expr = quote! { #expr.and_orientation(#o) };
        }
        if let Some(contrast) = self.media_contrast {
            let c = match contrast {
                ContrastKind::More => quote! { #ms::MediaContrast::More },
                ContrastKind::Less => quote! { #ms::MediaContrast::Less },
            };
            expr = quote! { #expr.and_contrast(#c) };
        }
        if let Some(fc) = self.media_forced_colors {
            expr = quote! { #expr.and_forced_colors(#fc) };
        }
        expr
    }

    /// Builds a unified `RulePredicate` token expression combining `@media`, `0..=4 @container`,
    /// self state, `group`, `peer`, `data-*`, and `:has(...)`.
    pub(crate) fn rule_predicate_tokens(&self) -> TokenStream {
        let ms = quote! { ::nativeview_style::__macro_support };
        let mut expr = quote! { <#ms::RulePredicate as ::core::default::Default>::default() };
        if self.has_media() {
            let mq = self.media_query_tokens();
            expr = quote! { #expr.with_media(#mq) };
        }
        for c in &self.containers {
            let cq = container_atom_query_tokens(c);
            let atom = match &c.name {
                Some(name) => quote! { #ms::ContainerAtom::named(#name, #cq) },
                None => quote! { #ms::ContainerAtom::unnamed(#cq) },
            };
            expr = quote! { #expr.with_container(#atom) };
        }
        if !self.states.is_empty() {
            let mask = combine_flags_tokens(&self.states);
            expr = quote! { #expr.with_self_state(#mask) };
        }
        if let Some(ref g) = self.group {
            let mask = combine_flags_tokens(&g.states);
            let target = match &g.name {
                Some(n) => quote! { #ms::TargetStateMatch::named(#n, #mask) },
                None => quote! { #ms::TargetStateMatch::unnamed(#mask) },
            };
            expr = quote! { #expr.with_group(#target) };
        }
        if let Some(ref p) = self.peer {
            let mask = combine_flags_tokens(&p.states);
            let target = match &p.name {
                Some(n) => quote! { #ms::TargetStateMatch::named(#n, #mask) },
                None => quote! { #ms::TargetStateMatch::unnamed(#mask) },
            };
            expr = quote! { #expr.with_peer(#target) };
        }
        for a in &self.attrs {
            let attr_tok = attr_atom_tokens(a);
            expr = quote! { #expr.with_attr(#attr_tok) };
        }
        if let Some(ref hc) = self.has_child {
            let direct = hc.direct_only;
            let state_tok = if hc.states.is_empty() {
                quote! { #ms::InteractionState::NONE }
            } else {
                combine_flags_tokens(&hc.states)
            };
            let attr_tok = match &hc.attr {
                Some(a) => {
                    let t = attr_atom_tokens(a);
                    quote! { ::core::option::Option::Some(#t) }
                }
                None => quote! { ::core::option::Option::None },
            };
            expr = quote! {
                #expr.with_has_child(#ms::HasChildPredicate {
                    state: #state_tok,
                    attr: #attr_tok,
                    direct_only: #direct,
                })
            };
        }
        expr
    }
}

fn container_atom_query_tokens(c: &ContainerAtomSpec) -> TokenStream {
    let ms = quote! { ::nativeview_style::__macro_support };
    let mut expr = quote! { #ms::ContainerQuery::EMPTY };
    if let Some(min) = c.min_px {
        expr = quote! { #expr.and_min_width(#min) };
    }
    if let Some(max) = c.max_px {
        expr = quote! { #expr.and_max_width(#max) };
    }
    if let Some(fb) = c.anchored {
        let v = match fb {
            AnchoredFallback::FlipBlock => quote! { #ms::AnchoredFallbackQuery::FlipBlock },
            AnchoredFallback::FlipInline => quote! { #ms::AnchoredFallbackQuery::FlipInline },
            AnchoredFallback::FlipBoth => quote! { #ms::AnchoredFallbackQuery::FlipBoth },
            AnchoredFallback::Any => quote! { #ms::AnchoredFallbackQuery::Any },
            AnchoredFallback::None => quote! { #ms::AnchoredFallbackQuery::None },
        };
        expr = quote! { #expr.and_anchored_fallback(#v) };
    }
    expr
}

fn attr_atom_tokens(a: &AttrAtomSpec) -> TokenStream {
    let ms = quote! { ::nativeview_style::__macro_support };
    let k = &a.key;
    match &a.value {
        Some(v) => quote! { #ms::AttrMatch::equals(#k, #v) },
        None => quote! { #ms::AttrMatch::exists(#k) },
    }
}

fn combine_flags_tokens(flags: &[StateFlag]) -> TokenStream {
    let parts: Vec<TokenStream> = flags.iter().map(|s| s.tokens()).collect();
    quote! { #(#parts)|* }
}
