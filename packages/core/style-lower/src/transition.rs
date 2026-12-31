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
        TransitionPreset::Shape => quote! { #target.transition_shape() },
        TransitionPreset::Filter => quote! { #target.transition_filter() },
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

/// Returns `true` when `raw` begins (after optional CSS ASCII whitespace and `/* ... */`
/// comments — never Unicode whitespace like `\u{00A0}`) with case-insensitive `linear(`.
fn starts_with_css_linear(raw: &str) -> bool {
    let b = raw.as_bytes();
    let mut pos = 0usize;
    loop {
        while pos < b.len() && matches!(b[pos], b' ' | b'\t' | b'\n' | b'\r' | 0x0C) {
            pos += 1;
        }
        if b.get(pos..pos + 2) == Some(b"/*") {
            pos += 2;
            let mut closed = false;
            while pos + 1 < b.len() {
                if b[pos] == b'*' && b[pos + 1] == b'/' {
                    pos += 2;
                    closed = true;
                    break;
                }
                pos += 1;
            }
            if !closed {
                return false;
            }
        } else {
            break;
        }
    }
    b.get(pos..pos + 6)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"linear"))
        && b.get(pos + 6) == Some(&b'(')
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
            if starts_with_css_linear(raw) {
                let stops = nativeview_physics::parse_css_linear_easing(raw).map_err(|e| {
                    syn::Error::new(span, format!("invalid `linear()` easing `{raw}`: {e}"))
                })?;
                let ms = quote! { ::nativeview_style::__macro_support };
                let items = stops.iter().map(|s| {
                    let input = s.input;
                    let output = s.output;
                    quote! { #ms::LinearStop { input: #input, output: #output } }
                });
                return Ok(quote! { #target.ease_linear_stops_static(&[#(#items),*]) });
            }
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
                format!("unsupported arbitrary easing `{raw}`: expected `cubic-bezier(x1,y1,x2,y2)` or `linear(...)`"),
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
    use crate::compile_tw_str;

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
    fn motion_utilities_under_state_viewport_container_and_media_variants_lower_to_style_rules() {
        let variants = [
            "hover:",
            "group-hover:",
            "data-[state=open]:",
            "md:",
            "max-sm:",
            "@md:",
            "@anchored-any:",
            "dark:focus:",
            "hover:motion-reduce:",
            "md:motion-safe:",
            "@md:pointer-coarse:",
            "motion-reduce:",
            "motion-safe:",
            "pointer-coarse:",
            "pointer-fine:",
        ];
        let utilities = [
            "animate-spin",
            "animate-none",
            "transition-colors",
            "transition-none",
            "duration-300",
            "delay-75",
            "ease-in",
            "ease-[cubic-bezier(0.4,0,0.2,1)]",
            "ease-[linear(0,_0.25_75%,_1)]",
        ];
        for variant in variants {
            for utility in utilities {
                let class = format!("{variant}{utility}");
                let out = compile_tw_str(&class, Span::call_site())
                    .unwrap_or_else(|e| panic!("`{class}` must lower via StyleRules: {e}"))
                    .to_string();
                assert!(out.contains("when_with"), "`{class}` must emit `when_with`: {out}");
            }
        }
        let err = compile_tw_str("starting:animate-spin", Span::call_site())
            .expect_err("starting:animate-spin")
            .to_string();
        assert!(err.contains("unsupported `starting:` utility"), "{err}");
    }

    #[test]
    fn motion_reduce_animate_none_lowers_into_static_style_rule_without_env_closure() {
        let out = compile_tw_str("motion-reduce:animate-none motion-reduce:opacity-50", Span::call_site())
            .expect("mixed motion-reduce stack must lower")
            .to_string();
        assert!(out.contains("StyleSpec :: Packed"), "{out}");
        assert!(out.contains("when_with"), "{out}");
        assert!(out.contains("and_reduced_motion (true)"), "{out}");
        assert!(out.contains(". animate_none ()"), "{out}");
        assert!(out.contains(". opacity (0.5f32)"), "{out}");
    }

    #[test]
    fn contradictory_motion_preferences_emit_nothing() {
        let out = compile_tw_str("motion-reduce:motion-safe:animate-spin", Span::call_site())
            .expect("impossible stack must compile")
            .to_string();
        assert!(!out.contains("animate_spin"), "{out}");
        assert!(out.contains("StyleSpec :: Empty"), "{out}");
        assert!(!out.contains("OnceLock"), "{out}");
    }

    #[test]
    fn invalid_arbitrary_easing_errors_at_compile_time() {
        let err = compile_tw_str("ease-[bogus(1,2)]", Span::call_site())
            .expect_err("invalid arbitrary easing must fail at compile time");
        let msg = err.to_string();
        assert!(msg.contains("unsupported arbitrary easing"), "unexpected error: {msg}");

        for bad in [
            "ease-[linear()]",
            "ease-[linear(0)]",
            "ease-[linear(0_0%_100%)]",
            "ease-[linear(0,_0.5_25px,_1)]",
            "ease-[linear(0,)]",
            "ease-[linear(0,_25%_0.5_75%,_1)]",
        ] {
            let err = compile_tw_str(bad, Span::call_site())
                .expect_err(&format!("`{bad}` must fail at compile time"));
            let msg = err.to_string();
            assert!(msg.contains("invalid `linear()` easing"), "`{bad}` error: {msg}");
        }
        // Unclosed paren inside arbitrary bracket is caught early by `style-syntax`.
        assert!(compile_tw_str("ease-[linear(0,_1]", Span::call_site()).is_err());

        // Multi-byte UTF-8 and non-CSS Unicode whitespace must reject cleanly without panicking.
        for utf8_bad in [
            "ease-[abc🎉def]",
            "ease-[aéééé]",
            "ease-[linear(🎉,1)]",
            "ease-[🎉linear(0,1)]",
            "ease-[\u{00A0}linear(0,1)]",
            "ease-[linear(0,1)\u{00A0}]",
        ] {
            assert!(
                compile_tw_str(utf8_bad, Span::call_site()).is_err(),
                "`{utf8_bad}` must return Err cleanly without panicking"
            );
        }
    }

    #[test]
    fn linear_arbitrary_easing_lowers_to_static_linear_stops() {
        for class in [
            "ease-[linear(0,_0.25_75%,_1)]",
            "ease-[linear(0,0.25_75%,1)]",
            "ease-[linear(0,0.5_25%_75%,1)]",
            "ease-[linear(0,-0.1_20%,1.2_80%,1)]",
            "ease-[LINEAR(0.2,_0.8)]",
            "ease-[/*_c_*/_linear(0,_1)_/*_c_*/]",
        ] {
            let out = compile_tw_str(class, Span::call_site())
                .unwrap_or_else(|e| panic!("`{class}` must lower: {e}"))
                .to_string();
            assert!(
                out.contains("ease_linear_stops_static") && out.contains("LinearStop"),
                "`{class}` lowered to: {out}"
            );
            assert!(
                out.contains("StyleSpec :: Packed"),
                "`{class}` must stay static StyleSpec::Packed, got: {out}"
            );
        }
    }
}
