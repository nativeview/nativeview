//! Thin bottom-edge convenience wrapper [`BottomSheet`] delegating directly to the unified
//! edge-anchored [`Sheet`] with `edge: SheetEdge::Bottom`, default `[Peek, Half, Full]` detents,
//! and grab handle enabled.

use nativeview_abi::EdgeInsets;
use nativeview_reactive::Callback;
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_view::{
    component, ChildrenFn, ModifierList, OptProp, OptTextProp, Prop, View,
};

pub use crate::components::overlays::sheet::{
    DragHandoff, PresenterEffectConfig, Sheet, SheetDetent, SheetEdge, SheetSnapOutcome,
    SheetState, SheetVariant,
};
use crate::components::layout::safe_area::{use_safe_area_insets, SafeAreaEdges, SafeAreaInsets};
use crate::recipes::{BottomSheetSlots, SheetSlots};
use crate::theme::use_theme;

/// Accessible multi-detent bottom sheet delegating directly to the unified [`Sheet`] with
/// `edge: SheetEdge::Bottom` and default `[Peek, Half, Full]` detents.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn BottomSheet(
    open: Prop<bool>,
    #[prop(default)] variant: Prop<SheetVariant>,
    #[prop(default = vec![SheetDetent::Peek, SheetDetent::Half, SheetDetent::Full])]
    detents: Prop<Vec<SheetDetent>>,
    #[prop(default = 1)] initial_detent: Prop<usize>,
    #[prop(default = 800.0)] viewport_height: Prop<f32>,
    #[prop(default = true)] dismissible: Prop<bool>,
    #[prop(default = SafeAreaEdges::BOTTOM | SafeAreaEdges::HORIZONTAL)]
    safe_area: Prop<SafeAreaEdges>,
    #[prop(default)] presenter_effect: OptProp<PresenterEffectConfig>,
    #[prop(default)] title: OptTextProp,
    #[prop(default)] previous_focus: OptTextProp,
    #[prop(optional, strip_option, into)] on_dismiss: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_detent_change: Option<Callback<SheetDetent>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: BottomSheetSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: ChildrenFn,
) -> impl View {
    let safe_area_copy = safe_area.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let vp_copy = viewport_height.into_copy();
    let BottomSheetSlots {
        root,
        handle,
        handle_bar,
        title: title_slot,
        content,
    } = slots;

    let sheet_slots = SheetSlots {
        root,
        handle,
        handle_bar,
        title: title_slot,
        content,
        ..Default::default()
    };

    let merged_nv_style = OptProp::Derived(Box::new(move || {
        let safe = use_safe_area_insets().masked(safe_area_copy.get());
        let base = if safe != SafeAreaInsets::ZERO {
            let theme = use_theme();
            Some(
                TypedStyle::new()
                    .padding_insets(EdgeInsets::all(theme.spacing.lg))
                    .merge_opt(nv_style_copy.get().as_ref()),
            )
        } else {
            nv_style_copy.get()
        };
        base
    }));

    let mut b = Sheet::builder()
        .open(open)
        .edge(SheetEdge::Bottom)
        .variant(variant)
        .detents(detents)
        .initial_detent(initial_detent)
        .viewport_extent(OptProp::Derived(Box::new(move || Some(vp_copy.get()))))
        .presenter_effect(presenter_effect)
        .dismissible(dismissible)
        .show_handle(OptProp::Static(Some(true)))
        .safe_area(safe_area_copy)
        .title(title)
        .previous_focus(previous_focus)
        .test_id(test_id)
        .class(class)
        .slots(sheet_slots)
        .nv_style(merged_nv_style)
        .with(with)
        .children(children);

    if let Some(cb) = on_dismiss {
        b = b.on_close(cb);
    }
    if let Some(cb) = on_detent_change {
        b = b.on_detent_change(cb);
    }
    b.build()
}
