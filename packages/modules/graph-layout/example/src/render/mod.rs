//! Pure deterministic `SvgPicture` + positioned label overlay builder turning a
//! [`GraphSnapshot`] into vector graphics for Skia (`SvgSkiaSystem`) and Web (`SvgWebSystem`).

use std::collections::HashSet;

use nativeview_abi::ColorRgba;
use nativeview_graph_layout::{EdgeIndex, EdgeKind, NodeIndex, Pt};
use nativeview_svg::{circle_path, StrokeCap, SvgPicture, VectorPathCmd, VectorShape};

use crate::state::{EDGE_BRIDGE, EDGE_CONTROL, GraphSnapshot, ViewMode};

mod focus;

/// Logical viewport width in CSS pixels.
pub const VIEWPORT_WIDTH: f32 = 720.0;
/// Logical viewport height in CSS pixels.
pub const VIEWPORT_HEIGHT: f32 = 340.0;

const CLUSTER_PALETTE: [ColorRgba; 5] = [
    ColorRgba::rgb(56, 189, 248),  // Sky
    ColorRgba::rgb(52, 211, 153),  // Emerald
    ColorRgba::rgb(167, 139, 250), // Violet
    ColorRgba::rgb(251, 113, 133), // Rose
    ColorRgba::rgb(34, 211, 238),  // Cyan
];

pub(super) const ACCENT_PATH: ColorRgba = ColorRgba::rgb(251, 191, 36);
pub(super) const ACCENT_FOCUS: ColorRgba = ColorRgba::rgb(248, 250, 252);
pub(super) const ACCENT_REVERSED: ColorRgba = ColorRgba::rgb(232, 121, 249);
pub(super) const NODE_INK: ColorRgba = ColorRgba::rgb(11, 17, 32);
const GRID_COLOR: ColorRgba = ColorRgba::rgba(51, 65, 85, 65);

/// Semantic styling kind for a positioned overlay label inside the viewport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabelKind {
    Cluster,
    Layer,
    Node,
    FocusNode,
    PathNode,
}

/// Positioned text label overlaid cleanly on top of the vector SVG viewport.
#[derive(Clone, Debug, PartialEq)]
pub struct LabelOverlay {
    pub key: String,
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub kind: LabelKind,
}

/// Complete renderable frame produced from a [`GraphSnapshot`].
#[derive(Clone, Debug, PartialEq)]
pub struct RenderedGraph {
    pub picture: SvgPicture,
    pub labels: Vec<LabelOverlay>,
    pub shape_count: usize,
    pub cmd_count: usize,
}

#[derive(Clone, Copy)]
pub(super) struct ViewportTransform {
    cx: f32,
    cy: f32,
    pub(super) scale: f32,
}

impl ViewportTransform {
    pub(super) fn fit(min_x: f32, max_x: f32, min_y: f32, max_y: f32, pad_x: f32, pad_y: f32) -> Self {
        let span_x = (max_x - min_x).max(1.0);
        let span_y = (max_y - min_y).max(1.0);
        let avail_w = (VIEWPORT_WIDTH - pad_x * 2.0).max(40.0);
        let avail_h = (VIEWPORT_HEIGHT - pad_y * 2.0).max(40.0);
        Self {
            cx: (min_x + max_x) * 0.5,
            cy: (min_y + max_y) * 0.5,
            scale: (avail_w / span_x).min(avail_h / span_y),
        }
    }

    #[inline]
    pub(super) fn map(self, p: Pt) -> (f32, f32) {
        (
            (p.x - self.cx) * self.scale + VIEWPORT_WIDTH * 0.5,
            (p.y - self.cy) * self.scale + VIEWPORT_HEIGHT * 0.5,
        )
    }
}

#[inline]
pub(super) fn palette_color(slot: u8) -> ColorRgba {
    CLUSTER_PALETTE[(slot as usize) % CLUSTER_PALETTE.len()]
}

#[inline]
pub(super) fn with_alpha(c: ColorRgba, a: u8) -> ColorRgba {
    ColorRgba::rgba(c.r, c.g, c.b, a)
}

#[inline]
pub(super) fn edge_kind_color(kind: EdgeKind, alpha: u8) -> ColorRgba {
    let base = if kind == EDGE_CONTROL {
        ColorRgba::rgb(192, 132, 252)
    } else if kind == EDGE_BRIDGE {
        ColorRgba::rgb(45, 212, 191)
    } else {
        ColorRgba::rgb(96, 165, 250)
    };
    with_alpha(base, alpha)
}

pub(super) fn arrow_head_shape(
    tip: (f32, f32),
    dir: (f32, f32),
    length: f32,
    half_width: f32,
    color: ColorRgba,
) -> Option<VectorShape> {
    let norm = (dir.0 * dir.0 + dir.1 * dir.1).sqrt();
    if !norm.is_finite() || norm < 1e-4 {
        return None;
    }
    let (ux, uy) = (dir.0 / norm, dir.1 / norm);
    let (px, py) = (-uy, ux);
    let (bx, by) = (tip.0 - ux * length, tip.1 - uy * length);
    Some(VectorShape::filled(
        vec![
            VectorPathCmd::MoveTo(tip.0, tip.1),
            VectorPathCmd::LineTo(bx + px * half_width, by + py * half_width),
            VectorPathCmd::LineTo(bx - px * half_width, by - py * half_width),
            VectorPathCmd::Close,
        ],
        color,
    ))
}

fn push_background_grid(shapes: &mut Vec<VectorShape>) {
    let mut cmds = Vec::new();
    let mut x = 40.0_f32;
    while x < VIEWPORT_WIDTH {
        cmds.push(VectorPathCmd::MoveTo(x, 0.0));
        cmds.push(VectorPathCmd::LineTo(x, VIEWPORT_HEIGHT));
        x += 40.0;
    }
    let mut y = 40.0_f32;
    while y < VIEWPORT_HEIGHT {
        cmds.push(VectorPathCmd::MoveTo(0.0, y));
        cmds.push(VectorPathCmd::LineTo(VIEWPORT_WIDTH, y));
        y += 40.0;
    }
    shapes.push(VectorShape::stroked(cmds, GRID_COLOR, 1.0));
}

fn clamp_and_deoverlap_labels(labels: &mut [LabelOverlay]) {
    let mut placed: Vec<(f32, f32, f32, f32)> = Vec::with_capacity(labels.len());
    for label in labels.iter_mut() {
        let est_w = (label.text.len() as f32 * 6.4 + 12.0).clamp(28.0, 124.0);
        let est_h = if label.kind == LabelKind::Cluster { 18.0 } else { 16.0 };
        let mut x = (label.x - est_w * 0.5).clamp(6.0, VIEWPORT_WIDTH - est_w - 6.0);
        let mut y = label.y.clamp(4.0, VIEWPORT_HEIGHT - est_h - 4.0);

        for _ in 0..8 {
            let collides = placed.iter().any(|&(px, py, pw, ph)| {
                x < px + pw + 3.0 && x + est_w + 3.0 > px && y < py + ph + 2.0 && y + est_h + 2.0 > py
            });
            if !collides {
                break;
            }
            if y + est_h + 18.0 < VIEWPORT_HEIGHT - 4.0 {
                y += 16.0;
            } else if y > 22.0 {
                y -= 16.0;
            } else {
                x = (x + 20.0).clamp(6.0, VIEWPORT_WIDTH - est_w - 6.0);
                break;
            }
        }
        label.x = x;
        label.y = y;
        placed.push((x, y, est_w, est_h));
    }
}

pub(super) fn path_sets(snapshot: &GraphSnapshot) -> (HashSet<NodeIndex>, HashSet<EdgeIndex>) {
    let mut nodes = HashSet::new();
    let mut edges = HashSet::new();
    if snapshot.show_shortest_path {
        for step in &snapshot.shortest_path_steps {
            nodes.insert(step.node);
            if let Some(edge) = step.edge {
                edges.insert(edge);
            }
        }
    }
    (nodes, edges)
}

fn render_overview(
    snapshot: &GraphSnapshot,
    shapes: &mut Vec<VectorShape>,
    labels: &mut Vec<LabelOverlay>,
) {
    let pg = &snapshot.preset_graph;
    let ov = &snapshot.overview;
    let n = ov.pos.len();
    if n == 0 {
        return;
    }

    let (mut min_x, mut max_x) = (f32::INFINITY, f32::NEG_INFINITY);
    let (mut min_y, mut max_y) = (f32::INFINITY, f32::NEG_INFINITY);
    for (&p, &r) in ov.pos.iter().zip(&ov.radius) {
        min_x = min_x.min(p.x - r);
        max_x = max_x.max(p.x + r);
        min_y = min_y.min(p.y - r);
        max_y = max_y.max(p.y + r);
    }
    let xf = ViewportTransform::fit(min_x, max_x, min_y, max_y, 52.0, 34.0);
    let (path_nodes, _) = path_sets(snapshot);

    // 1. Nested cluster circles painted shallowest-first (depth 0 -> depth 1 -> ...)
    let mut clusters: Vec<NodeIndex> = (0..n)
        .map(|i| NodeIndex::new(i as u32))
        .filter(|&ix| !pg.forest.is_leaf(ix))
        .collect();
    clusters.sort_by_key(|&ix| (pg.forest.depth[ix.index()], ix));

    for &c_ix in &clusters {
        let (cx, cy) = xf.map(ov.pos[c_ix.index()]);
        let sr = (ov.radius[c_ix.index()] * xf.scale).max(16.0);
        let depth = pg.forest.depth[c_ix.index()];
        let col = palette_color(pg.palette_slot(c_ix));
        let (fill_a, stroke_a, stroke_w) = if depth == 0 { (24, 165, 1.6) } else { (36, 205, 1.8) };
        shapes.push(
            VectorShape::filled(circle_path(cx, cy, sr), with_alpha(col, fill_a))
                .with_stroke(with_alpha(col, stroke_a), stroke_w),
        );

        let has_sub_clusters = pg.forest.children[c_ix.index()]
            .iter()
            .any(|&k| !pg.forest.is_leaf(k));
        labels.push(LabelOverlay {
            key: format!("c-{}", c_ix.raw()),
            text: pg.name(c_ix).to_owned(),
            x: cx,
            y: if depth == 0 && has_sub_clusters { cy - sr - 4.0 } else { cy - sr - 14.0 },
            kind: LabelKind::Cluster,
        });
    }

    // 2. Subtle intra-cluster leaf edges
    let mut intra_cmds = Vec::new();
    for (_, e) in pg.graph.edges() {
        if pg.forest.cluster(e.from) == pg.forest.cluster(e.to) {
            let (x0, y0) = xf.map(ov.pos[e.from.index()]);
            let (x1, y1) = xf.map(ov.pos[e.to.index()]);
            intra_cmds.push(VectorPathCmd::MoveTo(x0, y0));
            intra_cmds.push(VectorPathCmd::LineTo(x1, y1));
        }
    }
    if !intra_cmds.is_empty() {
        shapes.push(VectorShape::stroked(intra_cmds, ColorRgba::rgba(148, 163, 184, 72), 1.1));
    }

    // 3. Inter-cluster LOD edge bundles (`bundles()`) as curved Bezier arcs + arrowheads
    for bundle in &snapshot.bundles {
        let (x0, y0) = xf.map(ov.pos[bundle.from.index()]);
        let (x1, y1) = xf.map(ov.pos[bundle.to.index()]);
        let (dx, dy) = (x1 - x0, y1 - y0);
        let dist = (dx * dx + dy * dy).sqrt();
        if dist < 12.0 {
            continue;
        }
        let (ux, uy) = (dx / dist, dy / dist);
        let r0 = (ov.radius[bundle.from.index()] * xf.scale * 0.42).min(dist * 0.35);
        let r1 = (ov.radius[bundle.to.index()] * xf.scale * 0.48).min(dist * 0.38);
        let (sx, sy, ex, ey) = (x0 + ux * r0, y0 + uy * r0, x1 - ux * r1, y1 - uy * r1);
        let bend = (dist * 0.14).clamp(10.0, 26.0);
        let (mx, my) = ((sx + ex) * 0.5 - uy * bend, (sy + ey) * 0.5 + ux * bend);
        let width = (1.5 + (bundle.count as f32).sqrt() * 1.05).min(5.2);
        let col = edge_kind_color(bundle.kind, 185);
        shapes.push(
            VectorShape::stroked(
                vec![VectorPathCmd::MoveTo(sx, sy), VectorPathCmd::QuadTo(mx, my, ex, ey)],
                col,
                width,
            )
            .with_stroke_cap(StrokeCap::Round),
        );
        if let Some(arrow) = arrow_head_shape((ex, ey), (ex - mx, ey - my), 8.5, 4.2, col) {
            shapes.push(arrow);
        }
    }

    // 4. Shortest path overlay across exact leaf nodes when enabled
    if snapshot.show_shortest_path && snapshot.shortest_path_steps.len() >= 2 {
        for win in snapshot.shortest_path_steps.windows(2) {
            let (a, b) = (win[0].node, win[1].node);
            let (x0, y0) = xf.map(ov.pos[a.index()]);
            let (x1, y1) = xf.map(ov.pos[b.index()]);
            let (dx, dy) = (x1 - x0, y1 - y0);
            let dist = (dx * dx + dy * dy).sqrt().max(1.0);
            let (ux, uy) = (dx / dist, dy / dist);
            let trim = ((ov.radius[b.index()] * xf.scale).clamp(5.5, 11.5) + 4.0).min(dist * 0.45);
            let (ex, ey) = (x1 - ux * trim, y1 - uy * trim);
            let (mx, my) = ((x0 + ex) * 0.5 - uy * 12.0, (y0 + ey) * 0.5 + ux * 12.0);
            shapes.push(
                VectorShape::stroked(
                    vec![VectorPathCmd::MoveTo(x0, y0), VectorPathCmd::QuadTo(mx, my, ex, ey)],
                    ACCENT_PATH,
                    3.0,
                )
                .with_stroke_cap(StrokeCap::Round),
            );
            if let Some(arrow) = arrow_head_shape((ex, ey), (ex - mx, ey - my), 9.0, 4.5, ACCENT_PATH)
            {
                shapes.push(arrow);
            }
        }
    }

    // 5. Hex-packed leaf nodes
    for i in 0..n {
        let ix = NodeIndex::new(i as u32);
        if !pg.forest.is_leaf(ix) {
            continue;
        }
        let (nx, ny) = xf.map(ov.pos[i]);
        let sr = (ov.radius[i] * xf.scale).clamp(5.5, 11.5);
        let fill = palette_color(pg.palette_slot(ix));
        let is_focus = ix == snapshot.focus_node;
        let is_path = path_nodes.contains(&ix);

        if is_path {
            shapes.push(VectorShape::stroked(circle_path(nx, ny, sr + 3.8), ACCENT_PATH, 2.2));
        }
        if is_focus {
            shapes.push(VectorShape::stroked(circle_path(nx, ny, sr + 4.8), ACCENT_FOCUS, 2.0));
        }
        shapes.push(VectorShape::filled(circle_path(nx, ny, sr), fill).with_stroke(NODE_INK, 1.5));

        let is_endpoint = snapshot.show_shortest_path && (ix == pg.path_start || ix == pg.path_end);
        if is_focus || is_endpoint {
            // Offset callout pill outward past the parent cluster rim so sibling leaf circles stay unobstructed.
            let c_ix = pg.forest.cluster(ix);
            let (cx, cy) = xf.map(ov.pos[c_ix.index()]);
            let cr = (ov.radius[c_ix.index()] * xf.scale).max(16.0);
            let (dx, dy) = (nx - cx, ny - cy);
            let len = (dx * dx + dy * dy).sqrt();
            let (ux, uy) = if len > 2.0 { (dx / len, dy / len) } else { (1.0, 0.25) };
            let lx = (cx + ux * (cr + 26.0)).clamp(36.0, VIEWPORT_WIDTH - 36.0);
            let ly = (cy + uy * (cr + 16.0) - 8.0).clamp(8.0, VIEWPORT_HEIGHT - 22.0);
            let leader_col = if is_endpoint {
                with_alpha(ACCENT_PATH, 180)
            } else {
                with_alpha(ACCENT_FOCUS, 165)
            };
            shapes.push(VectorShape::stroked(
                vec![
                    VectorPathCmd::MoveTo(nx + ux * (sr + 3.0), ny + uy * (sr + 3.0)),
                    VectorPathCmd::LineTo(lx, ly + 8.0),
                ],
                leader_col,
                1.2,
            ));
            labels.push(LabelOverlay {
                key: format!("n-{}", ix.raw()),
                text: pg.name(ix).to_owned(),
                x: lx,
                y: ly,
                kind: if is_endpoint { LabelKind::PathNode } else { LabelKind::FocusNode },
            });
        }
    }
}

/// Converts a [`GraphSnapshot`] into a content-hashed [`SvgPicture`] and positioned label overlays.
#[must_use]
pub fn build_rendered_graph(snapshot: &GraphSnapshot) -> RenderedGraph {
    let mut shapes = Vec::with_capacity(96);
    let mut labels = Vec::with_capacity(32);

    push_background_grid(&mut shapes);
    match snapshot.view_mode {
        ViewMode::Overview => render_overview(snapshot, &mut shapes, &mut labels),
        ViewMode::Focus => focus::render_focus(snapshot, &mut shapes, &mut labels),
    }
    clamp_and_deoverlap_labels(&mut labels);

    let shape_count = shapes.len();
    let cmd_count: usize = shapes.iter().map(|s| s.path.len()).sum();
    let picture = SvgPicture::new((0.0, 0.0, VIEWPORT_WIDTH, VIEWPORT_HEIGHT), shapes);
    RenderedGraph {
        picture,
        labels,
        shape_count,
        cmd_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{GraphPreset, compute_snapshot};

    #[test]
    fn overview_and_focus_produce_distinct_nonempty_svg_pictures() {
        let ov = compute_snapshot(GraphPreset::EngineDag, ViewMode::Overview, 2, 0, true);
        let fo = compute_snapshot(GraphPreset::EngineDag, ViewMode::Focus, 2, 0, true);
        let r_ov = build_rendered_graph(&ov);
        let r_fo = build_rendered_graph(&fo);
        assert!(r_ov.shape_count >= 25);
        assert!(r_fo.shape_count >= 12);
        assert_ne!(r_ov.picture.content_hash, r_fo.picture.content_hash);
        assert!(!r_ov.labels.is_empty());
        assert!(!r_fo.labels.is_empty());
    }
}
