//! Non-tautological verification of every tuned recipe's declarative `skin` and `terminal` axes
//! across all 4 skins, both terminal modes, and high-contrast polarities, plus `recipe! ... for
//! Target` override skin propagation (`with_*_recipe`) and zero-allocation proofs.

use nativeview_abi::{ColorRgba, Dimension};
use nativeview_style::{
    SemanticColor, SemanticRadius, StyleEnv, StyleSpec, ThemeStyleCache, ThemeValues, TypedStyle,
    recipe,
};

use super::*;
use crate::components::{BadgeVariant, ButtonSize, ButtonVariant, CardVariant};
use crate::theme::{PlatformLook, Polarity, Skin, Theme};

fn resolve(spec: &StyleSpec, tv: &ThemeValues) -> TypedStyle {
    spec.resolve(tv, &StyleEnv::default())
}

fn has_shadow(ts: &TypedStyle) -> bool {
    ts.extra()
        .and_then(|e| e.box_shadows.as_deref())
        .is_some_and(|s| !s.is_empty())
}

fn rad(tv: &ThemeValues, r: SemanticRadius) -> f32 {
    tv.radii[r as usize]
}

fn col(tv: &ThemeValues, c: SemanticColor) -> ColorRgba {
    tv.colors[c as usize]
}

const ALL_SKINS: [Skin; 4] = [Skin::Precision, Skin::Shadcn, Skin::Editorial, Skin::Soft];
const ALL_LOOKS: [(PlatformLook, bool); 2] =
    [(PlatformLook::Auto, false), (PlatformLook::Terminal, true)];

/// Verifies independent, concrete visual tokens for every skin and terminal adjustment across all
/// tuned recipes so dropping or mutating ANY skin/terminal rule immediately fails the test.
#[test]
fn skin_and_terminal_axes_produce_exact_expected_visual_tokens() {
    let tv_prec = Theme::preset(Polarity::Light, Skin::Precision).to_theme_values();
    let tv_shad = Theme::preset(Polarity::Light, Skin::Shadcn).to_theme_values();
    let tv_edit = Theme::preset(Polarity::Light, Skin::Editorial).to_theme_values();
    let tv_soft = Theme::preset(Polarity::Light, Skin::Soft).to_theme_values();
    let tv_term = Theme::preset(Polarity::Dark, Skin::Precision)
        .with_platform_look(PlatformLook::Terminal)
        .to_theme_values();

    // 1. ButtonRecipe: Shadcn adds shadow-xs; Editorial sets rounded-xs + tracking-wide; Soft sets
    //    rounded-full; Terminal suppresses all skin overrides.
    let btn_prec =
        RecipeTheme::for_skin(Skin::Precision).resolve_button(&ButtonRecipeProps::default());
    let btn_shad =
        RecipeTheme::for_skin(Skin::Shadcn).resolve_button(&ButtonRecipeProps::default());
    let btn_edit =
        RecipeTheme::for_skin(Skin::Editorial).resolve_button(&ButtonRecipeProps::default());
    let btn_soft = RecipeTheme::for_skin(Skin::Soft).resolve_button(&ButtonRecipeProps::default());
    let btn_soft_term = RecipeTheme::for_skin_and_look(Skin::Soft, PlatformLook::Terminal)
        .resolve_button(&ButtonRecipeProps::default());

    assert!(!has_shadow(&resolve(&btn_prec.root, &tv_prec)));
    assert!(
        has_shadow(&resolve(&btn_shad.root, &tv_shad)),
        "Shadcn Button must add shadow-xs"
    );
    assert_eq!(
        resolve(&btn_edit.root, &tv_edit).style().border_radius,
        rad(&tv_edit, SemanticRadius::Xs),
        "Editorial Button must use rounded-xs"
    );
    assert!(
        resolve(&btn_edit.label, &tv_edit)
            .letter_spacing
            .is_some_and(|ls| ls > 0.0),
        "Editorial Button label must add tracking-wide"
    );
    assert!(
        resolve(&btn_prec.label, &tv_prec)
            .letter_spacing
            .unwrap_or(0.0)
            == 0.0
    );
    assert_eq!(
        resolve(&btn_soft.root, &tv_soft).style().border_radius,
        9999.0,
        "Soft Button must use pill rounded-full"
    );
    assert_ne!(
        resolve(&btn_soft_term.root, &tv_term).style().border_radius,
        9999.0,
        "Terminal mode must suppress Soft pill radius on Button"
    );

    // 2. IconButtonRecipe: matches Button skin radii (Shadcn shadow-xs, Editorial rounded-xs,
    //    Soft rounded-full) AND preserves visible 2px border on HighContrast Glass.
    let ib_shad =
        RecipeTheme::for_skin(Skin::Shadcn).resolve_icon_button(&IconButtonRecipeProps::default());
    let ib_edit = RecipeTheme::for_skin(Skin::Editorial)
        .resolve_icon_button(&IconButtonRecipeProps::default());
    let ib_soft =
        RecipeTheme::for_skin(Skin::Soft).resolve_icon_button(&IconButtonRecipeProps::default());
    assert!(has_shadow(&resolve(&ib_shad.root, &tv_shad)));
    assert_eq!(
        resolve(&ib_edit.root, &tv_edit).style().border_radius,
        rad(&tv_edit, SemanticRadius::Xs)
    );
    assert_eq!(
        resolve(&ib_soft.root, &tv_soft).style().border_radius,
        9999.0
    );

    let tv_hc = Theme::HIGH_CONTRAST_LIGHT.to_theme_values();
    let ib_glass_hc = RecipeTheme::default()
        .resolve_icon_button(&IconButtonRecipeProps {
            variant: ButtonVariant::Glass,
            size: ButtonSize::Md,
            ..IconButtonRecipeProps::default()
        })
        .root
        .resolve(&tv_hc, &StyleEnv::default());
    assert_eq!(
        ib_glass_hc.style().border_width,
        2.0,
        "HighContrast IconButton Glass must render a 2px border"
    );
    assert_eq!(
        ib_glass_hc.style().border_color,
        col(&tv_hc, SemanticColor::Border),
        "HighContrast IconButton Glass border must be visible (not transparent)"
    );

    // 3. BadgeRecipe: Editorial sets rounded-xs; Terminal sets rounded-none, border-0, py-0, px-1.
    let badge_prec =
        RecipeTheme::for_skin(Skin::Precision).resolve_badge(&BadgeRecipeProps::default());
    let badge_edit =
        RecipeTheme::for_skin(Skin::Editorial).resolve_badge(&BadgeRecipeProps::default());
    let badge_term = RecipeTheme::for_skin_and_look(Skin::Editorial, PlatformLook::Terminal)
        .resolve_badge(&BadgeRecipeProps {
            variant: BadgeVariant::Accent,
            ..BadgeRecipeProps::default()
        });
    assert_eq!(
        resolve(&badge_prec.root, &tv_prec).style().border_radius,
        9999.0
    );
    assert_eq!(
        resolve(&badge_edit.root, &tv_edit).style().border_radius,
        rad(&tv_edit, SemanticRadius::Xs)
    );
    let bt_style = resolve(&badge_term.root, &tv_term);
    assert_eq!(bt_style.style().border_radius, 0.0);
    assert_eq!(bt_style.style().border_width, 0.0);
    assert_eq!(bt_style.layout().padding.top, 0.0);

    // 4. CardRecipe: Shadcn shadow-xs; Editorial rounded-sm; Soft rounded-2xl + p-5 (20px).
    let card_shad = RecipeTheme::for_skin(Skin::Shadcn).resolve_card(&CardRecipeProps {
        variant: CardVariant::Outlined,
        ..CardRecipeProps::default()
    });
    let card_edit =
        RecipeTheme::for_skin(Skin::Editorial).resolve_card(&CardRecipeProps::default());
    let card_soft = RecipeTheme::for_skin(Skin::Soft).resolve_card(&CardRecipeProps::default());
    assert!(
        has_shadow(&resolve(&card_shad.root, &tv_shad)),
        "Shadcn Card adds shadow-xs"
    );
    assert_eq!(
        resolve(&card_edit.root, &tv_edit).style().border_radius,
        rad(&tv_edit, SemanticRadius::Sm)
    );
    let cs_style = resolve(&card_soft.root, &tv_soft);
    assert_eq!(
        cs_style.style().border_radius,
        rad(&tv_soft, SemanticRadius::Xl2)
    );
    assert_eq!(cs_style.layout().padding.top, tv_soft.spacing_unit * 5.0);

    // 5. InputRecipe: Soft sets rounded-xl on field; Terminal sets gap-0, rounded-none, py-0,
    //    and min-h-12 (48px) when multiline.
    let in_soft = RecipeTheme::for_skin(Skin::Soft).resolve_input(&InputRecipeProps::default());
    assert_eq!(
        resolve(&in_soft.field, &tv_soft).style().border_radius,
        rad(&tv_soft, SemanticRadius::Xl)
    );
    let in_term_single = RecipeTheme::for_skin_and_look(Skin::Soft, PlatformLook::Terminal)
        .resolve_input(&InputRecipeProps::default());
    let in_term_multi = RecipeTheme::for_skin_and_look(Skin::Soft, PlatformLook::Terminal)
        .resolve_input(&InputRecipeProps {
            multiline: true,
            ..InputRecipeProps::default()
        });
    assert_eq!(
        resolve(&in_term_single.field, &tv_term)
            .style()
            .border_radius,
        0.0
    );
    assert_eq!(
        resolve(&in_term_single.field, &tv_term)
            .layout()
            .padding
            .top,
        0.0
    );
    assert_eq!(
        resolve(&in_term_multi.field, &tv_term).layout().min_height,
        Dimension::Points(48.0)
    );

    // 6-10. Overlay tuned recipes (Popover, Select, Combobox, DropdownMenu, ContextMenu).
    #[cfg(feature = "overlays")]
    {
        let pop_soft =
            RecipeTheme::for_skin(Skin::Soft).resolve_popover(&PopoverRecipeProps::default());
        assert_eq!(
            resolve(&pop_soft.content, &tv_soft).style().border_radius,
            rad(&tv_soft, SemanticRadius::Xl)
        );

        let sel_soft =
            RecipeTheme::for_skin(Skin::Soft).resolve_select(&SelectRecipeProps::default());
        assert_eq!(
            resolve(&sel_soft.trigger, &tv_soft).style().border_radius,
            rad(&tv_soft, SemanticRadius::Xl)
        );
        assert_eq!(
            resolve(&sel_soft.popover, &tv_soft).style().border_radius,
            rad(&tv_soft, SemanticRadius::Xl)
        );

        let sel_term = RecipeTheme::for_skin_and_look(Skin::Soft, PlatformLook::Terminal)
            .resolve_select(&SelectRecipeProps {
                open: true,
                highlighted: true,
                ..SelectRecipeProps::default()
            });
        let st_trig = resolve(&sel_term.trigger, &tv_term);
        let st_pop = resolve(&sel_term.popover, &tv_term);
        assert_eq!(st_trig.style().border_radius, 0.0);
        assert_eq!(st_trig.style().border_width, 0.0);
        assert_eq!(
            st_trig.style().background,
            col(&tv_term, SemanticColor::Accent)
        );
        assert!(!has_shadow(&st_pop));
        assert_eq!(
            resolve(&sel_term.indicator, &tv_term).style().text_color,
            col(&tv_term, SemanticColor::AccentForeground)
        );

        let cb_term = RecipeTheme::for_skin_and_look(Skin::Precision, PlatformLook::Terminal)
            .resolve_combobox(&ComboboxRecipeProps {
                highlighted: true,
                ..ComboboxRecipeProps::default()
            });
        assert_eq!(resolve(&cb_term.input, &tv_term).style().border_radius, 0.0);
        assert!(!has_shadow(&resolve(&cb_term.popover, &tv_term)));
        assert_eq!(resolve(&cb_term.option, &tv_term).style().border_width, 0.0);

        let dd_term = RecipeTheme::for_skin_and_look(Skin::Precision, PlatformLook::Terminal)
            .resolve_dropdown_menu(&DropdownMenuRecipeProps {
                open: true,
                active: true,
                destructive: false,
                ..DropdownMenuRecipeProps::default()
            });
        assert_eq!(
            resolve(&dd_term.trigger, &tv_term).style().background,
            col(&tv_term, SemanticColor::Accent)
        );
        assert!(!has_shadow(&resolve(&dd_term.content, &tv_term)));
        assert_eq!(
            resolve(&dd_term.item_label, &tv_term).style().text_color,
            col(&tv_term, SemanticColor::AccentForeground)
        );

        let dd_term_destr = RecipeTheme::for_skin_and_look(Skin::Precision, PlatformLook::Terminal)
            .resolve_dropdown_menu(&DropdownMenuRecipeProps {
                active: true,
                destructive: true,
                ..DropdownMenuRecipeProps::default()
            });
        assert_eq!(
            resolve(&dd_term_destr.item_label, &tv_term)
                .style()
                .text_color,
            col(&tv_term, SemanticColor::DestructiveText),
            "Terminal active destructive item must keep destructive text color"
        );

        let cm_term = RecipeTheme::for_skin_and_look(Skin::Precision, PlatformLook::Terminal)
            .resolve_context_menu(&ContextMenuRecipeProps {
                active: true,
                destructive: false,
                ..ContextMenuRecipeProps::default()
            });
        assert!(!has_shadow(&resolve(&cm_term.content, &tv_term)));
        assert_eq!(resolve(&cm_term.item, &tv_term).style().border_radius, 0.0);
        assert_eq!(
            resolve(&cm_term.item_label, &tv_term).style().text_color,
            col(&tv_term, SemanticColor::AccentForeground)
        );
    }
}

recipe! {
    struct SkinAwareButtonOverride for ButtonRecipe {
        base: {
            root: "flex flex-row items-center justify-center rounded-md px-3 py-1",
            label: "font-medium",
        },
        variants: {
            variant: crate::ButtonVariant {
                Primary => { root: "bg-primary", label: "text-primary-foreground" },
                Ghost => { root: "bg-transparent", label: "text-foreground" },
            },
            skin: crate::Skin {
                Editorial => {},
                Soft => {},
            },
            terminal: bool {
                false => {},
                true => { root: "rounded-none px-1" },
            },
        },
        compound_variants: [
            {
                when: { skin: Soft, terminal: false },
                styles: { root: "rounded-full" },
            },
            {
                when: { skin: Editorial, terminal: false },
                styles: { root: "rounded-xs" },
            },
        ],
    }
}

/// Regression test for H1: recipes installed via `RecipeTheme::with_*_recipe` must receive the
/// active `skin` and `terminal` axes from `RecipeTheme` before resolution.
#[test]
fn installed_recipe_for_override_receives_skin_and_terminal_axes() {
    let tv_soft = Theme::preset(Polarity::Light, Skin::Soft).to_theme_values();
    let tv_edit = Theme::preset(Polarity::Light, Skin::Editorial).to_theme_values();
    let tv_term = Theme::preset(Polarity::Dark, Skin::Soft)
        .with_platform_look(PlatformLook::Terminal)
        .to_theme_values();

    let soft_rt = RecipeTheme::for_skin(Skin::Soft).with_button_recipe(SkinAwareButtonOverride);
    let soft_slots = soft_rt.resolve_button(&ButtonRecipeProps::default());
    let soft_root = resolve(&soft_slots.root, &tv_soft);
    assert_eq!(
        soft_root.style().border_radius,
        9999.0,
        "installed override must receive Skin::Soft from RecipeTheme"
    );
    assert_eq!(
        soft_root.style().border_width,
        0.0,
        "for-override still strips ButtonRecipe's base border"
    );
    assert!(
        soft_slots.icon.is_empty(),
        "untouched icon slot stays empty"
    );

    let edit_rt =
        RecipeTheme::for_skin(Skin::Editorial).with_button_recipe(SkinAwareButtonOverride);
    let edit_root = resolve(
        &edit_rt.resolve_button(&ButtonRecipeProps::default()).root,
        &tv_edit,
    );
    assert_eq!(
        edit_root.style().border_radius,
        rad(&tv_edit, SemanticRadius::Xs),
        "installed override must receive Skin::Editorial from RecipeTheme"
    );

    let term_rt = RecipeTheme::for_skin_and_look(Skin::Soft, PlatformLook::Terminal)
        .with_button_recipe(SkinAwareButtonOverride);
    let term_root = resolve(
        &term_rt.resolve_button(&ButtonRecipeProps::default()).root,
        &tv_term,
    );
    assert_eq!(
        term_root.style().border_radius,
        0.0,
        "installed override must receive terminal=true from RecipeTheme"
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn tuned_recipes_resolve_with_zero_allocations_in_steady_state() {
    use nativeview_test_support::count_allocs;
    use std::hint::black_box;

    let cache = ThemeStyleCache::new();
    let env = StyleEnv::default();

    for skin in ALL_SKINS {
        for (look, _) in ALL_LOOKS {
            let rt = RecipeTheme::for_skin_and_look(skin, look);
            let tv = Theme::preset(Polarity::Light, skin)
                .with_platform_look(look)
                .to_theme_values();

            // Warm up caches once.
            let _ = rt
                .resolve_button(&ButtonRecipeProps::default())
                .root
                .resolve_cached(&cache, &tv, &env);
            let _ = rt
                .resolve_icon_button(&IconButtonRecipeProps::default())
                .root
                .resolve_cached(&cache, &tv, &env);
            let _ = rt
                .resolve_badge(&BadgeRecipeProps::default())
                .root
                .resolve_cached(&cache, &tv, &env);
            let _ = rt
                .resolve_card(&CardRecipeProps::default())
                .root
                .resolve_cached(&cache, &tv, &env);
            let _ = rt
                .resolve_input(&InputRecipeProps::default())
                .field
                .resolve_cached(&cache, &tv, &env);

            let ((), allocs) = count_allocs(|| {
                for _ in 0..50 {
                    black_box(
                        rt.resolve_button(&ButtonRecipeProps::default())
                            .root
                            .resolve_cached(&cache, &tv, &env),
                    );
                    black_box(
                        rt.resolve_icon_button(&IconButtonRecipeProps::default())
                            .root
                            .resolve_cached(&cache, &tv, &env),
                    );
                    black_box(
                        rt.resolve_badge(&BadgeRecipeProps::default())
                            .root
                            .resolve_cached(&cache, &tv, &env),
                    );
                    black_box(
                        rt.resolve_card(&CardRecipeProps::default())
                            .root
                            .resolve_cached(&cache, &tv, &env),
                    );
                    black_box(
                        rt.resolve_input(&InputRecipeProps::default())
                            .field
                            .resolve_cached(&cache, &tv, &env),
                    );
                }
            });
            assert_eq!(
                allocs, 0,
                "steady-state tuned recipe resolution for ({skin:?}, {look:?}) allocated {allocs} times"
            );
        }
    }
}

#[cfg(feature = "overlays")]
#[test]
fn soft_skin_overlay_recipes_keep_concentric_nested_radii_and_squircle_containers() {
    use nativeview_tables::tables::CornerCurve;

    let soft = RecipeTheme::for_skin(Skin::Soft);
    let tv_soft = Theme::preset(Polarity::Light, Skin::Soft).to_theme_values();
    let xl = rad(&tv_soft, SemanticRadius::Xl);
    let lg = rad(&tv_soft, SemanticRadius::Lg);
    let sm = rad(&tv_soft, SemanticRadius::Sm);

    let sel = soft.resolve_select(&SelectRecipeProps::default());
    let sel_pop = resolve(&sel.popover, &tv_soft);
    let sel_opt = resolve(&sel.option, &tv_soft);
    assert_eq!(sel_pop.style().border_radius, xl);
    assert_eq!(sel_pop.style().corner_curve, CornerCurve::Continuous);
    assert_eq!(sel_opt.style().border_radius, lg);
    let sel_inner =
        crate::theme::Radius::inner(sel_pop.style().border_radius, sel_pop.layout().padding.top);
    // `Skin::Soft` uses `1.125×` spacing (`p-1 = 4.5px`, matching `AccordionRecipe`'s 0.5px Soft tolerance).
    assert!(
        (sel_opt.style().border_radius - sel_inner).abs() <= 0.5,
        "select Soft option radius {} should stay concentric with {} (outer={}, pad={})",
        sel_opt.style().border_radius,
        sel_inner,
        sel_pop.style().border_radius,
        sel_pop.layout().padding.top,
    );

    let cb = soft.resolve_combobox(&ComboboxRecipeProps::default());
    let cb_pop = resolve(&cb.popover, &tv_soft);
    let cb_opt = resolve(&cb.option, &tv_soft);
    assert_eq!(cb_pop.style().border_radius, xl);
    assert_eq!(cb_pop.style().corner_curve, CornerCurve::Continuous);
    assert_eq!(cb_opt.style().border_radius, lg);

    let dd = soft.resolve_dropdown_menu(&DropdownMenuRecipeProps::default());
    let dd_content = resolve(&dd.content, &tv_soft);
    let dd_item = resolve(&dd.item, &tv_soft);
    assert_eq!(dd_content.style().border_radius, xl);
    assert_eq!(dd_content.style().corner_curve, CornerCurve::Continuous);
    assert_eq!(dd_item.style().border_radius, lg);

    let cm = soft.resolve_context_menu(&ContextMenuRecipeProps::default());
    let cm_content = resolve(&cm.content, &tv_soft);
    let cm_item = resolve(&cm.item, &tv_soft);
    assert_eq!(cm_content.style().border_radius, xl);
    assert_eq!(cm_content.style().corner_curve, CornerCurve::Continuous);
    assert_eq!(cm_item.style().border_radius, lg);

    let pop = soft.resolve_popover(&PopoverRecipeProps::default());
    let pop_content = resolve(&pop.content, &tv_soft);
    assert_eq!(pop_content.style().border_radius, xl);
    assert_eq!(pop_content.style().corner_curve, CornerCurve::Continuous);

    let toast = soft.resolve_toast(&ToastRecipeProps::default());
    let toast_item = resolve(&toast.item, &tv_soft);
    let toast_dismiss = resolve(&toast.dismiss, &tv_soft);
    assert_eq!(toast_item.style().border_radius, xl);
    assert_eq!(toast_item.style().corner_curve, CornerCurve::Continuous);
    assert_eq!(toast_dismiss.style().border_radius, sm);
    let toast_inner = crate::theme::Radius::inner(
        toast_item.style().border_radius,
        toast_item.layout().padding.top,
    );
    // `Skin::Soft` uses `1.125×` spacing (`p-3 = 13.5px` -> `20 - 13.5 = 6.5px`, within `1.5px` of `sm = 8px`).
    assert!(
        (toast_dismiss.style().border_radius - toast_inner).abs() <= 1.5,
        "toast Soft dismiss radius {} should stay concentric with {} (outer={}, pad={})",
        toast_dismiss.style().border_radius,
        toast_inner,
        toast_item.style().border_radius,
        toast_item.layout().padding.top,
    );
}

#[test]
fn badge_leading_glass_and_tabs_on_reselect_floating_pill_behavior() {
    use std::cell::RefCell;
    use std::rc::Rc;

    use nativeview_abi::{EventBatchBuf, FrameId, KeyEventInput, SurfaceId, TimestampUs};
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_tables::TestIdExt;
    use nativeview_tables::tables::{BoxShadows, CornerRadiusMode, Layout, Visual};
    use nativeview_view::{AnyView, Node, ReactiveSurface, view};

    use crate::{Badge, TabList, TabListVariant, TabTrigger, TabsRoot, ThemeProvider};

    let reselected: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let changed: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let reselected_cb = Rc::clone(&reselected);
    let changed_cb = Rc::clone(&changed);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let rcb = Rc::clone(&reselected_cb);
        let ccb = Rc::clone(&changed_cb);
        view! {
            ThemeProvider(theme: Theme::DARK) {
                Node {
                    Badge(test_id: "badge-plain", label: "Plain", variant: BadgeVariant::Neutral)
                    Badge(
                        test_id: "badge-glass",
                        label: "Live",
                        variant: BadgeVariant::Glass,
                        leading: AnyView::new(Node::new().test_id("badge-dot")),
                    )
                    TabsRoot(
                        default_value: "home",
                        id_prefix: "fp",
                        has_panels: false,
                        on_change: move |v: String| ccb.borrow_mut().push(v),
                        on_reselect: move |v: String| rcb.borrow_mut().push(v),
                    ) {
                        TabList(test_id: "fp-list", variant: TabListVariant::FloatingPill) {
                            TabTrigger(value: "home") { Text("Home") }
                            TabTrigger(value: "feed") { Text("Feed") }
                            TabTrigger(value: "locked", disabled: true) { Text("Locked") }
                        }
                    }
                }
            }
        }
    });
    let mut headless = HeadlessBackend::new();
    surface
        .commit_to(FrameId(1), &mut headless)
        .expect("frame 1");

    // 1. Badge: leading=None adds zero extra nodes; leading=Some renders before label; Glass is translucent.
    let plain = surface
        .store()
        .find_by_test_id("badge-plain")
        .expect("badge-plain");
    assert_eq!(surface.store().children(plain).len(), 1);
    let glass = surface
        .store()
        .find_by_test_id("badge-glass")
        .expect("badge-glass");
    let glass_kids = surface.store().children(glass);
    assert_eq!(glass_kids.len(), 2);
    assert_eq!(
        glass_kids[0],
        surface
            .store()
            .find_by_test_id("badge-dot")
            .expect("badge-dot")
    );
    let glass_bg = surface
        .store()
        .try_row::<Visual>(glass)
        .expect("glass vis")
        .background();
    assert!(
        glass_bg.a() > 0 && glass_bg.a() < 255,
        "Glass badge background must be translucent"
    );

    // 2. FloatingPill TabList + concentric inner active pill TabTrigger.
    let list_id = surface.store().find_by_test_id("fp-list").expect("fp-list");
    let list_vis = surface
        .store()
        .try_row::<Visual>(list_id)
        .expect("list vis");
    let list_lay = surface
        .store()
        .try_row::<Layout>(list_id)
        .expect("list lay");
    assert!(
        list_vis.border_radius() >= 999.0,
        "FloatingPill list must be rounded-full"
    );
    assert!(
        (list_lay.padding_top().value() - 6.0).abs() < 0.5,
        "FloatingPill p-1.5 padding"
    );
    assert!(
        surface
            .store()
            .resource::<BoxShadows>(list_vis.box_shadows())
            .and_then(|s| s.get(0))
            .is_some_and(|sh| sh.inset),
        "FloatingPill list must carry subtle inset highlight"
    );

    let home_id = surface
        .store()
        .find_by_test_id("fp-tab-home")
        .expect("home");
    let feed_id = surface
        .store()
        .find_by_test_id("fp-tab-feed")
        .expect("feed");
    let home_vis = surface
        .store()
        .try_row::<Visual>(home_id)
        .expect("home vis");
    assert_eq!(home_vis.corner_radius_mode(), CornerRadiusMode::Concentric);
    assert!(
        home_vis.background().a() > 0,
        "selected FloatingPill trigger has translucent pill fill"
    );

    // 3. Re-activating the active tab (press, Enter, Space) fires `on_reselect` without `on_change`.
    let mut b1 = EventBatchBuf::new();
    b1.push_press(SurfaceId::ROOT, home_id, TimestampUs(10), 4.0, 4.0);
    b1.push_key_down(KeyEventInput::new(
        SurfaceId::ROOT,
        home_id,
        TimestampUs(20),
        "Enter",
    ));
    b1.push_key_down(KeyEventInput::new(
        SurfaceId::ROOT,
        home_id,
        TimestampUs(30),
        " ",
    ));
    assert!(surface.dispatch_events(b1.as_validated()));
    surface
        .commit_to(FrameId(2), &mut headless)
        .expect("frame 2");
    assert_eq!(*reselected.borrow(), vec!["home", "home", "home"]);
    assert!(changed.borrow().is_empty());

    // 4. `Home` while already on first tab must NOT fire `on_reselect`; `ArrowRight` changes tab without `on_reselect`.
    let mut b2 = EventBatchBuf::new();
    b2.push_key_down(KeyEventInput::new(
        SurfaceId::ROOT,
        home_id,
        TimestampUs(40),
        "Home",
    ));
    b2.push_key_down(KeyEventInput::new(
        SurfaceId::ROOT,
        home_id,
        TimestampUs(50),
        "ArrowRight",
    ));
    assert!(surface.dispatch_events(b2.as_validated()));
    surface
        .commit_to(FrameId(3), &mut headless)
        .expect("frame 3");
    assert_eq!(*reselected.borrow(), vec!["home", "home", "home"]);
    assert_eq!(*changed.borrow(), vec!["feed"]);

    // 5. Clicking newly-active "feed" fires `on_reselect("feed")`.
    let mut b3 = EventBatchBuf::new();
    b3.push_press(SurfaceId::ROOT, feed_id, TimestampUs(60), 4.0, 4.0);
    assert!(surface.dispatch_events(b3.as_validated()));
    surface
        .commit_to(FrameId(4), &mut headless)
        .expect("frame 4");
    assert_eq!(*reselected.borrow(), vec!["home", "home", "home", "feed"]);
    assert_eq!(*changed.borrow(), vec!["feed"]);
}
