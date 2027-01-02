//! Specialize slot selection at compile time. Each literal carries the set of combinations
//! that use it, so the lowerer can share its setters without reordering writes.

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Ident, LitStr};

use nativeview_style_lower::compile_tw_variants;

use super::emit::{emit_single_slot_spec_stmts, emit_slot_fallback_stmts, AxisMeta};
use super::parse::{RecipeDef, RecipeMode, VariantCondition, VariantKey};

/// Upper bound on Cartesian variant combinations per slot before falling back to layer merging.
const MAX_SPECIALIZED_COMBOS: usize = u64::BITS as usize;

#[derive(Clone)]
enum AxisBranch {
    Bool(bool),
    Enum(Ident),
    Wildcard,
}

impl AxisBranch {
    fn matches_key(&self, key: &VariantKey) -> bool {
        match (self, key) {
            (Self::Bool(b), VariantKey::Bool(lb)) => *b == lb.value,
            (Self::Enum(i), VariantKey::Ident(li)) => i == li,
            (Self::Wildcard, _) => false,
            _ => false,
        }
    }

    fn pattern_tokens(&self, axis: &AxisMeta) -> TokenStream {
        let ty = &axis.ty_tokens;
        match self {
            Self::Bool(b) => quote! { #b },
            Self::Enum(i) => quote! { #ty::#i },
            Self::Wildcard => quote! { _ },
        }
    }
}

/// Whether a slot name is safe to expose as a direct method on the recipe struct without
/// colliding with `resolve` or `resolve_specs`.
pub(crate) fn has_slot_method(slot: &Ident) -> bool {
    !matches!(slot.to_string().as_str(), "resolve" | "resolve_specs")
}

/// Emits one per-slot convenience method (`pub fn <slot>(&self, props: <Props>) -> StyleSpec`)
/// for every declared slot, resolving only that single slot with specialized 0-alloc `StyleSpec`
/// emission and `origins` recording intact.
pub(crate) fn emit_slot_methods(
    def: &RecipeDef,
    props_name: &Ident,
    all_slots: &[Ident],
    axes: &[AxisMeta],
    axis_map: &BTreeMap<String, usize>,
) -> syn::Result<TokenStream> {
    let mut methods = Vec::with_capacity(all_slots.len());
    let base_path = match &def.mode {
        RecipeMode::Extends(p) => Some(p),
        _ => None,
    };
    let has_base_props = base_path.is_some();
    let base_props_ref = if !axes.is_empty() {
        quote! { &props.base }
    } else {
        quote! { &props }
    };
    let inherited_set: BTreeSet<String> = def
        .slots
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .map(ToString::to_string)
        .collect();

    for slot in all_slots {
        if !has_slot_method(slot) {
            continue;
        }
        let body = if let Some(base_path) = base_path {
            let init = if inherited_set.contains(&slot.to_string()) {
                quote! {
                    let mut __nv_slot = <#base_path as ::nativeview_style::SlotRecipe>::resolve_slots(
                        &<#base_path as ::core::default::Default>::default(),
                        #base_props_ref,
                    ).#slot;
                }
            } else {
                quote! {
                    let mut __nv_slot = ::nativeview_style::StyleSpec::Empty;
                }
            };
            let layers = emit_single_slot_spec_stmts(def, axes, axis_map, has_base_props, slot)?;
            quote! {
                #init
                #layers
                __nv_slot
            }
        } else if let Some(expr) = try_emit_specialized_slot(def, slot, axes, axis_map)? {
            expr
        } else {
            let layers = emit_single_slot_spec_stmts(def, axes, axis_map, false, slot)?;
            quote! {
                let mut __nv_slot = ::nativeview_style::StyleSpec::Empty;
                #layers
                __nv_slot
            }
        };

        let doc = format!(
            "Resolves the `{slot}` slot into a cacheable [`StyleSpec`](::nativeview_style::StyleSpec)."
        );
        methods.push(quote! {
            #[doc = #doc]
            #[inline]
            #[allow(unused_variables, unused_mut, unreachable_patterns)]
            pub fn #slot(&self, props: #props_name) -> ::nativeview_style::StyleSpec {
                #body
            }
        });
    }

    Ok(quote! { #(#methods)* })
}

/// Emits the body of `resolve_specs` (initializing `__nv_out` and populating every slot before
/// consumer override merging) for a standalone (`extends`-free) recipe.
pub(crate) fn emit_standalone_specs_body(
    def: &RecipeDef,
    slots_name: &Ident,
    all_slots: &[Ident],
    axes: &[AxisMeta],
    axis_map: &BTreeMap<String, usize>,
) -> syn::Result<TokenStream> {
    let mut field_inits = Vec::with_capacity(all_slots.len());
    let mut fallback_slots: Vec<&Ident> = Vec::new();

    for slot in all_slots {
        if has_slot_method(slot) {
            field_inits.push(quote! { #slot: self.#slot(*props) });
        } else if let Some(expr) = try_emit_specialized_slot(def, slot, axes, axis_map)? {
            field_inits.push(quote! { #slot: #expr });
        } else {
            field_inits.push(quote! { #slot: ::nativeview_style::StyleSpec::Empty });
            fallback_slots.push(slot);
        }
    }

    let mut fallback_stmts = Vec::new();
    if !fallback_slots.is_empty() {
        let fb_set: BTreeSet<String> = fallback_slots.iter().map(|s| s.to_string()).collect();
        fallback_stmts.push(emit_slot_fallback_stmts(def, axes, axis_map, &fb_set)?);
    }

    Ok(quote! {
        let mut __nv_out = #slots_name {
            #(#field_inits,)*
        };
        #(#fallback_stmts)*
    })
}

/// Emits per-slot convenience methods for every slot touched by a `for TargetRecipe` override.
pub(crate) fn emit_override_for_slot_methods(
    def: &RecipeDef,
    props_name: &Ident,
    axes: &[AxisMeta],
    axis_map: &BTreeMap<String, usize>,
) -> syn::Result<TokenStream> {
    let touched = collect_touched_slots(def);
    emit_slot_methods(def, props_name, &touched, axes, axis_map)
}

/// Emits the body of `resolve_specs` for a `for TargetRecipe` fresh-override recipe: starts from
/// `TargetSlots::default()` (empty slots) and populates every touched slot via the same per-slot
/// specialization (zero heap allocations, distinct `ThemeStyleCache` keys, full `origins` spans).
pub(crate) fn emit_override_for_specs_body(
    def: &RecipeDef,
    slots_name: &Ident,
    axes: &[AxisMeta],
    axis_map: &BTreeMap<String, usize>,
) -> syn::Result<TokenStream> {
    let touched = collect_touched_slots(def);
    let mut assigns = Vec::with_capacity(touched.len());
    let mut fallback_slots: Vec<&Ident> = Vec::new();

    for slot in &touched {
        if has_slot_method(slot) {
            assigns.push(quote! { __nv_out.#slot = self.#slot(*props); });
        } else if let Some(expr) = try_emit_specialized_slot(def, slot, axes, axis_map)? {
            assigns.push(quote! { __nv_out.#slot = #expr; });
        } else {
            fallback_slots.push(slot);
        }
    }

    let mut fallback_stmts = Vec::new();
    if !fallback_slots.is_empty() {
        let fb_set: BTreeSet<String> = fallback_slots.iter().map(|s| s.to_string()).collect();
        fallback_stmts.push(emit_slot_fallback_stmts(def, axes, axis_map, &fb_set)?);
    }

    Ok(quote! {
        let mut __nv_out = <#slots_name as ::core::default::Default>::default();
        #(#assigns)*
        #(#fallback_stmts)*
    })
}

fn collect_touched_slots(def: &RecipeDef) -> Vec<Ident> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    let mut push = |slot: &Ident| {
        if seen.insert(slot.to_string()) {
            out.push(slot.clone());
        }
    };
    for sc in &def.base {
        push(&sc.slot);
    }
    for vg in &def.variants {
        for arm in &vg.arms {
            for sc in &arm.styles {
                push(&sc.slot);
            }
        }
    }
    for cv in &def.compound_variants {
        for sc in &cv.styles {
            push(&sc.slot);
        }
    }
    for cs in &def.compound_slots {
        for slot in &cs.slots {
            push(slot);
        }
    }
    out
}

fn try_emit_specialized_slot(
    def: &RecipeDef,
    slot: &Ident,
    axes: &[AxisMeta],
    axis_map: &BTreeMap<String, usize>,
) -> syn::Result<Option<TokenStream>> {
    let affecting = collect_affecting_axes(def, slot, axis_map)?;
    let domains: Vec<Vec<AxisBranch>> = affecting
        .iter()
        .map(|&idx| axis_domain(def, &axes[idx], idx))
        .collect();

    let total = domains
        .iter()
        .try_fold(1usize, |acc, d| acc.checked_mul(d.len()));
    let Some(total) = total else {
        return Ok(None);
    };
    if total > MAX_SPECIALIZED_COMBOS {
        return Ok(None);
    }

    let mut combos: Vec<Vec<&AxisBranch>> = vec![Vec::with_capacity(affecting.len())];
    for dom in &domains {
        let mut next = Vec::with_capacity(combos.len() * dom.len());
        for prefix in &combos {
            for br in dom {
                let mut row = prefix.clone();
                row.push(br);
                next.push(row);
            }
        }
        combos = next;
    }

    let layers = slot_layers(def, slot, &affecting, &combos, axis_map);
    let (builders, specs) = compile_tw_variants(&layers, total, def.records)?;
    if affecting.is_empty() {
        return Ok(Some(quote! { { #builders #(#specs)* } }));
    }
    let mut arms = Vec::with_capacity(combos.len());
    for (combo, spec_ts) in combos.iter().zip(specs) {
        let pats: Vec<TokenStream> = affecting
            .iter()
            .zip(combo.iter())
            .map(|(&idx, br)| br.pattern_tokens(&axes[idx]))
            .collect();
        let pat_ts = if pats.len() == 1 {
            pats[0].clone()
        } else {
            quote! { (#(#pats,)*) }
        };
        arms.push(quote! { #pat_ts => #spec_ts });
    }

    let scrutinee = if affecting.len() == 1 {
        let f = &axes[affecting[0]].name;
        quote! { props.#f }
    } else {
        let fields: Vec<&Ident> = affecting.iter().map(|&idx| &axes[idx].name).collect();
        quote! { (#(props.#fields,)*) }
    };

    Ok(Some(quote! {{
        #builders
        match #scrutinee {
            #(#arms,)*
        }
    }}))
}

fn collect_affecting_axes(
    def: &RecipeDef,
    slot: &Ident,
    axis_map: &BTreeMap<String, usize>,
) -> syn::Result<Vec<usize>> {
    let mut set = BTreeSet::new();
    for (idx, vg) in def.variants.iter().enumerate() {
        if vg
            .arms
            .iter()
            .any(|arm| arm.styles.iter().any(|sc| sc.slot == *slot))
        {
            set.insert(idx);
        }
    }
    for cv in &def.compound_variants {
        if cv.styles.iter().any(|sc| sc.slot == *slot) {
            record_when_axes(&cv.when, axis_map, &mut set)?;
        }
    }
    for cs in &def.compound_slots {
        if cs.slots.iter().any(|s| s == slot) {
            record_when_axes(&cs.when, axis_map, &mut set)?;
        }
    }
    Ok(set.into_iter().collect())
}

fn record_when_axes(
    when: &[VariantCondition],
    axis_map: &BTreeMap<String, usize>,
    out: &mut BTreeSet<usize>,
) -> syn::Result<()> {
    for cond in when {
        let Some(&idx) = axis_map.get(&cond.axis.to_string()) else {
            return Err(syn::Error::new(
                cond.axis.span(),
                format!("unknown variant axis `{}` in `when`", cond.axis),
            ));
        };
        out.insert(idx);
    }
    Ok(())
}

fn axis_domain(def: &RecipeDef, axis: &AxisMeta, axis_idx: usize) -> Vec<AxisBranch> {
    if axis.is_bool {
        return vec![AxisBranch::Bool(false), AxisBranch::Bool(true)];
    }
    if let Some(ref known) = axis.known_variants {
        return known.iter().cloned().map(AxisBranch::Enum).collect();
    }
    // External enum: collect every explicitly referenced variant identifier plus a wildcard branch.
    let mut seen = BTreeSet::new();
    let mut branches = Vec::new();
    let mut push_ident = |ident: &Ident| {
        if seen.insert(ident.to_string()) {
            branches.push(AxisBranch::Enum(ident.clone()));
        }
    };
    for arm in &def.variants[axis_idx].arms {
        if let VariantKey::Ident(ref i) = arm.key {
            push_ident(i);
        }
    }
    for cv in &def.compound_variants {
        for cond in &cv.when {
            if cond.axis == axis.name
                && let VariantKey::Ident(ref i) = cond.key
            {
                push_ident(i);
            }
        }
    }
    for cs in &def.compound_slots {
        for cond in &cs.when {
            if cond.axis == axis.name
                && let VariantKey::Ident(ref i) = cond.key
            {
                push_ident(i);
            }
        }
    }
    branches.push(AxisBranch::Wildcard);
    branches
}

fn slot_layers<'a>(
    def: &'a RecipeDef,
    slot: &Ident,
    affecting: &[usize],
    combos: &[Vec<&AxisBranch>],
    axis_map: &BTreeMap<String, usize>,
) -> Vec<(&'a LitStr, u64)> {
    let mask = |matches: &dyn Fn(&[&AxisBranch]) -> bool| {
        combos.iter().enumerate().fold(0, |bits, (i, combo)| {
            bits | (u64::from(matches(combo)) << i)
        })
    };
    let mut layers = Vec::new();
    let mut add = |styles: &'a [super::parse::SlotClass], bits| {
        for sc in styles {
            if sc.slot == *slot && bits != 0 {
                layers.push((&sc.class_lit, bits));
            }
        }
    };
    add(&def.base, mask(&|_| true));
    for (pos, &axis_idx) in affecting.iter().enumerate() {
        for arm in &def.variants[axis_idx].arms {
            add(&arm.styles, mask(&|combo| combo[pos].matches_key(&arm.key)));
        }
    }
    let conditions = |when: &[VariantCondition]| {
        mask(&|combo| when_matches(when, affecting, combo, axis_map))
    };
    for cv in &def.compound_variants {
        add(&cv.styles, conditions(&cv.when));
    }
    for cs in &def.compound_slots {
        if cs.slots.iter().any(|s| s == slot) {
            let bits = conditions(&cs.when);
            if bits != 0 {
                layers.push((&cs.class_lit, bits));
            }
        }
    }
    layers
}

fn when_matches(
    when: &[VariantCondition],
    affecting: &[usize],
    combo: &[&AxisBranch],
    axis_map: &BTreeMap<String, usize>,
) -> bool {
    for cond in when {
        let Some(&axis_idx) = axis_map.get(&cond.axis.to_string()) else {
            return false;
        };
        let Ok(pos) = affecting.binary_search(&axis_idx) else {
            return false;
        };
        if !combo[pos].matches_key(&cond.key) {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recipe::emit::build_axis_meta;

    #[test]
    fn one_builder_for_all_64_combinations_including_compounds() {
        let mut def: RecipeDef = syn::parse_quote! {
            struct Field {
                slots: { root },
                base: { root: "text-sm hover:bg-primary" },
                variants: {
                    a: bool { true => { root: "opacity-50" } },
                    b: bool { true => { root: "p-1" } },
                    c: bool { true => { root: "p-2" } },
                    d: bool { true => { root: "p-3" } },
                    e: bool { true => { root: "p-4" } },
                    f: bool { true => { root: "p-5" } },
                },
                compound_variants: [
                    { when: { a: true, f: true }, styles: { root: "text-lg" } },
                ],
            }
        };
        let axes: Vec<_> = def.variants.iter().map(|v| build_axis_meta(&def, v).unwrap()).collect();
        let indices = axes.iter().enumerate().map(|(i, a)| (a.name.to_string(), i)).collect();
        let root = syn::parse_quote!(root);
        for records in [false, true] {
            def.records = records;
            let code = try_emit_specialized_slot(&def, &root, &axes, &indices)
                .unwrap().unwrap().to_string();
            assert_eq!(code.matches("TypedStyle :: new").count(), 1);
            assert_eq!(code.matches("write_at").count(), if records { 8 } else { 0 });
        }
    }
}
