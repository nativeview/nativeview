//! Focus-mode Sugiyama layered graph vector rendering.

use nativeview_abi::ColorRgba;
use nativeview_svg::{circle_path, StrokeCap, StrokeJoin, VectorPathCmd, VectorShape};

use crate::state::GraphSnapshot;

use super::{
    arrow_head_shape, edge_kind_color, palette_color, path_sets, with_alpha, LabelKind,
    LabelOverlay, ViewportTransform, ACCENT_FOCUS, ACCENT_PATH, ACCENT_REVERSED, NODE_INK,
    VIEWPORT_HEIGHT,
};

pub(super) fn render_focus(
    snapshot: &GraphSnapshot,
    shapes: &mut Vec<VectorShape>,
    labels: &mut Vec<LabelOverlay>,
) {
    let pg = &snapshot.preset_graph;
    let fl = &snapshot.focus_layout;
    if fl.nodes.is_empty() {
        return;
    }

    let (mut min_x, mut max_x) = (f32::INFINITY, f32::NEG_INFINITY);
    let (mut min_y, mut max_y) = (f32::INFINITY, f32::NEG_INFINITY);
    for (&p, &r) in fl.pos.iter().zip(&fl.radius) {
        min_x = min_x.min(p.x - r);
        max_x = max_x.max(p.x + r);
        min_y = min_y.min(p.y - r);
        max_y = max_y.max(p.y + r);
    }
    for e in &fl.edges {
        for &p in &e.points {
            min_x = min_x.min(p.x);
            max_x = max_x.max(p.x);
            min_y = min_y.min(p.y);
            max_y = max_y.max(p.y);
        }
    }
    let xf = ViewportTransform::fit(min_x, max_x, min_y, max_y, 68.0, 46.0);
    let (path_nodes, path_edges) = path_sets(snapshot);

    // 1. Sugiyama layer guide columns
    for layer_idx in 0..snapshot.focus_layer_count() {
        let mut sum_x = 0.0_f32;
        let mut count = 0usize;
        for (i, &l) in fl.layer.iter().enumerate() {
            if l as usize == layer_idx {
                sum_x += xf.map(fl.pos[i]).0;
                count += 1;
            }
        }
        if count > 0 {
            let lx = sum_x / count as f32;
            shapes.push(VectorShape::stroked(
                vec![
                    VectorPathCmd::MoveTo(lx, 24.0),
                    VectorPathCmd::LineTo(lx, VIEWPORT_HEIGHT - 14.0),
                ],
                ColorRgba::rgba(100, 116, 139, 75),
                1.0,
            ));
            labels.push(LabelOverlay {
                key: format!("layer-{layer_idx}"),
                text: format!("L{layer_idx}"),
                x: lx,
                y: 5.0,
                kind: LabelKind::Layer,
            });
        }
    }

    let screen_radii: Vec<f32> =
        fl.radius.iter().map(|&r| (r * xf.scale).clamp(7.5, 14.5)).collect();

    // 2. Routed Sugiyama edge polylines (multi-layer dummy waypoints smoothed with QuadTo)
    for edge in &fl.edges {
        if edge.points.len() < 2 {
            continue;
        }
        let mut pts: Vec<(f32, f32)> = edge.points.iter().map(|&p| xf.map(p)).collect();
        let r_from = screen_radii.get(edge.from).copied().unwrap_or(9.0);
        let r_to = screen_radii.get(edge.to).copied().unwrap_or(9.0);

        if let (Some(&p0), Some(&p1)) = (pts.first(), pts.get(1)) {
            let (dx, dy) = (p1.0 - p0.0, p1.1 - p0.1);
            let d = (dx * dx + dy * dy).sqrt();
            if d > r_from + 2.0 {
                let t = (r_from + 1.5) / d;
                pts[0] = (p0.0 + dx * t, p0.1 + dy * t);
            }
        }
        let last = pts.len() - 1;
        let (edx, edy) = (pts[last].0 - pts[last - 1].0, pts[last].1 - pts[last - 1].1);
        let ed = (edx * edx + edy * edy).sqrt();
        if ed > r_to + 4.0 {
            let t = (r_to + 3.5) / ed;
            pts[last] = (pts[last].0 - edx * t, pts[last].1 - edy * t);
        }

        let mut cmds = Vec::with_capacity(pts.len() + 1);
        cmds.push(VectorPathCmd::MoveTo(pts[0].0, pts[0].1));
        if pts.len() == 2 {
            cmds.push(VectorPathCmd::LineTo(pts[1].0, pts[1].1));
        } else {
            for i in 1..last {
                let (ctrl, next) = (pts[i], pts[i + 1]);
                cmds.push(VectorPathCmd::QuadTo(
                    ctrl.0,
                    ctrl.1,
                    (ctrl.0 + next.0) * 0.5,
                    (ctrl.1 + next.1) * 0.5,
                ));
            }
            cmds.push(VectorPathCmd::LineTo(pts[last].0, pts[last].1));
        }

        let is_path = snapshot.show_shortest_path && path_edges.contains(&edge.edge);
        let (color, width) = if is_path {
            (ACCENT_PATH, 3.0)
        } else if edge.reversed {
            (ACCENT_REVERSED, 2.2)
        } else {
            (edge_kind_color(edge.kind, 195), 1.7)
        };
        shapes.push(
            VectorShape::stroked(cmds, color, width)
                .with_stroke_cap(StrokeCap::Round)
                .with_stroke_join(StrokeJoin::Round),
        );
        let (tip, prev) = (pts[last], pts[last - 1]);
        if let Some(arrow) = arrow_head_shape(tip, (tip.0 - prev.0, tip.1 - prev.1), 8.5, 4.2, color)
        {
            shapes.push(arrow);
        }
    }

    // 3. Sugiyama nodes + per-node labels
    for (i, &node_ix) in fl.nodes.iter().enumerate() {
        let (nx, ny) = xf.map(fl.pos[i]);
        let sr = screen_radii[i];
        let fill = palette_color(pg.palette_slot(node_ix));
        let is_focus = i == 0 || node_ix == fl.focus;
        let is_path = path_nodes.contains(&node_ix);

        if is_focus {
            shapes.push(VectorShape::stroked(
                circle_path(nx, ny, sr + 5.0),
                with_alpha(ACCENT_FOCUS, 180),
                2.0,
            ));
            shapes.push(
                VectorShape::filled(circle_path(nx, ny, sr + 2.0), with_alpha(fill, 75))
                    .with_stroke(ACCENT_FOCUS, 1.5),
            );
        } else if is_path {
            shapes.push(VectorShape::stroked(circle_path(nx, ny, sr + 3.8), ACCENT_PATH, 2.4));
        }
        shapes.push(VectorShape::filled(circle_path(nx, ny, sr), fill).with_stroke(NODE_INK, 1.6));

        labels.push(LabelOverlay {
            key: format!("f-{}", node_ix.raw()),
            text: pg.name(node_ix).to_owned(),
            x: nx,
            y: ny + sr + 3.0,
            kind: if is_focus {
                LabelKind::FocusNode
            } else if is_path {
                LabelKind::PathNode
            } else {
                LabelKind::Node
            },
        });
    }
}
