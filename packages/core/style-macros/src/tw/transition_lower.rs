//! Lowering helpers for `tw!` `transition-*`, `duration-*`, `delay-*`, `ease-*`, `animate-*`,
//! and `starting:*` entry-pose utilities.

use nativeview_style_syntax::{AnimationPreset, Axis2D, EasingKind, TransitionPreset, UtilityDecl};
use proc_macro2::{Span, TokenStream};
use quote::quote;

use super::values::lower_size_px;

pub(crate) fn lower_transition_preset(target: TokenStream, preset: TransitionPreset) -> TokenStream {
    match preset {
        TransitionPreset::None => quote! { #target.transition_none() },
        TransitionPreset::Colors => quote! { #target.transition_colors() },
        TransitionPreset::Opacity => quote! { #target.transition_opacity() },
        TransitionPreset::Transform => quote! { #target.transition_transform() },
        TransitionPreset::All | TransitionPreset::Default | TransitionPreset::Shadow => {
            quote! { #target.transition_all() }
        }
    }
}

pub(crate) fn lower_animation_preset(target: TokenStream, preset: AnimationPreset) -> TokenStream {
    match preset {
        AnimationPreset::None => quote! { #target.animate_none() },
        AnimationPreset::Spin => quote! { #target.animate_spin() },
        AnimationPreset::Pulse => quote! { #target.animate_pulse() },
        AnimationPreset::Bounce => quote! { #target.animate_bounce() },
        AnimationPreset::Ping => quote! { #target.animate_ping() },
    }
}

pub(crate) fn lower_duration_or_delay_ms(ms: f32) -> u32 {
    if ms.is_finite() && ms >= 0.0 {
        ms.round().min(u32::MAX as f32) as u32
    } else {
        0u32
    }
}

pub(crate) fn lower_easing(
    target: TokenStream,
    kind: &EasingKind,
    span: Span,
) -> syn::Result<TokenStream> {
    match kind {
        EasingKind::Linear => Ok(quote! { #target.ease_linear() }),
        EasingKind::In => Ok(quote! { #target.ease_in() }),
        EasingKind::Out => Ok(quote! { #target.ease_out() }),
        EasingKind::InOut => Ok(quote! { #target.ease_in_out() }),
        EasingKind::Arbitrary(raw) => {
            let (x1, y1, x2, y2) = parse_cubic_bezier(raw, span)?;
            Ok(quote! { #target.ease_cubic_bezier(#x1, #y1, #x2, #y2) })
        }
    }
}

/// Lowers a utility prefixed with `starting:` onto `TypedStyle`'s entry-pose starting channels.
pub(crate) fn lower_starting_utility(
    target: TokenStream,
    decl: &UtilityDecl,
    themed: bool,
    span: Span,
) -> syn::Result<TokenStream> {
    match decl {
        UtilityDecl::Opacity(o) => Ok(quote! { #target.starting_opacity(#o) }),
        UtilityDecl::Scale { axis: Axis2D::Both, factor } => {
            Ok(quote! { #target.starting_scale(#factor) })
        }
        UtilityDecl::Translate { axis: Axis2D::X, value, negative } => {
            let px = lower_size_px(value, *negative, themed);
            Ok(quote! { #target.starting_translate_x(#px) })
        }
        UtilityDecl::Translate { axis: Axis2D::Y, value, negative } => {
            let px = lower_size_px(value, *negative, themed);
            Ok(quote! { #target.starting_translate_y(#px) })
        }
        _ => Err(syn::Error::new(
            span,
            "unsupported `starting:` utility: only `starting:opacity-*`, `starting:scale-*`, `starting:translate-x-*`, and `starting:translate-y-*` are supported",
        )),
    }
}

fn parse_cubic_bezier(raw: &str, span: Span) -> syn::Result<(f32, f32, f32, f32)> {
    let trimmed = raw.trim();
    let inner = trimmed
        .strip_prefix("cubic-bezier(")
        .and_then(|s| s.strip_suffix(')'))
        .ok_or_else(|| {
            syn::Error::new(
                span,
                format!("unsupported arbitrary easing `{raw}`: expected `cubic-bezier(x1,y1,x2,y2)`"),
            )
        })?;
    let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
    if parts.len() != 4 {
        return Err(syn::Error::new(
            span,
            format!("invalid `cubic-bezier` `{raw}`: expected 4 comma-separated numbers"),
        ));
    }
    let parse_num = |s: &str| -> syn::Result<f32> {
        let v: f32 = s.parse().map_err(|_| {
            syn::Error::new(span, format!("invalid number `{s}` in easing `{raw}`"))
        })?;
        if !v.is_finite() {
            return Err(syn::Error::new(span, format!("non-finite number `{s}` in easing `{raw}`")));
        }
        Ok(v)
    };
    let (x1, y1, x2, y2) = (
        parse_num(parts[0])?,
        parse_num(parts[1])?,
        parse_num(parts[2])?,
        parse_num(parts[3])?,
    );
    if !(0.0..=1.0).contains(&x1) || !(0.0..=1.0).contains(&x2) {
        return Err(syn::Error::new(
            span,
            format!("invalid `cubic-bezier` `{raw}`: x1 and x2 must be within `0.0..=1.0`"),
        ));
    }
    Ok((x1, y1, x2, y2))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tw::compile_tw_str;

    #[test]
    fn unsupported_starting_utility_errors_at_compile_time() {
        let err = compile_tw_str("starting:bg-red-500", Span::call_site())
            .expect_err("starting:bg-red-500 must fail at compile time");
        let msg = err.to_string();
        assert!(msg.contains("unsupported `starting:` utility"), "unexpected error: {msg}");
    }

    #[test]
    fn animate_presets_lower_to_typed_style_builders() {
        for (class, builder) in [
            ("animate-none", "animate_none"),
            ("animate-spin", "animate_spin"),
            ("animate-pulse", "animate_pulse"),
            ("animate-bounce", "animate_bounce"),
            ("animate-ping", "animate_ping"),
        ] {
            let out = compile_tw_str(class, Span::call_site())
                .unwrap_or_else(|e| panic!("`{class}` must lower: {e}"))
                .to_string();
            assert!(out.contains(&format!(". {builder} ()")), "`{class}` lowered to: {out}");
        }
    }

    #[test]
    fn animate_under_state_media_container_or_starting_variants_errors_at_compile_time() {
        for class in [
            "hover:animate-spin",
            "group-hover:animate-bounce",
            "md:animate-pulse",
            "motion-reduce:animate-none",
            "@md:animate-ping",
            "dark:focus:animate-spin",
        ] {
            let err = compile_tw_str(class, Span::call_site())
                .expect_err(class)
                .to_string();
            assert!(
                err.contains("`animate-*` cannot be combined with state, media, or container variants"),
                "`{class}`: {err}"
            );
        }
        let err = compile_tw_str("starting:animate-spin", Span::call_site())
            .expect_err("starting:animate-spin")
            .to_string();
        assert!(err.contains("unsupported `starting:` utility"), "{err}");
    }

    #[test]
    fn invalid_arbitrary_easing_errors_at_compile_time() {
        let err = compile_tw_str("ease-[bogus(1,2)]", Span::call_site())
            .expect_err("invalid arbitrary easing must fail at compile time");
        let msg = err.to_string();
        assert!(msg.contains("unsupported arbitrary easing"), "unexpected error: {msg}");
    }
}
