//! `tw!("...")` proc-macro lowering and shared utility-string compiler used by `recipe!`.

mod analyze;
mod borders_lower;
mod color_lower;
mod const_pack;
mod filter_lower;
mod gradient_lower;
mod grid_lower;
mod lower;
mod mask_lower;
mod predicate_emit;
mod size_lower;
mod spacing_lower;
mod state_flag;
mod static_check;
mod transition_lower;
mod values;

use nativeview_style_syntax::{hash_style_key, iter_whitespace_tokens, parse_classes, ParsedClass};
use proc_macro2::{Span, TokenStream};
use quote::quote;

use analyze::ClassifiedVariants;
use borders_lower::{is_divide_utility, lower_group_divide};
use gradient_lower::lower_group_conic;
use lower::{lower_class, LowerTarget};
use mask_lower::lower_group_mask;
use static_check::{is_pure_semantic_classes, is_static_classes};
use transition_lower::lower_starting_utility;

/// Entrypoint for the `tw!("...")` proc-macro.
pub(crate) fn expand_tw(input: TokenStream) -> TokenStream {
    let lit: syn::LitStr = match syn::parse2(input) {
        Ok(l) => l,
        Err(err) => return err.to_compile_error(),
    };
    match compile_tw_lit(&lit) {
        Ok(ts) => ts,
        Err(err) => err.to_compile_error(),
    }
}

/// Compiles a string literal containing Tailwind CSS v4 / Uniwind utility classes into a
/// `::nativeview_style::StyleSpec` expression.
pub(crate) fn compile_tw_lit(lit: &syn::LitStr) -> syn::Result<TokenStream> {
    compile_tw_str(&lit.value(), lit.span())
}

/// Compiles a utility class string `raw` at `span` into a `::nativeview_style::StyleSpec`
/// expression (AOT `.rodata` `StyleSpec::ConstPacked` for pure scalar/semantic classes,
/// `OnceLock<Arc<PackedStyle>>` for static styles with rules/heap resources, or an `xxh64`-keyed
/// `themed`/`semantic` resolver).
pub(crate) fn compile_tw_str(raw: &str, span: Span) -> syn::Result<TokenStream> {
    let parsed = parse_classes(raw).map_err(|err| syn::Error::new(span, err.to_string()))?;
    if parsed.is_empty() {
        return Ok(quote! { ::nativeview_style::StyleSpec::Empty });
    }

    let classified = classify_all(&parsed.classes, span)?;
    if const_pack::can_const_pack_classes(&parsed.classes, &classified) {
        return const_pack::emit_const_packed_spec(&[(&parsed.classes, &classified)], span);
    }

    let is_static = is_static_classes(&parsed.classes, &classified);
    let is_pure_semantic = !is_static && is_pure_semantic_classes(&parsed.classes, &classified);
    let body = emit_class_statements(&parsed.classes, &classified, !is_static, span)?;

    if is_static {
        Ok(quote! {
            {
                static __NV_STATIC_STYLE: ::std::sync::OnceLock<
                    ::std::sync::Arc<::nativeview_style::PackedStyle>,
                > = ::std::sync::OnceLock::new();
                ::nativeview_style::StyleSpec::Packed(::core::clone::Clone::clone(
                    __NV_STATIC_STYLE.get_or_init(|| {
                        #[allow(unused_imports, unused_mut, unused_variables)]
                        use ::nativeview_style::__macro_support::StylePatchExt as _;
                        let mut __nv_style = ::nativeview_style::TypedStyle::new();
                        #body
                        ::nativeview_style::PackedStyle::new_arc(__nv_style)
                    }),
                ))
            }
        })
    } else {
        let normalized = normalize_class_string(raw);
        let id = hash_style_key(&normalized);
        let ctor = if is_pure_semantic {
            quote! { ::nativeview_style::StyleSpec::semantic }
        } else {
            quote! { ::nativeview_style::StyleSpec::themed }
        };
        Ok(quote! {
            #ctor(#id, |__nv_theme, __nv_env| {
                #[allow(unused_imports, unused_mut, unused_variables)]
                use ::nativeview_style::__macro_support::StylePatchExt as _;
                let mut __nv_style = ::nativeview_style::TypedStyle::new();
                #body
                __nv_style
            })
        })
    }
}

/// Compiles an ordered slice of utility class string literals (for example a `recipe!` slot's
/// active base + variant + compound layers) into a single `.rodata` `StyleSpec::ConstPacked`,
/// `OnceLock<Arc<PackedStyle>>`, or `xxh64`-keyed `StyleSpec::themed`/`StyleSpec::semantic` with
/// zero intermediate `StyleSpec::Dynamic` closures.
pub(crate) fn compile_tw_layers(layers: &[&syn::LitStr]) -> syn::Result<TokenStream> {
    let mut parsed_layers: Vec<(Span, Vec<ParsedClass>, Vec<ClassifiedVariants>, String)> =
        Vec::with_capacity(layers.len());
    let mut all_const_packable = true;
    let mut all_static = true;
    let mut all_static_or_semantic = true;
    let mut any_class = false;

    for lit in layers {
        let raw = lit.value();
        let span = lit.span();
        let parsed = parse_classes(&raw).map_err(|err| syn::Error::new(span, err.to_string()))?;
        if parsed.is_empty() {
            continue;
        }
        any_class = true;
        let classified = classify_all(&parsed.classes, span)?;
        if !const_pack::can_const_pack_classes(&parsed.classes, &classified) {
            all_const_packable = false;
        }
        let layer_static = is_static_classes(&parsed.classes, &classified);
        if !layer_static {
            all_static = false;
            if !is_pure_semantic_classes(&parsed.classes, &classified) {
                all_static_or_semantic = false;
            }
        }
        let norm = normalize_class_string(&raw);
        parsed_layers.push((span, parsed.classes, classified, norm));
    }

    if !any_class {
        return Ok(quote! { ::nativeview_style::StyleSpec::Empty });
    }

    if all_const_packable {
        let first_span = parsed_layers[0].0;
        let layer_refs: Vec<(&[ParsedClass], &[ClassifiedVariants])> = parsed_layers
            .iter()
            .map(|(_, classes, classified, _)| (classes.as_slice(), classified.as_slice()))
            .collect();
        return const_pack::emit_const_packed_spec(&layer_refs, first_span);
    }

    let mut bodies = Vec::with_capacity(parsed_layers.len());
    let mut key_buf = String::from("recipe");
    for (span, classes, classified, norm) in &parsed_layers {
        bodies.push(emit_class_statements(classes, classified, !all_static, *span)?);
        key_buf.push('\x1f');
        key_buf.push_str(norm);
    }

    if all_static {
        Ok(quote! {
            {
                static __NV_STATIC_STYLE: ::std::sync::OnceLock<
                    ::std::sync::Arc<::nativeview_style::PackedStyle>,
                > = ::std::sync::OnceLock::new();
                ::nativeview_style::StyleSpec::Packed(::core::clone::Clone::clone(
                    __NV_STATIC_STYLE.get_or_init(|| {
                        #[allow(unused_imports, unused_mut, unused_variables)]
                        use ::nativeview_style::__macro_support::StylePatchExt as _;
                        let mut __nv_style = ::nativeview_style::TypedStyle::new();
                        #(#bodies)*
                        ::nativeview_style::PackedStyle::new_arc(__nv_style)
                    }),
                ))
            }
        })
    } else {
        let id = hash_style_key(&key_buf);
        let ctor = if all_static_or_semantic {
            quote! { ::nativeview_style::StyleSpec::semantic }
        } else {
            quote! { ::nativeview_style::StyleSpec::themed }
        };
        Ok(quote! {
            #ctor(#id, |__nv_theme, __nv_env| {
                #[allow(unused_imports, unused_mut, unused_variables)]
                use ::nativeview_style::__macro_support::StylePatchExt as _;
                let mut __nv_style = ::nativeview_style::TypedStyle::new();
                #(#bodies)*
                __nv_style
            })
        })
    }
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
