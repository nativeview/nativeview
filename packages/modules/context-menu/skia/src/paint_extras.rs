//! Skia overlay painting for lifted [`PlacedPreview`] cards and companion [`PlacedAccessory`]
//! surfaces alongside the context menu panel.

use nativeview_backend_skia::{PluginCanvas, PluginTextStyle, to_skia_color};
use nativeview_context_menu::policy::{
    menu_bg_color, menu_border_color, menu_corner_radius, menu_hover_bg_color,
    menu_subtitle_color, menu_text_color,
};
use nativeview_store::{NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{TextContent, Visual};
use skia_safe::{ClipOp, Paint, PaintStyle, RRect, Rect};

use crate::layout::{PlacedAccessory, PlacedPreview};

pub(crate) fn collect_subtree_texts<'a>(store: &'a NodeStore, node: NodeId, depth: usize, out: &mut Vec<&'a str>) {
    if depth > 6 || !store.is_live(node) || out.len() >= 8 {
        return;
    }
    if let Some(tc) = store.try_row::<TextContent>(node) {
        let text = tc.text();
        if !text.is_empty() {
            out.push(text);
        }
    }
    for &child in store.children(node) {
        collect_subtree_texts(store, child, depth + 1, out);
    }
}

pub(crate) fn first_subtree_text<'a>(store: &'a NodeStore, node: NodeId, depth: usize) -> Option<&'a str> {
    if depth > 6 || !store.is_live(node) {
        return None;
    }
    if let Some(tc) = store.try_row::<TextContent>(node)
        && !tc.text().is_empty()
    {
        return Some(tc.text());
    }
    for &child in store.children(node) {
        if let Some(t) = first_subtree_text(store, child, depth + 1) {
            return Some(t);
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn draw_surface_chrome(
    store: Option<&NodeStore>,
    node_id: NodeId,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    default_radius: f32,
    bg_override: Option<Rgba>,
    target: &PluginCanvas<'_>,
) -> RRect {
    let is_dark = target.is_dark_color_scheme();
    let vis = store.and_then(|s| s.try_row::<Visual>(node_id));
    let bg = bg_override.unwrap_or_else(|| {
        vis.as_ref()
            .map(|v| v.background())
            .filter(|c| c.a() > 0)
            .unwrap_or_else(|| menu_bg_color(is_dark))
    });
    let border = vis
        .as_ref()
        .map(|v| v.border_color())
        .filter(|c| c.a() > 0)
        .unwrap_or_else(|| menu_border_color(is_dark));
    let radius = vis
        .as_ref()
        .map(|v| v.border_radius())
        .filter(|&r| r.is_finite() && r > 0.0)
        .unwrap_or(default_radius);

    let canvas = target.canvas();
    let mut paint = Paint::default();
    paint.set_anti_alias(true);

    let rect = Rect::from_xywh(x, y, width, height);
    let rrect = RRect::new_rect_xy(rect, radius, radius);
    paint.set_style(PaintStyle::Fill).set_color(to_skia_color(bg));
    canvas.draw_rrect(rrect, &paint);

    let bw = vis
        .as_ref()
        .map(|v| v.border_width())
        .filter(|&w| w.is_finite() && w > 0.0)
        .unwrap_or(1.0);
    paint
        .set_style(PaintStyle::Stroke)
        .set_stroke_width(bw)
        .set_color(to_skia_color(border));
    canvas.draw_rrect(
        RRect::new_rect_xy(
            Rect::from_xywh(x + 0.5, y + 0.5, (width - 1.0).max(0.0), (height - 1.0).max(0.0)),
            (radius - 0.5).max(0.0),
            (radius - 0.5).max(0.0),
        ),
        &paint,
    );
    rrect
}

/// Paints a lifted [`PlacedPreview`] card (and its live store text subtree when available) into
/// the Skia overlay canvas.
pub(crate) fn paint_preview(
    store: Option<&NodeStore>,
    pv: &PlacedPreview,
    target: &PluginCanvas<'_>,
) {
    let rrect = draw_surface_chrome(
        store,
        pv.node_id,
        pv.x,
        pv.y,
        pv.width,
        pv.height,
        pv.border_radius,
        pv.background_color,
        target,
    );
    let Some(store) = store else {
        return;
    };
    let is_dark = target.is_dark_color_scheme();
    let text_color = menu_text_color(is_dark);
    let sub_color = menu_subtitle_color(is_dark);

    let canvas = target.canvas();
    canvas.save();
    canvas.clip_rrect(rrect, ClipOp::Intersect, true);

    let mut lines = Vec::new();
    collect_subtree_texts(store, pv.node_id, 0, &mut lines);
    let mut cy = pv.y + 12.0;
    for (idx, line) in lines.into_iter().enumerate() {
        if cy > pv.y + pv.height - 8.0 {
            break;
        }
        let st = if idx == 0 {
            PluginTextStyle {
                font_size: 13.5,
                font_weight: 600,
                color: text_color,
                monospace: false,
            }
        } else {
            PluginTextStyle {
                font_size: 12.0,
                font_weight: 400,
                color: sub_color,
                monospace: false,
            }
        };
        target.draw_text(line, pv.x + 12.0, cy, st);
        cy += if idx == 0 { 20.0 } else { 17.0 };
    }
    canvas.restore();
}

/// Paints one companion [`PlacedAccessory`] overlay (and its interactive child buttons / labels)
/// into the Skia overlay canvas.
pub(crate) fn paint_accessory(
    store: Option<&NodeStore>,
    acc: &PlacedAccessory,
    target: &PluginCanvas<'_>,
) {
    let default_radius = menu_corner_radius().min(acc.height * 0.5);
    let rrect = draw_surface_chrome(
        store,
        acc.node_id,
        acc.x,
        acc.y,
        acc.width,
        acc.height,
        default_radius,
        None,
        target,
    );
    let Some(store) = store else {
        return;
    };
    let is_dark = target.is_dark_color_scheme();
    let text_color = menu_text_color(is_dark);
    let hover_bg = menu_hover_bg_color(is_dark);

    let canvas = target.canvas();
    canvas.save();
    canvas.clip_rrect(rrect, ClipOp::Intersect, true);

    if !acc.child_hits.is_empty() {
        let mut paint = Paint::default();
        paint.set_anti_alias(true);
        for child in &acc.child_hits {
            let cell_bg = store
                .try_row::<Visual>(child.node_id)
                .map(|v| v.background())
                .filter(|c| c.a() > 0)
                .unwrap_or(hover_bg);
            let cell_r = store
                .try_row::<Visual>(child.node_id)
                .map(|v| v.border_radius())
                .filter(|&r| r.is_finite() && r > 0.0)
                .unwrap_or((child.height * 0.5).min(8.0));
            paint.set_style(PaintStyle::Fill).set_color(to_skia_color(cell_bg));
            canvas.draw_rrect(
                RRect::new_rect_xy(
                    Rect::from_xywh(child.x, child.y, child.width, child.height),
                    cell_r,
                    cell_r,
                ),
                &paint,
            );
            if let Some(lbl) = first_subtree_text(store, child.node_id, 0) {
                let st = PluginTextStyle {
                    font_size: 13.0,
                    font_weight: 500,
                    color: text_color,
                    monospace: false,
                };
                target.draw_text(lbl, child.x + 6.0, child.y + (child.height - 14.0).max(2.0) * 0.5, st);
            }
        }
    } else if let Some(lbl) = first_subtree_text(store, acc.node_id, 0) {
        let st = PluginTextStyle {
            font_size: 12.5,
            font_weight: 500,
            color: text_color,
            monospace: false,
        };
        target.draw_text(lbl, acc.x + 10.0, acc.y + (acc.height - 14.0).max(2.0) * 0.5, st);
    }

    canvas.restore();
}
