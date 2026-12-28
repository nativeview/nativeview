//! Generic one-pass upload trait ([`Scene2DTarget`]) and optional `feature = "graph-layout"`
//! adapter for uploading `nativeview_graph_layout::OverviewLayout` / `FocusLayout` directly
//! into [`GpuScene2D`].

use crate::labels::LabelInstance;
use crate::primitives::{CircleInstance, EdgeInstance, RoundedRectInstance};
use crate::scene::GpuScene2D;

/// Domain-agnostic sink trait implemented by [`GpuScene2D`] so external layout engines can stream
/// circles, rounded rectangles, Bézier edges, and labels in a single pass without coupling to `wgpu`.
pub trait Scene2DTarget {
    /// Clears existing geometry and preallocates space for the incoming primitive counts.
    fn reset_scene(&mut self, circles: usize, rects: usize, edges: usize);
    /// Appends one [`CircleInstance`] to the scene.
    fn add_circle(&mut self, circle: CircleInstance);
    /// Appends one [`RoundedRectInstance`] to the scene.
    fn add_rounded_rect(&mut self, rect: RoundedRectInstance);
    /// Appends one [`EdgeInstance`] to the scene.
    fn add_edge(&mut self, edge: EdgeInstance);
    /// Appends one optional [`LabelInstance`] to the scene (no-op by default).
    fn add_label(&mut self, label: LabelInstance) {
        let _ = label;
    }
}

impl Scene2DTarget for GpuScene2D {
    fn reset_scene(&mut self, circles: usize, rects: usize, edges: usize) {
        self.clear();
        self.reserve(circles, rects, edges);
    }

    fn add_circle(&mut self, circle: CircleInstance) {
        let _ = self.push_circle(circle);
    }

    fn add_rounded_rect(&mut self, rect: RoundedRectInstance) {
        let _ = self.push_rounded_rect(rect);
    }

    fn add_edge(&mut self, edge: EdgeInstance) {
        let _ = self.push_edge(edge);
    }

    fn add_label(&mut self, label: LabelInstance) {
        let _ = self.push_label(label);
    }
}

/// Computes the quadratic Bezier control point midway between `p0` and `p2` offset
/// perpendicularly by `bend`.
#[inline]
#[must_use]
pub fn curved_control(p0: [f32; 2], p2: [f32; 2], bend: f32) -> [f32; 2] {
    let dx = p2[0] - p0[0];
    let dy = p2[1] - p0[1];
    let mid_x = 0.5 * (p0[0] + p2[0]);
    let mid_y = 0.5 * (p0[1] + p2[1]);
    [mid_x - dy * bend, mid_y + dx * bend]
}

/// Optional adapter bridging `nativeview-graph-layout` into any [`Scene2DTarget`].
#[cfg(feature = "graph-layout")]
pub mod graph_layout {
    use nativeview_graph_layout::{Bundle, FocusLayout, Forest, Graph, OverviewLayout};

    pub use super::curved_control;
    use super::Scene2DTarget;
    use crate::labels::{LabelAnchor, LabelInstance};
    use crate::primitives::{CircleInstance, ColorRgba32, EdgeInstance, PrimitiveId};

    /// Visual styling parameters for uploading an [`OverviewLayout`].
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct OverviewStyle {
        /// Fill color for leaf nodes.
        pub leaf_fill: ColorRgba32,
        /// Stroke color for leaf nodes.
        pub leaf_stroke: ColorRgba32,
        /// Stroke width in world units for leaf nodes.
        pub leaf_stroke_width: f32,
        /// Translucent fill color for parent cluster circles.
        pub cluster_fill: ColorRgba32,
        /// Perimeter stroke color for parent cluster circles.
        pub cluster_stroke: ColorRgba32,
        /// Perimeter stroke width for parent cluster circles.
        pub cluster_stroke_width: f32,
        /// Stroke color for inter-cluster edge bundles and edges.
        pub edge_color: ColorRgba32,
        /// Base edge thickness in world units.
        pub edge_width: f32,
        /// Base edge opacity in `0.0..=1.0`.
        pub edge_opacity: f32,
        /// Fractional perpendicular curvature offset for quadratic Bézier edges.
        pub curve_bend: f32,
        /// Foreground text color for node and cluster labels.
        pub label_color: ColorRgba32,
        /// Screen-pixel font size for leaf node labels.
        pub label_font_size_px: f32,
        /// Screen-pixel font size for cluster header labels.
        pub cluster_label_font_size_px: f32,
    }

    impl Default for OverviewStyle {
        fn default() -> Self {
            Self {
                leaf_fill: ColorRgba32::from_hex(0x4F8EF7, 1.0),
                leaf_stroke: ColorRgba32::from_hex(0xB8D4FF, 0.85),
                leaf_stroke_width: 0.12,
                cluster_fill: ColorRgba32::from_hex(0x1E2636, 0.35),
                cluster_stroke: ColorRgba32::from_hex(0x52658A, 0.7),
                cluster_stroke_width: 0.25,
                edge_color: ColorRgba32::from_hex(0x8FA7D6, 1.0),
                edge_width: 0.2,
                edge_opacity: 0.45,
                curve_bend: 0.14,
                label_color: ColorRgba32::from_hex(0xE2E8F0, 1.0),
                label_font_size_px: 12.0,
                cluster_label_font_size_px: 14.0,
            }
        }
    }

    /// Visual styling parameters for uploading a [`FocusLayout`].
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct FocusStyle {
        /// Accent fill color for the focal node.
        pub focus_fill: ColorRgba32,
        /// Fill color for non-focal neighbourhood nodes.
        pub node_fill: ColorRgba32,
        /// Stroke color for neighbourhood nodes.
        pub node_stroke: ColorRgba32,
        /// Stroke width in world units for neighbourhood nodes.
        pub node_stroke_width: f32,
        /// Stroke color for routed focus edges.
        pub edge_color: ColorRgba32,
        /// Stroke width in world units for routed focus edges.
        pub edge_width: f32,
        /// Base opacity for routed focus edges.
        pub edge_opacity: f32,
        /// Foreground text color for node labels.
        pub label_color: ColorRgba32,
        /// Screen-pixel font size for focus node labels.
        pub label_font_size_px: f32,
    }

    impl Default for FocusStyle {
        fn default() -> Self {
            Self {
                focus_fill: ColorRgba32::from_hex(0xF59E0B, 1.0),
                node_fill: ColorRgba32::from_hex(0x3B82F6, 1.0),
                node_stroke: ColorRgba32::from_hex(0xDBEAFE, 0.9),
                node_stroke_width: 0.14,
                edge_color: ColorRgba32::from_hex(0x94A3B8, 1.0),
                edge_width: 0.18,
                edge_opacity: 0.75,
                label_color: ColorRgba32::from_hex(0xF8FAFC, 1.0),
                label_font_size_px: 12.0,
            }
        }
    }

    /// Uploads a full [`OverviewLayout`] (cluster rings, leaf nodes, and either cluster LOD
    /// `bundles` or raw graph edges) into `target` in one pass.
    pub fn upload_overview_layout(
        target: &mut impl Scene2DTarget,
        graph: &Graph,
        forest: &Forest,
        layout: &OverviewLayout,
        bundles: Option<&[Bundle]>,
        style: &OverviewStyle,
    ) {
        upload_overview_layout_with_labels(target, graph, forest, layout, bundles, style, None);
    }

    /// Uploads an [`OverviewLayout`] plus optional per-node display labels (indexed by node index).
    pub fn upload_overview_layout_with_labels(
        target: &mut impl Scene2DTarget,
        graph: &Graph,
        forest: &Forest,
        layout: &OverviewLayout,
        bundles: Option<&[Bundle]>,
        style: &OverviewStyle,
        node_labels: Option<&[&str]>,
    ) {
        let n = layout.pos.len().min(layout.radius.len()).min(forest.len());
        let edge_est = bundles.map_or_else(|| graph.edge_count(), <[Bundle]>::len);
        target.reset_scene(n, 0, edge_est);

        if let Some(bundle_list) = bundles {
            for (idx, b) in bundle_list.iter().enumerate() {
                let (a, c) = (b.from.index(), b.to.index());
                if a >= n || c >= n {
                    continue;
                }
                let p0 = [layout.pos[a].x, layout.pos[a].y];
                let p2 = [layout.pos[c].x, layout.pos[c].y];
                let p1 = curved_control(p0, p2, style.curve_bend);
                let width = style.edge_width * (1.0 + (b.count as f32).ln().max(0.0) * 0.5);
                let opacity = (style.edge_opacity * (1.0 + (b.count as f32).ln() * 0.25)).min(0.95);
                target.add_edge(EdgeInstance::quad_bezier(
                    PrimitiveId(idx as u32),
                    p0,
                    p1,
                    p2,
                    width,
                    style.edge_color,
                    opacity,
                ));
            }
        } else {
            for (edge_idx, e) in graph.edges() {
                let (a, c) = (e.from.index(), e.to.index());
                if a >= n || c >= n {
                    continue;
                }
                let p0 = [layout.pos[a].x, layout.pos[a].y];
                let p2 = [layout.pos[c].x, layout.pos[c].y];
                let p1 = curved_control(p0, p2, style.curve_bend);
                target.add_edge(EdgeInstance::quad_bezier(
                    PrimitiveId(edge_idx.raw()),
                    p0,
                    p1,
                    p2,
                    style.edge_width,
                    style.edge_color,
                    style.edge_opacity,
                ));
            }
        }

        // Paint order: clusters by depth (a nested cluster over its parent), every leaf over all
        // clusters. Emitting in that order keeps the scene's painter-ordered insert an append.
        let is_cluster = |i: usize| !forest.children[i].is_empty();
        let cluster_depth_span = (0..n)
            .filter(|&i| is_cluster(i))
            .map(|i| forest.depth[i])
            .max()
            .map_or(1.0, |d| d as f32 + 1.0);
        let z_of = |i: usize| {
            if is_cluster(i) {
                forest.depth[i] as f32 / cluster_depth_span
            } else {
                1.0
            }
        };
        let mut paint_order: Vec<usize> = (0..n).collect();
        paint_order.sort_by(|&a, &b| z_of(a).total_cmp(&z_of(b)).then(a.cmp(&b)));
        for i in paint_order {
            let is_cluster = is_cluster(i);
            let p = layout.pos[i];
            let r = layout.radius[i];
            let mut circle = if is_cluster {
                CircleInstance::new(
                    PrimitiveId(i as u32),
                    [p.x, p.y],
                    r,
                    style.cluster_fill,
                    style.cluster_stroke,
                    style.cluster_stroke_width,
                )
            } else {
                CircleInstance::new(
                    PrimitiveId(i as u32),
                    [p.x, p.y],
                    r,
                    style.leaf_fill,
                    style.leaf_stroke,
                    style.leaf_stroke_width,
                )
            };
            circle.z_order = z_of(i);
            target.add_circle(circle);

            if let Some(text) = node_labels.and_then(|ls| ls.get(i)).copied()
                && !text.is_empty()
            {
                let font_size = if is_cluster {
                    style.cluster_label_font_size_px
                } else {
                    style.label_font_size_px
                };
                let lbl = LabelInstance::new(
                    PrimitiveId(i as u32),
                    [p.x, p.y],
                    text,
                    font_size,
                    style.label_color,
                )
                .with_priority(if is_cluster { 100 } else { 0 })
                .with_anchor(if is_cluster {
                    LabelAnchor::Above {
                        offset_world: r,
                        offset_px: 4.0,
                    }
                } else {
                    LabelAnchor::Below {
                        offset_world: r,
                        offset_px: 3.0,
                    }
                });
                target.add_label(lbl);
            }
        }
    }

    /// Uploads a layered [`FocusLayout`] (nodes + routed polyline edges) into `target` in one pass.
    pub fn upload_focus_layout(
        target: &mut impl Scene2DTarget,
        layout: &FocusLayout,
        style: &FocusStyle,
    ) {
        upload_focus_layout_with_labels(target, layout, style, None);
    }

    /// Uploads a layered [`FocusLayout`] plus optional per-node display labels indexed by
    /// `node_id.index()`.
    pub fn upload_focus_layout_with_labels(
        target: &mut impl Scene2DTarget,
        layout: &FocusLayout,
        style: &FocusStyle,
        node_labels: Option<&[&str]>,
    ) {
        let seg_est: usize = layout
            .edges
            .iter()
            .map(|e| e.points.len().saturating_sub(1))
            .sum();
        target.reset_scene(layout.nodes.len(), 0, seg_est);

        for edge in &layout.edges {
            if edge.points.len() == 2 {
                let p0 = [edge.points[0].x, edge.points[0].y];
                let p2 = [edge.points[1].x, edge.points[1].y];
                target.add_edge(EdgeInstance::quad_bezier(
                    PrimitiveId(edge.edge.raw()),
                    p0,
                    [0.5 * (p0[0] + p2[0]), 0.5 * (p0[1] + p2[1])],
                    p2,
                    style.edge_width,
                    style.edge_color,
                    style.edge_opacity,
                ));
            } else if edge.points.len() >= 3 {
                // Emit smooth quadratic spline segments through intermediate waypoints.
                for win in edge.points.windows(2) {
                    let p0 = [win[0].x, win[0].y];
                    let p2 = [win[1].x, win[1].y];
                    target.add_edge(EdgeInstance::quad_bezier(
                        PrimitiveId(edge.edge.raw()),
                        p0,
                        [0.5 * (p0[0] + p2[0]), 0.5 * (p0[1] + p2[1])],
                        p2,
                        style.edge_width,
                        style.edge_color,
                        style.edge_opacity,
                    ));
                }
            }
        }

        for (i, &node_id) in layout.nodes.iter().enumerate() {
            let p = layout.pos[i];
            let r = layout.radius[i];
            let fill = if node_id == layout.focus {
                style.focus_fill
            } else {
                style.node_fill
            };
            let mut c = CircleInstance::new(
                PrimitiveId(node_id.raw()),
                [p.x, p.y],
                r,
                fill,
                style.node_stroke,
                style.node_stroke_width,
            );
            c.z_order = if node_id == layout.focus { 2.0 } else { 1.0 };
            target.add_circle(c);

            if let Some(text) = node_labels.and_then(|ls| ls.get(node_id.index())).copied()
                && !text.is_empty()
            {
                let is_focus = node_id == layout.focus;
                let lbl = LabelInstance::new(
                    PrimitiveId(node_id.raw()),
                    [p.x, p.y],
                    text,
                    style.label_font_size_px,
                    style.label_color,
                )
                .with_priority(if is_focus { 1000 } else { 100 })
                .with_anchor(LabelAnchor::Below {
                    offset_world: r,
                    offset_px: 3.0,
                });
                target.add_label(lbl);
            }
        }
    }
}
