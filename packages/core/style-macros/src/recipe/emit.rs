//! Struct/enum builders and layer resolution emitters for `recipe!`.

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::Ident;

use nativeview_style_lower::compile_tw_lit;

use super::parse::{RecipeDef, RecipeMode, VariantAxisTy, VariantCondition, VariantGroup, VariantKey};

pub(crate) struct AxisMeta {
    pub(crate) name: Ident,
    pub(crate) is_bool: bool,
    pub(crate) ty_tokens: TokenStream,
    pub(crate) generated_enum: Option<TokenStream>,
    pub(crate) known_variants: Option<Vec<Ident>>,
    pub(crate) default_expr: TokenStream,
}

#[derive(Clone, Copy)]
pub(crate) enum LayerMode {
    Spec,
    SingleSlotSpec,
    Resolved,
}

pub(crate) fn build_axis_meta(def: &RecipeDef, vg: &VariantGroup) -> syn::Result<AxisMeta> {
    let vis = &def.vis;
    let all_bool = !vg.arms.is_empty()
        && vg.arms.iter().all(|a| matches!(a.key, VariantKey::Bool(_)));
    let is_bool = matches!(vg.explicit_ty, Some(VariantAxisTy::Bool)) || all_bool;

    let default_cond = def.default_variants.iter().find(|c| c.axis == vg.name);

    if is_bool {
        let mut seen_bool = [false; 2];
        for arm in &vg.arms {
            match &arm.key {
                VariantKey::Bool(b) => {
                    let slot = usize::from(b.value);
                    if seen_bool[slot] {
                        return Err(syn::Error::new(
                            b.span(),
                            format!("duplicate `{}` arm in boolean variant `{}`", b.value, vg.name),
                        ));
                    }
                    seen_bool[slot] = true;
                }
                VariantKey::Ident(i) => {
                    return Err(syn::Error::new(
                        i.span(),
                        format!("boolean variant `{}` only accepts `true` or `false` keys", vg.name),
                    ));
                }
            }
        }
        let default_expr = match default_cond {
            Some(c) => match &c.key {
                VariantKey::Bool(b) => quote! { #b },
                VariantKey::Ident(i) => {
                    return Err(syn::Error::new(
                        i.span(),
                        format!("expected `true` or `false` for boolean variant `{}`", vg.name),
                    ));
                }
            },
            None => quote! { false },
        };
        return Ok(AxisMeta {
            name: vg.name.clone(),
            is_bool: true,
            ty_tokens: quote! { bool },
            generated_enum: None,
            known_variants: None,
            default_expr,
        });
    }

    if let Some(VariantAxisTy::ExistingEnum(ref path)) = vg.explicit_ty {
        let mut seen_arms = BTreeSet::new();
        for arm in &vg.arms {
            match &arm.key {
                VariantKey::Ident(i) => {
                    if !seen_arms.insert(i.to_string()) {
                        return Err(syn::Error::new(
                            i.span(),
                            format!("duplicate arm `{i}` in variant axis `{}`", vg.name),
                        ));
                    }
                }
                VariantKey::Bool(b) => {
                    return Err(syn::Error::new(
                        b.span(),
                        format!("cannot mix boolean key into enum variant `{}`", vg.name),
                    ));
                }
            }
        }
        let default_expr = match default_cond {
            Some(c) => match &c.key {
                VariantKey::Ident(i) => quote! { #path::#i },
                VariantKey::Bool(b) => {
                    return Err(syn::Error::new(
                        b.span(),
                        format!("expected enum variant identifier for `{}`", vg.name),
                    ));
                }
            },
            None => quote! { <#path as ::core::default::Default>::default() },
        };
        return Ok(AxisMeta {
            name: vg.name.clone(),
            is_bool: false,
            ty_tokens: quote! { #path },
            generated_enum: None,
            known_variants: None,
            default_expr,
        });
    }

    if matches!(def.mode, RecipeMode::OverrideFor(_)) {
        return Err(syn::Error::new(
            vg.name.span(),
            format!(
                "variant axis `{}` in a `for` override recipe must specify its enum type (e.g. `{}: PathToEnum {{ ... }}`) or use `bool` keys",
                vg.name, vg.name
            ),
        ));
    }

    let enum_name_str =
        nativeview_style_syntax::recipe_variant_enum_name(&def.name.to_string(), &vg.name.to_string());
    let enum_name = format_ident!("{}", enum_name_str);
    let mut variants = Vec::with_capacity(vg.arms.len());
    let mut seen_variants = BTreeSet::new();
    for arm in &vg.arms {
        match &arm.key {
            VariantKey::Ident(i) => {
                if !seen_variants.insert(i.to_string()) {
                    return Err(syn::Error::new(
                        i.span(),
                        format!("duplicate arm `{i}` in variant axis `{}`", vg.name),
                    ));
                }
                variants.push(i.clone());
            }
            VariantKey::Bool(b) => {
                return Err(syn::Error::new(
                    b.span(),
                    format!("cannot mix boolean key into enum variant `{}`", vg.name),
                ));
            }
        }
    }
    if variants.is_empty() {
        return Err(syn::Error::new(
            vg.name.span(),
            format!("variant axis `{}` must declare at least one arm", vg.name),
        ));
    }
    let default_ident = match default_cond {
        Some(c) => match &c.key {
            VariantKey::Ident(i) => {
                if !seen_variants.contains(&i.to_string()) {
                    return Err(syn::Error::new(
                        i.span(),
                        format!("unknown variant `{i}` for axis `{}` in `default_variants`", vg.name),
                    ));
                }
                i.clone()
            }
            VariantKey::Bool(b) => {
                return Err(syn::Error::new(
                    b.span(),
                    format!("expected enum variant identifier for `{}`", vg.name),
                ));
            }
        },
        None => variants[0].clone(),
    };

    let enum_doc = format!("Variant axis `{}` for [`{}`].", vg.name, def.name);
    let var_docs: Vec<String> = variants
        .iter()
        .map(|v| format!("`{v}` variant option."))
        .collect();
    let generated = quote! {
        #[doc = #enum_doc]
        #[derive(::core::fmt::Debug, ::core::clone::Clone, ::core::marker::Copy, ::core::cmp::PartialEq, ::core::cmp::Eq, ::core::hash::Hash)]
        #vis enum #enum_name {
            #(
                #[doc = #var_docs]
                #variants,
            )*
        }

        impl ::core::default::Default for #enum_name {
            #[inline]
            fn default() -> Self {
                Self::#default_ident
            }
        }

        impl #enum_name {
            /// Every variant case declared on this axis, in declaration order.
            pub const ALL: &'static [Self] = &[#(Self::#variants,)*];

            /// Canonical identifier names of every variant case, in declaration order.
            pub const VARIANT_NAMES: &'static [&'static str] = &[#(stringify!(#variants),)*];

            /// Canonical Rust identifier name of this variant case.
            #[inline]
            pub const fn as_str(self) -> &'static str {
                match self {
                    #(Self::#variants => stringify!(#variants),)*
                }
            }
        }

        impl ::nativeview_style::VariantCases for #enum_name {
            const ALL: &'static [Self] = Self::ALL;

            #[inline]
            fn case_name(self) -> &'static str {
                self.as_str()
            }
        }
    };

    Ok(AxisMeta {
        name: vg.name.clone(),
        is_bool: false,
        ty_tokens: quote! { #enum_name },
        generated_enum: Some(generated),
        known_variants: Some(variants),
        default_expr: quote! { #enum_name::#default_ident },
    })
}

pub(crate) fn emit_props_def(
    def: &RecipeDef,
    props_name: &Ident,
    axes: &[AxisMeta],
) -> TokenStream {
    let vis = &def.vis;
    match &def.mode {
        RecipeMode::OverrideFor(target_path) => {
            let doc = format!(
                "Variant selection props reused from target recipe for [`{}`].",
                def.name
            );
            return quote! {
                #[doc = #doc]
                #vis type #props_name = <#target_path as ::nativeview_style::SlotRecipe>::Variants;
            };
        }
        RecipeMode::Extends(base_path) if axes.is_empty() => {
            let doc = format!(
                "Variant selection props inherited from base recipe for [`{}`].",
                def.name
            );
            return quote! {
                #[doc = #doc]
                #vis type #props_name = <#base_path as ::nativeview_style::SlotRecipe>::Variants;
            };
        }
        _ => {}
    }

    let mut fields = Vec::new();
    let mut defaults = Vec::new();
    let mut builders = Vec::new();

    if let RecipeMode::Extends(ref base_path) = def.mode {
        fields.push(quote! {
            /// Inherited variant props for the extended base recipe.
            pub base: <#base_path as ::nativeview_style::SlotRecipe>::Variants,
        });
        defaults.push(quote! {
            base: <<#base_path as ::nativeview_style::SlotRecipe>::Variants as ::core::default::Default>::default(),
        });
        builders.push(quote! {
            /// Replaces the inherited base recipe variant props.
            #[inline]
            pub fn base(
                mut self,
                base: <#base_path as ::nativeview_style::SlotRecipe>::Variants,
            ) -> Self {
                self.base = base;
                self
            }
        });
    }

    for axis in axes {
        let fname = &axis.name;
        let fty = &axis.ty_tokens;
        let fdef = &axis.default_expr;
        let fdoc = format!("Selected `{fname}` variant.");
        let bdoc = format!("Sets the `{fname}` variant.");
        fields.push(quote! {
            #[doc = #fdoc]
            pub #fname: #fty,
        });
        defaults.push(quote! { #fname: #fdef, });
        builders.push(quote! {
            #[doc = #bdoc]
            #[inline]
            pub fn #fname(mut self, value: #fty) -> Self {
                self.#fname = value;
                self
            }
        });
    }

    let doc = format!("Variant selection props for [`{}`].", def.name);
    quote! {
        #[doc = #doc]
        #[derive(::core::fmt::Debug, ::core::clone::Clone, ::core::marker::Copy, ::core::cmp::PartialEq, ::core::cmp::Eq)]
        #vis struct #props_name {
            #(#fields)*
        }

        impl ::core::default::Default for #props_name {
            #[inline]
            fn default() -> Self {
                Self { #(#defaults)* }
            }
        }

        impl #props_name {
            #(#builders)*
        }
    }
}

pub(crate) fn emit_slots_struct(
    vis: &syn::Visibility,
    slots_name: &Ident,
    slots: &[Ident],
) -> TokenStream {
    let field_docs: Vec<String> = slots
        .iter()
        .map(|s| format!("Style specification for the `{s}` slot."))
        .collect();
    let builder_docs: Vec<String> = slots
        .iter()
        .map(|s| format!("Sets a consumer override for the `{s}` slot."))
        .collect();
    let doc = "Per-slot [`StyleSpec`](::nativeview_style::StyleSpec) bundle and consumer overrides.";
    quote! {
        #[doc = #doc]
        #[derive(::core::fmt::Debug, ::core::clone::Clone, ::core::default::Default)]
        #vis struct #slots_name {
            #(
                #[doc = #field_docs]
                pub #slots: ::nativeview_style::StyleSpec,
            )*
        }

        impl #slots_name {
            #(
                #[doc = #builder_docs]
                #[inline]
                pub fn #slots(mut self, spec: impl ::nativeview_style::IntoStyleSpec) -> Self {
                    self.#slots = spec.into_style_spec();
                    self
                }
            )*
        }

        impl ::nativeview_style::RepeatableInput for #slots_name {}
    }
}

pub(crate) fn emit_resolved_struct(
    vis: &syn::Visibility,
    resolved_name: &Ident,
    slots: &[Ident],
) -> TokenStream {
    let field_docs: Vec<String> = slots
        .iter()
        .map(|s| format!("Resolved [`TypedStyle`](::nativeview_style::TypedStyle) for the `{s}` slot."))
        .collect();
    let getter_docs: Vec<String> = slots
        .iter()
        .map(|s| format!("Borrows the resolved [`TypedStyle`](::nativeview_style::TypedStyle) for the `{s}` slot."))
        .collect();
    let doc = "Resolved per-slot [`TypedStyle`](::nativeview_style::TypedStyle) bundle.";
    quote! {
        #[doc = #doc]
        #[derive(::core::fmt::Debug, ::core::clone::Clone, ::core::default::Default)]
        #vis struct #resolved_name {
            #(
                #[doc = #field_docs]
                pub #slots: ::nativeview_style::TypedStyle,
            )*
        }

        impl #resolved_name {
            #(
                #[doc = #getter_docs]
                #[inline]
                pub fn #slots(&self) -> &::nativeview_style::TypedStyle {
                    &self.#slots
                }
            )*
        }
    }
}

/// Emits sequential `StyleSpec::merge` fallback statements targeting `__nv_slot` for one slot.
pub(crate) fn emit_single_slot_spec_stmts(
    def: &RecipeDef,
    axes: &[AxisMeta],
    axis_map: &BTreeMap<String, usize>,
    has_base_props: bool,
    slot: &Ident,
) -> syn::Result<TokenStream> {
    let mut filter = BTreeSet::new();
    filter.insert(slot.to_string());
    emit_layer_stmts_filtered(def, axes, axis_map, has_base_props, LayerMode::SingleSlotSpec, Some(&filter))
}

/// Emits sequential `StyleSpec::merge` fallback statements only for slots in `slot_filter`.
pub(crate) fn emit_slot_fallback_stmts(
    def: &RecipeDef,
    axes: &[AxisMeta],
    axis_map: &BTreeMap<String, usize>,
    slot_filter: &BTreeSet<String>,
) -> syn::Result<TokenStream> {
    emit_layer_stmts_filtered(def, axes, axis_map, false, LayerMode::Spec, Some(slot_filter))
}

pub(crate) fn emit_layer_stmts(
    def: &RecipeDef,
    axes: &[AxisMeta],
    axis_map: &BTreeMap<String, usize>,
    has_base_props: bool,
    mode: LayerMode,
) -> syn::Result<TokenStream> {
    emit_layer_stmts_filtered(def, axes, axis_map, has_base_props, mode, None)
}

fn emit_layer_stmts_filtered(
    def: &RecipeDef,
    axes: &[AxisMeta],
    axis_map: &BTreeMap<String, usize>,
    has_base_props: bool,
    mode: LayerMode,
    slot_filter: Option<&BTreeSet<String>>,
) -> syn::Result<TokenStream> {
    let want = |s: &Ident| slot_filter.is_none_or(|f| f.contains(&s.to_string()));
    let mut stmts = Vec::new();

    for sc in &def.base {
        if want(&sc.slot) {
            stmts.push(emit_apply_slot_class(&sc.slot, &sc.class_lit, mode, def.records)?);
        }
    }

    for (idx, vg) in def.variants.iter().enumerate() {
        let axis = &axes[idx];
        let field = &axis.name;
        let mut arms_ts = Vec::new();
        for arm in &vg.arms {
            let pat = key_pattern(axis, &arm.key)?;
            let mut body = Vec::new();
            for sc in &arm.styles {
                if want(&sc.slot) {
                    body.push(emit_apply_slot_class(&sc.slot, &sc.class_lit, mode, def.records)?);
                }
            }
            arms_ts.push(quote! { #pat => { #(#body)* } });
        }
        let needs_wild =
            axis.is_bool || matches!(vg.explicit_ty, Some(VariantAxisTy::ExistingEnum(_)));
        let wild = needs_wild.then(|| quote! { _ => {} });
        stmts.push(quote! {
            match props.#field {
                #(#arms_ts)*
                #wild
            }
        });
    }

    for cv in &def.compound_variants {
        let cond = build_when_cond(&cv.when, axes, axis_map, has_base_props)?;
        let mut body = Vec::new();
        for sc in &cv.styles {
            if want(&sc.slot) {
                body.push(emit_apply_slot_class(&sc.slot, &sc.class_lit, mode, def.records)?);
            }
        }
        if body.is_empty() {
            continue;
        }
        if let Some(c) = cond {
            stmts.push(quote! { if #c { #(#body)* } });
        } else {
            stmts.push(quote! { #(#body)* });
        }
    }

    for cs in &def.compound_slots {
        let cond = build_when_cond(&cs.when, axes, axis_map, has_base_props)?;
        let matching_slots: Vec<&Ident> = cs.slots.iter().filter(|s| want(s)).collect();
        if matching_slots.is_empty() {
            continue;
        }
        let spec_ts = compile_tw_lit(&cs.class_lit, def.records)?;
        let mut body = Vec::new();
        for slot in matching_slots {
            body.push(emit_apply_compiled_spec(slot, &spec_ts, mode));
        }
        if let Some(c) = cond {
            stmts.push(quote! { if #c { #(#body)* } });
        } else {
            stmts.push(quote! { #(#body)* });
        }
    }

    Ok(quote! { #(#stmts)* })
}

fn emit_apply_slot_class(
    slot: &Ident,
    class_lit: &syn::LitStr,
    mode: LayerMode,
    records: bool,
) -> syn::Result<TokenStream> {
    let spec_ts = compile_tw_lit(class_lit, records)?;
    Ok(emit_apply_compiled_spec(slot, &spec_ts, mode))
}

fn emit_apply_compiled_spec(slot: &Ident, spec_ts: &TokenStream, mode: LayerMode) -> TokenStream {
    match mode {
        LayerMode::Spec => quote! {
            {
                let __prev = ::core::mem::take(&mut __nv_out.#slot);
                __nv_out.#slot = __prev.merge(#spec_ts);
            }
        },
        LayerMode::SingleSlotSpec => quote! {
            {
                let __prev = ::core::mem::take(&mut __nv_slot);
                __nv_slot = __prev.merge(#spec_ts);
            }
        },
        LayerMode::Resolved => quote! {
            {
                let __layer = (#spec_ts).resolve(theme, env);
                __nv_out.#slot.merge(&__layer);
            }
        },
    }
}

fn key_pattern(axis: &AxisMeta, key: &VariantKey) -> syn::Result<TokenStream> {
    let ty = &axis.ty_tokens;
    match (axis.is_bool, key) {
        (true, VariantKey::Bool(b)) => Ok(quote! { #b }),
        (false, VariantKey::Ident(i)) => {
            if let Some(ref known) = axis.known_variants
                && !known.iter().any(|k| k == i)
            {
                return Err(syn::Error::new(
                    i.span(),
                    format!("unknown variant `{i}` for axis `{}`", axis.name),
                ));
            }
            Ok(quote! { #ty::#i })
        }
        (_, other) => Err(syn::Error::new(
            other.span(),
            format!("mismatched key type for variant axis `{}`", axis.name),
        )),
    }
}

fn build_when_cond(
    when: &[VariantCondition],
    axes: &[AxisMeta],
    axis_map: &BTreeMap<String, usize>,
    has_base_props: bool,
) -> syn::Result<Option<TokenStream>> {
    if when.is_empty() {
        return Ok(None);
    }
    let mut parts = Vec::with_capacity(when.len());
    for cond in when {
        let Some(&idx) = axis_map.get(&cond.axis.to_string()) else {
            return Err(syn::Error::new(
                cond.axis.span(),
                if has_base_props {
                    format!(
                        "unknown variant axis `{}` in `when` (compound rules can only match axes declared on this recipe)",
                        cond.axis
                    )
                } else {
                    format!("unknown variant axis `{}` in `when`", cond.axis)
                },
            ));
        };
        let axis = &axes[idx];
        let field = &axis.name;
        let pat = key_pattern(axis, &cond.key)?;
        parts.push(quote! { props.#field == #pat });
    }
    Ok(Some(quote! { #(#parts)&&* }))
}
