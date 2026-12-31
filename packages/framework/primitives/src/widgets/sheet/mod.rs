//! Unstyled edge-anchored Sheet primitive (`sheet::{Root, Trigger, Backdrop, Content, Handle,
//! Title, Description, Close, Presenter}`) plus headless state machine ([`SheetState`]),
//! sizing/edge primitives ([`SheetEdge`], [`SheetDetent`]), and presenter effect wrapper
//! ([`SheetPresenter`] / [`SheetHost`]).

pub mod dock;
mod drag;
pub mod edge;
pub mod geometry;
pub mod layout;
pub mod obstruction;
pub mod presenter;
mod presenter_host;
mod queries;
mod snap;
pub mod state;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_floating;

pub use dock::{SheetCloseKind, SheetDockRect, SheetMorphFrame};
pub use edge::{
    DEFAULT_FIT_CONTENT_FRACTION, MAX_FIT_CONTENT_FRACTION, MIN_SHEET_EXTENT_PX, SheetDetent,
    SheetEdge, SheetSide,
};
pub use geometry::{
    MIN_CONCENTRIC_FLOATING_RADIUS_PX, SheetCornerResolutionInput, SheetGeometryStyle,
    adjust_safe_area_for_inset, drawer_spring, floating_edge_margins, resolve_sheet_corners,
    resolve_strict_concentric_sheet_corners,
};
pub use layout::{
    KeyedSettledRect, ResolvedSheetMorph, SHEET_SCROLLBAR_GUTTER_BASE_PX, SettledOpenKey,
    effective_display_corners, effective_extra_toolbar_height, effective_sheet_extent_px,
    floating_available_extent_px, resolve_floating_geometry, resolve_sheet_detents,
    safari_below_icb_px, safari_right_rail_px, safari_under_toolbar_active, safe_edges_for_side,
    scrub_sheet_scrim, sheet_scrollbar_gutter_px,
};
pub use obstruction::{
    SheetObstructionContext, SheetObstructionProvider, try_use_sheet_obstruction,
    use_sheet_obstruction_height, use_sheet_obstruction_signal,
};
pub use presenter::{
    MAX_STACKED_SHEETS, PresenterEffectConfig, PresenterTransform, SheetHost, SheetPresenter,
    SheetPresenterContext, SheetPresenterState, SheetToken, use_sheet_presenter,
};
pub use state::{
    DEFAULT_AXIS_LOCK_SLOP_PX, DEFAULT_DISMISS_PROGRESS_THRESHOLD, DEFAULT_FLICK_VELOCITY_PX_S,
    DEFAULT_PROJECTION_TIME_S, DragHandoff, MAX_SHEET_DETENTS, REDUCED_MOTION_FADE_S, SheetConfig,
    SheetLifecycleState, SheetSnapOutcome, SheetState, default_sheet_spring,
};

use nativeview_interop::traits::{Locale, use_trait};
use nativeview_reactive::{Callback, provide_context, try_use_context};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::LayoutDirection;
use nativeview_view::{
    AnyView, ChildrenFn, ModifierList, Node, OptProp, OptTextProp, Prop, View, component,
};

use super::dialog;

#[derive(Clone, Copy)]
struct SheetEdgeContext {
    edge: SheetEdge,
    side: SheetSide,
}

/// Reads the active logical [`SheetEdge`] inside a [`Root`] sheet subtree.
#[inline]
pub fn use_sheet_edge() -> SheetEdge {
    try_use_context::<SheetEdgeContext>().map_or(SheetEdge::Trailing, |c| c.edge)
}

/// Reads the resolved physical [`SheetSide`] inside a [`Root`] sheet subtree.
#[inline]
pub fn use_sheet_side() -> SheetSide {
    try_use_context::<SheetEdgeContext>().map_or(SheetSide::Right, |c| c.side)
}

/// Root provider for a compound headless Sheet (built over [`dialog::Root`] with RTL-aware
/// [`SheetEdge`] resolution).
#[component]
pub fn Root(
    #[prop(default)] open: OptProp<bool>,
    #[prop(default = false)] default_open: bool,
    #[prop(default = SheetEdge::Trailing)] edge: SheetEdge,
    #[prop(optional, strip_option)] side: Option<SheetSide>,
    #[prop(optional, strip_option)] direction: Option<LayoutDirection>,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(default = true)] close_on_escape: Prop<bool>,
    #[prop(default = true)] close_on_backdrop: Prop<bool>,
    #[prop(default)] id: OptTextProp,
    children: AnyView,
) -> impl View {
    let dir = direction.unwrap_or_else(|| {
        if use_trait::<Locale>().is_rtl() {
            LayoutDirection::Rtl
        } else {
            LayoutDirection::Ltr
        }
    });
    let (resolved_edge, resolved_side) = match side {
        Some(s) => (SheetEdge::from_side(s, dir), s),
        None => (edge, edge.resolve(dir)),
    };
    provide_context(SheetEdgeContext {
        edge: resolved_edge,
        side: resolved_side,
    });
    let mut b = dialog::Root::builder()
        .open(open)
        .default_open(default_open)
        .close_on_escape(close_on_escape)
        .close_on_backdrop(close_on_backdrop)
        .id(id)
        .children(children);
    if let Some(cb) = on_open_change {
        b = b.on_open_change(cb);
    }
    b.build()
}

/// Interactive trigger opening the enclosing [`Root`] sheet.
#[component]
pub fn Trigger(
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    dialog::Trigger::builder()
        .disabled(disabled)
        .test_id(test_id)
        .accessibility_label(accessibility_label)
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .children(children)
        .build()
}

/// Backdrop scrim rendered while the sheet is open.
#[component]
pub fn Backdrop(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
) -> impl View {
    dialog::Backdrop::builder()
        .test_id(test_id)
        .class(class)
        .nv_style(nv_style)
        .build()
}

/// Sheet content panel mounted in the modal overlay layer while open.
#[component]
pub fn Content(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    dialog::Content::builder()
        .test_id(test_id)
        .accessibility_label(accessibility_label)
        .class(class)
        .nv_style(nv_style)
        .children(children)
        .build()
}

/// Unstyled drag handle slot inside a compound sheet.
#[component]
pub fn Handle(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] children: Option<AnyView>,
) -> impl View {
    let nv_copy = nv_style.into_copy();
    let mut node = Node::new()
        .test_id(test_id)
        .data_slot("sheet-handle")
        .class(class)
        .with(with);
    if nv_copy.is_reactive() || nativeview_reactive::untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    if let Some(child) = children {
        node.child(child)
    } else {
        node
    }
}

/// Accessible sheet title.
#[component]
pub fn Title(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    dialog::Title::builder()
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .children(children)
        .build()
}

/// Accessible sheet description.
#[component]
pub fn Description(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    dialog::Description::builder()
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .children(children)
        .build()
}

/// Interactive button closing the enclosing [`Root`] sheet.
#[component]
pub fn Close(
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    dialog::Close::builder()
        .disabled(disabled)
        .test_id(test_id)
        .accessibility_label(accessibility_label)
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .children(children)
        .build()
}

/// Re-export [`SheetPresenter`] as `sheet::Presenter`.
pub use presenter::SheetPresenter as Presenter;
