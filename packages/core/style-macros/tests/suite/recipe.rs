//! Tests for `recipe!`: slots, enum/bool/existing-enum variants, compound_variants,
//! compound_slots, default_variants, `extends`, per-slot overrides, and `SlotRecipe` trait.

use nativeview_abi::ColorRgba;
use nativeview_style::{
    recipe, tw, SemanticColor, SlotRecipe, StyleEnv, StyleSpec, ThemeStyleCache, ThemeValues,
};
use nativeview_tables::tables::PointerEvents;

recipe! {
    pub struct ButtonRecipe {
        slots: { root, label, icon },
        base: {
            root: "flex-row items-center justify-center gap-2 rounded-md",
            label: "font-semibold text-center",
            icon: "shrink-0",
        },
        variants: {
            variant: {
                Primary => { root: "bg-primary hover:bg-primary/90", label: "text-primary-foreground" },
                Destructive => { root: "bg-destructive hover:bg-destructive/90", label: "text-destructive-foreground" },
                Ghost => { root: "hover:bg-accent", label: "text-foreground" },
            },
            size: {
                Sm => { root: "min-h-8 px-3", label: "text-xs" },
                Md => { root: "min-h-9 px-4", label: "text-sm" },
            },
            loading: bool {
                true => { root: "opacity-70 pointer-events-none" },
            },
        },
        compound_variants: [
            { when: { variant: Primary, size: Sm }, styles: { root: "px-2.5" } },
        ],
        compound_slots: [
            { slots: [label, icon], when: { variant: Primary }, class: "opacity-95" },
        ],
        default_variants: { variant: Primary, size: Md, loading: false },
    }
}

recipe! {
    pub struct PillButtonRecipe extends ButtonRecipe {
        base: {
            root: "rounded-full",
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExternalTone {
    #[default]
    Neutral,
    Danger,
}

recipe! {
    pub struct ExtendedBadgeButton extends ButtonRecipe {
        slots: { root, label, icon },
        extra_slots: { badge },
        base: {
            root: "rounded-xl",
            badge: "rounded-full px-1.5",
        },
        variants: {
            tone: ExternalTone {
                Neutral => { badge: "bg-muted text-muted-foreground" },
                Danger => { badge: "bg-destructive text-destructive-foreground" },
            },
        },
        default_variants: { tone: Neutral },
    }
}

#[test]
fn recipe_resolves_defaults_variants_compounds_and_overrides() {
    let theme = ThemeValues::light();
    let env = StyleEnv::default();

    assert_eq!(ButtonRecipe::SLOT_NAMES, &["root", "label", "icon"]);

    // Default props: Primary + Md + loading=false
    let def_props = ButtonRecipeProps::default();
    assert_eq!(def_props.variant, ButtonVariant::Primary);
    assert_eq!(def_props.size, ButtonSize::Md);
    assert!(!def_props.loading);

    let r = ButtonRecipe.resolve(&def_props, &ButtonRecipeSlots::default(), &theme, &env);
    assert_eq!(r.root().style().background, theme.color(SemanticColor::Primary));
    assert_eq!(r.root().layout().padding.left, 16.0); // px-4
    assert_eq!(r.label().style().text_color, theme.color(SemanticColor::PrimaryForeground));
    // compound_slots applies `opacity-95` to both `label` and `icon` when Primary.
    assert!((r.label().style().opacity - 0.95).abs() < 1e-5);
    assert!((r.icon().style().opacity - 0.95).abs() < 1e-5);

    // Primary + Sm + loading=true triggers compound_variant (`px-2.5` = 10px) and loading.
    let sm_props = ButtonRecipeProps::default()
        .size(ButtonSize::Sm)
        .loading(true);
    let r_sm = ButtonRecipe.resolve(&sm_props, &ButtonRecipeSlots::default(), &theme, &env);
    assert_eq!(r_sm.root().layout().padding.left, 10.0);
    assert!((r_sm.root().style().opacity - 0.7).abs() < 1e-5);
    assert_eq!(r_sm.root().pointer_events, Some(PointerEvents::None));

    // Ghost variant skips Primary compound_slots.
    let ghost_props = ButtonRecipeProps::default().variant(ButtonVariant::Ghost);
    let r_ghost = ButtonRecipe.resolve(&ghost_props, &ButtonRecipeSlots::default(), &theme, &env);
    assert_eq!(r_ghost.label().style().text_color, theme.color(SemanticColor::Foreground));
    assert!((r_ghost.icon().style().opacity - 1.0).abs() < 1e-5);

    // Consumer per-slot overrides win over everything.
    let overrides = ButtonRecipeSlots::default()
        .root(tw!("px-[32px] bg-[#ff0000]"))
        .label(tw!("opacity-50"));
    let r_ov = ButtonRecipe.resolve(&sm_props, &overrides, &theme, &env);
    assert_eq!(r_ov.root().layout().padding.left, 32.0);
    assert_eq!(r_ov.root().style().background, ColorRgba::rgb(255, 0, 0));
    assert!((r_ov.label().style().opacity - 0.5).abs() < 1e-5);

    // `resolve_specs` returns cacheable StyleSpecs matching `resolve`.
    let specs = ButtonRecipe.resolve_specs(&sm_props, &overrides);
    assert_eq!(
        specs.root.resolve(&theme, &env).style().background,
        ColorRgba::rgb(255, 0, 0)
    );
    let trait_slots = <ButtonRecipe as SlotRecipe>::default_slots(&ButtonRecipe);
    assert_eq!(
        trait_slots.root.resolve(&theme, &env).style().background,
        theme.color(SemanticColor::Primary)
    );
}

#[test]
fn recipe_extends_inherits_base_and_supports_extra_slots_and_external_enums() {
    let theme = ThemeValues::light();
    let env = StyleEnv::default();

    // 1. PillButtonRecipe inherits slots and props directly without repeating them.
    let pill = PillButtonRecipe.resolve(
        &PillButtonRecipeProps::default(),
        &PillButtonRecipeSlots::default(),
        &theme,
        &env,
    );
    assert_eq!(pill.root().style().border_radius, 9999.0);
    assert_eq!(pill.root().style().background, theme.color(SemanticColor::Primary));
    assert_eq!(pill.label().style().text_color, theme.color(SemanticColor::PrimaryForeground));

    // Consumer overrides still win over PillButtonRecipe's `rounded-full`.
    let pill_ov = PillButtonRecipe.resolve(
        &PillButtonRecipeProps::default(),
        &PillButtonRecipeSlots::default().root(tw!("rounded-none")),
        &theme,
        &env,
    );
    assert_eq!(pill_ov.root().style().border_radius, 0.0);

    // 2. ExtendedBadgeButton adds `extra_slots: { badge }` and an external enum variant.
    assert_eq!(ExtendedBadgeButton::SLOT_NAMES, &["root", "label", "icon", "badge"]);
    let ext_props = ExtendedBadgeButtonProps::default()
        .base(ButtonRecipeProps::default().size(ButtonSize::Sm))
        .tone(ExternalTone::Danger);
    let ext = ExtendedBadgeButton.resolve(
        &ext_props,
        &ExtendedBadgeButtonSlots::default(),
        &theme,
        &env,
    );
    assert_eq!(ext.root().layout().padding.left, 10.0); // inherited compound_variant from ButtonRecipe!
    assert_eq!(ext.badge().style().background, theme.color(SemanticColor::Destructive));
    assert_eq!(ext.badge().style().border_radius, 9999.0);
}

#[test]
fn recipe_emits_distinct_cacheable_themed_ids_per_variant_combination() {
    let theme = ThemeValues::light();
    let env = StyleEnv::default();
    let cache = ThemeStyleCache::new();
    let empty_ov = ButtonRecipeSlots::default();

    let primary_md = ButtonRecipe.resolve_specs(&ButtonRecipeProps::default(), &empty_ov);
    let destructive_md = ButtonRecipe.resolve_specs(
        &ButtonRecipeProps::default().variant(ButtonVariant::Destructive),
        &empty_ov,
    );
    let primary_sm = ButtonRecipe.resolve_specs(
        &ButtonRecipeProps::default().size(ButtonSize::Sm),
        &empty_ov,
    );
    let primary_loading = ButtonRecipe.resolve_specs(
        &ButtonRecipeProps::default().loading(true),
        &empty_ov,
    );

    let extract_id = |spec: &StyleSpec, label: &str| -> u64 {
        match spec {
            StyleSpec::Themed { id, .. } => *id,
            other => panic!("expected cacheable StyleSpec::Themed for {label}, got {other:?}"),
        }
    };

    let id_prim_md = extract_id(&primary_md.root, "Primary+Md root");
    let id_dest_md = extract_id(&destructive_md.root, "Destructive+Md root");
    let id_prim_sm = extract_id(&primary_sm.root, "Primary+Sm root");
    let id_prim_load = extract_id(&primary_loading.root, "Primary+Md+loading root");

    assert_ne!(id_prim_md, id_dest_md, "Primary and Destructive MUST have distinct cache IDs");
    assert_ne!(id_prim_md, id_prim_sm, "Md and Sm MUST have distinct cache IDs");
    assert_ne!(id_prim_md, id_prim_load, "loading=false and loading=true MUST have distinct cache IDs");
    assert_ne!(id_dest_md, id_prim_sm);

    // Resolving through the same ThemeStyleCache must never collide and must return exact styles.
    let packed_prim = primary_md.root.resolve_cached(&cache, &theme, &env);
    let packed_dest = destructive_md.root.resolve_cached(&cache, &theme, &env);
    let packed_sm = primary_sm.root.resolve_cached(&cache, &theme, &env);
    assert_eq!(cache.len(), 3);
    assert_eq!(packed_prim.style().style().background, theme.color(SemanticColor::Primary));
    assert_eq!(packed_dest.style().style().background, theme.color(SemanticColor::Destructive));
    assert_eq!(packed_sm.style().layout().padding.left, 10.0);

    // Second lookup for Primary hits cache and shares the exact same Arc<PackedStyle>.
    let packed_prim_hit = primary_md.root.resolve_cached(&cache, &theme, &env);
    assert!(std::sync::Arc::ptr_eq(&packed_prim, &packed_prim_hit));
    assert_eq!(cache.len(), 3);
}

recipe! {
    /// Fresh replacement recipe targeting `ButtonRecipe` via `for`: reuses `ButtonRecipe`'s
    /// `Props`, `Slots`, and `Resolved` types while defining completely fresh styles from scratch
    /// (dropping `ButtonRecipe`'s `rounded-md`, `gap-2`, and `icon` classes).
    pub struct FlatButtonRecipe for ButtonRecipe {
        base: {
            root: "flex-row items-center justify-center rounded-none",
            label: "font-medium",
        },
        variants: {
            variant: ButtonVariant {
                Primary => { root: "bg-secondary", label: "text-secondary-foreground" },
                Destructive => { root: "bg-destructive", label: "text-destructive-foreground" },
                Ghost => { root: "bg-transparent", label: "text-foreground" },
            },
            size: ButtonSize {
                Sm => { root: "px-2" },
                Md => { root: "px-5" },
            },
            loading: bool {
                true => { root: "opacity-40" },
            },
        },
        compound_variants: [
            { when: { variant: Primary, size: Sm }, styles: { root: "px-1.5" } },
        ],
        compound_slots: [
            { slots: [label], when: { variant: Primary }, class: "opacity-80" },
        ],
    }
}

recipe! {
    struct KpiCardRecipe {
        slots: { root, label },
        variants: {
            variant: {
                Default => {
                    root: "flex-1 p-2.5 gap-1 bg-card rounded-lg",
                    label: "text-xs text-muted-foreground",
                },
                Compact => {
                    root: "flex-1 p-1 gap-0.5 bg-card rounded-md",
                    label: "text-[10px] text-muted-foreground",
                },
            },
        },
        default_variants: { variant: Default },
    }
}

#[test]
fn recipe_for_override_shares_props_slots_and_replaces_styles_from_scratch() {
    fn assert_same_slot_recipe<R: SlotRecipe<Variants = ButtonRecipeProps, Slots = ButtonRecipeSlots>>(
        _: R,
    ) {
    }
    assert_same_slot_recipe(FlatButtonRecipe);
    assert_eq!(FlatButtonRecipe::SLOT_NAMES, ButtonRecipe::SLOT_NAMES);

    let theme = ThemeValues::light();
    let env = StyleEnv::default();
    let cache = ThemeStyleCache::new();

    // Default props come from ButtonRecipeProps (Primary + Md + loading=false) and are Copy.
    let def_props = FlatButtonRecipeProps::default();
    let r = FlatButtonRecipe.resolve(&def_props, &FlatButtonRecipeSlots::default(), &theme, &env);

    // Unlike `extends`, `ButtonRecipe`'s `rounded-md` and `gap-2` are completely gone!
    assert_eq!(r.root().style().border_radius, 0.0);
    assert_eq!(r.root().layout().gap, 0.0);
    assert_eq!(r.root().layout().padding.left, 20.0); // px-5
    assert_eq!(r.root().style().background, theme.color(SemanticColor::Secondary));
    assert_eq!(r.label().style().text_color, theme.color(SemanticColor::SecondaryForeground));
    assert!((r.label().style().opacity - 0.8).abs() < 1e-5);

    // Per-slot methods work directly on `for` recipes and reuse `Copy` props across closures.
    let root_from_method = move || FlatButtonRecipe.root(def_props);
    let label_from_method = move || FlatButtonRecipe.label(def_props);
    assert_eq!(root_from_method().resolve(&theme, &env), *r.root());
    assert_eq!(label_from_method().resolve(&theme, &env), *r.label());

    // Untouched slot (`icon`) stays completely empty (does NOT inherit ButtonRecipe's `shrink-0`).
    let specs = FlatButtonRecipe.resolve_specs(&def_props, &FlatButtonRecipeSlots::default());
    assert!(specs.icon.is_empty(), "untouched `icon` slot must stay StyleSpec::Empty");

    // Compound variant + bool variant apply cleanly.
    let sm_loading = ButtonRecipeProps::default()
        .size(ButtonSize::Sm)
        .loading(true);
    let r_sm = FlatButtonRecipe.resolve(&sm_loading, &FlatButtonRecipeSlots::default(), &theme, &env);
    assert_eq!(r_sm.root().layout().padding.left, 6.0); // px-1.5
    assert!((r_sm.root().style().opacity - 0.4).abs() < 1e-5);

    // Consumer overrides merge last over `for` recipe.
    let ov = FlatButtonRecipeSlots::default()
        .root(tw!("rounded-xl"))
        .icon(tw!("shrink-0"));
    let r_ov = FlatButtonRecipe.resolve(&def_props, &ov, &theme, &env);
    assert_eq!(r_ov.root().style().border_radius, 12.0);
    let specs_ov = FlatButtonRecipe.resolve_specs(&def_props, &ov);
    assert!(!specs_ov.icon.is_empty());

    // Distinct cacheable StyleSpec::Themed IDs per variant combination.
    let specs_ghost = FlatButtonRecipe.resolve_specs(
        &ButtonRecipeProps::default().variant(ButtonVariant::Ghost),
        &FlatButtonRecipeSlots::default(),
    );
    let id_prim = match specs.root {
        StyleSpec::Themed { id, .. } => id,
        other => panic!("expected StyleSpec::Themed for Primary root, got {other:?}"),
    };
    let id_ghost = match specs_ghost.root {
        StyleSpec::Themed { id, .. } => id,
        other => panic!("expected StyleSpec::Themed for Ghost root, got {other:?}"),
    };
    assert_ne!(id_prim, id_ghost);
    let p1 = specs.root.resolve_cached(&cache, &theme, &env);
    let p2 = specs_ghost.root.resolve_cached(&cache, &theme, &env);
    assert!(!std::sync::Arc::ptr_eq(&p1, &p2));
}

#[test]
fn per_slot_methods_and_copy_props_work_across_multiple_move_closures() {
    let theme = ThemeValues::light();
    let env = StyleEnv::default();

    // Enum name strips trailing `Recipe` -> `KpiCardVariant`.
    let look = KpiCardRecipeProps { variant: KpiCardVariant::Compact };
    // `KpiCardRecipeProps: Copy` allows capturing `look` by value in multiple `move` closures.
    let root_closure = move || KpiCardRecipe.root(look);
    let label_closure = move || KpiCardRecipe.label(look);

    let root_spec = root_closure();
    let label_spec = label_closure();
    let all_specs = KpiCardRecipe.resolve_specs(&look, &KpiCardRecipeSlots::default());

    assert_eq!(root_spec.resolve(&theme, &env), all_specs.root.resolve(&theme, &env));
    assert_eq!(label_spec.resolve(&theme, &env), all_specs.label.resolve(&theme, &env));
    assert_eq!(root_spec.resolve(&theme, &env).layout().padding.left, 4.0);

    // Extending recipes with declared slots also expose per-slot methods.
    let ext_look = ExtendedBadgeButtonProps::default()
        .base(ButtonRecipeProps::default().size(ButtonSize::Sm))
        .tone(ExternalTone::Danger);
    let badge_spec = ExtendedBadgeButton.badge(ext_look);
    assert_eq!(
        badge_spec.resolve(&theme, &env).style().background,
        theme.color(SemanticColor::Destructive)
    );
}

#[test]
fn recipe_generated_enums_expose_const_case_list_and_variant_cases_trait() {
    use nativeview_style::VariantCases;

    assert_eq!(
        ButtonVariant::ALL,
        &[ButtonVariant::Primary, ButtonVariant::Destructive, ButtonVariant::Ghost]
    );
    assert_eq!(ButtonVariant::VARIANT_NAMES, &["Primary", "Destructive", "Ghost"]);
    assert_eq!(ButtonVariant::Primary.as_str(), "Primary");
    assert_eq!(ButtonVariant::Destructive.as_str(), "Destructive");
    assert_eq!(ButtonVariant::Ghost.as_str(), "Ghost");

    assert_eq!(ButtonSize::ALL, &[ButtonSize::Sm, ButtonSize::Md]);
    assert_eq!(ButtonSize::VARIANT_NAMES, &["Sm", "Md"]);
    assert_eq!(ButtonSize::Sm.as_str(), "Sm");
    assert_eq!(ButtonSize::Md.as_str(), "Md");

    // `VariantCases` trait matches the inherent constants and works with `bool`.
    assert_eq!(<ButtonVariant as VariantCases>::ALL, ButtonVariant::ALL);
    const { assert!(!<ButtonVariant as VariantCases>::IS_BOOL) };
    assert_eq!(ButtonVariant::Ghost.case_name(), "Ghost");
    assert_eq!(<bool as VariantCases>::ALL, &[false, true]);
    const { assert!(<bool as VariantCases>::IS_BOOL) };
    assert_eq!(false.case_name(), "false");
    assert_eq!(true.case_name(), "true");

    // `recipe! ... for Target` reuses Target's enum and its `ALL` / `as_str` constants.
    let props: FlatButtonRecipeProps = ButtonRecipeProps::default();
    assert_eq!(props.variant.as_str(), "Primary");
    assert!(ButtonVariant::ALL.contains(&props.variant));
}

recipe! {
    struct Layered {
        slots: { root },
        base: { root: "p-1" },
        variants: {
            hover: bool { true => { root: "hover:opacity-50" } },
            themed: bool { true => { root: "text-sm hc:p-4 dark:bg-primary" } },
            large: bool { true => { root: "p-2" } },
        },
        compound_slots: [
            { slots: [root], when: { themed: true, large: true }, class: "p-3" },
        ],
    }
}

#[test]
fn shared_layers_preserve_storage_and_order_for_every_selection() {
    let env = StyleEnv::default();
    for (hover, themed, large, expected) in [
        (false, false, false, tw!("p-1")),
        (false, false, true, tw!("p-1 p-2")),
        (true, false, false, tw!("p-1 hover:opacity-50")),
        (true, false, true, tw!("p-1 hover:opacity-50 p-2")),
        (false, true, false, tw!("p-1 text-sm hc:p-4 dark:bg-primary")),
        (false, true, true, tw!("p-1 text-sm hc:p-4 dark:bg-primary p-2 p-3")),
        (true, true, false, tw!("p-1 hover:opacity-50 text-sm hc:p-4 dark:bg-primary")),
        (true, true, true, tw!("p-1 hover:opacity-50 text-sm hc:p-4 dark:bg-primary p-2 p-3")),
    ] {
        let props = LayeredProps { hover, themed, large };
        let spec = Layered.root(props);
        assert_eq!(std::mem::discriminant(&spec), std::mem::discriminant(&expected));
        for theme in [
            ThemeValues::light(),
            ThemeValues::dark(),
            ThemeValues::high_contrast_light(),
            ThemeValues::high_contrast_dark(),
        ] {
            assert_eq!(spec.resolve(&theme, &env), expected.resolve(&theme, &env), "{props:?}");
        }
    }
}
