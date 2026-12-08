//! Consumable safe-area hooks ([`use_safe_area_insets`], [`use_window_safe_area_insets`]),
//! [`SafeArea`] inset container, and safe-by-default [`AppShell`] root layout built on
//! `nativeview_interop::traits::SafeAreaInsets` and `TraitValueScope`.

use nativeview_abi::EdgeInsets;
pub use nativeview_interop::traits::{SafeAreaEdges, SafeAreaInsets};
use nativeview_interop::traits::{use_trait, use_trait_store};
use nativeview_style::TypedStyle;
use nativeview_view::{
    component, AnyView, ModifierList, Node, OptProp, OptTextProp, Prop, TraitValueScope, View,
};

use crate::theme::use_theme;

/// Subscribes strictly to the unconsumed [`SafeAreaInsets`] in the nearest [`TraitScope`] or root
/// `ReactiveTraitStore`, clamping any non-finite or negative values to `0.0`.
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

/// Container that pads its children by unconsumed [`SafeAreaInsets`] on the selected `edges`
/// (default [`SafeAreaEdges::ALL`]) while painting its own background edge-to-edge, and consumes
/// those edges for descendants via `TraitValueScope` so nested safe-area containers never
/// double-pad.
#[component]
pub fn SafeArea(
    #[prop(default = SafeAreaEdges::ALL)] edges: Prop<SafeAreaEdges>,
    #[prop(default = true)] consume: Prop<bool>,
    #[prop(default)] base_padding: OptProp<EdgeInsets>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] test_id: OptTextProp,
    children: AnyView,
) -> impl View {
    let edges = edges.into_copy();
    let consume = consume.into_copy();
    let base_padding = base_padding.into_copy();
    let nv_style = nv_style.into_copy();

    let inner = TraitValueScope::<SafeAreaInsets, _>::new(
        move || {
            let current = use_safe_area_insets();
            if consume.get() {
                current.consuming(edges.get())
            } else {
                current
            }
        },
        children,
    );

    Node::new()
        .test_id(test_id)
        .with(with)
        .style(move || {
            let safe = use_safe_area_insets().masked(edges.get());
            let base = base_padding.get().unwrap_or(EdgeInsets::all(0.0));
            let combined = safe.add_to_edge_insets(base);
            TypedStyle::new()
                .flex_col()
                .merge_opt(nv_style.get().as_ref())
                .padding_insets(combined)
        })
        .child(inner)
}

/// Safe-by-default root application shell (`100% × 100%`, edge-to-edge canvas background) with
/// optional `top` (e.g. [`Navbar`](crate::Navbar)) and `bottom` (e.g. tab/action bar) chrome slots.
///
/// - **Default (`safe_area = SafeAreaEdges::ALL`)**:
///   - When `top` is present, `top` sits at `y = 0` and receives `TOP | HORIZONTAL` unconsumed
///     insets so a [`Navbar`](crate::Navbar) bleeds its own background behind the status bar /
///     Dynamic Island while padding its controls below it; the main body skips `TOP`.
///   - When `bottom` is present, `bottom` receives `BOTTOM | HORIZONTAL` unconsumed insets so
///     bottom chrome bleeds behind the home indicator; the main body skips `BOTTOM`.
///   - When `top` and/or `bottom` are omitted, the main body automatically pads itself for every
///     unclaimed edge in `safe_area` and consumes all active edges for descendants (zero
///     double-padding).
/// - **Full-bleed opt-out**: pass `safe_area: SafeAreaEdges::NONE` (or a subset like
///   `SafeAreaEdges::BOTTOM | SafeAreaEdges::HORIZONTAL` for a hero bleeding under the status bar);
///   unclaimed OS insets remain available to descendants that wrap floating controls in [`SafeArea`].
#[component]
#[allow(clippy::too_many_arguments)]
pub fn AppShell(
    #[prop(optional, strip_option)] top: Option<AnyView>,
    #[prop(optional, strip_option)] bottom: Option<AnyView>,
    #[prop(default = SafeAreaEdges::ALL)] safe_area: Prop<SafeAreaEdges>,
    #[prop(default)] content_padding: OptProp<EdgeInsets>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] content_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] test_id: OptTextProp,
    children: AnyView,
) -> impl View {
    let safe_area = safe_area.into_copy();
    let content_padding = content_padding.into_copy();
    let nv_style = nv_style.into_copy();
    let content_style = content_style.into_copy();

    let has_top = top.is_some();
    let has_bottom = bottom.is_some();

    let mut root = Node::new()
        .test_id(test_id)
        .with(with)
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_col()
                .width_pct(100.0)
                .height_pct(100.0)
                .bg(theme.surface.canvas)
                .color(theme.text.primary)
                .merge_opt(nv_style.get().as_ref())
        });

    if let Some(top_view) = top {
        let top_scoped = TraitValueScope::<SafeAreaInsets, _>::new(
            move || {
                let active = safe_area
                    .get()
                    .intersection(SafeAreaEdges::TOP | SafeAreaEdges::HORIZONTAL);
                use_safe_area_insets().masked(active)
            },
            top_view,
        );
        root = root.child(
            Node::new()
                .style(TypedStyle::new().width_pct(100.0).flex_shrink(0.0).flex_col())
                .child(top_scoped),
        );
    }

    let body_scoped = TraitValueScope::<SafeAreaInsets, _>::new(
        move || use_safe_area_insets().consuming(safe_area.get()),
        children,
    );
    root = root.child(
        Node::new()
            .style(move || {
                let mut body_edges = safe_area.get();
                if has_top {
                    body_edges = body_edges.without(SafeAreaEdges::TOP);
                }
                if has_bottom {
                    body_edges = body_edges.without(SafeAreaEdges::BOTTOM);
                }
                let safe = use_safe_area_insets().masked(body_edges);
                let base = content_padding.get().unwrap_or(EdgeInsets::all(0.0));
                TypedStyle::new()
                    .flex_col()
                    .flex_grow(1.0)
                    .flex_shrink(1.0)
                    .width_pct(100.0)
                    .min_height_px(0.0)
                    .merge_opt(content_style.get().as_ref())
                    .padding_insets(safe.add_to_edge_insets(base))
            })
            .child(body_scoped),
    );

    if let Some(bottom_view) = bottom {
        let bottom_scoped = TraitValueScope::<SafeAreaInsets, _>::new(
            move || {
                let active = safe_area
                    .get()
                    .intersection(SafeAreaEdges::BOTTOM | SafeAreaEdges::HORIZONTAL);
                use_safe_area_insets().masked(active)
            },
            bottom_view,
        );
        root = root.child(
            Node::new()
                .style(TypedStyle::new().width_pct(100.0).flex_shrink(0.0).flex_col())
                .child(bottom_scoped),
        );
    }

    root
}
