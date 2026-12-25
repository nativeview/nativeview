//! Unit tests for [`RecipeTheme::for_platform_look`] and [`crate::ThemeProvider`] terminal recipe
//! installation & nesting semantics.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{Dimension, FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_reactive::LocalSignal;
use nativeview_style::{tw, SemanticColor, StyleEnv, StyleSpec};
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::tables::{Layout, Visual};
use nativeview_tables::TestIdExt;
use nativeview_view::{view, ReactiveSurface};

use super::*;
use crate::components::BadgeVariant;
use crate::theme::Skin;
use crate::{Badge, PlatformLook, Theme, ThemeProvider};

fn resolve(spec: &StyleSpec, tv: &nativeview_style::ThemeValues) -> nativeview_style::TypedStyle {
    spec.resolve(tv, &StyleEnv::default())
}

#[test]
fn terminal_recipe_theme_tunes_badge_and_overlay_controls_for_cell_grid() {
    let theme = Theme::DARK.with_platform_look(PlatformLook::Terminal);
    let tv = theme.to_theme_values();
    let rt = RecipeTheme::for_platform_look(PlatformLook::Terminal);

    // 1. Badge: exact 1-row geometry across variants (py-0, border-0, rounded-none, px-1).
    for (variant, subtle) in [
        (BadgeVariant::Neutral, false),
        (BadgeVariant::Accent, false),
        (BadgeVariant::Hairline, false),
        (BadgeVariant::Accent, true),
    ] {
        let slots = rt.resolve_badge(&BadgeRecipeProps {
            variant,
            subtle,
            ..BadgeRecipeProps::default()
        });
        let root = resolve(&slots.root, &tv);
        assert_eq!(root.style().border_width, 0.0, "terminal badge border_width");
        assert_eq!(root.style().border_radius, 0.0, "terminal badge border_radius");
        assert_eq!(root.layout().padding.top, 0.0, "terminal badge py-0 top");
        assert_eq!(root.layout().padding.bottom, 0.0, "terminal badge py-0 bottom");
        assert_eq!(root.layout().padding.left, 4.0, "terminal badge px-1 left");
        assert_eq!(root.layout().padding.right, 4.0, "terminal badge px-1 right");
    }

    // 1b. Input: single-row cell-aligned field (min-h-0, py-0, px-2, 1pt border, rounded-none,
    //     gap-0), preserving invalid destructive border, multiline min-h-12, and inset focus rings.
    let input_single = rt.resolve_input(&InputRecipeProps::default());
    let input_root = resolve(&input_single.root, &tv);
    let input_field = resolve(&input_single.field, &tv);
    assert_eq!(input_root.layout().gap, 0.0, "terminal input root gap-0");
    assert_eq!(
        input_field.layout().min_height,
        Dimension::Points(0.0),
        "terminal single-line input min-h-0"
    );
    assert_eq!(input_field.layout().padding.top, 0.0, "terminal input py-0 top");
    assert_eq!(input_field.layout().padding.bottom, 0.0, "terminal input py-0 bottom");
    assert_eq!(input_field.layout().padding.left, 8.0, "terminal input px-2 left");
    assert_eq!(input_field.layout().padding.right, 8.0, "terminal input px-2 right");
    assert_eq!(input_field.style().border_width, 1.0, "terminal input 1pt border");
    assert_eq!(input_field.style().border_radius, 0.0, "terminal input rounded-none");
    assert_eq!(
        input_field.style().border_color,
        tv.color(SemanticColor::Input),
        "valid terminal input keeps border-input color"
    );
    for (state, label) in [
        (InteractionState::FOCUS, "focus"),
        (InteractionState::FOCUS_VISIBLE, "focus-visible"),
    ] {
        let mut merged_bb = input_field.box_borders_value().unwrap_or_default();
        let mut saw_state = false;
        for rule in input_field.style_rules() {
            if rule.predicate == nativeview_tables::rules::RulePredicate::state(state) {
                saw_state = true;
                if let Some(pb) = rule.patch.box_borders {
                    merged_bb.merge_from(&pb, false);
                }
            }
        }
        assert!(saw_state, "terminal input must retain {label} rules");
        assert_eq!(merged_bb.ring_width, 1.0, "terminal input {label} inset 1px ring");
        assert_eq!(merged_bb.ring_offset_width, 0.0, "terminal input {label} 0px ring offset");
        assert!(merged_bb.ring_inset, "terminal input {label} ring-inset");
    }

    let input_invalid = rt.resolve_input(&InputRecipeProps {
        invalid: true,
        ..InputRecipeProps::default()
    });
    let input_invalid_field = resolve(&input_invalid.field, &tv);
    assert_eq!(
        input_invalid_field.style().border_color,
        tv.color(SemanticColor::DestructiveText),
        "invalid terminal input must preserve destructive border color"
    );

    let input_multiline = rt.resolve_input(&InputRecipeProps {
        multiline: true,
        ..InputRecipeProps::default()
    });
    let input_multiline_field = resolve(&input_multiline.field, &tv);
    assert_eq!(
        input_multiline_field.layout().min_height,
        Dimension::Points(48.0),
        "multiline terminal input must set min-h-12 (48pt)"
    );

    #[cfg(feature = "overlays")]
    {
        // 2. Select trigger: 1 row tall at any probed CSI 16t cell height (min-h-0), py-0, border-0, inset focus outline.
        let sel_idle = rt.resolve_select(&SelectRecipeProps::default());
        let trigger = resolve(&sel_idle.trigger, &tv);
        assert_eq!(
            trigger.layout().min_height,
            Dimension::Points(0.0),
            "terminal select trigger min-h-0"
        );
        assert_eq!(trigger.layout().padding.top, 0.0, "terminal select trigger py-0");
        assert_eq!(trigger.layout().padding.bottom, 0.0, "terminal select trigger py-0");
        assert_eq!(trigger.style().border_width, 0.0, "terminal select trigger border-0");
        assert_eq!(trigger.style().border_radius, 0.0, "terminal select trigger rounded-none");
        let mut merged_bb = trigger.box_borders_value().unwrap_or_default();
        let mut saw_fv = false;
        for rule in trigger.style_rules() {
            if rule.predicate == nativeview_tables::rules::RulePredicate::state(InteractionState::FOCUS_VISIBLE) {
                saw_fv = true;
                if let Some(pb) = rule.patch.box_borders {
                    merged_bb.merge_from(&pb, false);
                }
            }
        }
        assert!(saw_fv, "terminal select trigger must retain focus-visible rules");
        assert_eq!(merged_bb.ring_width, 1.0, "inset 1px focus ring");
        assert_eq!(merged_bb.ring_offset_width, 0.0, "inset 0px ring offset");
        assert!(merged_bb.ring_inset, "inset focus ring");

        // 3. Select popover: 1-cell aligned border + zero gap + sharp corners.
        let popover = resolve(&sel_idle.popover, &tv);
        assert_eq!(popover.style().border_width, 1.0, "terminal select popover 1pt border");
        assert_eq!(popover.style().border_radius, 0.0, "terminal select popover rounded-none");
        assert_eq!(popover.layout().gap, 0.0, "terminal select popover gap-0");
        assert_eq!(popover.layout().padding.left, 7.0, "1pt border + 7pt pad = 8pt (1 col)");
        assert_eq!(popover.layout().padding.top, 15.0, "1pt border + 15pt pad = 16pt (1 row)");

        // 4. Select option: 1 row tall, border-0 in both idle & highlighted, solid accent highlight
        //    with high-contrast label & indicator.
        let opt_idle = resolve(&sel_idle.option, &tv);
        assert_eq!(opt_idle.layout().min_height, Dimension::Points(0.0));
        assert_eq!(opt_idle.style().border_width, 0.0);
        assert_eq!(opt_idle.layout().padding.top, 0.0);

        let sel_hl = rt.resolve_select(&SelectRecipeProps {
            highlighted: true,
            selected: true,
            ..SelectRecipeProps::default()
        });
        let opt_hl = resolve(&sel_hl.option, &tv);
        let label_hl = resolve(&sel_hl.option_label, &tv);
        let ind_hl = resolve(&sel_hl.indicator, &tv);
        assert_eq!(opt_hl.style().border_width, 0.0, "highlighted option must stay border-0");
        assert_eq!(opt_hl.style().background, tv.color(SemanticColor::Accent));
        assert_eq!(label_hl.style().text_color, tv.color(SemanticColor::AccentForeground));
        assert_eq!(ind_hl.style().text_color, tv.color(SemanticColor::AccentForeground));

        // 5. Combobox, DropdownMenu, and ContextMenu share the same compact cell-grid discipline.
        let cb = rt.resolve_combobox(&ComboboxRecipeProps {
            highlighted: true,
            ..ComboboxRecipeProps::default()
        });
        assert_eq!(resolve(&cb.popover, &tv).layout().gap, 0.0);
        assert_eq!(resolve(&cb.option, &tv).style().border_width, 0.0);
        assert_eq!(resolve(&cb.option, &tv).layout().min_height, Dimension::Points(0.0));
        assert_eq!(
            resolve(&cb.option_label, &tv).style().text_color,
            tv.color(SemanticColor::AccentForeground)
        );

        let dd = rt.resolve_dropdown_menu(&DropdownMenuRecipeProps {
            active: true,
            ..DropdownMenuRecipeProps::default()
        });
        assert_eq!(resolve(&dd.content, &tv).layout().gap, 0.0);
        assert_eq!(resolve(&dd.item, &tv).style().border_width, 0.0);
        assert_eq!(resolve(&dd.item, &tv).layout().min_height, Dimension::Points(0.0));
        assert_eq!(
            resolve(&dd.item_label, &tv).style().text_color,
            tv.color(SemanticColor::AccentForeground)
        );

        let dd_dest = rt.resolve_dropdown_menu(&DropdownMenuRecipeProps {
            active: true,
            destructive: true,
            ..DropdownMenuRecipeProps::default()
        });
        assert_eq!(
            resolve(&dd_dest.item_label, &tv).style().text_color,
            tv.color(SemanticColor::DestructiveText),
            "destructive active menu item must keep destructive text color"
        );

        let cm = rt.resolve_context_menu(&ContextMenuRecipeProps {
            active: true,
            ..ContextMenuRecipeProps::default()
        });
        assert_eq!(resolve(&cm.content, &tv).layout().gap, 0.0);
        assert_eq!(resolve(&cm.item, &tv).style().border_width, 0.0);
        assert_eq!(resolve(&cm.item, &tv).layout().min_height, Dimension::Points(0.0));
        assert_eq!(
            resolve(&cm.item_label, &tv).style().text_color,
            tv.color(SemanticColor::AccentForeground)
        );
    }
}

#[test]
fn non_terminal_platform_looks_leave_default_recipes_untouched() {
    let default_rt = RecipeTheme::default();
    let tv = Theme::DARK.to_theme_values();

    for look in [
        PlatformLook::Auto,
        PlatformLook::Apple,
        PlatformLook::Material,
        PlatformLook::Fluent,
        PlatformLook::Adwaita,
    ] {
        let rt = RecipeTheme::for_platform_look(look);
        let d_badge = resolve(&default_rt.resolve_badge(&BadgeRecipeProps::default()).root, &tv);
        let l_badge = resolve(&rt.resolve_badge(&BadgeRecipeProps::default()).root, &tv);
        assert_eq!(l_badge.style().border_width, d_badge.style().border_width);
        assert_eq!(l_badge.layout().padding.top, d_badge.layout().padding.top);
        assert_eq!(l_badge.style().border_radius, d_badge.style().border_radius);
        assert_eq!(l_badge.style().border_width, 1.0, "{look:?} keeps default 1px badge border");

        #[cfg(feature = "overlays")]
        {
            let d_sel = default_rt.resolve_select(&SelectRecipeProps::default());
            let l_sel = rt.resolve_select(&SelectRecipeProps::default());
            assert_eq!(
                resolve(&l_sel.trigger, &tv).layout().min_height,
                resolve(&d_sel.trigger, &tv).layout().min_height
            );
            assert_eq!(
                resolve(&l_sel.option, &tv).layout().min_height,
                resolve(&d_sel.option, &tv).layout().min_height
            );
        }
    }
}

#[test]
fn theme_provider_auto_installs_terminal_recipes_and_respects_explicit_providers() {
    let look_sig_slot: Rc<Cell<Option<LocalSignal<PlatformLook>>>> = Rc::new(Cell::new(None));
    let slot_view = Rc::clone(&look_sig_slot);

    let custom_recipes = RecipeTheme::default().extend_badge(|_, slots| {
        slots.root = core::mem::take(&mut slots.root).merge(tw!("border-4 rounded-xl"));
    });
    let custom_outer = custom_recipes.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let dyn_look = LocalSignal::new(PlatformLook::Auto);
        slot_view.set(Some(dyn_look));
        let inner_custom = custom_recipes.clone();
        let outer_custom = custom_outer.clone();

        view! {
            ThemeProvider(theme: Theme::DARK) {
                Badge(label: "DEFAULT", test_id: "badge-default")

                ThemeProvider(theme: Theme::DARK.with_platform_look(PlatformLook::Terminal)) {
                    Badge(label: "TERM", test_id: "badge-terminal")

                    RecipeThemeProvider(theme: inner_custom) {
                        Badge(label: "INNER", test_id: "badge-inner-explicit")
                    }

                    ThemeProvider(theme: Theme::LIGHT) {
                        Badge(label: "NESTED_LIGHT", test_id: "badge-nested-non-terminal")
                    }
                }

                RecipeThemeProvider(theme: outer_custom) {
                    ThemeProvider(theme: Theme::DARK.with_platform_look(PlatformLook::Terminal)) {
                        Badge(label: "OUTER", test_id: "badge-outer-explicit")
                    }
                }

                ThemeProvider(theme: move || Theme::DARK.with_platform_look(dyn_look.get())) {
                    Badge(label: "DYN", test_id: "badge-dynamic")
                }
            }
        }
    });

    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).expect("frame 1");

    let badge_border_and_py = |store: &nativeview_store::NodeStore, tid: &str| {
        let id = store.find_by_test_id(tid).unwrap_or_else(|| panic!("missing {tid}"));
        let vis = store.row::<Visual>(id);
        let lay = store.row::<Layout>(id);
        (vis.border_width(), lay.padding_top().value())
    };

    // Default Theme::DARK untouched.
    assert_eq!(badge_border_and_py(surface.store(), "badge-default"), (1.0, 4.0));
    // Terminal ThemeProvider auto-installs terminal recipes.
    assert_eq!(badge_border_and_py(surface.store(), "badge-terminal"), (0.0, 0.0));
    // Explicit inner RecipeThemeProvider overrides ThemeProvider(Terminal).
    assert_eq!(badge_border_and_py(surface.store(), "badge-inner-explicit"), (4.0, 4.0));
    // Nested non-terminal ThemeProvider restores default recipes.
    assert_eq!(badge_border_and_py(surface.store(), "badge-nested-non-terminal"), (1.0, 4.0));
    // Explicit outer RecipeThemeProvider is not clobbered by inner ThemeProvider(Terminal).
    assert_eq!(badge_border_and_py(surface.store(), "badge-outer-explicit"), (4.0, 4.0));
    // Dynamic ThemeProvider starts Auto -> default recipes.
    assert_eq!(badge_border_and_py(surface.store(), "badge-dynamic"), (1.0, 4.0));

    // Switch dynamic ThemeProvider to Terminal -> updates reactively.
    let dyn_look = look_sig_slot.get().expect("dyn_look");
    surface.run_in_runtime(|| dyn_look.set(PlatformLook::Terminal));
    surface.commit_to(FrameId(2), &mut headless).expect("frame 2");
    assert_eq!(badge_border_and_py(surface.store(), "badge-dynamic"), (0.0, 0.0));

    // Switch back to Auto -> restores default recipes.
    surface.run_in_runtime(|| dyn_look.set(PlatformLook::Auto));
    surface.commit_to(FrameId(3), &mut headless).expect("frame 3");
    assert_eq!(badge_border_and_py(surface.store(), "badge-dynamic"), (1.0, 4.0));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn recipe_theme_lazy_constructors_allocate_nothing() {
    use std::hint::black_box;
    use nativeview_test_support::count_allocs;

    let (probe_box, probe_allocs) = count_allocs(|| black_box(Box::new(1u8)));
    drop(probe_box);
    assert!(probe_allocs >= 1, "CountingAlloc positive control must observe >= 1 alloc");

    let (themes, allocs) = count_allocs(|| {
        let a = RecipeTheme::default();
        let b = RecipeTheme::new();
        let c = RecipeTheme::for_platform_look(PlatformLook::Terminal);
        let d = RecipeTheme::for_platform_look(PlatformLook::Auto);
        let e = RecipeTheme::for_skin(Skin::Soft);
        let f = RecipeTheme::for_skin(Skin::Shadcn);
        let g = RecipeTheme::for_skin(Skin::Editorial);
        let h = RecipeTheme::for_skin(Skin::Precision);
        black_box((
            a.clone(),
            b.clone(),
            c.clone(),
            d.clone(),
            e.clone(),
            f.clone(),
            g.clone(),
            h.clone(),
        ))
    });
    drop(themes);
    assert_eq!(
        allocs, 0,
        "default/look/preset RecipeTheme construction and cloning must perform 0 heap allocations"
    );
}

#[test]
fn style_preset_recipe_themes_match_expected_slots() {
    let tv = Theme::DARK.to_theme_values();
    let default_rt = RecipeTheme::default();

    {
        let rt = RecipeTheme::for_skin(Skin::Precision);
        assert_eq!(
            resolve(&rt.resolve_button(&ButtonRecipeProps::default()).root, &tv).style().border_radius,
            resolve(&default_rt.resolve_button(&ButtonRecipeProps::default()).root, &tv).style().border_radius,
        );
        assert_eq!(
            resolve(&rt.resolve_card(&CardRecipeProps::default()).root, &tv).style().border_radius,
            resolve(&default_rt.resolve_card(&CardRecipeProps::default()).root, &tv).style().border_radius,
        );
    }

    let shadcn = RecipeTheme::for_skin(Skin::Shadcn);
    assert_eq!(
        resolve(&shadcn.resolve_card(&CardRecipeProps::default()).root, &tv).style().border_radius,
        resolve(&tw!("rounded-lg"), &tv).style().border_radius,
        "Shadcn card rounded-lg"
    );
    assert_eq!(
        resolve(&shadcn.resolve_button(&ButtonRecipeProps::default()).root, &tv)
            .style()
            .border_radius,
        resolve(&tw!("rounded-md"), &tv).style().border_radius,
        "Shadcn button rounded-md"
    );

    let editorial = RecipeTheme::for_skin(Skin::Editorial);
    assert_eq!(
        resolve(&editorial.resolve_card(&CardRecipeProps::default()).root, &tv)
            .style()
            .border_radius,
        resolve(&tw!("rounded-sm"), &tv).style().border_radius,
        "Editorial card rounded-sm"
    );
    assert_eq!(
        resolve(&editorial.resolve_badge(&BadgeRecipeProps::default()).root, &tv)
            .style()
            .border_radius,
        resolve(&tw!("rounded-xs"), &tv).style().border_radius,
        "Editorial badge rounded-xs"
    );
    let ed_btn = editorial.resolve_button(&ButtonRecipeProps::default());
    assert_eq!(
        resolve(&ed_btn.root, &tv).style().border_radius,
        resolve(&tw!("rounded-xs"), &tv).style().border_radius,
        "Editorial button rounded-xs"
    );
    assert!(
        resolve(&ed_btn.label, &tv)
            .letter_spacing
            .is_some_and(|ls| ls > 0.0),
        "Editorial button tracking-wide"
    );

    let soft = RecipeTheme::for_skin(Skin::Soft);
    let soft_card = resolve(&soft.resolve_card(&CardRecipeProps::default()).root, &tv);
    assert_eq!(
        soft_card.style().border_radius,
        resolve(&tw!("rounded-2xl"), &tv).style().border_radius,
        "Soft card rounded-2xl"
    );
    assert_eq!(
        soft_card.layout().padding.top,
        resolve(&tw!("p-5"), &tv).layout().padding.top,
        "Soft card p-5"
    );
    assert_eq!(
        resolve(&soft.resolve_input(&InputRecipeProps::default()).field, &tv)
            .style()
            .border_radius,
        resolve(&tw!("rounded-xl"), &tv).style().border_radius,
        "Soft input rounded-xl"
    );
    assert_eq!(
        resolve(&soft.resolve_button(&ButtonRecipeProps::default()).root, &tv)
            .style()
            .border_radius,
        resolve(&tw!("rounded-full"), &tv).style().border_radius,
        "Soft button rounded-full"
    );

    #[cfg(feature = "overlays")]
    {
        let xl_radius = resolve(&tw!("rounded-xl"), &tv).style().border_radius;
        let soft_sel = soft.resolve_select(&SelectRecipeProps::default());
        assert_eq!(resolve(&soft_sel.trigger, &tv).style().border_radius, xl_radius);
        assert_eq!(resolve(&soft_sel.popover, &tv).style().border_radius, xl_radius);
        let soft_pop = soft.resolve_popover(&PopoverRecipeProps::default());
        assert_eq!(resolve(&soft_pop.content, &tv).style().border_radius, xl_radius);
    }
}

#[test]
fn chained_extend_layers_on_top_of_base_look_and_preset() {
    let tv = Theme::DARK.to_theme_values();

    let term_ext = RecipeTheme::for_platform_look(PlatformLook::Terminal)
        .extend_badge(|_, slots| {
            slots.root = core::mem::take(&mut slots.root).merge(tw!("px-3"));
        })
        .extend_badge(|_, slots| {
            slots.root = core::mem::take(&mut slots.root).merge(tw!("pt-1"));
        });
    let badge_root = resolve(&term_ext.resolve_badge(&BadgeRecipeProps::default()).root, &tv);
    assert_eq!(badge_root.style().border_width, 0.0, "preserves terminal border-0");
    assert_eq!(badge_root.style().border_radius, 0.0, "preserves terminal rounded-none");
    assert_eq!(badge_root.layout().padding.left, 12.0, "applies first extend px-3");
    assert_eq!(badge_root.layout().padding.top, 4.0, "applies second extend pt-1");
    assert_eq!(badge_root.layout().padding.bottom, 0.0, "preserves terminal py-0 bottom");

    // Replacing badge recipe with a custom `for BadgeRecipe` override discards terminal badge
    // tweaks without affecting terminal input.
    nativeview_style::recipe! {
        struct BorderedBadgeOverride for BadgeRecipe {
            base: {
                root: "border rounded-md px-2 py-1",
                label: "text-xs font-semibold",
            },
        }
    }
    let term_replaced = RecipeTheme::for_platform_look(PlatformLook::Terminal)
        .with_badge_recipe(BorderedBadgeOverride);
    let replaced_badge = resolve(
        &term_replaced.resolve_badge(&BadgeRecipeProps::default()).root,
        &tv,
    );
    assert_eq!(
        replaced_badge.style().border_width,
        1.0,
        "replaced badge uses custom BorderedBadgeOverride"
    );
    let term_input = resolve(
        &term_replaced.resolve_input(&InputRecipeProps::default()).field,
        &tv,
    );
    assert_eq!(term_input.style().border_radius, 0.0, "unmodified input stays terminal-tuned");

    // Extending on top of Skin::Soft layers over Soft's rounded-full button.
    let soft_ext = RecipeTheme::for_skin(Skin::Soft).extend_button(|_, slots| {
        slots.root = core::mem::take(&mut slots.root).merge(tw!("px-8"));
    });
    let btn_root = resolve(&soft_ext.resolve_button(&ButtonRecipeProps::default()).root, &tv);
    assert!(btn_root.style().border_radius >= 999.0, "preserves Soft rounded-full");
    assert_eq!(btn_root.layout().padding.left, 32.0, "applies extend px-8");

    // Copy-on-write isolation when cloning a theme with overrides.
    let shared = RecipeTheme::default().extend_badge(|_, slots| {
        slots.root = core::mem::take(&mut slots.root).merge(tw!("px-5"));
    });
    let forked = shared.clone().extend_card(|_, slots| {
        slots.root = core::mem::take(&mut slots.root).merge(tw!("p-8"));
    });
    assert_ne!(
        resolve(&shared.resolve_card(&CardRecipeProps::default()).root, &tv).layout().padding.top,
        32.0,
        "cloning and extending card must not mutate the original RecipeTheme"
    );
    assert_eq!(
        resolve(&forked.resolve_card(&CardRecipeProps::default()).root, &tv).layout().padding.top,
        32.0
    );
    assert_eq!(
        resolve(&forked.resolve_badge(&BadgeRecipeProps::default()).root, &tv).layout().padding.left,
        20.0
    );
}

#[test]
fn recipe_theme_partial_eq_across_looks_presets_and_overrides() {
    assert_eq!(RecipeTheme::default(), RecipeTheme::new());
    assert_eq!(
        RecipeTheme::for_platform_look(PlatformLook::Terminal),
        RecipeTheme::for_platform_look(PlatformLook::Terminal),
    );
    assert_ne!(
        RecipeTheme::for_platform_look(PlatformLook::Terminal),
        RecipeTheme::for_platform_look(PlatformLook::Auto),
    );
    assert_eq!(
        RecipeTheme::for_platform_look(PlatformLook::Auto),
        RecipeTheme::default(),
    );
    assert_ne!(
        RecipeTheme::for_skin(Skin::Soft),
        RecipeTheme::for_skin(Skin::Precision),
    );
    assert_ne!(
        RecipeTheme::for_skin(Skin::Shadcn),
        RecipeTheme::for_skin(Skin::Editorial),
    );
    assert_eq!(
        RecipeTheme::for_skin(Skin::Precision),
        RecipeTheme::default(),
    );

    let ext_a = RecipeTheme::default().extend_badge(|_, _| {});
    let ext_b = RecipeTheme::default().extend_badge(|_, _| {});
    assert_eq!(ext_a, ext_a.clone());
    assert_ne!(ext_a, RecipeTheme::default());
    assert_ne!(ext_a, ext_b);

    let with_a = RecipeTheme::default().with_badge_recipe(BadgeRecipe);
    let with_b = RecipeTheme::default().with_badge_recipe(BadgeRecipe);
    assert_eq!(with_a, with_a.clone());
    assert_ne!(with_a, RecipeTheme::default());
    assert_ne!(with_a, with_b);

    let term_ext = RecipeTheme::for_platform_look(PlatformLook::Terminal).extend_badge(|_, _| {});
    assert_ne!(term_ext, RecipeTheme::for_platform_look(PlatformLook::Terminal));
    assert_ne!(term_ext, ext_a);
}
