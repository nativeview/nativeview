//! Consumable safe-area hooks ([`use_safe_area_insets`], [`use_window_safe_area_insets`]) and
//! [`SafeArea`] inset container built directly on `nativeview_interop::traits::SafeAreaInsets`
//! and [`TraitValueScope`](crate::TraitValueScope).
//!
//! Living in `nativeview-view` lets both raw `nativeview-view` apps and `nativeview-ui` chrome
//! (`AppShell`, `Navbar`, `Sheet`, `BottomSheet`, `KeyboardAvoidingView`) share the exact same
//! consumable safe-area mechanism with zero double-padding.

use nativeview_abi::EdgeInsets;
pub use nativeview_interop::traits::{
    BrowserViewportAlignment, DisplayCornerRadii, DisplayCutout, DisplayCutoutEdge,
    DisplayCutoutFlags, DisplayCutoutKind, FoldableDisplayMode, NvDisplayCutoutRect,
    SafariToolbarMode, SafeAreaEdges, SafeAreaInsets, ScreenOrientationKind,
};
use nativeview_interop::traits::{use_trait, use_trait_store};
use nativeview_style::TypedStyle;

use crate::context::{ChildTarget, MountCx};
use crate::modifier::ModifierList;
use crate::node::Node;
use crate::origins::WrittenBy;
use crate::prop::{IntoOptProp, IntoOptTextProp, IntoProp, OptProp, OptTextProp, Prop};
use crate::traits::TraitValueScope;
use crate::view::{AnyView, IntoAnyView, View};

/// Subscribes strictly to the unconsumed [`SafeAreaInsets`] in the nearest
/// [`TraitScope`](crate::TraitScope) or root `ReactiveTraitStore`, clamping any non-finite or
/// negative values to `0.0`.
#[track_caller]
#[inline]
pub fn use_safe_area_insets() -> SafeAreaInsets {
    use_trait::<SafeAreaInsets>().sanitized()
}

/// Subscribes to the raw physical OS [`SafeAreaInsets`] published on the root
/// `ReactiveTraitStore` (ignoring ancestor consumption scopes).
///
/// Falls back to [`use_safe_area_insets`] when no root `ReactiveTraitStore` is mounted (for
/// example inside isolated `TraitScope` previews or unit tests).
#[track_caller]
#[inline]
pub fn use_window_safe_area_insets() -> SafeAreaInsets {
    if let Some(store) = use_trait_store() {
        store.read_reactive::<SafeAreaInsets>().sanitized()
    } else {
        use_safe_area_insets()
    }
}

/// Subscribes strictly to the active [`DisplayCutout`] in the nearest [`TraitScope`](crate::TraitScope)
/// (allowing simulated cutout previews) or the root `ReactiveTraitStore`.
#[track_caller]
#[inline]
pub fn use_display_cutout() -> DisplayCutout {
    use_trait::<DisplayCutout>().sanitized()
}

/// Subscribes to the physical OS [`DisplayCutout`] published on the root `ReactiveTraitStore`,
/// ignoring ancestor simulation scopes.
#[track_caller]
#[inline]
pub fn use_window_display_cutout() -> DisplayCutout {
    if let Some(store) = use_trait_store() {
        store.read_reactive::<DisplayCutout>().sanitized()
    } else {
        use_display_cutout()
    }
}

/// Subscribes strictly to the active [`DisplayCornerRadii`] in the nearest
/// [`TraitScope`](crate::TraitScope) (allowing simulated device-corner previews) or the root
/// `ReactiveTraitStore`.
#[track_caller]
#[inline]
pub fn use_display_corner_radii() -> DisplayCornerRadii {
    use_trait::<DisplayCornerRadii>().sanitized()
}

/// Subscribes to the physical OS [`DisplayCornerRadii`] published on the root
/// `ReactiveTraitStore`, ignoring ancestor simulation scopes.
#[track_caller]
#[inline]
pub fn use_window_display_corner_radii() -> DisplayCornerRadii {
    if let Some(store) = use_trait_store() {
        store.read_reactive::<DisplayCornerRadii>().sanitized()
    } else {
        use_display_corner_radii()
    }
}

/// Subscribes strictly to the active [`BrowserViewportAlignment`] in the nearest
/// [`TraitScope`](crate::TraitScope) (allowing simulated Safari/foldable viewport previews) or
/// the root `ReactiveTraitStore`.
#[track_caller]
#[inline]
pub fn use_browser_viewport_alignment() -> BrowserViewportAlignment {
    use_trait::<BrowserViewportAlignment>().sanitized()
}

/// Container that pads its children by unconsumed [`SafeAreaInsets`] on the selected `edges`
/// (default [`SafeAreaEdges::ALL`]) while painting its own background edge-to-edge, and consumes
/// those edges for descendants via [`TraitValueScope`] so nested safe-area containers never
/// double-pad.
///
/// Works identically with both the `view!` macro (`SafeArea(edges: ..., test_id: ...) { ... }`)
/// and direct builder chaining (`SafeArea::new().edges(...).children(...)`), with zero dependency
/// on `nativeview-ui`.
pub struct SafeArea {
    edges: Prop<SafeAreaEdges>,
    consume: Prop<bool>,
    base_padding: OptProp<EdgeInsets>,
    nv_style: OptProp<TypedStyle>,
    with: ModifierList,
    test_id: OptTextProp,
    children: AnyView,
    written_by: WrittenBy,
}

impl Default for SafeArea {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl SafeArea {
    /// Creates a new [`SafeArea`] container padding and consuming [`SafeAreaEdges::ALL`] by default.
    #[must_use]
    #[crate::origins(callers)]
    pub fn new() -> Self {
        Self {
            edges: Prop::Static(SafeAreaEdges::ALL),
            consume: Prop::Static(true),
            base_padding: OptProp::default(),
            nv_style: OptProp::default(),
            with: ModifierList::default(),
            test_id: OptTextProp::default(),
            children: AnyView::empty(),
            written_by: WrittenBy::here(),
        }
    }

    /// Builder entrypoint used by the `view!` macro (`SafeArea(edges: ...) { ... }`).
    #[must_use]
    #[inline]
    #[crate::origins(callers)]
    pub fn builder() -> Self {
        Self::new()
    }

    /// Finalizes [`Self::builder`] for the `view!` macro.
    #[must_use]
    #[inline]
    pub fn build(self) -> Self {
        self
    }

    /// Selects which safe-area edges this container pads and (when `consume` is true) consumes.
    #[must_use]
    pub fn edges<M>(mut self, edges: impl IntoProp<SafeAreaEdges, M>) -> Self {
        self.edges = edges.into_prop();
        self
    }

    /// Controls whether padded `edges` are consumed for descendants (default `true`).
    #[must_use]
    pub fn consume<M>(mut self, consume: impl IntoProp<bool, M>) -> Self {
        self.consume = consume.into_prop();
        self
    }

    /// Additional base padding added on top of the active safe-area insets.
    #[must_use]
    pub fn base_padding<M>(mut self, padding: impl IntoOptProp<EdgeInsets, M>) -> Self {
        self.base_padding = padding.into_opt_prop();
        self
    }

    /// Optional [`TypedStyle`] merged onto the outer safe-area container (e.g. edge-to-edge
    /// background fill).
    #[must_use]
    pub fn nv_style<M>(mut self, style: impl IntoOptProp<TypedStyle, M>) -> Self {
        self.nv_style = style.into_opt_prop();
        self
    }

    /// Extra typed modifiers attached to the outer container node.
    #[must_use]
    pub fn with(mut self, with: impl Into<ModifierList>) -> Self {
        self.with = with.into();
        self
    }

    /// Optional `test_id` attached to the outer container node.
    #[must_use]
    pub fn test_id<M>(mut self, test_id: impl IntoOptTextProp<M>) -> Self {
        self.test_id = test_id.into_opt_text_prop();
        self
    }

    /// Sets the child view rendered inside the consumed safe-area scope.
    #[must_use]
    #[crate::origins(callers)]
    pub fn children(mut self, children: impl IntoAnyView) -> Self {
        self.children = children.into_any_view();
        self
    }

    /// Ergonomic alias for [`Self::children`] accepting any single [`View`].
    #[must_use]
    #[crate::origins(callers)]
    pub fn child<V: View + 'static>(self, child: V) -> Self {
        self.children(AnyView::new(child))
    }
}

impl View for SafeArea {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let edges = self.edges.into_copy();
        let consume = self.consume.into_copy();
        let base_padding = self.base_padding.into_copy();
        let nv_style = self.nv_style.into_copy();

        let inner = TraitValueScope::<SafeAreaInsets, _>::new(
            move || {
                let current = use_safe_area_insets();
                if consume.get() {
                    current.consuming(edges.get())
                } else {
                    current
                }
            },
            self.children,
        );

        let by = self.written_by;
        Node::added(by)
            .test_id(self.test_id)
            .with(self.with)
            .style(move || {
                let safe = use_safe_area_insets().masked(edges.get());
                let base = base_padding.get().unwrap_or(EdgeInsets::all(0.0));
                let style = by.style(TypedStyle::new(), move |s| {
                    s.flex_col().padding_insets(base)
                });
                let style = style.merge_opt(nv_style.get().as_ref());
                by.style(style, move |s| s.add_padding_insets(safe.to_edge_insets()))
            })
            .child_any(AnyView::passed_on(inner))
            .mount(cx, target);
    }
}
