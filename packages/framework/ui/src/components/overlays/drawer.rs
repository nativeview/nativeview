//! First-party floating concentric [`Drawer`] component built directly on [`Sheet`].
//!
//! Defaults to a bottom-anchored floating inset card (`inset_px = 8.0`) whose outer corners adapt
//! concentrically to the host display's [`nativeview_view::DisplayCornerRadii`], driven by the
//! fitted iOS 26 [`drawer_spring`] with full 1:1 drag-to-dismiss, multi-detent, keyboard lift,
//! RTL, Safari under-toolbar, Liquid Glass, and [`crate::SheetDock`] morph support.

use nativeview_primitives::sheet::{
    PresenterEffectConfig, SheetDetent, SheetEdge, SheetGeometryStyle, drawer_spring,
};
use nativeview_reactive::Callback;
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::HeroTransitionMode;
use nativeview_view::{
    ChildrenFn, ModifierList, OptProp, OptTextProp, Prop, SafeAreaEdges, View, component,
};

use crate::components::overlays::sheet::{Sheet, SheetDockHandle, SheetVariant};
use crate::recipes::SheetSlots;
use crate::theme::SpringSpec;

/// First-party floating concentric drawer built strictly on top of [`Sheet`].
///
/// Defaults to `edge: SheetEdge::Bottom`, `floating: true`,
/// `inset_px: Some(SheetGeometryStyle::DEFAULT_FLOATING_INSET_PX)`,
/// `spring: Some(drawer_spring())`, `under_toolbar: true`, `modal: true`, `draggable: true`,
/// `dismissible: true`, `close_on_escape: true`, `close_on_backdrop: true`, and
/// `safe_area: SafeAreaEdges::ALL`. Pass `floating: false` to switch to a flush edge sheet
/// without changing component APIs.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Drawer(
    open: Prop<bool>,
    #[prop(default = SheetEdge::Bottom)] edge: Prop<SheetEdge>,
    #[prop(default)] direction: OptProp<LayoutDirection>,
    #[prop(default)] variant: Prop<SheetVariant>,
    #[prop(default = true)] floating: Prop<bool>,
    #[prop(default)] inset_px: OptProp<f32>,
    #[prop(default = true)] under_toolbar: Prop<bool>,
    #[prop(default = true)] modal: Prop<bool>,
    #[prop(default)] detents: Prop<Vec<SheetDetent>>,
    #[prop(default = 0)] initial_detent: Prop<usize>,
    #[prop(default = 300.0)] width_px: Prop<f32>,
    #[prop(default)] viewport_extent: OptProp<f32>,
    #[prop(default)] presenter_effect: OptProp<PresenterEffectConfig>,
    #[prop(default)] spring: OptProp<SpringSpec>,
    #[prop(default = true)] draggable: Prop<bool>,
    #[prop(default)] show_handle: OptProp<bool>,
    #[prop(default = true)] dismissible: Prop<bool>,
    #[prop(default = true)] close_on_escape: Prop<bool>,
    #[prop(default = true)] close_on_backdrop: Prop<bool>,
    #[prop(default = SafeAreaEdges::ALL)] safe_area: Prop<SafeAreaEdges>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] title: OptTextProp,
    #[prop(default)] close_label: OptTextProp,
    #[prop(default)] close_accessibility_label: OptTextProp,
    #[prop(default)] close_test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] previous_focus: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(optional, strip_option)] dock: Option<SheetDockHandle>,
    #[prop(optional, strip_option)] dock_preview: Option<ChildrenFn>,
    #[prop(optional, strip_option)] footer: Option<ChildrenFn>,
    #[prop(default)] transition_mode: Prop<HeroTransitionMode>,
    #[prop(optional, strip_option, into)] on_dock: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(optional, strip_option, into)] on_close: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_detent_change: Option<Callback<SheetDetent>>,
    #[prop(optional, strip_option, into)] on_progress: Option<Callback<f32>>,
    #[prop(optional, strip_option, into)] on_focus_change: Option<Callback<Option<String>>>,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: SheetSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: ChildrenFn,
) -> impl View {
    let inset_copy = inset_px.into_copy();
    let spring_copy = spring.into_copy();

    let resolved_inset = OptProp::Derived(Box::new(move || {
        inset_copy
            .get()
            .or(Some(SheetGeometryStyle::DEFAULT_FLOATING_INSET_PX))
    }));
    let resolved_spring = OptProp::Derived(Box::new(move || {
        Some(spring_copy.get().unwrap_or_else(drawer_spring))
    }));

    let mut b = Sheet::builder()
        .open(open)
        .edge(edge)
        .direction(direction)
        .variant(variant)
        .floating(floating)
        .inset_px(resolved_inset)
        .under_toolbar(under_toolbar)
        .modal(modal)
        .detents(detents)
        .initial_detent(initial_detent)
        .width_px(width_px)
        .viewport_extent(viewport_extent)
        .presenter_effect(presenter_effect)
        .spring(resolved_spring)
        .draggable(draggable)
        .show_handle(show_handle)
        .dismissible(dismissible)
        .close_on_escape(close_on_escape)
        .close_on_backdrop(close_on_backdrop)
        .safe_area(safe_area)
        .id(id)
        .title(title)
        .close_label(close_label)
        .close_accessibility_label(close_accessibility_label)
        .close_test_id(close_test_id)
        .accessibility_label(accessibility_label)
        .previous_focus(previous_focus)
        .test_id(test_id)
        .transition_mode(transition_mode)
        .class(class)
        .slots(slots)
        .nv_style(nv_style)
        .with(with)
        .children(children);

    if let Some(dk) = dock {
        b = b.dock(dk);
    }
    if let Some(dp) = dock_preview {
        b = b.dock_preview(dp);
    }
    if let Some(ft) = footer {
        b = b.footer(ft);
    }
    if let Some(cb) = on_dock {
        b = b.on_dock(cb);
    }
    if let Some(cb) = on_open_change {
        b = b.on_open_change(cb);
    }
    if let Some(cb) = on_close {
        b = b.on_close(cb);
    }
    if let Some(cb) = on_detent_change {
        b = b.on_detent_change(cb);
    }
    if let Some(cb) = on_progress {
        b = b.on_progress(cb);
    }
    if let Some(cb) = on_focus_change {
        b = b.on_focus_change(cb);
    }
    b.build()
}
