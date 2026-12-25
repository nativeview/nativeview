//! Entrypoint and orchestration for `recipe! { ... }` (Slice S4 multi-part slot recipes).

mod emit;
mod parse;
mod spec_emit;

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::Ident;

use emit::{
    build_axis_meta, emit_layer_stmts, emit_props_def, emit_resolved_struct, emit_slots_struct,
    AxisMeta, LayerMode,
};
use parse::{RecipeDef, RecipeMode, SlotClass};
use spec_emit::{
    emit_override_for_slot_methods, emit_override_for_specs_body, emit_slot_methods,
    emit_standalone_specs_body,
};

/// Entrypoint for `recipe! { ... }`. With `records` each class literal keeps its place in the source.
pub(crate) fn expand_recipe(input: TokenStream, records: bool) -> TokenStream {
    match syn::parse2::<RecipeDef>(input) {
        Ok(def) => match emit_recipe(&RecipeDef { records, ..def }) {
            Ok(ts) => ts,
            Err(err) => err.to_compile_error(),
        },
        Err(err) => err.to_compile_error(),
    }
}

fn emit_recipe(def: &RecipeDef) -> syn::Result<TokenStream> {
    let vis = &def.vis;
    let name = &def.name;
    let attrs = &def.attrs;
    let props_name = format_ident!("{}Props", name);
    let slots_name = format_ident!("{}Slots", name);
    let resolved_name = format_ident!("{}Resolved", name);

    if !def.extra_slots.is_empty() && def.slots.is_none() {
        return Err(syn::Error::new(
            def.extra_slots[0].span(),
            "`extra_slots` requires repeating the inherited `slots: { ... }` list on the extending recipe",
        ));
    }

    let declared_slots: Option<Vec<Ident>> = def.slots.as_ref().map(|base_slots| {
        let mut all = base_slots.clone();
        all.extend(def.extra_slots.iter().cloned());
        all
    });
    if let Some(ref all_slots) = declared_slots {
        let mut seen = BTreeSet::new();
        for slot in all_slots {
            if !seen.insert(slot.to_string()) {
                return Err(syn::Error::new(
                    slot.span(),
                    format!("duplicate slot `{slot}` in recipe declaration"),
                ));
            }
        }
        validate_slots(def, all_slots)?;
    }

    let mut axes: Vec<AxisMeta> = Vec::with_capacity(def.variants.len());
    let mut axis_map: BTreeMap<String, usize> = BTreeMap::new();
    for vg in &def.variants {
        let meta = build_axis_meta(def, vg)?;
        axis_map.insert(vg.name.to_string(), axes.len());
        axes.push(meta);
    }

    for cond in &def.default_variants {
        if !axis_map.contains_key(&cond.axis.to_string()) {
            return Err(syn::Error::new(
                cond.axis.span(),
                format!("unknown variant axis `{}` in `default_variants`", cond.axis),
            ));
        }
    }

    let generated_enums: Vec<&TokenStream> = axes
        .iter()
        .filter_map(|a| a.generated_enum.as_ref())
        .collect();

    let has_base_props = matches!(def.mode, RecipeMode::Extends(_));
    let props_def = emit_props_def(def, &props_name, &axes);

    let (slots_def, resolved_def, slot_names_const) = match (&def.mode, &declared_slots) {
        (RecipeMode::OverrideFor(target_path), _) => (
            quote! {
                /// Per-slot [`StyleSpec`](::nativeview_style::StyleSpec) overrides reused from the target recipe.
                #vis type #slots_name = <#target_path as ::nativeview_style::SlotRecipe>::Slots;
            },
            quote! {
                /// Resolved per-slot [`TypedStyle`](::nativeview_style::TypedStyle) values reused from the target recipe.
                #vis type #resolved_name = <#target_path as ::nativeview_style::SlotRecipeResolved>::Resolved;
            },
            quote! { <#target_path as ::nativeview_style::SlotRecipe>::SLOT_NAMES },
        ),
        (RecipeMode::Extends(base_path), None) => (
            quote! {
                /// Per-slot [`StyleSpec`](::nativeview_style::StyleSpec) overrides inherited from the base recipe.
                #vis type #slots_name = <#base_path as ::nativeview_style::SlotRecipe>::Slots;
            },
            quote! {
                /// Resolved per-slot [`TypedStyle`](::nativeview_style::TypedStyle) values inherited from the base recipe.
                #vis type #resolved_name = <#base_path as ::nativeview_style::SlotRecipeResolved>::Resolved;
            },
            quote! { <#base_path as ::nativeview_style::SlotRecipe>::SLOT_NAMES },
        ),
        (_, Some(all_slots)) => {
            let s_def = emit_slots_struct(vis, &slots_name, all_slots);
            let r_def = emit_resolved_struct(vis, &resolved_name, all_slots);
            let names: Vec<String> = all_slots.iter().map(|i| i.to_string()).collect();
            (s_def, r_def, quote! { &[#(#names),*] })
        }
        (RecipeMode::Standalone, None) => {
            return Err(syn::Error::new(
                name.span(),
                "internal error: recipe missing slots",
            ));
        }
    };

    let (init_specs, merge_spec_overrides, init_resolved, merge_resolved_overrides) =
        emit_init_and_override_stmts(
            def,
            &slots_name,
            &resolved_name,
            declared_slots.as_deref(),
            !axes.is_empty(),
        );

    let slot_methods = match (&def.mode, &declared_slots) {
        (_, Some(all_slots)) => emit_slot_methods(def, &props_name, all_slots, &axes, &axis_map)?,
        (RecipeMode::OverrideFor(_), None) => {
            emit_override_for_slot_methods(def, &props_name, &axes, &axis_map)?
        }
        _ => quote! {},
    };

    let (specs_body, resolved_layers) = match (&def.mode, &declared_slots) {
        (RecipeMode::Standalone, Some(all_slots)) => {
            let specialized =
                emit_standalone_specs_body(def, &slots_name, all_slots, &axes, &axis_map)?;
            let resolved =
                emit_layer_stmts(def, &axes, &axis_map, has_base_props, LayerMode::Resolved)?;
            (specialized, resolved)
        }
        (RecipeMode::OverrideFor(_), _) => {
            let specialized =
                emit_override_for_specs_body(def, &slots_name, &axes, &axis_map)?;
            let resolved =
                emit_layer_stmts(def, &axes, &axis_map, false, LayerMode::Resolved)?;
            (specialized, resolved)
        }
        _ => {
            let spec_layers =
                emit_layer_stmts(def, &axes, &axis_map, has_base_props, LayerMode::Spec)?;
            let resolved =
                emit_layer_stmts(def, &axes, &axis_map, has_base_props, LayerMode::Resolved)?;
            (
                quote! {
                    #init_specs
                    #spec_layers
                },
                resolved,
            )
        }
    };

    let merge_slots_impl = match (&def.mode, &declared_slots) {
        (RecipeMode::OverrideFor(target_path), _)
        | (RecipeMode::Extends(target_path), None) => quote! {
            <#target_path as ::nativeview_style::SlotRecipeResolved>::merge_slot_overrides(specs, overrides);
        },
        (_, Some(all_slots)) => quote! {
            #(
                if !overrides.#all_slots.is_empty() {
                    let prev = ::core::mem::take(&mut specs.#all_slots);
                    specs.#all_slots = prev.merge(::core::clone::Clone::clone(&overrides.#all_slots));
                }
            )*
        },
        (RecipeMode::Standalone, None) => quote! {},
    };

    let merge_resolved_impl = match (&def.mode, &declared_slots) {
        (RecipeMode::OverrideFor(target_path), _)
        | (RecipeMode::Extends(target_path), None) => quote! {
            <#target_path as ::nativeview_style::SlotRecipeResolved>::merge_resolved_overrides(
                resolved, overrides, theme, env,
            );
        },
        (_, Some(all_slots)) => quote! {
            #(
                if !overrides.#all_slots.is_empty() {
                    let ov = overrides.#all_slots.resolve(theme, env);
                    resolved.#all_slots.merge(&ov);
                }
            )*
        },
        (RecipeMode::Standalone, None) => quote! {},
    };

    let main_doc = if !attrs.iter().any(|a| a.path().is_ident("doc")) {
        let s = format!("Compile-time multi-part slot recipe `{name}`.");
        quote! { #[doc = #s] }
    } else {
        quote! {}
    };

    Ok(quote! {
        #(#generated_enums)*

        #props_def

        #slots_def

        #resolved_def

        #main_doc
        #(#attrs)*
        #[derive(::core::fmt::Debug, ::core::clone::Clone, ::core::marker::Copy, ::core::default::Default)]
        #vis struct #name;

        impl #name {
            /// Static list of slot names exposed by this recipe.
            pub const SLOT_NAMES: &'static [&'static str] = #slot_names_const;

            #slot_methods

            /// Resolves every slot into a cacheable [`StyleSpec`](::nativeview_style::StyleSpec)
            /// with consumer `overrides` merged last.
            #[allow(unused_variables, unused_mut, unreachable_patterns)]
            pub fn resolve_specs(
                &self,
                props: &#props_name,
                overrides: &#slots_name,
            ) -> #slots_name {
                #specs_body
                #merge_spec_overrides
                __nv_out
            }

            /// Resolves every slot directly into a concrete [`TypedStyle`](::nativeview_style::TypedStyle)
            /// for `(theme, env)` with consumer `overrides` merged last.
            #[allow(unused_variables, unused_mut)]
            pub fn resolve(
                &self,
                props: &#props_name,
                overrides: &#slots_name,
                theme: &::nativeview_style::ThemeValues,
                env: &::nativeview_style::StyleEnv,
            ) -> #resolved_name {
                let mut __nv_out = <Self as ::nativeview_style::SlotRecipeResolved>::resolve_base(
                    self, props, theme, env,
                );
                #merge_resolved_overrides
                __nv_out
            }
        }

        impl ::nativeview_style::SlotRecipe for #name {
            type Slots = #slots_name;
            type Variants = #props_name;
            const SLOT_NAMES: &'static [&'static str] = Self::SLOT_NAMES;

            #[inline]
            fn resolve_slots(&self, variants: &Self::Variants) -> Self::Slots {
                self.resolve_specs(
                    variants,
                    &<#slots_name as ::core::default::Default>::default(),
                )
            }
        }

        impl ::nativeview_style::SlotRecipeResolved for #name {
            type Resolved = #resolved_name;

            #[allow(unused_variables, unused_mut, unreachable_patterns)]
            fn resolve_base(
                &self,
                props: &Self::Variants,
                theme: &::nativeview_style::ThemeValues,
                env: &::nativeview_style::StyleEnv,
            ) -> Self::Resolved {
                #init_resolved
                #resolved_layers
                __nv_out
            }

            fn merge_resolved_overrides(
                resolved: &mut Self::Resolved,
                overrides: &Self::Slots,
                theme: &::nativeview_style::ThemeValues,
                env: &::nativeview_style::StyleEnv,
            ) {
                #merge_resolved_impl
            }

            fn merge_slot_overrides(specs: &mut Self::Slots, overrides: &Self::Slots) {
                #merge_slots_impl
            }
        }
    })
}

fn validate_slots(def: &RecipeDef, all_slots: &[Ident]) -> syn::Result<()> {
    let valid: BTreeSet<String> = all_slots.iter().map(|i| i.to_string()).collect();
    let check = |sc: &SlotClass| -> syn::Result<()> {
        if !valid.contains(&sc.slot.to_string()) {
            return Err(syn::Error::new(
                sc.slot.span(),
                format!("unknown slot `{}` (not listed in `slots: {{ ... }}`)", sc.slot),
            ));
        }
        Ok(())
    };
    for sc in &def.base {
        check(sc)?;
    }
    for vg in &def.variants {
        for arm in &vg.arms {
            for sc in &arm.styles {
                check(sc)?;
            }
        }
    }
    for cv in &def.compound_variants {
        for sc in &cv.styles {
            check(sc)?;
        }
    }
    for cs in &def.compound_slots {
        for slot in &cs.slots {
            if !valid.contains(&slot.to_string()) {
                return Err(syn::Error::new(
                    slot.span(),
                    format!("unknown slot `{slot}` in `compound_slots`"),
                ));
            }
        }
    }
    Ok(())
}

fn emit_init_and_override_stmts(
    def: &RecipeDef,
    slots_name: &Ident,
    resolved_name: &Ident,
    declared_slots: Option<&[Ident]>,
    has_own_variants: bool,
) -> (TokenStream, TokenStream, TokenStream, TokenStream) {
    let base_props_ref = if has_own_variants {
        quote! { &props.base }
    } else {
        quote! { props }
    };

    match (&def.mode, declared_slots) {
        (RecipeMode::OverrideFor(target_path), _) => (
            quote! {
                let mut __nv_out = <#slots_name as ::core::default::Default>::default();
            },
            quote! {
                <#target_path as ::nativeview_style::SlotRecipeResolved>::merge_slot_overrides(
                    &mut __nv_out, overrides,
                );
            },
            quote! {
                let mut __nv_out = <#resolved_name as ::core::default::Default>::default();
            },
            quote! {
                <#target_path as ::nativeview_style::SlotRecipeResolved>::merge_resolved_overrides(
                    &mut __nv_out, overrides, theme, env,
                );
            },
        ),
        (RecipeMode::Extends(base_path), None) => (
            quote! {
                let mut __nv_out = <#base_path as ::nativeview_style::SlotRecipe>::resolve_slots(
                    &<#base_path as ::core::default::Default>::default(),
                    #base_props_ref,
                );
            },
            quote! {
                <#base_path as ::nativeview_style::SlotRecipeResolved>::merge_slot_overrides(
                    &mut __nv_out, overrides,
                );
            },
            quote! {
                let mut __nv_out = <#base_path as ::nativeview_style::SlotRecipeResolved>::resolve_base(
                    &<#base_path as ::core::default::Default>::default(),
                    #base_props_ref,
                    theme,
                    env,
                );
            },
            quote! {
                <#base_path as ::nativeview_style::SlotRecipeResolved>::merge_resolved_overrides(
                    &mut __nv_out, overrides, theme, env,
                );
            },
        ),
        (RecipeMode::Extends(base_path), Some(all_slots)) => {
            let inherited: Vec<&Ident> = def.slots.as_deref().unwrap_or(&[]).iter().collect();
            let extra: Vec<&Ident> = def.extra_slots.iter().collect();
            (
                quote! {
                    let __nv_base = <#base_path as ::nativeview_style::SlotRecipe>::resolve_slots(
                        &<#base_path as ::core::default::Default>::default(),
                        #base_props_ref,
                    );
                    let mut __nv_out = #slots_name {
                        #(#inherited: __nv_base.#inherited,)*
                        #(#extra: ::nativeview_style::StyleSpec::Empty,)*
                    };
                },
                quote! {
                    #(
                        if !overrides.#all_slots.is_empty() {
                            let prev = ::core::mem::take(&mut __nv_out.#all_slots);
                            __nv_out.#all_slots = prev.merge(::core::clone::Clone::clone(&overrides.#all_slots));
                        }
                    )*
                },
                quote! {
                    let __nv_base = <#base_path as ::nativeview_style::SlotRecipeResolved>::resolve_base(
                        &<#base_path as ::core::default::Default>::default(),
                        #base_props_ref,
                        theme,
                        env,
                    );
                    let mut __nv_out = #resolved_name {
                        #(#inherited: __nv_base.#inherited,)*
                        #(#extra: ::nativeview_style::TypedStyle::new(),)*
                    };
                },
                quote! {
                    #(
                        if !overrides.#all_slots.is_empty() {
                            let __ov = overrides.#all_slots.resolve(theme, env);
                            __nv_out.#all_slots.merge(&__ov);
                        }
                    )*
                },
            )
        }
        (RecipeMode::Standalone, Some(all_slots)) => (
            quote! { let mut __nv_out = <#slots_name as ::core::default::Default>::default(); },
            quote! {
                #(
                    if !overrides.#all_slots.is_empty() {
                        let prev = ::core::mem::take(&mut __nv_out.#all_slots);
                        __nv_out.#all_slots = prev.merge(::core::clone::Clone::clone(&overrides.#all_slots));
                    }
                )*
            },
            quote! { let mut __nv_out = <#resolved_name as ::core::default::Default>::default(); },
            quote! {
                #(
                    if !overrides.#all_slots.is_empty() {
                        let __ov = overrides.#all_slots.resolve(theme, env);
                        __nv_out.#all_slots.merge(&__ov);
                    }
                )*
            },
        ),
        (RecipeMode::Standalone, None) => (quote! {}, quote! {}, quote! {}, quote! {}),
    }
}
