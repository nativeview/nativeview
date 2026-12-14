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
use nativeview_tables::{TestIdExt, VisualSnapshot};
use nativeview_view::{view, ReactiveSurface};

use super::*;
use crate::components::BadgeVariant;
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
        let slots = (rt.badge)(&BadgeRecipeProps { variant, subtle });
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
    let input_single = (rt.input)(&InputRecipeProps::default());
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
        let mut vis: VisualSnapshot = *input_field.style();
        let mut saw_state = false;
        for rule in input_field.state_rules() {
            if rule.state == state {
                saw_state = true;
                nativeview_tables::apply_patch_to_visual(&rule.patch.patch, &mut vis);
            }
        }
        assert!(saw_state, "terminal input must retain {label} rules");
        assert_eq!(vis.outline_width, 1.0, "terminal input {label} inset 1px outline");
        assert_eq!(vis.outline_offset, -1.0, "terminal input {label} inset -1px offset");
    }

    let input_invalid = (rt.input)(&InputRecipeProps {
        invalid: true,
        ..InputRecipeProps::default()
    });
    let input_invalid_field = resolve(&input_invalid.field, &tv);
    assert_eq!(
        input_invalid_field.style().border_color,
        tv.color(SemanticColor::DestructiveText),
        "invalid terminal input must preserve destructive border color"
    );

    let input_multiline = (rt.input)(&InputRecipeProps {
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
        let sel_idle = (rt.select)(&SelectRecipeProps::default());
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
        let mut fv_vis: VisualSnapshot = *trigger.style();
        let mut saw_fv = false;
        for rule in trigger.state_rules() {
            if rule.state == InteractionState::FOCUS_VISIBLE {
                saw_fv = true;
                nativeview_tables::apply_patch_to_visual(&rule.patch.patch, &mut fv_vis);
            }
        }
        assert!(saw_fv, "terminal select trigger must retain focus-visible rules");
        assert_eq!(fv_vis.outline_width, 1.0, "inset 1px focus outline");
        assert_eq!(fv_vis.outline_offset, -1.0, "inset -1px focus offset");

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

        let sel_hl = (rt.select)(&SelectRecipeProps {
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
        let cb = (rt.combobox)(&ComboboxRecipeProps {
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

        let dd = (rt.dropdown_menu)(&DropdownMenuRecipeProps {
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

        let dd_dest = (rt.dropdown_menu)(&DropdownMenuRecipeProps {
            active: true,
            destructive: true,
            ..DropdownMenuRecipeProps::default()
        });
        assert_eq!(
            resolve(&dd_dest.item_label, &tv).style().text_color,
            tv.color(SemanticColor::DestructiveText),
            "destructive active menu item must keep destructive text color"
        );

        let cm = (rt.context_menu)(&ContextMenuRecipeProps {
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
        let d_badge = resolve(&(default_rt.badge)(&BadgeRecipeProps::default()).root, &tv);
        let l_badge = resolve(&(rt.badge)(&BadgeRecipeProps::default()).root, &tv);
        assert_eq!(l_badge.style().border_width, d_badge.style().border_width);
        assert_eq!(l_badge.layout().padding.top, d_badge.layout().padding.top);
        assert_eq!(l_badge.style().border_radius, d_badge.style().border_radius);
        assert_eq!(l_badge.style().border_width, 1.0, "{look:?} keeps default 1px badge border");

        #[cfg(feature = "overlays")]
        {
            let d_sel = (default_rt.select)(&SelectRecipeProps::default());
            let l_sel = (rt.select)(&SelectRecipeProps::default());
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
