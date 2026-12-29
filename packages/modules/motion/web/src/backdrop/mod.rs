//! Backdrop-filter survival under ancestor opacity fades on Web.
//!
//! Per W3C Filter Effects Level 2, any ancestor with `opacity < 1` establishes a Backdrop Root,
//! preventing descendant `backdrop-filter` surfaces (glass sheets, popovers, dialogs, cards) from
//! sampling the scene behind the ancestor until opacity reaches `1`.
//!
//! [`plan_backdrop_opacity_route`] computes the minimal disjoint opacity frontier below a fading
//! ancestor so opacity animates directly on the backdrop-filter surfaces and non-backdrop sibling
//! subtrees while keeping the ancestor and transparent intermediate wrappers at `opacity: 1`.
//! Nested fading ancestors targeting the same leaf compose multiplicatively via [`compose`].

pub mod compose;
#[cfg(target_arch = "wasm32")]
pub(crate) mod dom;
#[cfg(target_arch = "wasm32")]
pub(crate) mod registry;

use nativeview_abi::ColorRgba;
use nativeview_backend_web::table_system::{
    has_registered_backdrop_probes, node_has_backdrop_filter,
};
use nativeview_store::{NodeId, NodeStore, NvTable, Rgba};
use nativeview_tables::tables::{
    BorderStyle, CornerCurve, CornerRadiusMode, CornerShapeKind, Isolation, TextContent, Visual,
};

/// Maximum tree depth walked when searching for backdrop-filter descendants.
const MAX_WALK_DEPTH: usize = 64;

/// Solid own-paint color channels on a skipped wrapper ancestor (e.g. a modal backdrop scrim)
/// whose RGBA alpha scales in lockstep with the routed opacity frontier while keeping the
/// wrapper itself at `opacity: 1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WrapperColorFade {
    /// Skipped wrapper node.
    pub node: NodeId,
    /// Solid authored `Visual::background`, if non-transparent.
    pub background: Option<ColorRgba>,
    /// Solid authored `Visual::border_color`, if a border is painted.
    pub border_color: Option<ColorRgba>,
}

/// Minimal disjoint opacity frontier for routing an ancestor's opacity fade past transparent or
/// solid-scrim wrappers onto its backdrop-filter surfaces and non-backdrop sibling subtrees.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BackdropOpacityPlan {
    /// Disjoint frontier targets `(node, effective_opacity)` where `effective_opacity` includes
    /// both the target's own `Visual::opacity` and any skipped intermediate wrapper opacities.
    pub targets: Vec<(NodeId, f32)>,
    /// Each target's own authored `Visual::opacity` (parallel to `targets`), used by the
    /// multiplicative fade composer so intermediate wrapper opacities are never double-counted.
    pub target_own: Vec<f32>,
    /// Skipped wrapper nodes kept at `opacity: 1` (checked on `wasm32` for `[data-nv-glass-layer]`
    /// merged glass union decorations).
    pub wrappers: Vec<NodeId>,
    /// Skipped intermediate wrappers (`wrapper != root`) carrying authored `Visual::opacity < 1`,
    /// seeded into the multiplicative composer under their own node id.
    pub wrapper_opacities: Vec<(NodeId, f32)>,
    /// Skipped wrappers with solid `background` / `border_color` whose alpha scales in lockstep.
    pub wrapper_colors: Vec<WrapperColorFade>,
}

impl BackdropOpacityPlan {
    /// Whether this plan has at least one frontier target to receive routed opacity.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.targets.is_empty()
    }

    /// Own authored `Visual::opacity` of target at index `idx` (defaults to `1.0`).
    #[inline]
    pub fn own_opacity(&self, idx: usize) -> f32 {
        self.target_own.get(idx).copied().unwrap_or(1.0)
    }
}

/// Scales `color`'s alpha channel by `factor` (clamped to `0.0..=1.0`).
#[inline]
pub fn scale_color_alpha(color: ColorRgba, factor: f32) -> ColorRgba {
    let f = if factor.is_finite() { factor.clamp(0.0, 1.0) } else { 1.0 };
    let a = (f32::from(color.a) * f).round().clamp(0.0, 255.0) as u8;
    ColorRgba::rgba(color.r, color.g, color.b, a)
}

/// Authored `Visual::opacity` of `node`, defaulting to `1.0` and clamped to `0.0..=1.0`.
#[inline]
pub fn authored_opacity(store: &NodeStore, node: NodeId) -> f32 {
    store.try_row::<Visual>(node).map_or(1.0, |v| {
        let o = v.opacity();
        if o.is_finite() { o.clamp(0.0, 1.0) } else { 1.0 }
    })
}

/// Returns `true` when `node` carries any realizing own-paint plugin table (`Svg`, `Canvas`,
/// `Image`, `Video`, `WebHtml`, native controls, etc.) whose paint cannot be factored out into
/// wrapper background/border colors.
fn has_own_paint_plugin(store: &NodeStore, node: NodeId) -> bool {
    let text_slot = TextContent::slot();
    for slot in store.node_tables(node).iter_slots() {
        if slot != text_slot
            && store.table_desc(slot).is_some_and(|d| d.realization_priority > 0)
        {
            return true;
        }
    }
    false
}

/// Returns whether `node` can remain at `opacity: 1` while its opacity is routed to its children,
/// optionally returning solid `background` / `border_color` channels that must alpha-fade in sync.
///
/// Rejects nodes with own text, own-paint plugins (`Svg`/`Canvas`/`Image`/`Video`/`WebHtml`),
/// CSS `filter`, `mask-image`, `clip-path`, `border-shape`, `box-borders` (including custom dash
/// patterns), `CornerRadiusMode::Concentric`, `mix-blend-mode != Normal`, `isolation: isolate`,
/// gradients (`background_fill`), shadows, outlines, custom non-circular corner shapes with paint,
/// or token-palette-bound background/border/outline colors.
fn routable_wrapper_colors(store: &NodeStore, node: NodeId) -> Option<Option<WrapperColorFade>> {
    if store.try_row::<TextContent>(node).is_some_and(|t| !t.text().is_empty()) {
        return None;
    }
    if has_own_paint_plugin(store, node) {
        return None;
    }
    let Some(v) = store.try_row::<Visual>(node) else {
        return Some(None);
    };
    if !v.filter().is_none()
        || !v.mask_image().is_none()
        || !v.background_fill().is_none()
        || !v.box_shadows().is_none()
        || !v.box_borders().is_none()
        || !v.border_shape().is_none()
        || !v.clip_path().is_none()
        || v.corner_radius_mode() == CornerRadiusMode::Concentric
        || !v.mix_blend_mode().is_normal()
        || v.isolation() == Isolation::Isolate
        || (v.outline_width().is_finite()
            && v.outline_width() > 0.0
            && v.outline_style() != BorderStyle::None)
    {
        return None;
    }
    if nativeview_tables::usage::token_palette_used()
        && store.tokens().has_any_palette()
        && let Some(sem) = store.semantic_color_bindings(node)
        && (sem.background.is_some() || sem.border_color.is_some() || sem.outline_color.is_some())
    {
        return None;
    }
    let bg = (v.background() != Rgba::TRANSPARENT).then(|| ColorRgba::from(v.background()));
    let has_border = v.border_width().is_finite()
        && v.border_width() > 0.0
        && v.border_style() != BorderStyle::None
        && v.border_color() != Rgba::TRANSPARENT;
    let border_color = has_border.then(|| ColorRgba::from(v.border_color()));
    if (bg.is_some() || border_color.is_some())
        && (v.corner_curve() != CornerCurve::Circular || v.corner_shape() != CornerShapeKind::Round)
    {
        return None;
    }
    if bg.is_some() || border_color.is_some() {
        Some(Some(WrapperColorFade { node, background: bg, border_color }))
    } else {
        Some(None)
    }
}

fn has_backdrop_descendant(store: &NodeStore, node: NodeId, depth: usize) -> bool {
    if depth >= MAX_WALK_DEPTH {
        return false;
    }
    for &child in store.children(node) {
        if !store.is_live(child) {
            continue;
        }
        if node_has_backdrop_filter(store, child) || has_backdrop_descendant(store, child, depth + 1) {
            return true;
        }
    }
    false
}

fn collect_frontier(
    store: &NodeStore,
    node: NodeId,
    depth: usize,
    acc_factor: f32,
    plan: &mut BackdropOpacityPlan,
) {
    if depth >= MAX_WALK_DEPTH {
        let own = authored_opacity(store, node);
        plan.targets.push((node, own * acc_factor));
        plan.target_own.push(own);
        return;
    }
    for &child in store.children(node) {
        if !store.is_live(child) {
            continue;
        }
        if node_has_backdrop_filter(store, child) || !has_backdrop_descendant(store, child, depth + 1) {
            let own = authored_opacity(store, child);
            plan.targets.push((child, own * acc_factor));
            plan.target_own.push(own);
            continue;
        }
        if let Some(colors) = routable_wrapper_colors(store, child) {
            let child_op = authored_opacity(store, child);
            plan.wrappers.push(child);
            if child_op < 1.0 - 1e-4 {
                plan.wrapper_opacities.push((child, child_op));
            }
            if let Some(wc) = colors {
                plan.wrapper_colors.push(wc);
            }
            collect_frontier(store, child, depth + 1, acc_factor * child_op, plan);
        } else {
            let own = authored_opacity(store, child);
            plan.targets.push((child, own * acc_factor));
            plan.target_own.push(own);
        }
    }
}

/// Computes the backdrop-safe opacity routing plan for a fading ancestor `root`.
///
/// Returns `None` when:
/// - No `Visual::backdrop_filter` or registered backdrop plugin is active anywhere (2-instruction fast path),
/// - `root` itself is already a backdrop surface (fading `root` directly keeps its blur live),
/// - `root` has no backdrop-filter descendants, or
/// - `root` paints non-decomposable own chrome (text, own-paint plugin, gradient, shadow, filter,
///   mask, clip-path, border-shape, dash-pattern, concentric corners, blend mode, or isolation).
pub fn plan_backdrop_opacity_route(store: &NodeStore, root: NodeId) -> Option<BackdropOpacityPlan> {
    if !nativeview_tables::usage::filter_used() && !has_registered_backdrop_probes() {
        return None;
    }
    if !store.is_live(root) || node_has_backdrop_filter(store, root) {
        return None;
    }
    if !has_backdrop_descendant(store, root, 0) {
        return None;
    }
    let root_colors = routable_wrapper_colors(store, root)?;
    let mut plan = BackdropOpacityPlan::default();
    plan.wrappers.push(root);
    if let Some(wc) = root_colors {
        plan.wrapper_colors.push(wc);
    }
    collect_frontier(store, root, 0, 1.0, &mut plan);
    (!plan.targets.is_empty()).then_some(plan)
}

#[cfg(test)]
mod tests {
    use nativeview_abi::ColorRgba;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
    use nativeview_tables::filter::{Filter, FilterList, FilterListRes};
    use nativeview_tables::shape::{BoxShape, BoxShapeRes};
    use nativeview_tables::tables::{
        BlendMode, BoxBorders, CornerRadiusMode, DashPattern, Isolation, TextContent, Visual,
    };

    use super::*;

    fn blur_res() -> FilterListRes {
        FilterListRes(FilterList::from_slice(&[Filter::Blur(12.0)]))
    }

    #[test]
    fn frontier_routes_opacity_to_backdrop_descendant_and_siblings_skipping_transparent_wrappers() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let root = tx.create();
        let mid = tx.create();
        let glass = tx.create();
        let glass_child = tx.create();
        let sibling = tx.create();
        tx.set_children(NodeId::ROOT, &[root]);
        tx.set_children(root, &[mid, sibling]);
        tx.set_children(mid, &[glass]);
        tx.set_children(glass, &[glass_child]);
        let blur = blur_res();
        tx.edit::<Visual>(glass).backdrop_filter(Some(&blur)).opacity(0.8);
        tx.edit::<Visual>(sibling).opacity(0.5);
        tx.commit_into(&mut ChangeSet::default());

        let plan = plan_backdrop_opacity_route(&store, root).expect("backdrop route");
        assert_eq!(plan.wrappers, vec![root, mid]);
        assert_eq!(plan.targets, vec![(glass, 0.8), (sibling, 0.5)]);
        assert_eq!(plan.target_own, vec![0.8, 0.5]);
        assert!(plan.wrapper_colors.is_empty());
        assert!(plan.wrapper_opacities.is_empty());
        assert!(plan_backdrop_opacity_route(&store, glass).is_none());
        assert!(plan_backdrop_opacity_route(&store, sibling).is_none());
    }

    #[test]
    fn intermediate_faded_wrapper_propagates_factor_and_records_wrapper_opacity() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let outer = tx.create();
        let mid = tx.create();
        let glass = tx.create();
        tx.set_children(NodeId::ROOT, &[outer]);
        tx.set_children(outer, &[mid]);
        tx.set_children(mid, &[glass]);
        let blur = blur_res();
        tx.edit::<Visual>(mid).opacity(0.5);
        tx.edit::<Visual>(glass).backdrop_filter(Some(&blur)).opacity(0.8);
        tx.commit_into(&mut ChangeSet::default());

        let plan = plan_backdrop_opacity_route(&store, outer).expect("outer route");
        assert_eq!(plan.wrappers, vec![outer, mid]);
        assert_eq!(plan.wrapper_opacities, vec![(mid, 0.5)]);
        assert_eq!(plan.targets, vec![(glass, 0.4)]);
        assert_eq!(plan.target_own, vec![0.8]);
    }

    #[test]
    fn rejects_non_decomposable_wrapper_chrome() {
        let mut store = NodeStore::new();
        let blur = blur_res();
        let shape = BoxShapeRes(BoxShape::Capsule);
        let mut dashed = BoxBorders::default();
        dashed.set_dash(DashPattern::new(4.0, 2.0));

        let mut make_case = |configure: &dyn Fn(&mut nativeview_store::Transaction<'_>, NodeId)| -> NodeId {
            let mut tx = store.tx();
            let wrap = tx.create();
            let glass = tx.create();
            tx.set_children(wrap, &[glass]);
            tx.edit::<Visual>(glass).backdrop_filter(Some(&blur));
            configure(&mut tx, wrap);
            tx.commit_into(&mut ChangeSet::default());
            wrap
        };

        let w_border_shape = make_case(&|tx, n| { tx.edit::<Visual>(n).border_shape(Some(&shape)); });
        let w_clip_path = make_case(&|tx, n| { tx.edit::<Visual>(n).clip_path(Some(&shape)); });
        let w_dash = make_case(&|tx, n| { tx.edit::<Visual>(n).box_borders(Some(&dashed)); });
        let w_concentric = make_case(&|tx, n| { tx.edit::<Visual>(n).corner_radius_mode(CornerRadiusMode::Concentric); });
        let w_blend = make_case(&|tx, n| { tx.edit::<Visual>(n).mix_blend_mode(BlendMode::Multiply); });
        let w_isolate = make_case(&|tx, n| { tx.edit::<Visual>(n).isolation(Isolation::Isolate); });
        let w_text = make_case(&|tx, n| { tx.edit::<TextContent>(n).text("Own text"); });

        for (label, node) in [
            ("border_shape", w_border_shape),
            ("clip_path", w_clip_path),
            ("dash_pattern", w_dash),
            ("concentric", w_concentric),
            ("mix_blend_mode", w_blend),
            ("isolation", w_isolate),
            ("text", w_text),
        ] {
            assert!(
                plan_backdrop_opacity_route(&store, node).is_none(),
                "wrapper with {label} must not be decomposed"
            );
        }
    }

    #[test]
    fn solid_scrim_wrapper_records_color_fade() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let scrim = tx.create();
        let glass = tx.create();
        tx.set_children(NodeId::ROOT, &[scrim]);
        tx.set_children(scrim, &[glass]);
        let blur = blur_res();
        tx.edit::<Visual>(scrim).background(Rgba::new(15, 23, 42, 140));
        tx.edit::<Visual>(glass).backdrop_filter(Some(&blur));
        tx.commit_into(&mut ChangeSet::default());

        let plan = plan_backdrop_opacity_route(&store, scrim).expect("scrim route");
        assert_eq!(plan.targets, vec![(glass, 1.0)]);
        assert_eq!(plan.wrapper_colors.len(), 1);
        assert_eq!(plan.wrapper_colors[0].background, Some(ColorRgba::rgba(15, 23, 42, 140)));
        assert_eq!(scale_color_alpha(ColorRgba::rgba(15, 23, 42, 140), 0.5), ColorRgba::rgba(15, 23, 42, 70));
    }
}
