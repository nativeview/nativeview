//! Thin bottom-edge convenience wrapper [`BottomSheet`] delegating directly to the unified
//! edge-anchored [`Sheet`] with `edge: SheetEdge::Bottom`, default `[Peek, Half, Full]` detents,
//! and grab handle enabled.

use nativeview_abi::EdgeInsets;
use nativeview_reactive::{Callback, untrack};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::Side;
use nativeview_view::{
    AnyView, ChildrenFn, ModifierList, Node, OptProp, OptTextProp, Prop, View, component,
};

use crate::components::layout::safe_area::{SafeAreaEdges, SafeAreaInsets};
pub use crate::components::overlays::sheet::{
    DragHandoff, PresenterEffectConfig, Sheet, SheetDetent, SheetEdge, SheetObstructionContext,
    SheetObstructionProvider, SheetSnapOutcome, SheetState, SheetVariant,
    try_use_sheet_obstruction, use_sheet_obstruction_height, use_sheet_obstruction_signal,
};
use crate::parts::sheet_safe_area_insets;
use crate::recipes::{BottomSheetSlots, SheetSlots};
use crate::theme::use_theme;

/// Accessible multi-detent bottom sheet delegating directly to the unified [`Sheet`] with
/// `edge: SheetEdge::Bottom` and default `[Peek, Half, Full]` detents.
///
/// Set `modal: false` for a persistent, non-modal bottom sheet (no backdrop scrim, no focus trap,
/// touches above the sheet pass through to underlying content, and live height is published to
/// [`use_sheet_obstruction_height`]).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn BottomSheet(
    open: Prop<bool>,
    #[prop(default)] variant: Prop<SheetVariant>,
    #[prop(default)] floating: Prop<bool>,
    #[prop(default)] inset_px: OptProp<f32>,
    #[prop(default = vec![SheetDetent::Peek, SheetDetent::Half, SheetDetent::Full])] detents: Prop<
        Vec<SheetDetent>,
    >,
    #[prop(default = 1)] initial_detent: Prop<usize>,
    /// Optional controlled detent index (`0` = lowest detent, e.g. `Peek`, `1` = `Half`, `2` = `Full`).
    #[prop(default)] active_detent: OptProp<usize>,
    #[prop(default)] viewport_height: OptProp<f32>,
    /// Optional bottom offset in logical px positioning the sheet above a persistent bottom bar.
    #[prop(default = 0.0)] bottom_offset_px: Prop<f32>,
    /// When `false`, renders non-modally (`OverlayLayer::Hint`, no scrim, no focus trap, touches
    /// above the sheet pass through cleanly).
    #[prop(default = true)] modal: Prop<bool>,
    #[prop(default = true)] draggable: Prop<bool>,
    #[prop(default = true)] dismissible: Prop<bool>,
    #[prop(default = true)] close_on_escape: Prop<bool>,
    #[prop(default = true)] close_on_backdrop: Prop<bool>,
    #[prop(default = SafeAreaEdges::BOTTOM | SafeAreaEdges::HORIZONTAL)] safe_area: Prop<
        SafeAreaEdges,
    >,
    #[prop(default)] presenter_effect: OptProp<PresenterEffectConfig>,
    #[prop(default)] title: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] previous_focus: OptTextProp,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(optional, strip_option, into)] on_dismiss: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_detent_change: Option<Callback<SheetDetent>>,
    #[prop(optional, strip_option, into)] on_progress: Option<Callback<f32>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: BottomSheetSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: ChildrenFn,
) -> impl View {
    let floating_copy = floating.into_copy();
    let safe_area_copy = safe_area.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let vp_copy = viewport_height.into_copy();
    let bottom_offset_copy = bottom_offset_px.into_copy();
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
        // Floating sheets and bottom-bar-offset sheets let `Sheet` manage insets without injecting
        // extra `theme.spacing.lg` root padding.
        if floating_copy.get() || bottom_offset_copy.get() > 0.0 {
            return nv_style_copy.get();
        }
        let safe = sheet_safe_area_insets(safe_area_copy.get(), Side::Bottom);
        if safe != SafeAreaInsets::ZERO {
            let theme = use_theme();
            Some(
                TypedStyle::new()
                    .padding_insets(EdgeInsets::all(theme.spacing.lg))
                    .merge_opt(nv_style_copy.get().as_ref()),
            )
        } else {
            nv_style_copy.get()
        }
    }));

    let wrapped_children = ChildrenFn::new(move || {
        let inner = children.call();
        if !floating_copy.is_reactive() && untrack(|| !floating_copy.get()) {
            return inner;
        }
        AnyView::new(
            Node::new()
                .style(move || {
                    let base = TypedStyle::col()
                        .flex_grow(1.0)
                        .min_height_px(0.0)
                        .width_pct(100.0);
                    if floating_copy.get() {
                        let theme = use_theme();
                        base.padding_insets(EdgeInsets::all(theme.spacing.md))
                    } else {
                        base
                    }
                })
                .child(inner),
        )
    });

    let mut b = Sheet::builder()
        .open(open)
        .edge(SheetEdge::Bottom)
        .variant(variant)
        .floating(floating_copy)
        .inset_px(inset_px)
        .detents(detents)
        .initial_detent(initial_detent)
        .active_detent(active_detent)
        .bottom_offset_px(bottom_offset_copy)
        .viewport_extent(OptProp::Derived(Box::new(move || vp_copy.get())))
        .presenter_effect(presenter_effect)
        .modal(modal)
        .draggable(draggable)
        .dismissible(dismissible)
        .close_on_escape(close_on_escape)
        .close_on_backdrop(close_on_backdrop)
        .show_handle(OptProp::Static(Some(true)))
        .safe_area(safe_area_copy)
        .title(title)
        .accessibility_label(accessibility_label)
        .previous_focus(previous_focus)
        .test_id(test_id)
        .class(class)
        .slots(sheet_slots)
        .nv_style(merged_nv_style)
        .with(with)
        .children(wrapped_children);

    if let Some(cb) = on_open_change {
        b = b.on_open_change(cb);
    }
    if let Some(cb) = on_dismiss {
        b = b.on_close(cb);
    }
    if let Some(cb) = on_detent_change {
        b = b.on_detent_change(cb);
    }
    if let Some(cb) = on_progress {
        b = b.on_progress(cb);
    }
    b.build()
}
