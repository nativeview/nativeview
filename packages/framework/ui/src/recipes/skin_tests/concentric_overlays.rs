//! Items in overlays of `Skin::Soft` follow the corners of the panel around them.

use nativeview_style::SemanticRadius;

use super::super::*;
use super::{rad, resolve};
use crate::theme::{Polarity, Skin, Theme};

#[test]
fn soft_skin_overlay_recipes_keep_concentric_nested_radii_and_squircle_containers() {
    use nativeview_tables::tables::{CornerCurve, CornerRadiusMode};

    let soft = RecipeTheme::for_skin(Skin::Soft);
    let tv_soft = Theme::preset(Polarity::Light, Skin::Soft).to_theme_values();
    let xl = rad(&tv_soft, SemanticRadius::Xl);
    let sm = rad(&tv_soft, SemanticRadius::Sm);

    let sel = soft.resolve_select(&SelectRecipeProps::default());
    let sel_pop = resolve(&sel.popover, &tv_soft);
    let sel_opt = resolve(&sel.option, &tv_soft);
    assert_eq!(sel_pop.style().border_radius, xl);
    assert_eq!(sel_pop.style().corner_curve, CornerCurve::Continuous);
    assert_eq!(
        sel_opt.style().corner_radius_mode,
        CornerRadiusMode::Concentric
    );
    assert_eq!(sel_opt.style().border_radius, 0.0);
    let sel_inner =
        crate::theme::Radius::inner(sel_pop.style().border_radius, sel_pop.layout().padding.top);
    assert!(
        sel_inner > 0.0 && sel_inner < sel_pop.style().border_radius,
        "select Soft concentric inner radius {sel_inner} should be strictly inside outer {}",
        sel_pop.style().border_radius,
    );

    let cb = soft.resolve_combobox(&ComboboxRecipeProps::default());
    let cb_pop = resolve(&cb.popover, &tv_soft);
    let cb_opt = resolve(&cb.option, &tv_soft);
    assert_eq!(cb_pop.style().border_radius, xl);
    assert_eq!(cb_pop.style().corner_curve, CornerCurve::Continuous);
    assert_eq!(
        cb_opt.style().corner_radius_mode,
        CornerRadiusMode::Concentric
    );

    let dd = soft.resolve_dropdown_menu(&DropdownMenuRecipeProps::default());
    let dd_content = resolve(&dd.content, &tv_soft);
    let dd_item = resolve(&dd.item, &tv_soft);
    assert_eq!(dd_content.style().border_radius, xl);
    assert_eq!(dd_content.style().corner_curve, CornerCurve::Continuous);
    assert_eq!(
        dd_item.style().corner_radius_mode,
        CornerRadiusMode::Concentric
    );

    let cm = soft.resolve_context_menu(&ContextMenuRecipeProps::default());
    let cm_content = resolve(&cm.content, &tv_soft);
    let cm_item = resolve(&cm.item, &tv_soft);
    assert_eq!(cm_content.style().border_radius, xl);
    assert_eq!(cm_content.style().corner_curve, CornerCurve::Continuous);
    assert_eq!(
        cm_item.style().corner_radius_mode,
        CornerRadiusMode::Concentric
    );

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
