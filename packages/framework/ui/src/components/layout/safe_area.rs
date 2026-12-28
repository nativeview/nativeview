//! Safe-by-default [`AppShell`] root layout and re-exports of [`nativeview_view::safe_area`]
//! (`SafeArea`, `SafeAreaEdges`, `SafeAreaInsets`, `use_safe_area_insets`,
//! `use_window_safe_area_insets`).

use nativeview_abi::EdgeInsets;
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_view::{
    AnyView, ModifierList, Node, OptProp, OptTextProp, Prop, TraitValueScope, View, component,
};
pub use nativeview_view::{
    BrowserViewportAlignment, DisplayCornerRadii, DisplayCutout, DisplayCutoutEdge,
    DisplayCutoutFlags, DisplayCutoutKind, FoldableDisplayMode, NvDisplayCutoutRect,
    SafariToolbarMode, SafeArea, SafeAreaEdges, SafeAreaInsets, ScreenOrientationKind,
    use_browser_viewport_alignment, use_display_corner_radii, use_display_cutout,
    use_safe_area_insets, use_window_display_corner_radii, use_window_display_cutout,
    use_window_safe_area_insets,
};

use crate::recipes::{
    AppShellRecipe, AppShellRecipeProps, AppShellSlots, merge_slot_and_class, try_use_recipe_theme,
};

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
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: AppShellSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] content_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] test_id: OptTextProp,
    children: AnyView,
) -> impl View {
    let safe_area = safe_area.into_copy();
    let content_padding = content_padding.into_copy();
    let class_copy = class.into_copy();
    let nv_style = nv_style.into_copy();
    let content_style = content_style.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let AppShellSlots {
        root: slot_root,
        top: slot_top,
        body: slot_body,
        bottom: slot_bottom,
    } = slots;
    let resolve_shell = move || {
        let props = AppShellRecipeProps::default();
        match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_app_shell(&props)),
            None => AppShellRecipe.resolve_slots(&props),
        }
    };

    let has_top = top.is_some();
    let has_bottom = bottom.is_some();

    let mut root = Node::new()
        .test_id(test_id)
        .data_slot("app-shell")
        .with(with)
        .class(move || {
            merge_slot_and_class(resolve_shell().root, slot_root.clone(), class_copy.get())
        })
        .style(move || TypedStyle::new().merge_opt(nv_style.get().as_ref()));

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
                .data_slot("app-shell-top")
                .class(move || resolve_shell().top.merge(slot_top.clone()))
                .child(top_scoped),
        );
    }

    let body_scoped = TraitValueScope::<SafeAreaInsets, _>::new(
        move || use_safe_area_insets().consuming(safe_area.get()),
        children,
    );
    root = root.child(
        Node::new()
            .data_slot("app-shell-body")
            .class(move || resolve_shell().body.merge(slot_body.clone()))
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
                    .padding_insets(base)
                    .merge_opt(content_style.get().as_ref())
                    .add_padding_insets(safe.to_edge_insets())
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
                .data_slot("app-shell-bottom")
                .class(move || resolve_shell().bottom.merge(slot_bottom.clone()))
                .child(bottom_scoped),
        );
    }

    root
}
