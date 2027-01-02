//! Turns utility classes into the Rust code that sets them: calls of `TypedStyle` builders.
//!
//! `tw!`, `class: ".."` and `recipe!` put this code into the app. Tools use the same translation for
//! an app that runs already, so a class that is edited means what it will mean after the next build.
//!
//! ```rust
//! let lit = syn::parse_str("\"hover:p-4\"").unwrap();
//! let code = nativeview_style_lower::compile_tw_lit(&lit, false).unwrap().to_string();
//! assert!(code.contains("when_with") && code.contains("padding"), "{code}");
//! ```

#![warn(missing_docs)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

mod analyze;
mod borders;
mod color_lower;
mod const_pack;
mod decoration;
mod filter;
mod gradient;
mod grid;
mod lower;
mod mask;
mod predicate_emit;
mod size;
mod spacing;
mod state_flag;
mod static_check;
mod transition;
mod values;

use nativeview_style_syntax::{hash_style_key, iter_whitespace_tokens, parse_classes, ParsedClass};
use proc_macro2::{Span, TokenStream};
use quote::{quote, quote_spanned};

pub use color_lower::math::rgba_tokens;
pub use nativeview_style_syntax::recipe_variant_enum_name;

use analyze::ClassifiedVariants;
use borders::{is_divide_utility, lower_group_divide};
use gradient::lower_group_conic;
use lower::{lower_class, LowerTarget};
use mask::lower_group_mask;
use static_check::{is_pure_semantic_classes, is_static_classes};
use transition::lower_starting_utility;

/// Entrypoint for the `tw!("...")` proc-macro. With `records` the style keeps the place of the
/// literal in the source.
pub fn expand_tw(input: TokenStream, records: bool) -> TokenStream {
    let lit: syn::LitStr = match syn::parse2(input) {
        Ok(l) => l,
        Err(err) => return err.to_compile_error(),
    };
    match compile_tw_lit(&lit, records) {
        Ok(ts) => ts,
        Err(err) => err.to_compile_error(),
    }
}

/// Compiles a string literal containing Tailwind CSS v4 / Uniwind utility classes into a
/// `::nativeview_style::StyleSpec` expression.
pub fn compile_tw_lit(lit: &syn::LitStr, records: bool) -> syn::Result<TokenStream> {
    compile_tw_layers(&[lit], records)
}

/// The statements that set `classes` on the style in the variable `__nv_style`, with the theme in
/// `__nv_theme` and the environment in `__nv_env`.
///
/// ```rust
/// let code = nativeview_style_lower::class_statements("opacity-50").unwrap().to_string();
/// assert_eq!(code, "__nv_style = __nv_style . opacity (0.5f32) ;");
/// ```
pub fn class_statements(classes: &str) -> syn::Result<TokenStream> {
    let span = Span::call_site();
    let classes = parse_classes(classes).map_err(|err| syn::Error::new(span, err.to_string()))?.classes;
    let classified = classify_all(&classes, span)?;
    emit_class_statements(&classes, &classified, !is_static_classes(&classes, &classified), span)
}

#[cfg(test)]
fn compile_tw_str(raw: &str, span: Span) -> syn::Result<TokenStream> {
    compile_tw_lit(&syn::LitStr::new(raw, span), false)
}

/// One class literal, parsed.
struct Layer {
    classes: Vec<ParsedClass>,
    classified: Vec<ClassifiedVariants>,
    normalized: String,
    span: Span,
}

/// Compiles an ordered slice of utility class string literals (one `tw!` literal, or a `recipe!`
/// slot's active base + variant + compound layers) into a single `StyleSpec` expression:
///
/// - `.rodata` `StyleSpec::ConstPacked` for pure scalar/semantic classes,
/// - `OnceLock<Arc<PackedStyle>>` for static styles with rules/heap resources,
/// - an `xxh64`-keyed `StyleSpec::themed`/`StyleSpec::semantic` resolver otherwise.
///
/// With `records` each literal is one write at its place in the source. The kind of the expression
/// stays the same, so a build that records mounts styles the way a release build does, and
/// `const STYLE: StyleSpec = tw!("...")` stays a constant.
pub fn compile_tw_layers(lits: &[&syn::LitStr], records: bool) -> syn::Result<TokenStream> {
    let mut layers: Vec<Layer> = Vec::with_capacity(lits.len());
    for lit in lits {
        let (raw, span) = (lit.value(), lit.span());
        let classes = parse_classes(&raw).map_err(|err| syn::Error::new(span, err.to_string()))?.classes;
        if !classes.is_empty() {
            let classified = classify_all(&classes, span)?;
            layers.push(Layer { classes, classified, normalized: normalize_class_string(&raw), span });
        }
    }
    let all = |check: fn(&[ParsedClass], &[ClassifiedVariants]) -> bool| {
        layers.iter().all(|l| check(&l.classes, &l.classified))
    };
    if layers.is_empty() {
        return Ok(quote! { ::nativeview_style::StyleSpec::Empty });
    }
    if all(const_pack::can_const_pack_classes) {
        return const_pack::emit_const_packed_spec(&layers, records);
    }

    let is_static = all(is_static_classes);
    let mut bodies = Vec::with_capacity(layers.len());
    for layer in &layers {
        let body = emit_class_statements(&layer.classes, &layer.classified, !is_static, layer.span)?;
        bodies.push(if records {
            let place = quote_spanned! { layer.span => ::core::panic::Location::caller() };
            if is_static {
                quote! {
                    __nv_style = __nv_style.record_at(#place, |mut __nv_style| { #body __nv_style });
                }
            } else {
                quote! {
                    __nv_style = __nv_style.write_at(
                        #place,
                        __nv_theme,
                        __nv_env,
                        |mut __nv_style, __nv_theme, __nv_env| { #body __nv_style },
                    );
                }
            }
        } else {
            body
        });
    }
    // The lowering writes these numbers: 45 degrees are no misspelled `FRAC_PI_4`.
    let style = quote! {
        #[allow(unused_imports, unused_mut, unused_variables)]
        use ::nativeview_style::__macro_support::StylePatchExt as _;
        #[allow(clippy::approx_constant)]
        let __nv_style = {
            let mut __nv_style = ::nativeview_style::TypedStyle::new();
            #(#bodies)*
            __nv_style
        };
    };
    if is_static {
        return Ok(quote! {
            {
                static __NV_STATIC_STYLE: ::std::sync::OnceLock<
                    ::std::sync::Arc<::nativeview_style::PackedStyle>,
                > = ::std::sync::OnceLock::new();
                ::nativeview_style::StyleSpec::Packed(::core::clone::Clone::clone(
                    __NV_STATIC_STYLE.get_or_init(|| {
                        #style
                        ::nativeview_style::PackedStyle::new_arc(__nv_style)
                    }),
                ))
            }
        });
    }
    let ctor = if all(|c, v| is_static_classes(c, v) || is_pure_semantic_classes(c, v)) {
        quote! { ::nativeview_style::StyleSpec::semantic }
    } else {
        quote! { ::nativeview_style::StyleSpec::themed }
    };
    let id = style_key(&layers, records);
    Ok(quote! {
        #ctor(#id, |__nv_theme, __nv_env| {
            #style
            __nv_style
        })
    })
}

/// Cache key of a resolver. Equal class text shares one cache entry, except where every literal
/// keeps its own place.
fn style_key(layers: &[Layer], records: bool) -> u64 {
    let mut key = String::new();
    for (i, layer) in layers.iter().enumerate() {
        if i > 0 {
            key.push('\x1f');
        }
        key.push_str(&layer.normalized);
        if records {
            key.push_str(&format!("\x1e{:?}", layer.span));
        }
    }
    if records {
        key.push_str(&format!("\x1e{}", std::env::var("CARGO_CRATE_NAME").unwrap_or_default()));
    }
    hash_style_key(&key)
}

fn classify_all(classes: &[ParsedClass], span: Span) -> syn::Result<Vec<ClassifiedVariants>> {
    classes
        .iter()
        .map(|cls| ClassifiedVariants::from_class(cls, span))
        .collect()
}

/// Normalizes whitespace runs so equivalent class strings hash to the same `xxh64` cache key.
fn normalize_class_string(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for (idx, (tok, _)) in iter_whitespace_tokens(raw).enumerate() {
        if idx > 0 {
            out.push(' ');
        }
        out.push_str(tok);
    }
    out
}

/// Groups consecutive classes with identical variant stacks and emits `TypedStyle` mutation
/// statements in exact source order.
fn emit_class_statements(
    classes: &[ParsedClass],
    classified: &[ClassifiedVariants],
    themed: bool,
    span: Span,
) -> syn::Result<TokenStream> {
    let mut groups: Vec<(&ClassifiedVariants, Vec<&ParsedClass>)> = Vec::new();
    for (cls, cv) in classes.iter().zip(classified.iter()) {
        if let Some((last_cv, last_items)) = groups.last_mut()
            && *last_cv == cv
        {
            last_items.push(cls);
        } else {
            groups.push((cv, vec![cls]));
        }
    }

    let mut base_divide_x: Option<nativeview_style_syntax::StrokeWidth> = None;
    let mut base_divide_y: Option<nativeview_style_syntax::StrokeWidth> = None;
    for (cls, cv) in classes.iter().zip(classified.iter()) {
        if !cv.has_rule_predicate() && !cv.is_starting && !cv.impossible {
            match cls.utility {
                nativeview_style_syntax::UtilityDecl::DivideWidth {
                    axis: nativeview_style_syntax::Axis2D::X,
                    width,
                } => base_divide_x = Some(width),
                nativeview_style_syntax::UtilityDecl::DivideWidth {
                    axis: nativeview_style_syntax::Axis2D::Y,
                    width,
                } => base_divide_y = Some(width),
                _ => {}
            }
        }
    }

    let mut stmts = Vec::with_capacity(groups.len());
    for (cv, items) in groups {
        if cv.impossible {
            continue;
        }
        let inner = emit_group_stmt(cv, &items, base_divide_x, base_divide_y, themed, span)?;
        if let Some(guard) = cv.guard_expr() {
            stmts.push(quote! {
                if #guard {
                    #inner
                }
            });
        } else {
            stmts.push(inner);
        }
    }
    Ok(quote! { #(#stmts)* })
}

fn emit_group_stmt(
    cv: &ClassifiedVariants,
    items: &[&ParsedClass],
    base_divide_x: Option<nativeview_style_syntax::StrokeWidth>,
    base_divide_y: Option<nativeview_style_syntax::StrokeWidth>,
    themed: bool,
    span: Span,
) -> syn::Result<TokenStream> {
    if cv.is_starting {
        let mut style_expr = quote! { __nv_style };
        for cls in items {
            style_expr = lower_starting_utility(style_expr, &cls.utility, themed, span)?;
        }
        return Ok(quote! {
            __nv_style = #style_expr;
        });
    }

    let divide_patch = lower_group_divide(items, base_divide_x, base_divide_y, themed, span)?;
    let has_non_divide = items.iter().any(|cls| !is_divide_utility(&cls.utility));

    if cv.has_rule_predicate() {
        let pred = cv.rule_predicate_tokens();
        let mut out = TokenStream::new();
        if has_non_divide {
            let mut patch_expr = quote! { __nv_patch };
            for cls in items {
                patch_expr = lower_class(
                    patch_expr,
                    &cls.utility,
                    LowerTarget::Patch,
                    themed,
                    span,
                    cv.is_marker,
                )?;
            }
            patch_expr = lower_group_conic(patch_expr, items, themed, span)?;
            patch_expr = lower_group_mask(patch_expr, items, themed, true, span)?;
            out.extend(quote! {
                __nv_style = __nv_style.when_with(#pred, |__nv_patch| #patch_expr);
            });
        }
        if let Some(div_expr) = divide_patch {
            let ms = quote! { ::nativeview_style::__macro_support };
            out.extend(quote! {
                __nv_style = __nv_style.when_with(
                    (#pred).with_structural(#ms::StructuralFlags::CHILDREN_NOT_FIRST),
                    |__nv_divide_patch| #div_expr,
                );
            });
        }
        return Ok(out);
    }

    // Unconditional base declarations.
    let mut out = TokenStream::new();
    if has_non_divide {
        let mut style_expr = quote! { __nv_style };
        for cls in items {
            style_expr = lower_class(
                style_expr,
                &cls.utility,
                LowerTarget::Style,
                themed,
                span,
                cv.is_marker,
            )?;
        }
        style_expr = lower_group_conic(style_expr, items, themed, span)?;
        style_expr = lower_group_mask(style_expr, items, themed, false, span)?;
        out.extend(quote! {
            __nv_style = #style_expr;
        });
    }
    if let Some(div_expr) = divide_patch {
        let ms = quote! { ::nativeview_style::__macro_support };
        out.extend(quote! {
            __nv_style = __nv_style.when_with(
                #ms::RulePredicate::default()
                    .with_structural(#ms::StructuralFlags::CHILDREN_NOT_FIRST),
                |__nv_divide_patch| #div_expr,
            );
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrollbar_utilities_lower_as_static_packed_and_state_rules() {
        let stmt = class_statements("overflow-x-auto scrollbar-none")
            .expect("lower overflow-x-auto scrollbar-none")
            .to_string();
        assert!(stmt.contains("overflow_x"), "expected overflow_x in `{stmt}`");
        assert!(
            stmt.contains("scrollbars (:: nativeview_style :: __macro_support :: Scrollbars :: Never)"),
            "expected Scrollbars::Never in `{stmt}`"
        );

        let all = class_statements("scrollbar-auto scrollbar-always scrollbar-none")
            .expect("lower all scrollbars")
            .to_string();
        assert!(all.contains("Scrollbars :: Auto"), "missing Auto in `{all}`");
        assert!(all.contains("Scrollbars :: Always"), "missing Always in `{all}`");
        assert!(all.contains("Scrollbars :: Never"), "missing Never in `{all}`");

        let hover = class_statements("hover:scrollbar-none")
            .expect("lower hover:scrollbar-none")
            .to_string();
        assert!(hover.contains("when_with"), "expected conditional patch in `{hover}`");
        assert!(hover.contains("Scrollbars :: Never"), "expected Never in `{hover}`");

        // Static non-const-packable (Scroll sync stays on `StyleSpec::Packed`, never `themed`).
        let lowered = compile_tw_str("overflow-x-auto scrollbar-none", Span::call_site())
            .expect("compile_tw_str")
            .to_string();
        assert!(
            lowered.contains("StyleSpec :: Packed"),
            "expected StyleSpec::Packed for scrollbars utility, got `{lowered}`"
        );
        assert!(
            !lowered.contains("StyleSpec :: ConstPacked") && !lowered.contains("StyleSpec :: themed"),
            "unexpected lowering path: `{lowered}`"
        );
    }

    #[test]
    fn concentric_radius_lowers_const_packed_themed_and_state_rules() {
        let const_bare = compile_tw_str("rounded-concentric", Span::call_site())
            .expect("compile rounded-concentric")
            .to_string();
        assert!(
            const_bare.contains("StyleSpec :: ConstPacked")
                && const_bare.contains("rounded_concentric ()"),
            "expected const-packed rounded_concentric, got `{const_bare}`"
        );

        let const_min = compile_tw_str("rounded-concentric-[6px]", Span::call_site())
            .expect("compile rounded-concentric-[6px]")
            .to_string();
        assert!(
            const_min.contains("StyleSpec :: ConstPacked")
                && const_min.contains("rounded_concentric_min (6"),
            "expected const-packed rounded_concentric_min, got `{const_min}`"
        );

        let themed_rem = compile_tw_str("rounded-concentric-[0.5rem]", Span::call_site())
            .expect("compile rounded-concentric-[0.5rem]")
            .to_string();
        assert!(
            themed_rem.contains("StyleSpec :: themed")
                && themed_rem.contains("rounded_concentric_min"),
            "rem floor must fall through to themed lowering, got `{themed_rem}`"
        );

        let hover = class_statements("rounded-concentric hover:rounded-concentric-[4px]")
            .expect("lower hover concentric")
            .to_string();
        assert!(hover.contains("rounded_concentric ()"), "missing base in `{hover}`");
        assert!(hover.contains("when_with"), "missing hover rule in `{hover}`");
        assert!(hover.contains("rounded_concentric_min"), "missing min in `{hover}`");
    }

    #[test]
    fn fading_edge_utilities_lower_base_responsive_state_and_arbitrary() {
        let base_static = compile_tw_str("overflow-x-auto fading-edge-none", Span::call_site())
            .expect("compile fading-edge-none")
            .to_string();
        assert!(
            base_static.contains("StyleSpec :: Packed")
                && base_static.contains("fading_edge_length (0"),
            "expected Packed static fading-edge-none, got `{base_static}`"
        );

        let base_px = compile_tw_str("fading-edge-[24px]", Span::call_site())
            .expect("compile fading-edge-[24px]")
            .to_string();
        assert!(
            base_px.contains("StyleSpec :: Packed")
                && base_px.contains("fading_edge_length (24"),
            "expected Packed fading-edge-[24px], got `{base_px}`"
        );

        let themed_scale = compile_tw_str("fading-edge-6", Span::call_site())
            .expect("compile fading-edge-6")
            .to_string();
        assert!(
            themed_scale.contains("StyleSpec :: themed")
                && themed_scale.contains("fading_edge_length")
                && themed_scale.contains("SpaceStep (6"),
            "expected themed SpaceStep(6.0) for fading-edge-6, got `{themed_scale}`"
        );

        let themed_rem_var = class_statements("fading-edge-[1.5rem] fading-edge-(--fade)")
            .expect("lower rem and custom var")
            .to_string();
        assert!(
            themed_rem_var.contains("Rem (1.5") && themed_rem_var.contains("\"--fade\""),
            "expected Rem(1.5) and --fade lookup, got `{themed_rem_var}`"
        );

        let conditional = class_statements(
            "overflow-x-auto md:fading-edge-6 hover:fading-edge-none",
        )
        .expect("lower conditional fading-edge")
        .to_string();
        assert!(
            conditional.contains("when_with") && conditional.contains("fading_edge_length"),
            "expected conditional fading_edge_length rules, got `{conditional}`"
        );
    }

    #[test]
    fn border_corner_join_and_stripe_utilities_lower_across_all_tiers() {
        let const_follow = compile_tw_str("border-follow-curve", Span::call_site())
            .expect("compile border-follow-curve")
            .to_string();
        assert!(
            const_follow.contains("StyleSpec :: ConstPacked")
                && const_follow.contains("border_follow_curve ()"),
            "expected const-packed border_follow_curve, got `{const_follow}`"
        );

        let const_flat = compile_tw_str("border-flat-clip", Span::call_site())
            .expect("compile border-flat-clip")
            .to_string();
        assert!(
            const_flat.contains("StyleSpec :: ConstPacked")
                && const_flat.contains("border_flat_clip ()"),
            "expected const-packed border_flat_clip, got `{const_flat}`"
        );

        // Concrete stripe -> StyleSpec::Packed.
        let packed_stripe = compile_tw_str("stripe-s-4 stripe-blue-500", Span::call_site())
            .expect("compile static stripe")
            .to_string();
        assert!(
            packed_stripe.contains("StyleSpec :: Packed")
                && packed_stripe.contains("stripe_side_width")
                && packed_stripe.contains("EdgeStripeSide :: Start")
                && packed_stripe.contains("stripe_color"),
            "expected Packed static stripe, got `{packed_stripe}`"
        );

        // Semantic stripe without alpha -> StyleSpec::semantic + bind_stripe_color_semantic.
        let sem_stripe = compile_tw_str(
            "stripe-s-4 stripe-primary hover:stripe-destructive active:stripe-none",
            Span::call_site(),
        )
        .expect("compile semantic stripe")
        .to_string();
        assert!(
            sem_stripe.contains("StyleSpec :: semantic")
                && sem_stripe.contains("bind_stripe_color_semantic")
                && sem_stripe.contains("stripe_none ()"),
            "expected semantic stripe spec, got `{sem_stripe}`"
        );

        // Semantic stripe WITH alpha -> StyleSpec::themed + stripe_color (preserving alpha).
        let alpha_stripe = compile_tw_str("stripe-s-4 stripe-primary/50", Span::call_site())
            .expect("compile alpha stripe")
            .to_string();
        assert!(
            alpha_stripe.contains("StyleSpec :: themed")
                && alpha_stripe.contains("stripe_color (")
                && !alpha_stripe.contains("bind_stripe_color_semantic"),
            "expected themed concrete alpha stripe, got `{alpha_stripe}`"
        );

        // Rem stripe width -> StyleSpec::themed.
        let rem_stripe = compile_tw_str("stripe-e-[0.25rem]", Span::call_site())
            .expect("compile rem stripe")
            .to_string();
        assert!(
            rem_stripe.contains("StyleSpec :: themed")
                && rem_stripe.contains("EdgeStripeSide :: End"),
            "expected themed rem stripe, got `{rem_stripe}`"
        );
    }
}
