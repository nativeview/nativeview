//! Recipes and theme helpers: chromatic muted text, corners that follow the ones around them, and
//! square corners in the terminal.

use nativeview_style::TypedStyle;
use nativeview_tables::tables::{BlendMode, CornerRadiusMode};
use nativeview_ui::prelude::*;
#[cfg(feature = "overlays")]
use nativeview_ui::recipes::{
    ComboboxRecipeProps, ContextMenuRecipeProps, DialogRecipeProps, DropdownMenuRecipeProps,
    SelectRecipeProps, SheetRecipeProps,
};
use nativeview_ui::recipes::{RecipeTheme, TabsRecipeProps};
use nativeview_ui::surface::SurfaceStyleExt;
#[cfg(feature = "overlays")]
use nativeview_ui::theme::{Polarity, Skin};

#[test]
fn plus_lighter_chromatic_muted_text_and_concentric_zero_shift_recipes() {
    // 1. Chromatic muted text helper: Dark emits BlendMode::PlusLighter, Light emits
    //    BlendMode::Multiply (avoiding white washout!), HC & forced_colors emit BlendMode::Normal.
    assert_eq!(
        Theme::DARK.chromatic_muted_text_blend(false),
        BlendMode::PlusLighter
    );
    assert_eq!(
        Theme::LIGHT.chromatic_muted_text_blend(false),
        BlendMode::Multiply
    );
    for theme in [&Theme::LIGHT, &Theme::DARK] {
        let expected = if theme.is_dark() {
            BlendMode::PlusLighter
        } else {
            BlendMode::Multiply
        };
        assert_eq!(theme.chromatic_muted_text_blend(true), BlendMode::Normal);
        assert_eq!(theme.chromatic_muted_text_color(true), theme.text.secondary);
        let st = TypedStyle::new().chromatic_muted_text(theme, false);
        assert_eq!(st.mix_blend_mode_value(), Some(expected));
        let st_fc = TypedStyle::new().chromatic_muted_text(theme, true);
        assert_eq!(st_fc.mix_blend_mode_value(), Some(BlendMode::Normal));
    }
    for hc in [&Theme::HIGH_CONTRAST_LIGHT, &Theme::HIGH_CONTRAST_DARK] {
        assert_eq!(hc.chromatic_muted_text_blend(false), BlendMode::Normal);
        assert_eq!(hc.chromatic_muted_text_color(false), hc.text.secondary);
    }

    // 2. Select, Combobox, ContextMenu, Dialog, Sheet, and default Tabs resolve
    //    CornerRadiusMode::Concentric while Terminal stays 0.0, and highlighted/selected variants
    //    never thicken border width (zero-shift hover/selection chrome).
    let rt = RecipeTheme::default();
    let tv = Theme::LIGHT.to_theme_values();
    let env = nativeview_style::StyleEnv::default();

    #[cfg(feature = "overlays")]
    {
        let sel_idle = rt.resolve_select(&SelectRecipeProps::default());
        let sel_hi = rt.resolve_select(&SelectRecipeProps {
            highlighted: true,
            ..SelectRecipeProps::default()
        });
        let s_idle = sel_idle.option.resolve(&tv, &env);
        let s_hi = sel_hi.option.resolve(&tv, &env);
        assert_eq!(
            s_idle.style().corner_radius_mode,
            CornerRadiusMode::Concentric
        );
        assert_eq!(s_idle.style().border_width, s_hi.style().border_width);

        let cb = rt.resolve_combobox(&ComboboxRecipeProps::default());
        assert_eq!(
            cb.option.resolve(&tv, &env).style().corner_radius_mode,
            CornerRadiusMode::Concentric
        );
        assert_eq!(
            cb.tag.resolve(&tv, &env).style().corner_radius_mode,
            CornerRadiusMode::Concentric
        );

        let cm = rt.resolve_context_menu(&ContextMenuRecipeProps::default());
        assert_eq!(
            cm.item.resolve(&tv, &env).style().corner_radius_mode,
            CornerRadiusMode::Concentric
        );

        let dlg = rt.resolve_dialog(&DialogRecipeProps::default());
        assert_eq!(
            dlg.close.resolve(&tv, &env).style().corner_radius_mode,
            CornerRadiusMode::Concentric
        );

        let sh = rt.resolve_sheet(&SheetRecipeProps::default());
        assert_eq!(
            sh.handle.resolve(&tv, &env).style().corner_radius_mode,
            CornerRadiusMode::Concentric
        );
        assert_eq!(
            sh.close.resolve(&tv, &env).style().corner_radius_mode,
            CornerRadiusMode::Concentric
        );
    }

    let tabs = rt.resolve_tabs(&TabsRecipeProps::default());
    assert_eq!(
        tabs.trigger.resolve(&tv, &env).style().corner_radius_mode,
        CornerRadiusMode::Concentric
    );
}

#[cfg(feature = "overlays")]
#[test]
fn skin_terminal_zero_radius_concentric_recipes_and_dropdown_alignment() {
    let term = RecipeTheme::for_skin_and_look(Skin::Soft, PlatformLook::Terminal);
    let tv_term = Theme::preset(Polarity::Light, Skin::Soft)
        .with_platform_look(PlatformLook::Terminal)
        .to_theme_values();
    let env = nativeview_style::StyleEnv::default();

    let sel = term.resolve_select(&SelectRecipeProps::default());
    assert_eq!(
        sel.trigger.resolve(&tv_term, &env).style().border_radius,
        0.0
    );
    assert_eq!(
        sel.popover.resolve(&tv_term, &env).style().border_radius,
        0.0
    );
    assert_eq!(
        sel.option.resolve(&tv_term, &env).style().border_radius,
        0.0
    );

    let cb = term.resolve_combobox(&ComboboxRecipeProps::default());
    assert_eq!(cb.input.resolve(&tv_term, &env).style().border_radius, 0.0);
    assert_eq!(cb.tag.resolve(&tv_term, &env).style().border_radius, 0.0);
    assert_eq!(
        cb.popover.resolve(&tv_term, &env).style().border_radius,
        0.0
    );
    assert_eq!(cb.option.resolve(&tv_term, &env).style().border_radius, 0.0);

    let dd = term.resolve_dropdown_menu(&DropdownMenuRecipeProps::default());
    assert_eq!(
        dd.trigger.resolve(&tv_term, &env).style().border_radius,
        0.0
    );
    assert_eq!(
        dd.content.resolve(&tv_term, &env).style().border_radius,
        0.0
    );
    assert_eq!(dd.item.resolve(&tv_term, &env).style().border_radius, 0.0);

    let cm = term.resolve_context_menu(&ContextMenuRecipeProps::default());
    assert_eq!(
        cm.content.resolve(&tv_term, &env).style().border_radius,
        0.0
    );
    assert_eq!(cm.item.resolve(&tv_term, &env).style().border_radius, 0.0);

    let dlg = term.resolve_dialog(&DialogRecipeProps::default());
    assert_eq!(
        dlg.content.resolve(&tv_term, &env).style().border_radius,
        0.0
    );
    assert_eq!(dlg.close.resolve(&tv_term, &env).style().border_radius, 0.0);

    let sh = term.resolve_sheet(&SheetRecipeProps::default());
    assert_eq!(sh.root.resolve(&tv_term, &env).style().border_radius, 0.0);
    assert_eq!(sh.handle.resolve(&tv_term, &env).style().border_radius, 0.0);
    assert_eq!(sh.close.resolve(&tv_term, &env).style().border_radius, 0.0);
}
