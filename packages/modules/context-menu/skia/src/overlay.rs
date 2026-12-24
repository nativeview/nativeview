//! Top-layer post-scene [`PaintLayer`] for [`crate::ContextMenuSkiaSystem`].
//!
//! Snapshots the active [`ContextMenuPopupState`] plus preview/accessory chrome and text from
//! [`NodeStore`] before rasterization so GPU and CPU presenters paint the full context-menu stack
//! above the entire retained scene (never clipped to the trigger node's `PluginPictureCache`).

use nativeview_backend_skia::{PaintLayer, PluginCanvas, PluginTextStyle, VisualSnapshot, to_skia_color};
use nativeview_context_menu::policy::{
    menu_bg_color, menu_border_color, menu_corner_radius, menu_hover_bg_color,
    menu_subtitle_color, menu_text_color,
};
use nativeview_store::{NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{ColorSchemeHint, Visual};
use skia_safe::{ClipOp, Paint, PaintStyle, RRect, Rect};

use crate::paint_extras::{collect_subtree_texts, first_subtree_text};
use crate::{ContextMenuPopupState, ContextMenuSkiaSystem, PlacedAccessory, PlacedPreview};

#[derive(Debug, Clone)]
struct SurfaceChromeSnapshot {
    background: Option<Rgba>,
    border_color: Option<Rgba>,
    border_radius: Option<f32>,
    border_width: Option<f32>,
}

impl SurfaceChromeSnapshot {
    fn from_store(store: &NodeStore, node_id: NodeId, bg_override: Option<Rgba>) -> Self {
        let vis = store.try_row::<Visual>(node_id);
        Self {
            background: bg_override
                .or_else(|| vis.as_ref().map(|v| v.background()).filter(|c| c.a() > 0)),
            border_color: vis.as_ref().map(|v| v.border_color()).filter(|c| c.a() > 0),
            border_radius: vis
                .as_ref()
                .map(|v| v.border_radius())
                .filter(|&r| r.is_finite() && r > 0.0),
            border_width: vis
                .as_ref()
                .map(|v| v.border_width())
                .filter(|&w| w.is_finite() && w > 0.0),
        }
    }

    fn draw(
        &self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        default_radius: f32,
        target: &PluginCanvas<'_>,
    ) -> RRect {
        let is_dark = target.is_dark_color_scheme();
        let bg = self.background.unwrap_or_else(|| menu_bg_color(is_dark));
        let border = self.border_color.unwrap_or_else(|| menu_border_color(is_dark));
        let radius = self.border_radius.unwrap_or(default_radius);
        let bw = self.border_width.unwrap_or(1.0);

        let canvas = target.canvas();
        let mut paint = Paint::default();
        paint.set_anti_alias(true);

        let rect = Rect::from_xywh(x, y, width, height);
        let rrect = RRect::new_rect_xy(rect, radius, radius);
        paint.set_style(PaintStyle::Fill).set_color(to_skia_color(bg));
        canvas.draw_rrect(rrect, &paint);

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
}

#[derive(Debug, Clone)]
struct PreviewPaintSnapshot {
    placed: PlacedPreview,
    chrome: SurfaceChromeSnapshot,
    lines: Vec<String>,
}

#[derive(Debug, Clone)]
struct AccessoryChildSnapshot {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    background: Option<Rgba>,
    border_radius: Option<f32>,
    opacity: f32,
    label: Option<String>,
}

#[derive(Debug, Clone)]
struct AccessoryPaintSnapshot {
    placed: PlacedAccessory,
    chrome: SurfaceChromeSnapshot,
    children: Vec<AccessoryChildSnapshot>,
    fallback_label: Option<String>,
}

#[derive(Debug, Clone)]
struct PopupPaintSnapshot {
    popup: ContextMenuPopupState,
    is_dark: bool,
    preview: Option<PreviewPaintSnapshot>,
    accessories: Vec<AccessoryPaintSnapshot>,
}

fn resolve_is_dark(store: &NodeStore, node: NodeId, default_is_dark: bool) -> bool {
    let mut cur = node;
    for _ in 0..nativeview_layout::MAX_TREE_DEPTH {
        if let Some(vis) = store.try_row::<Visual>(cur) {
            match vis.color_scheme() {
                ColorSchemeHint::Dark => return true,
                ColorSchemeHint::Light => return false,
                _ => {}
            }
        }
        let Some(parent) = store.parent(cur) else {
            break;
        };
        if parent == cur {
            break;
        }
        cur = parent;
    }
    default_is_dark
}

impl PopupPaintSnapshot {
    fn capture(
        store: &NodeStore,
        popup: ContextMenuPopupState,
        default_is_dark: bool,
        style_of: impl Fn(NodeId) -> VisualSnapshot,
    ) -> Self {
        let is_dark = resolve_is_dark(store, popup.node(), default_is_dark);
        let preview = popup.preview.map(|placed| {
            let mut raw_lines = Vec::new();
            collect_subtree_texts(store, placed.node_id, 0, &mut raw_lines);
            PreviewPaintSnapshot {
                placed,
                chrome: SurfaceChromeSnapshot::from_store(store, placed.node_id, placed.background_color),
                lines: raw_lines.into_iter().map(str::to_owned).collect(),
            }
        });
        let accessories = popup
            .accessories
            .iter()
            .map(|placed| {
                let children = placed
                    .child_hits
                    .iter()
                    .map(|child| {
                        let vis = style_of(child.node_id);
                        AccessoryChildSnapshot {
                            x: child.x,
                            y: child.y,
                            width: child.width,
                            height: child.height,
                            background: Some(Rgba::from(vis.background)).filter(|c| c.a() > 0),
                            border_radius: Some(vis.border_radius).filter(|&r| r.is_finite() && r > 0.0),
                            opacity: vis.opacity,
                            label: first_subtree_text(store, child.node_id, 0).map(str::to_owned),
                        }
                    })
                    .collect();
                let fallback_label = if placed.child_hits.is_empty() {
                    first_subtree_text(store, placed.node_id, 0).map(str::to_owned)
                } else {
                    None
                };
                AccessoryPaintSnapshot {
                    placed: placed.clone(),
                    chrome: SurfaceChromeSnapshot::from_store(store, placed.node_id, None),
                    children,
                    fallback_label,
                }
            })
            .collect();
        Self {
            popup,
            is_dark,
            preview,
            accessories,
        }
    }

    fn paint(&self, target: &PluginCanvas<'_>) {
        let is_dark = target.is_dark_color_scheme();
        let text_color = menu_text_color(is_dark);
        let sub_color = menu_subtitle_color(is_dark);
        let hover_bg = menu_hover_bg_color(is_dark);

        if self.preview.is_some() || !self.accessories.is_empty() {
            let scrim = if is_dark {
                Rgba::new(0, 0, 0, 107)
            } else {
                Rgba::new(0, 0, 0, 36)
            };
            let mut sp = Paint::default();
            sp.set_style(PaintStyle::Fill).set_color(to_skia_color(scrim));
            target.canvas().draw_rect(
                Rect::from_xywh(0.0, 0.0, self.popup.view_w, self.popup.view_h),
                &sp,
            );
        }

        if let Some(pv) = self.preview.as_ref() {
            let rrect = pv.chrome.draw(
                pv.placed.x,
                pv.placed.y,
                pv.placed.width,
                pv.placed.height,
                pv.placed.border_radius,
                target,
            );
            let canvas = target.canvas();
            canvas.save();
            canvas.clip_rrect(rrect, ClipOp::Intersect, true);
            let mut cy = pv.placed.y + 12.0;
            for (idx, line) in pv.lines.iter().enumerate() {
                if cy > pv.placed.y + pv.placed.height - 8.0 {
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
                target.draw_text(line, pv.placed.x + 12.0, cy, st);
                cy += if idx == 0 { 20.0 } else { 17.0 };
            }
            canvas.restore();
        }

        for acc in &self.accessories {
            let default_radius = menu_corner_radius().min(acc.placed.height * 0.5);
            let rrect = acc.chrome.draw(
                acc.placed.x,
                acc.placed.y,
                acc.placed.width,
                acc.placed.height,
                default_radius,
                target,
            );
            let canvas = target.canvas();
            canvas.save();
            canvas.clip_rrect(rrect, ClipOp::Intersect, true);
            if !acc.children.is_empty() {
                let mut paint = Paint::default();
                paint.set_anti_alias(true);
                for child in &acc.children {
                    let cell_bg = child.background.unwrap_or(hover_bg);
                    let cell_r = child
                        .border_radius
                        .unwrap_or_else(|| (child.height * 0.5).min(8.0));
                    let cell_rrect = RRect::new_rect_xy(
                        Rect::from_xywh(child.x, child.y, child.width, child.height),
                        cell_r,
                        cell_r,
                    );
                    if child.opacity < 1.0 {
                        canvas.save_layer_alpha_f(*cell_rrect.rect(), child.opacity.max(0.0));
                    }
                    paint.set_style(PaintStyle::Fill).set_color(to_skia_color(cell_bg));
                    canvas.draw_rrect(cell_rrect, &paint);
                    if let Some(lbl) = child.label.as_deref() {
                        let st = PluginTextStyle {
                            font_size: 13.0,
                            font_weight: 500,
                            color: text_color,
                            monospace: false,
                        };
                        target.draw_text(
                            lbl,
                            child.x + 6.0,
                            child.y + (child.height - 14.0).max(2.0) * 0.5,
                            st,
                        );
                    }
                    if child.opacity < 1.0 {
                        canvas.restore();
                    }
                }
            } else if let Some(lbl) = acc.fallback_label.as_deref() {
                let st = PluginTextStyle {
                    font_size: 12.5,
                    font_weight: 500,
                    color: text_color,
                    monospace: false,
                };
                target.draw_text(
                    lbl,
                    acc.placed.x + 10.0,
                    acc.placed.y + (acc.placed.height - 14.0).max(2.0) * 0.5,
                    st,
                );
            }
            canvas.restore();
        }

        ContextMenuSkiaSystem::paint_panels_only(&self.popup, target);
    }
}

/// Post-scene top-layer [`PaintLayer`] rendering the active [`ContextMenuSkiaSystem`] popup,
/// lifted `Preview`, companion `MenuAccessory` surfaces, and cascading submenu panel.
#[derive(Debug, Default)]
pub struct ContextMenuPaintLayer {
    snapshot: Option<PopupPaintSnapshot>,
}

impl ContextMenuPaintLayer {
    /// Creates an empty [`ContextMenuPaintLayer`].
    #[must_use]
    pub const fn new() -> Self {
        Self { snapshot: None }
    }

    /// Captures the active popup snapshot from `system` and `store` for the upcoming frame.
    /// `style_of` resolves an accessory control's style with its state rules applied, so
    /// `:hover` and `:active` show as they do in the scene.
    pub fn prepare(
        &mut self,
        system: &ContextMenuSkiaSystem,
        store: &NodeStore,
        default_is_dark: bool,
        style_of: impl Fn(NodeId) -> VisualSnapshot,
    ) {
        self.snapshot = system
            .active_popup()
            .map(|popup| PopupPaintSnapshot::capture(store, popup, default_is_dark, style_of));
    }

    /// Returns `true` when an active popup snapshot is ready to paint.
    #[inline]
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.snapshot.is_some()
    }
}

impl PaintLayer for ContextMenuPaintLayer {
    fn paint(&self, canvas: &skia_safe::Canvas, scale_factor: f32) {
        let Some(snap) = self.snapshot.as_ref() else {
            return;
        };
        let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
            scale_factor
        } else {
            1.0
        };
        canvas.save();
        if (scale - 1.0).abs() > f32::EPSILON {
            canvas.scale((scale, scale));
        }
        let target = PluginCanvas::new(canvas, snap.popup.view_w, snap.popup.view_h, Rgba::BLACK)
            .with_dark_color_scheme(snap.is_dark);
        snap.paint(&target);
        canvas.restore();
    }
}
