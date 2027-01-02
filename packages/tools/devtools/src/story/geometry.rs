//! Effective visibility tree and geometric break detectors (line-wrap jumps, sweep-line sibling
//! overlaps with `Display::Contents` flattening, per-axis clipping/overflow with exact Taffy box
//! edges and intentional ellipsis exemptions).

use std::collections::BTreeMap;

use nativeview_abi::NodeId;
use nativeview_engine::semantics::SemanticStyleOracle;
use nativeview_engine::{LayoutRect, Viewport};
use nativeview_layout::{
    LaidOutScene, LayoutWarningFlags, ResolvedTextStyle, ResponsivePatches, StoreLayoutEngine,
    StyleCascade, compute_layout_warnings, resolve_fallback_box_edges, resolve_inherited_text,
};
use nativeview_store::{MAX_TREE_DEPTH, NodeStore};
use nativeview_tables::tables::{
    Accessibility, Interaction, Overflow, PointerEvents, Position, Scroll, TextContent,
    TextOverflow, Typography, Visual, resolve_inherited_text_overflow,
};
use nativeview_view::ReactiveSurface;

use super::audit::{
    FindingKey, FindingSample, is_stage_wrapper, node_origin_place, node_test_id,
};
use super::{BreakRulerConfig, FindingKind, FindingSeverity};

/// Effective inherited visibility and interactivity flags computed top-down in one pass.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct NodeVisState {
    pub(super) vis_hidden: bool,
    pub(super) zero_opacity: bool,
    pub(super) inert: bool,
    pub(super) aria_hidden: bool,
    pub(super) pe_none: bool,
}

impl NodeVisState {
    /// `true` when the node paints visually (`visibility: visible` and effective `opacity > 0`).
    #[inline]
    pub(super) const fn is_painted(self) -> bool {
        !self.vis_hidden && !self.zero_opacity
    }

    /// `true` when the node can receive pointer/assistive interaction.
    #[inline]
    pub(super) const fn is_hit_interactive(self) -> bool {
        self.is_painted() && !self.inert && !self.aria_hidden && !self.pe_none
    }
}

/// Top-down reachable tree snapshot excluding `display: none` and closed overlay subtrees.
pub(super) struct EffectiveTree {
    nodes: Vec<(NodeId, NodeVisState)>,
    index: BTreeMap<NodeId, NodeVisState>,
}

impl EffectiveTree {
    /// Walks `store` from `NodeId::ROOT`, pruning `display: none` and closed overlay subtrees
    /// while propagating CSS `Visibility::resolve`, `opacity <= 0.0`, `inert`, `aria-hidden`, and
    /// `pointer-events: none` through `styles`.
    pub(super) fn collect(store: &NodeStore, styles: &dyn SemanticStyleOracle) -> Self {
        let mut nodes = Vec::new();
        let mut index = BTreeMap::new();
        if store.is_live(NodeId::ROOT) {
            walk_effective(
                store,
                styles,
                NodeId::ROOT,
                0,
                NodeVisState::default(),
                &mut nodes,
                &mut index,
            );
        }
        Self { nodes, index }
    }

    #[inline]
    pub(super) fn nodes(&self) -> &[(NodeId, NodeVisState)] {
        &self.nodes
    }

    #[inline]
    pub(super) fn state_of(&self, id: NodeId) -> Option<NodeVisState> {
        self.index.get(&id).copied()
    }
}

fn walk_effective(
    store: &NodeStore,
    styles: &dyn SemanticStyleOracle,
    id: NodeId,
    depth: usize,
    parent: NodeVisState,
    out: &mut Vec<(NodeId, NodeVisState)>,
    index: &mut BTreeMap<NodeId, NodeVisState>,
) {
    if depth > MAX_TREE_DEPTH || !store.is_live(id) || styles.is_display_none(store, id) {
        return;
    }

    let vis_hidden = styles.visibility(store, id).resolve(parent.vis_hidden);
    let zero_opacity = parent.zero_opacity || styles.opacity(store, id) <= 0.0;
    let inter = store.try_row::<Interaction>(id);
    let inert = parent.inert || inter.as_ref().is_some_and(|i| i.inert());
    let pe_none = inter
        .as_ref()
        .and_then(|i| i.pointer_events())
        .map_or(parent.pe_none, |pe| pe == PointerEvents::None);
    let aria_hidden =
        parent.aria_hidden || store.try_row::<Accessibility>(id).is_some_and(|a| a.hidden());

    let state = NodeVisState {
        vis_hidden,
        zero_opacity,
        inert,
        aria_hidden,
        pe_none,
    };
    out.push((id, state));
    index.insert(id, state);

    for &child in store.children(id) {
        walk_effective(store, styles, child, depth + 1, state, out, index);
    }
}

/// Widest-visible typography baseline recorded per text node during a descending width sweep.
#[derive(Debug, Clone, Copy)]
pub(super) struct TextBaseline {
    height: f32,
    lines: u32,
    font_size: f32,
    line_height_px: f32,
}

fn resolved_text_metrics(store: &NodeStore, id: NodeId) -> (f32, f32) {
    let mut chain = Vec::new();
    let mut cur = Some(id);
    for _ in 0..MAX_TREE_DEPTH {
        let Some(n) = cur else { break };
        chain.push(n);
        cur = store.parent(n).filter(|&p| !p.is_null() && p != n);
    }
    let mut style = ResolvedTextStyle::default();
    for &n in chain.iter().rev() {
        style = resolve_inherited_text(store, n, style);
    }
    let font_size = if style.font_size.is_finite() && style.font_size > 0.0 {
        style.font_size
    } else {
        16.0
    };
    let lh = style.line_height;
    let line_height_px = if lh.is_auto() {
        font_size * 1.2
    } else if lh.is_points() && lh.value().is_finite() && lh.value() > 0.0 {
        lh.value()
    } else if lh.is_percent() && lh.value().is_finite() && lh.value() > 0.0 {
        font_size * (lh.value() / 100.0)
    } else {
        font_size * 1.2
    };
    (font_size, line_height_px.max(1.0))
}

fn estimated_line_count(height: f32, line_height_px: f32) -> u32 {
    if !height.is_finite() || height <= 0.0 {
        return 1;
    }
    (height / line_height_px).round().max(1.0) as u32
}

/// Detects genuine line-count growth relative to the widest width at which each text node was
/// visible (requiring unchanged `font_size`/`line_height` so responsive typography scaling does
/// not false-positive).
pub(super) fn detect_line_wraps<E: StoreLayoutEngine>(
    surface: &ReactiveSurface,
    scene: &LaidOutScene<E>,
    tree: &EffectiveTree,
    cfg: &BreakRulerConfig,
    baselines: &mut BTreeMap<NodeId, TextBaseline>,
    hits: &mut BTreeMap<FindingKey, FindingSample>,
) {
    let store = surface.store();
    for &(id, vis) in tree.nodes() {
        if !vis.is_painted() {
            continue;
        }
        let Some(txt) = store.try_row::<TextContent>(id) else {
            continue;
        };
        if txt.text().trim().is_empty() {
            continue;
        }
        let Some(rect) = scene.layout_of(id) else {
            continue;
        };
        if rect.height <= 0.0 {
            continue;
        }
        let (font_size, line_height_px) = resolved_text_metrics(store, id);
        let cur_lines = estimated_line_count(rect.height, line_height_px);
        let entry = baselines.entry(id).or_insert(TextBaseline {
            height: rect.height,
            lines: cur_lines,
            font_size,
            line_height_px,
        });
        // Intentional responsive `font_size` / `line_height` change resets the typography baseline.
        if (entry.font_size - font_size).abs() > 0.05
            || (entry.line_height_px - line_height_px).abs() > 0.05
        {
            *entry = TextBaseline {
                height: rect.height,
                lines: cur_lines,
                font_size,
                line_height_px,
            };
            continue;
        }
        let min_jump = cfg.wrap_epsilon_px.max(0.5 * font_size);
        if cur_lines > entry.lines && rect.height > entry.height + min_jump {
            let key = FindingKey {
                kind: FindingKind::LineWrapJump,
                node_id: id.raw(),
                related_node_id: 0,
                sub_key: 0,
            };
            hits.entry(key).or_insert_with(|| FindingSample {
                severity: FindingSeverity::Warning,
                test_id: node_test_id(store, id),
                origin: node_origin_place(surface, id),
                message: format!(
                    "text wrapped from {} line(s) ({:.1}px) to {} line(s) ({:.1}px)",
                    entry.lines, entry.height, cur_lines, rect.height
                ),
            });
        }
    }
}

/// Sweep-line O(N log N + K) sibling overlap detector flattening `Display::Contents` wrappers
/// and excluding out-of-flow/sticky (`Absolute`, `Fixed`, `Sticky`) boxes.
pub(super) fn detect_sibling_overlaps<E: StoreLayoutEngine>(
    surface: &ReactiveSurface,
    scene: &LaidOutScene<E>,
    tree: &EffectiveTree,
    cfg: &BreakRulerConfig,
    hits: &mut BTreeMap<FindingKey, FindingSample>,
) {
    let store = surface.store();
    let cascade = scene.style_cascade();
    let eps = cfg.overlap_epsilon_px;
    let mut flow_children: Vec<(NodeId, LayoutRect)> = Vec::new();

    for &(parent, parent_vis) in tree.nodes() {
        if !parent_vis.is_painted() {
            continue;
        }
        if cascade.is_display_contents(store, parent) {
            continue;
        }
        flow_children.clear();
        collect_flow_siblings(store, scene, &cascade, tree, parent, eps, 0, &mut flow_children);
        if flow_children.len() < 2 {
            continue;
        }
        flow_children.sort_by(|(_, a), (_, b)| a.x.total_cmp(&b.x));

        for i in 0..flow_children.len() {
            let (a_id, a) = flow_children[i];
            let a_right = a.x + a.width;
            for &(b_id, b) in &flow_children[i + 1..] {
                if b.x >= a_right - eps {
                    break;
                }
                let ix = a_right.min(b.x + b.width) - a.x.max(b.x);
                let iy = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
                if ix > eps && iy > eps {
                    let (lo, hi) = if a_id.raw() <= b_id.raw() {
                        (a_id, b_id)
                    } else {
                        (b_id, a_id)
                    };
                    let key = FindingKey {
                        kind: FindingKind::SiblingOverlap,
                        node_id: lo.raw(),
                        related_node_id: hi.raw(),
                        sub_key: 0,
                    };
                    hits.entry(key).or_insert_with(|| FindingSample {
                        severity: FindingSeverity::Error,
                        test_id: node_test_id(store, lo),
                        origin: node_origin_place(surface, lo),
                        message: format!(
                            "siblings #{} and #{} overlap by {:.1}×{:.1}px",
                            lo.raw(),
                            hi.raw(),
                            ix,
                            iy
                        ),
                    });
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_flow_siblings<E: StoreLayoutEngine, R: ResponsivePatches + ?Sized>(
    store: &NodeStore,
    scene: &LaidOutScene<E>,
    cascade: &StyleCascade<'_, R>,
    tree: &EffectiveTree,
    parent: NodeId,
    eps: f32,
    depth: usize,
    out: &mut Vec<(NodeId, LayoutRect)>,
) {
    if depth > 16 {
        return;
    }
    for &child in store.children(parent) {
        let Some(vis) = tree.state_of(child) else {
            continue;
        };
        let eff = cascade.effective_box(store, child);
        if eff.is_contents() {
            collect_flow_siblings(store, scene, cascade, tree, child, eps, depth + 1, out);
            continue;
        }
        if !vis.is_painted() {
            continue;
        }
        if matches!(eff.position, Position::Absolute | Position::Fixed | Position::Sticky) {
            continue;
        }
        if let Some(r) = scene.visual_rect_of(store, child).or_else(|| scene.layout_of(child))
            && r.width > eps
            && r.height > eps
        {
            out.push((child, r));
        }
    }
}

fn ancestor_overflow_axes<R: ResponsivePatches + ?Sized>(
    store: &NodeStore,
    cascade: &StyleCascade<'_, R>,
    anc: NodeId,
) -> (Overflow, Overflow) {
    let mut axes = store.try_row::<Scroll>(anc).map(|s| s.axes());
    let (mut ox, mut oy) = store.try_row::<Visual>(anc).map_or(
        (Overflow::Visible, Overflow::Visible),
        |v| (v.overflow_x(), v.overflow_y()),
    );
    cascade.visit(store, anc, |_, pv| {
        if let Some(a) = pv.get_prop(Scroll::AXES) {
            axes = Some(a);
        }
        if let Some(x) = pv.get_prop(Visual::OVERFLOW_X) {
            ox = x;
        }
        if let Some(y) = pv.get_prop(Visual::OVERFLOW_Y) {
            oy = y;
        }
    });
    if let Some(a) = axes {
        return a.to_overflow();
    }
    (ox, oy)
}

fn has_intentional_text_truncation(store: &NodeStore, id: NodeId) -> bool {
    let is_text_related = store.has::<TextContent>(id)
        || store
            .children(id)
            .iter()
            .any(|&c| store.has::<TextContent>(c));
    if !is_text_related {
        return false;
    }
    let mut cur = Some(id);
    for _ in 0..MAX_TREE_DEPTH {
        let Some(n) = cur else { break };
        if let Some(typo) = store.try_row::<Typography>(n) {
            if typo.max_lines().is_some() {
                return true;
            }
            if typo.is_text_overflow_explicit()
                && matches!(
                    typo.text_overflow(),
                    TextOverflow::Ellipsis | TextOverflow::Token
                )
            {
                return true;
            }
        }
        cur = store.parent(n).filter(|&p| !p.is_null() && p != n);
    }
    let (mode, token) = resolve_inherited_text_overflow(store, id);
    matches!(mode, TextOverflow::Token) && !token.is_empty()
}

/// Detects clipping against non-scrollable `overflow: hidden/clip` ancestors (tracking scrollable
/// containment independently per X/Y axis), viewport horizontal overflow, and self-clipping
/// `OVERFLOW_CLIP` using real Taffy-captured `ResolvedBoxEdges`.
pub(super) fn detect_clipping_and_overflow<E: StoreLayoutEngine>(
    surface: &ReactiveSurface,
    scene: &LaidOutScene<E>,
    tree: &EffectiveTree,
    viewport: Viewport,
    cfg: &BreakRulerConfig,
    hits: &mut BTreeMap<FindingKey, FindingSample>,
) {
    let store = surface.store();
    let cascade = scene.style_cascade();
    let eps = cfg.clip_epsilon_px;

    for &(id, vis_state) in tree.nodes() {
        if is_stage_wrapper(store, id) || !vis_state.is_painted() {
            continue;
        }
        let Some(layout_rect) = scene.layout_of(id) else {
            continue;
        };
        let visual_rect = scene.visual_rect_of(store, id).unwrap_or(layout_rect);
        if visual_rect.width <= eps || visual_rect.height <= eps {
            continue;
        }
        let intentional_ellipsis = has_intentional_text_truncation(store, id);

        // 1. Check per-axis clipping against non-scrollable ancestors.
        let mut cur = store.parent(id);
        let mut inside_scrollable_x = false;
        let mut inside_scrollable_y = false;
        let mut clipped_x_by_ancestor = false;
        for _ in 0..MAX_TREE_DEPTH {
            let Some(anc) = cur else { break };
            if anc.is_null() {
                break;
            }
            let (ox, oy) = ancestor_overflow_axes(store, &cascade, anc);
            let scroll_x = ox.is_scrollable();
            let scroll_y = oy.is_scrollable();
            let clip_x = !inside_scrollable_x && !scroll_x && ox.clips();
            let clip_y = !inside_scrollable_y && !scroll_y && oy.clips();

            if !intentional_ellipsis
                && (clip_x || clip_y)
                && let Some(anc_layout) = scene.layout_of(anc)
            {
                let anc_vis = scene.visual_rect_of(store, anc).unwrap_or(anc_layout);
                let edges = scene
                    .layout_engine()
                    .box_edges_of(anc)
                    .unwrap_or_else(|| resolve_fallback_box_edges(store, anc, anc_layout));
                let clip_box = edges.padding_box(anc_vis);
                let out_x = clip_x
                    && (visual_rect.x < clip_box.x - eps
                        || visual_rect.x + visual_rect.width > clip_box.x + clip_box.width + eps);
                let out_y = clip_y
                    && (visual_rect.y < clip_box.y - eps
                        || visual_rect.y + visual_rect.height > clip_box.y + clip_box.height + eps);
                if out_x || out_y {
                    if out_x {
                        clipped_x_by_ancestor = true;
                    }
                    let key = FindingKey {
                        kind: FindingKind::ContentClipping,
                        node_id: id.raw(),
                        related_node_id: anc.raw(),
                        sub_key: 0,
                    };
                    hits.entry(key).or_insert_with(|| FindingSample {
                        severity: FindingSeverity::Error,
                        test_id: node_test_id(store, id),
                        origin: node_origin_place(surface, id),
                        message: format!(
                            "node #{} ({:.1}..{:.1} × {:.1}..{:.1}) is clipped by ancestor #{} ({:.1}..{:.1} × {:.1}..{:.1})",
                            id.raw(),
                            visual_rect.x,
                            visual_rect.x + visual_rect.width,
                            visual_rect.y,
                            visual_rect.y + visual_rect.height,
                            anc.raw(),
                            clip_box.x,
                            clip_box.x + clip_box.width,
                            clip_box.y,
                            clip_box.y + clip_box.height
                        ),
                    });
                    break;
                }
            }
            if scroll_x {
                inside_scrollable_x = true;
            }
            if scroll_y {
                inside_scrollable_y = true;
            }
            if inside_scrollable_x && inside_scrollable_y {
                break;
            }
            cur = store.parent(anc).filter(|&p| p != anc);
        }

        // 2. Check horizontal overflow outside viewport width when not enclosed by a horizontal
        //    scroll view and not already clipped by an ancestor.
        if !intentional_ellipsis
            && !clipped_x_by_ancestor
            && !inside_scrollable_x
            && (visual_rect.x < -eps || visual_rect.x + visual_rect.width > viewport.width + eps)
        {
            let key = FindingKey {
                kind: FindingKind::ContentClipping,
                node_id: id.raw(),
                related_node_id: 0,
                sub_key: 0,
            };
            hits.entry(key).or_insert_with(|| FindingSample {
                severity: FindingSeverity::Error,
                test_id: node_test_id(store, id),
                origin: node_origin_place(surface, id),
                message: format!(
                    "node #{} overflows viewport width {:.0}px (x={:.1}, right={:.1})",
                    id.raw(),
                    viewport.width,
                    visual_rect.x,
                    visual_rect.x + visual_rect.width
                ),
            });
        }

        // 3. Check `LayoutWarningFlags::OVERFLOW_CLIP` for self-clipped boxes using captured
        //    Taffy `ResolvedBoxEdges` (with fallback edges only when the engine omits them).
        if !intentional_ellipsis {
            let (ox, oy) = ancestor_overflow_axes(store, &cascade, id);
            let is_scroll = ox.is_scrollable() || oy.is_scrollable();
            let clips = ox.clips() || oy.clips();
            if clips && !is_scroll {
                let edges = scene
                    .layout_engine()
                    .box_edges_of(id)
                    .unwrap_or_else(|| resolve_fallback_box_edges(store, id, layout_rect));
                let flags = compute_layout_warnings(
                    store,
                    id,
                    layout_rect,
                    visual_rect,
                    edges,
                    viewport,
                    clips,
                    is_scroll,
                );
                if flags.contains(LayoutWarningFlags::OVERFLOW_CLIP) {
                    let key = FindingKey {
                        kind: FindingKind::ContentClipping,
                        node_id: id.raw(),
                        related_node_id: 0,
                        sub_key: 1,
                    };
                    hits.entry(key).or_insert_with(|| FindingSample {
                        severity: FindingSeverity::Error,
                        test_id: node_test_id(store, id),
                        origin: node_origin_place(surface, id),
                        message: format!(
                            "node #{} clips its own overflowing content ({:.1}×{:.1}px inside {:.1}×{:.1}px)",
                            id.raw(),
                            edges.content_w,
                            edges.content_h,
                            layout_rect.width,
                            layout_rect.height
                        ),
                    });
                }
            }
        }
    }
}
