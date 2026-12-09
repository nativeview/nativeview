//! Struct/enum builders and layer resolution emitters for `recipe!`.

use std::collections::BTreeMap;

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::Ident;

use crate::tw::compile_tw_lit;

use super::parse::{RecipeDef, VariantAxisTy, VariantCondition, VariantGroup, VariantKey};

pub(crate) struct AxisMeta {
    pub(crate) name: Ident,
    pub(crate) is_bool: bool,
    pub(crate) ty_tokens: TokenStream,
    pub(crate) generated_enum: Option<TokenStream>,
    pub(crate) default_expr: TokenStream,
}

#[derive(Clone, Copy)]
pub(crate) enum LayerMode {
    Spec,
    Resolved,
}

pub(crate) fn build_axis_meta(def: &RecipeDef, vg: &VariantGroup) -> syn::Result<AxisMeta> {
    let vis = &def.vis;
    let all_bool = !vg.arms.is_empty()
        && vg.arms.iter().all(|a| matches!(a.key, VariantKey::Bool(_)));
    let is_bool = matches!(vg.explicit_ty, Some(VariantAxisTy::Bool)) || all_bool;

    let default_cond = def.default_variants.iter().find(|c| c.axis == vg.name);

    if is_bool {
        for arm in &vg.arms {
            if !matches!(arm.key, VariantKey::Bool(_)) {
                return Err(syn::Error::new(
                    arm.key.span(),
                    format!("boolean variant `{}` only accepts `true` or `false` keys", vg.name),
                ));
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
            default_expr,
        });
    }

    if let Some(VariantAxisTy::ExistingEnum(ref path)) = vg.explicit_ty {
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
            None => quote! { <#path as Default>::default() },
        };
        return Ok(AxisMeta {
            name: vg.name.clone(),
            is_bool: false,
            ty_tokens: quote! { #path },
            generated_enum: None,
            default_expr,
        });
    }

    let enum_name = format_ident!("{}{}", def.name, to_pascal_case(&vg.name.to_string()));
    let mut variants = Vec::with_capacity(vg.arms.len());
    for arm in &vg.arms {
        match &arm.key {
            VariantKey::Ident(i) => variants.push(i.clone()),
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
            VariantKey::Ident(i) => i.clone(),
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
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #vis enum #enum_name {
            #(
                #[doc = #var_docs]
                #variants,
            )*
        }

        impl Default for #enum_name {
            #[inline]
            fn default() -> Self {
                Self::#default_ident
            }
        }
    };

    Ok(AxisMeta {
        name: vg.name.clone(),
        is_bool: false,
        ty_tokens: quote! { #enum_name },
        generated_enum: Some(generated),
        default_expr: quote! { #enum_name::#default_ident },
    })
}

pub(crate) fn emit_props_def(
    def: &RecipeDef,
    props_name: &Ident,
    axes: &[AxisMeta],
) -> TokenStream {
    let vis = &def.vis;
    if let Some(ref base_path) = def.extends
        && axes.is_empty()
    {
        let doc = format!(
            "Variant selection props inherited from base recipe for [`{}`].",
            def.name
        );
        return quote! {
            #[doc = #doc]
            #vis type #props_name = <#base_path as ::nativeview_style::SlotRecipe>::Variants;
        };
    }

    let mut fields = Vec::new();
    let mut defaults = Vec::new();
    let mut builders = Vec::new();

    if let Some(ref base_path) = def.extends {
        fields.push(quote! {
            /// Inherited variant props for the extended base recipe.
            pub base: <#base_path as ::nativeview_style::SlotRecipe>::Variants,
        });
        defaults.push(quote! {
            base: <<#base_path as ::nativeview_style::SlotRecipe>::Variants as Default>::default(),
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
        #[derive(Debug, Clone, PartialEq, Eq)]
        #vis struct #props_name {
            #(#fields)*
        }

        impl Default for #props_name {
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
        #[derive(Debug, Clone, Default)]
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
        #[derive(Debug, Clone, Default)]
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

pub(crate) fn emit_layer_stmts(
    def: &RecipeDef,
    axes: &[AxisMeta],
    axis_map: &BTreeMap<String, usize>,
    has_base_props: bool,
    mode: LayerMode,
) -> syn::Result<TokenStream> {
    let mut stmts = Vec::new();

    for sc in &def.base {
        stmts.push(emit_apply_slot_class(&sc.slot, &sc.class_lit, mode)?);
    }

    for (idx, vg) in def.variants.iter().enumerate() {
        let axis = &axes[idx];
        let field = &axis.name;
        let mut arms_ts = Vec::new();
        for arm in &vg.arms {
            let pat = key_pattern(axis, &arm.key)?;
            let mut body = Vec::new();
            for sc in &arm.styles {
                body.push(emit_apply_slot_class(&sc.slot, &sc.class_lit, mode)?);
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
            body.push(emit_apply_slot_class(&sc.slot, &sc.class_lit, mode)?);
        }
        if let Some(c) = cond {
            stmts.push(quote! { if #c { #(#body)* } });
        } else {
            stmts.push(quote! { #(#body)* });
        }
    }

    for cs in &def.compound_slots {
        let cond = build_when_cond(&cs.when, axes, axis_map, has_base_props)?;
        let spec_ts = compile_tw_lit(&cs.class_lit)?;
        let mut body = Vec::new();
        for slot in &cs.slots {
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
) -> syn::Result<TokenStream> {
    let spec_ts = compile_tw_lit(class_lit)?;
    Ok(emit_apply_compiled_spec(slot, &spec_ts, mode))
}

fn emit_apply_compiled_spec(slot: &Ident, spec_ts: &TokenStream, mode: LayerMode) -> TokenStream {
    match mode {
        LayerMode::Spec => quote! {
            {
                let __prev = core::mem::take(&mut __nv_out.#slot);
                __nv_out.#slot = __prev.merge(#spec_ts);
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
        (false, VariantKey::Ident(i)) => Ok(quote! { #ty::#i }),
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

fn to_pascal_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for part in s.split(['_', '-']).filter(|p| !p.is_empty()) {
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.extend(first.to_uppercase());
            out.push_str(chars.as_str());
        }
    }
    if out.is_empty() {
        "Variant".to_owned()
    } else {
        out
    }
}
