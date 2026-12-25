//! `syn::parse::Parse` AST for the `recipe! { ... }` multi-part slot recipe DSL.

use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{braced, bracketed, Attribute, Ident, LitBool, LitStr, Path, Token, Visibility};

/// Relationship of a `recipe!` definition to an existing recipe.
pub(crate) enum RecipeMode {
    /// Standalone recipe declaring its own `slots` and `Props`.
    Standalone,
    /// Layered extension (`extends BaseRecipe`) that merges on top of the base recipe's styles.
    Extends(Path),
    /// Fresh replacement (`for TargetRecipe`) that reuses the target's `Props`, `Slots`, and
    /// `Resolved` types while defining completely fresh styles from scratch.
    OverrideFor(Path),
}

/// Top-level parsed `recipe! { ... }` definition.
pub(crate) struct RecipeDef {
    pub(crate) attrs: Vec<Attribute>,
    pub(crate) vis: Visibility,
    pub(crate) name: Ident,
    pub(crate) mode: RecipeMode,
    pub(crate) slots: Option<Vec<Ident>>,
    pub(crate) extra_slots: Vec<Ident>,
    pub(crate) base: Vec<SlotClass>,
    pub(crate) variants: Vec<VariantGroup>,
    pub(crate) compound_variants: Vec<CompoundVariant>,
    pub(crate) compound_slots: Vec<CompoundSlot>,
    pub(crate) default_variants: Vec<VariantCondition>,
    /// Each class literal keeps its place in the source.
    pub(crate) records: bool,
}

/// One `slot_name: "utility classes"` mapping.
pub(crate) struct SlotClass {
    pub(crate) slot: Ident,
    pub(crate) class_lit: LitStr,
}

/// One variant axis (enum or `bool`).
pub(crate) struct VariantGroup {
    pub(crate) name: Ident,
    pub(crate) explicit_ty: Option<VariantAxisTy>,
    pub(crate) arms: Vec<VariantArm>,
}

/// Explicit type annotation on a variant axis (`bool` or an existing enum path).
pub(crate) enum VariantAxisTy {
    Bool,
    ExistingEnum(Path),
}

/// One `Key => { slot: "classes", ... }` arm inside a variant group.
pub(crate) struct VariantArm {
    pub(crate) key: VariantKey,
    pub(crate) styles: Vec<SlotClass>,
}

/// Either an enum variant identifier (`Primary`) or a boolean literal (`true` / `false`).
#[derive(Clone)]
pub(crate) enum VariantKey {
    Ident(Ident),
    Bool(LitBool),
}

impl VariantKey {
    pub(crate) fn span(&self) -> proc_macro2::Span {
        match self {
            Self::Ident(i) => i.span(),
            Self::Bool(b) => b.span(),
        }
    }
}

/// One `axis: Key` condition inside `when: { ... }` or `default_variants: { ... }`.
pub(crate) struct VariantCondition {
    pub(crate) axis: Ident,
    pub(crate) key: VariantKey,
}

/// `{ when: { variant: Primary, size: Sm }, styles: { root: "px-2.5" } }`.
pub(crate) struct CompoundVariant {
    pub(crate) when: Vec<VariantCondition>,
    pub(crate) styles: Vec<SlotClass>,
}

/// `{ slots: [label, icon], when: { variant: Primary }, class: "opacity-95" }`.
pub(crate) struct CompoundSlot {
    pub(crate) slots: Vec<Ident>,
    pub(crate) when: Vec<VariantCondition>,
    pub(crate) class_lit: LitStr,
}

impl Parse for RecipeDef {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let attrs = input.call(Attribute::parse_outer)?;
        let vis: Visibility = input.parse()?;
        let _struct_kw: Token![struct] = input.parse()?;
        let name: Ident = input.parse()?;

        let mode = if input.peek(Token![for]) {
            let _for_kw: Token![for] = input.parse()?;
            RecipeMode::OverrideFor(input.parse::<Path>()?)
        } else if input.peek(Ident) {
            let kw: Ident = input.parse()?;
            if kw != "extends" {
                return Err(syn::Error::new(
                    kw.span(),
                    format!("expected `extends`, `for`, or `{{`, found `{kw}`"),
                ));
            }
            RecipeMode::Extends(input.parse::<Path>()?)
        } else {
            RecipeMode::Standalone
        };

        let body;
        braced!(body in input);

        let mut slots = None;
        let mut slots_span = None;
        let mut extra_slots = Vec::new();
        let mut extra_slots_span = None;
        let mut base = Vec::new();
        let mut variants = Vec::new();
        let mut compound_variants = Vec::new();
        let mut compound_slots = Vec::new();
        let mut default_variants = Vec::new();
        let mut default_variants_span = None;

        while !body.is_empty() {
            let section: Ident = body.parse()?;
            let _: Token![:] = body.parse()?;
            match section.to_string().as_str() {
                "slots" => {
                    slots_span = Some(section.span());
                    let inner;
                    braced!(inner in body);
                    let list: Punctuated<Ident, Token![,]> =
                        Punctuated::parse_terminated(&inner)?;
                    slots = Some(list.into_iter().collect());
                }
                "extra_slots" => {
                    extra_slots_span = Some(section.span());
                    let inner;
                    braced!(inner in body);
                    let list: Punctuated<Ident, Token![,]> =
                        Punctuated::parse_terminated(&inner)?;
                    extra_slots = list.into_iter().collect();
                }
                "base" => {
                    base = parse_slot_class_block(&body)?;
                }
                "variants" => {
                    let inner;
                    braced!(inner in body);
                    while !inner.is_empty() {
                        variants.push(parse_variant_group(&inner)?);
                        let _ = inner.parse::<Token![,]>();
                    }
                }
                "compound_variants" => {
                    let inner;
                    bracketed!(inner in body);
                    while !inner.is_empty() {
                        compound_variants.push(parse_compound_variant(&inner)?);
                        let _ = inner.parse::<Token![,]>();
                    }
                }
                "compound_slots" => {
                    let inner;
                    bracketed!(inner in body);
                    while !inner.is_empty() {
                        compound_slots.push(parse_compound_slot(&inner)?);
                        let _ = inner.parse::<Token![,]>();
                    }
                }
                "default_variants" => {
                    default_variants_span = Some(section.span());
                    default_variants = parse_condition_block(&body)?;
                }
                other => {
                    return Err(syn::Error::new(
                        section.span(),
                        format!(
                            "unknown `recipe!` section `{other}` (expected `slots`, `extra_slots`, `base`, `variants`, `compound_variants`, `compound_slots`, or `default_variants`)"
                        ),
                    ));
                }
            }
            let _ = body.parse::<Token![,]>();
        }

        if matches!(mode, RecipeMode::Standalone) && slots.is_none() {
            return Err(syn::Error::new(
                name.span(),
                "`recipe!` requires a `slots: { ... }` section unless using `extends BaseRecipe` or `for TargetRecipe`",
            ));
        }

        if matches!(mode, RecipeMode::OverrideFor(_)) {
            if let Some(span) = slots_span {
                return Err(syn::Error::new(
                    span,
                    "`slots` is not allowed on a `for` override recipe because it reuses the target recipe's `Slots` type",
                ));
            }
            if let Some(span) = extra_slots_span {
                return Err(syn::Error::new(
                    span,
                    "`extra_slots` is not allowed on a `for` override recipe because it reuses the target recipe's `Slots` type",
                ));
            }
            if let Some(span) = default_variants_span {
                return Err(syn::Error::new(
                    span,
                    "`default_variants` is not allowed on a `for` override recipe because defaults come from the target recipe's `Props` type",
                ));
            }
        }

        Ok(Self {
            attrs,
            vis,
            name,
            mode,
            slots,
            extra_slots,
            base,
            variants,
            compound_variants,
            compound_slots,
            default_variants,
            records: false,
        })
    }
}

fn parse_slot_class_block(input: ParseStream<'_>) -> syn::Result<Vec<SlotClass>> {
    let inner;
    braced!(inner in input);
    let mut out = Vec::new();
    while !inner.is_empty() {
        let slot: Ident = inner.parse()?;
        let _: Token![:] = inner.parse()?;
        let class_lit: LitStr = inner.parse()?;
        out.push(SlotClass { slot, class_lit });
        let _ = inner.parse::<Token![,]>();
    }
    Ok(out)
}

fn parse_variant_group(input: ParseStream<'_>) -> syn::Result<VariantGroup> {
    let name: Ident = input.parse()?;
    let _: Token![:] = input.parse()?;

    let explicit_ty = if input.peek(syn::token::Brace) {
        None
    } else {
        let path: Path = input.parse()?;
        if path.is_ident("bool") {
            Some(VariantAxisTy::Bool)
        } else {
            Some(VariantAxisTy::ExistingEnum(path))
        }
    };

    let body;
    braced!(body in input);
    let mut arms = Vec::new();
    while !body.is_empty() {
        let key = parse_variant_key(&body)?;
        let _: Token![=>] = body.parse()?;
        let styles = parse_slot_class_block(&body)?;
        arms.push(VariantArm { key, styles });
        let _ = body.parse::<Token![,]>();
    }

    Ok(VariantGroup {
        name,
        explicit_ty,
        arms,
    })
}

fn parse_variant_key(input: ParseStream<'_>) -> syn::Result<VariantKey> {
    if input.peek(LitBool) {
        Ok(VariantKey::Bool(input.parse()?))
    } else {
        Ok(VariantKey::Ident(input.parse()?))
    }
}

fn parse_condition_block(input: ParseStream<'_>) -> syn::Result<Vec<VariantCondition>> {
    let inner;
    braced!(inner in input);
    let mut out = Vec::new();
    while !inner.is_empty() {
        let axis: Ident = inner.parse()?;
        let _: Token![:] = inner.parse()?;
        let key = parse_variant_key(&inner)?;
        out.push(VariantCondition { axis, key });
        let _ = inner.parse::<Token![,]>();
    }
    Ok(out)
}

fn parse_compound_variant(input: ParseStream<'_>) -> syn::Result<CompoundVariant> {
    let inner;
    braced!(inner in input);
    let mut when = Vec::new();
    let mut styles = Vec::new();
    while !inner.is_empty() {
        let key: Ident = inner.parse()?;
        let _: Token![:] = inner.parse()?;
        match key.to_string().as_str() {
            "when" => when = parse_condition_block(&inner)?,
            "styles" | "class" => styles = parse_slot_class_block(&inner)?,
            other => {
                return Err(syn::Error::new(
                    key.span(),
                    format!(
                        "unknown `compound_variants` field `{other}` (expected `when` or `styles`)"
                    ),
                ));
            }
        }
        let _ = inner.parse::<Token![,]>();
    }
    Ok(CompoundVariant { when, styles })
}

fn parse_compound_slot(input: ParseStream<'_>) -> syn::Result<CompoundSlot> {
    let inner;
    braced!(inner in input);
    let mut slots = Vec::new();
    let mut when = Vec::new();
    let mut class_lit: Option<LitStr> = None;
    while !inner.is_empty() {
        let key: Ident = inner.parse()?;
        let _: Token![:] = inner.parse()?;
        match key.to_string().as_str() {
            "slots" => {
                let s_inner;
                bracketed!(s_inner in inner);
                let list: Punctuated<Ident, Token![,]> = Punctuated::parse_terminated(&s_inner)?;
                slots = list.into_iter().collect();
            }
            "when" => when = parse_condition_block(&inner)?,
            "class" => class_lit = Some(inner.parse()?),
            other => {
                return Err(syn::Error::new(
                    key.span(),
                    format!(
                        "unknown `compound_slots` field `{other}` (expected `slots`, `when`, or `class`)"
                    ),
                ));
            }
        }
        let _ = inner.parse::<Token![,]>();
    }
    let class_lit = class_lit.ok_or_else(|| {
        syn::Error::new(inner.span(), "`compound_slots` entry requires `class: \"...\"`")
    })?;
    Ok(CompoundSlot {
        slots,
        when,
        class_lit,
    })
}
