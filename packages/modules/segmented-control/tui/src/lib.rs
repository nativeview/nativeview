//! TUI [`TuiTableSystem`] leaf adapter painting standalone [`SegmentedControl`]
//! (`nv.segmented_control`) controls onto terminal cell grids with zero hot-path allocations.
//!
//! ## Registration
//!
//! ```rust,no_run
//! use nativeview_backend_tui::TuiBackend;
//!
//! let mut backend = TuiBackend::new(80, 24);
//! nativeview_segmented_control_tui::register_on(&mut backend);
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

use std::sync::Arc;

use nativeview_backend_tui::{
    blend_over, contrasting_ink, default_control_watched_slots, ensure_min_contrast, is_node_rtl,
    measure_single_line_cols, muted_glyph_color, rgba_to_color, BorderGlyphs, CellAttrs,
    CellMetrics, CellRect, TuiBackend, TuiPainter, TuiTableRegistry, TuiTableSystem,
};
use nativeview_compositor::CompositorTableSystem;
use nativeview_layout::{LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine};
use nativeview_segmented_control::policy::{
    segmented_control_accent_color, segmented_control_pill_color, segmented_control_text_color,
    segmented_control_track_color,
};
use nativeview_segmented_control::{
    read_segmented_options, segment_index_from_norm, SegmentedControl, MAX_SEGMENTS,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{has_visual_children, Interaction, Visual};

/// Hit-tests node-local cell column `local_col` inside a `width`-column segmented control,
/// returning the enabled segment index matching [`segment_index_from_norm`].
#[inline]
pub fn hit_test_segment_cell(
    store: &NodeStore,
    node: NodeId,
    local_col: u16,
    width: u16,
    is_rtl: bool,
) -> Option<usize> {
    if width == 0 || local_col >= width {
        return None;
    }
    let row = store.try_row::<SegmentedControl>(node)?;
    let core_disabled = store
        .try_row::<Interaction>(node)
        .is_some_and(|i| i.disabled());
    if row.disabled() || core_disabled {
        return None;
    }
    let view = read_segmented_options(store, row.options())?;
    let count = view.len().min(MAX_SEGMENTS);
    if count == 0 {
        return None;
    }
    let norm = (f32::from(local_col) + 0.5) / f32::from(width);
    let idx = segment_index_from_norm(norm, count, is_rtl)?;
    let opt = view.get(idx)?;
    (!opt.disabled).then_some(idx)
}

/// Cell-multiple [`LeafMeasureHook`] for standalone `nv.segmented_control` nodes on terminal grids.
pub struct SegmentedControlTuiMeasureHook {
    metrics: CellMetrics,
}

impl Default for SegmentedControlTuiMeasureHook {
    fn default() -> Self {
        Self::new(CellMetrics::default())
    }
}

impl SegmentedControlTuiMeasureHook {
    /// Creates a segmented-control measure hook aligned to `metrics`.
    #[inline]
    pub const fn new(metrics: CellMetrics) -> Self {
        Self { metrics }
    }
}

impl LeafMeasureHook for SegmentedControlTuiMeasureHook {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        if has_visual_children(ctx.store, ctx.node) {
            return None;
        }
        let row = ctx.store.try_row::<SegmentedControl>(ctx.node)?;
        let metrics = self.metrics.resolve_from_measurer(ctx.text_measurer);
        let total_cols = match read_segmented_options(ctx.store, row.options()) {
            Some(view) if !view.is_empty() => {
                let count = view.len().min(MAX_SEGMENTS);
                let mut max_seg = 3usize;
                for opt in view.iter().take(count) {
                    let (cols, _) = measure_single_line_cols(ctx.text_measurer, opt.label);
                    max_seg = max_seg.max(cols);
                }
                // Equal-width segments `(max_seg + 2)` + `(count - 1)` dividers + `2` outer brackets.
                count * (max_seg + 2) + count.saturating_sub(1) + 2
            }
            _ => 8,
        };
        Some(Size {
            width: (total_cols as f32) * metrics.cell_width,
            height: metrics.cell_height,
        })
    }
}

/// [`TuiTableSystem`] plugin painting standalone [`SegmentedControl`] (`nv.segmented_control`)
/// nodes on a terminal cell grid.
#[derive(Debug, Default, Clone, Copy)]
pub struct SegmentedControlTuiSystem;

impl CompositorTableSystem for SegmentedControlTuiSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        SegmentedControl::slot()
    }

    #[inline]
    fn invalidates_on_children(&self) -> bool {
        true
    }

    #[inline]
    fn suppresses_text_content(&self) -> bool {
        true
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        default_control_watched_slots()
    }
}

impl TuiTableSystem for SegmentedControlTuiSystem {
    fn cell_pointer_norm(
        &self,
        store: &NodeStore,
        node: NodeId,
        rel_col: i32,
        rel_row: i32,
        bounds: CellRect,
    ) -> Option<(f32, f32)> {
        if has_visual_children(store, node)
            || bounds.is_empty()
            || rel_col < 0
            || rel_row < 0
            || rel_col >= i32::from(bounds.width)
            || rel_row >= i32::from(bounds.height)
        {
            return None;
        }
        let row = store.try_row::<SegmentedControl>(node)?;
        let view = read_segmented_options(store, row.options())?;
        let count = view.len().min(MAX_SEGMENTS);
        if count == 0 {
            return None;
        }
        let has_explicit_border = store
            .try_row::<Visual>(node)
            .is_some_and(|v| v.border_width().is_finite() && v.border_width() > 0.0);
        let has_frame = !has_explicit_border && bounds.width >= 3;
        let (inner_x, inner_w) = if has_frame {
            (1u16, bounds.width.saturating_sub(2).max(1))
        } else {
            (0u16, bounds.width)
        };
        let local_col = (rel_col as u16)
            .saturating_sub(inner_x)
            .min(inner_w.saturating_sub(1));
        let is_rtl = is_node_rtl(store, node);
        let idx = hit_test_segment_cell(store, node, local_col, inner_w, is_rtl)?;
        let vis = if is_rtl { count - 1 - idx } else { idx };
        let norm_x = (vis as f32 + 0.5) / (count as f32);
        Some((norm_x, 0.5))
    }

    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut TuiPainter<'_>) -> bool {
        if has_visual_children(store, node) {
            return false;
        }
        let Some(row) = store.try_row::<SegmentedControl>(node) else {
            return false;
        };
        let (w, h) = (painter.width(), painter.height());
        if w == 0 || h == 0 {
            return false;
        }

        let core_disabled = store
            .try_row::<Interaction>(node)
            .is_some_and(|i| i.disabled());
        let disabled = row.disabled() || core_disabled;
        let focused = painter.is_focused();
        let hovered = painter.is_hovered();
        let active = painter.is_active();
        let is_dark = painter.is_dark_color_scheme();
        let is_rtl = painter.is_rtl(store, node);

        let track_bg = rgba_to_color(segmented_control_track_color(is_dark));
        let vis = store.try_row::<Visual>(node);
        let has_explicit_bg = vis
            .as_ref()
            .is_some_and(|v| v.background().a() > 0 || !v.background_fill().is_none());
        let has_explicit_border = vis
            .as_ref()
            .is_some_and(|v| v.border_width().is_finite() && v.border_width() > 0.0);
        if !has_explicit_bg {
            painter.fill_all(track_bg);
        }

        let content = painter.content_rect(store, node);
        let bg_ref = if !has_explicit_bg {
            track_bg
        } else {
            painter.bg_rgba_at(content.x, content.y)
        };
        let base_text = ensure_min_contrast(
            rgba_to_color(segmented_control_text_color(is_dark)),
            bg_ref,
            4.5,
        );
        let raw_accent = rgba_to_color(
            row.tint()
                .unwrap_or_else(|| segmented_control_accent_color(is_dark)),
        );
        let accent = ensure_min_contrast(raw_accent, bg_ref, 3.0);
        let chrome_fg = ensure_min_contrast(muted_glyph_color(is_dark), bg_ref, 3.0);
        let pill_bg = match row.tint() {
            Some(t) => rgba_to_color(t),
            None if (focused || active) && !disabled => accent,
            None => rgba_to_color(segmented_control_pill_color(is_dark)),
        };
        let pill_ink = contrasting_ink(blend_over(pill_bg, bg_ref));
        let frame_hi = (focused || active || hovered) && !disabled;
        let (inner_x, inner_y, inner_w, inner_h) = if has_explicit_border {
            if (focused || active) && !disabled {
                painter.stroke_focus_ring(CellRect::new(0, 0, w, h), accent);
            }
            (content.x, content.y, content.width, content.height)
        } else if content.height >= 3 && content.width >= 4 {
            let frame_color = if frame_hi { accent } else { chrome_fg };
            let frame_glyphs = if (focused || active) && !disabled {
                BorderGlyphs::HEAVY
            } else {
                BorderGlyphs::ROUNDED
            };
            let frame_attrs = if (focused || active) && !disabled {
                CellAttrs::BOLD
            } else {
                CellAttrs::NONE
            };
            painter.stroke_border(content, frame_glyphs, frame_color, frame_attrs);
            (
                content.x.saturating_add(1),
                content.y.saturating_add(1),
                content.width - 2,
                content.height - 2,
            )
        } else if content.width >= 3 {
            let bracket_color = if frame_hi { accent } else { chrome_fg };
            let bracket_attrs = if (focused || active) && !disabled {
                CellAttrs::BOLD
            } else {
                CellAttrs::NONE
            };
            let row_y = content.y.saturating_add(content.height.saturating_sub(1) / 2);
            painter.put_char(content.x, row_y, '[', bracket_color, None, bracket_attrs);
            painter.put_char(
                content.right().saturating_sub(1),
                row_y,
                ']',
                bracket_color,
                None,
                bracket_attrs,
            );
            (content.x.saturating_add(1), row_y, content.width - 2, 1u16)
        } else {
            (content.x, content.y, content.width, content.height)
        };

        let Some(view) = read_segmented_options(store, row.options()) else {
            return true;
        };
        let count = view.len().min(MAX_SEGMENTS);
        if count == 0 || inner_w == 0 {
            return true;
        }

        let selected_idx = row.selected_index().as_usize().filter(|&i| i < count);
        let visual_slot = |idx: usize| -> usize { if is_rtl { count - 1 - idx } else { idx } };
        let selected_vis = selected_idx.map(visual_slot);

        let paint_segment = |painter: &mut TuiPainter<'_>,
                             seg_rect: CellRect,
                             label: &str,
                             is_selected: bool,
                             opt_disabled: bool,
                             centered: bool| {
            if is_selected && !disabled {
                painter.fill_rect(seg_rect, pill_bg);
            }
            let fg = if opt_disabled {
                chrome_fg
            } else if is_selected {
                pill_ink
            } else {
                base_text
            };
            let mut attrs = if !opt_disabled && is_selected {
                CellAttrs::BOLD
            } else {
                CellAttrs::NONE
            };
            if is_selected && focused && !opt_disabled {
                attrs = attrs.union(CellAttrs::UNDERLINE);
            }
            if !label.is_empty() {
                if centered {
                    painter.draw_text_centered(seg_rect, label, fg, attrs);
                } else {
                    let pad_y = seg_rect.height.saturating_sub(1) / 2;
                    painter.with_clip(seg_rect, |p| {
                        p.draw_text(seg_rect.x, seg_rect.y.saturating_add(pad_y), label, fg, attrs);
                    });
                }
            }
        };

        // When constrained narrower than `count`, render the selected option cleanly instead of
        // collapsing leading segments to width 0.
        if usize::from(inner_w) < count {
            let idx = selected_idx.unwrap_or(0);
            if let Some(opt) = view.get(idx) {
                let seg_rect = CellRect::new(inner_x, inner_y, inner_w, inner_h);
                paint_segment(
                    painter,
                    seg_rect,
                    opt.label,
                    selected_idx == Some(idx),
                    disabled || opt.disabled,
                    false,
                );
            }
            return true;
        }

        let dividers = count.saturating_sub(1);
        let has_dividers = usize::from(inner_w) >= count + dividers;
        let usable_w = if has_dividers {
            usize::from(inner_w) - dividers
        } else {
            usize::from(inner_w)
        };

        let seg_bounds = |vis_i: usize| -> (u16, u16) {
            let start_u = (vis_i * usable_w) / count;
            let end_u = ((vis_i + 1) * usable_w) / count;
            let div_off = if has_dividers { vis_i } else { 0 };
            let x = inner_x.saturating_add((start_u + div_off) as u16);
            let sw = end_u.saturating_sub(start_u) as u16;
            (x, sw)
        };

        // Draw dividers between segments.
        if has_dividers {
            for boundary in 1..count {
                let (next_x, _) = seg_bounds(boundary);
                let div_x = next_x.saturating_sub(1);
                let touches_active =
                    selected_vis.is_some_and(|v| v == boundary || v + 1 == boundary);
                let div_fg = if touches_active && (focused || active) && !disabled {
                    accent
                } else {
                    chrome_fg
                };
                for dy in 0..inner_h {
                    painter.put_char(div_x, inner_y + dy, '│', div_fg, None, CellAttrs::NONE);
                }
            }
        }

        // Paint each segment's uniform fill and centered label (no REVERSE cutout).
        for (i, opt) in view.iter().take(count).enumerate() {
            let vis_i = visual_slot(i);
            let (sx, sw) = seg_bounds(vis_i);
            if sw == 0 {
                continue;
            }
            let seg_rect = CellRect::new(sx, inner_y, sw, inner_h);
            paint_segment(
                painter,
                seg_rect,
                opt.label,
                selected_idx == Some(i),
                disabled || opt.disabled,
                true,
            );
        }

        true
    }
}

/// Registers [`SegmentedControlTuiSystem`] on `registry`.
pub fn register(registry: &mut TuiTableRegistry) {
    registry.register(SegmentedControlTuiSystem);
}

/// Registers both [`SegmentedControlTuiSystem`] and [`SegmentedControlTuiMeasureHook`] on `backend`.
pub fn register_on<L: StoreLayoutEngine>(backend: &mut TuiBackend<L>) {
    let metrics = backend.metrics();
    backend.register_table_system(SegmentedControlTuiSystem);
    backend.register_measure_hook(
        SegmentedControl::slot(),
        Arc::new(SegmentedControlTuiMeasureHook::new(metrics)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_engine::StoreBackend;
    use nativeview_segmented_control::{SegmentOptionItem, SegmentedOptions};
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::{Direction, FlexDirection, Interaction, Layout};
    use nativeview_tables::FocusModality;

    #[test]
    fn segmented_control_renders_options_active_fill_rtl_and_hit_test() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (ltr_id, rtl_id, bordered_id);
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .flex_direction(FlexDirection::Column)
                .width(Length::points(36.0 * 8.0))
                .height(Length::points(8.0 * 16.0));

            let opts = SegmentedOptions::new(vec![
                SegmentOptionItem::new("day", "Day"),
                SegmentOptionItem::new("week", "Week"),
                SegmentOptionItem {
                    value: "year".into(),
                    label: "Year".into(),
                    disabled: true,
                },
            ]);

            ltr_id = tx.create();
            tx.edit::<Interaction>(ltr_id).focusable(true);
            tx.edit::<SegmentedControl>(ltr_id)
                .selected_index(nativeview_segmented_control::SegmentIndex(1));
            tx.set_resource(ltr_id, SegmentedControl::OPTIONS, Some(&opts));

            rtl_id = tx.create();
            tx.edit::<Layout>(rtl_id).direction(Direction::Rtl);
            tx.edit::<SegmentedControl>(rtl_id)
                .selected_index(nativeview_segmented_control::SegmentIndex(0));
            tx.set_resource(rtl_id, SegmentedControl::OPTIONS, Some(&opts));

            bordered_id = tx.create();
            tx.edit::<Layout>(bordered_id)
                .width(Length::points(24.0 * 8.0))
                .height(Length::points(3.0 * 16.0));
            tx.edit::<SegmentedControl>(bordered_id)
                .selected_index(nativeview_segmented_control::SegmentIndex(0));
            tx.set_resource(bordered_id, SegmentedControl::OPTIONS, Some(&opts));

            tx.set_children(NodeId::ROOT, &[ltr_id, rtl_id, bordered_id]);
            tx.commit_into(&mut changes);
        }

        let mut backend = TuiBackend::new(36, 8);
        register_on(&mut backend);
        backend.commit(&store, &changes).expect("commit");
        let text = backend.snapshot_text();
        assert!(text.contains("Day") && text.contains("Week") && text.contains("Year"), "missing labels:\n{text}");
        assert!(text.contains('│'), "expected segment dividers:\n{text}");
        assert!(text.contains('╭') && text.contains('╯'), "expected bordered tab box:\n{text}");

        // Disabled segment 2 cannot be hit-tested; enabled segments 0 and 1 return their indices.
        assert_eq!(hit_test_segment_cell(&store, ltr_id, 2, 24, false), Some(0));
        assert_eq!(hit_test_segment_cell(&store, ltr_id, 12, 24, false), Some(1));
        assert_eq!(hit_test_segment_cell(&store, ltr_id, 22, 24, false), None);

        // Focus uses uniform accent pill + BOLD|UNDERLINE with NO REVERSE cutout.
        backend.set_focus(&store, Some(ltr_id), FocusModality::Keyboard);
        let row0_has_reverse = (0..36).any(|x| {
            backend
                .grid()
                .get(x, 0)
                .is_some_and(|c| c.attrs.contains(CellAttrs::REVERSE))
        });
        assert!(!row0_has_reverse, "focused active segment must NOT emit REVERSE cutout");
        let row0_has_underline = (0..36).any(|x| {
            backend
                .grid()
                .get(x, 0)
                .is_some_and(|c| c.attrs.contains(CellAttrs::UNDERLINE) && c.attrs.contains(CellAttrs::BOLD))
        });
        assert!(row0_has_underline, "focused active segment must highlight with BOLD|UNDERLINE");
    }

    #[test]
    fn narrow_widths_render_selected_option_and_light_contrast_meets_wcag() {
        use nativeview_abi::ColorRgba;
        use nativeview_backend_tui::contrast_ratio;

        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let narrow_id;
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .flex_direction(FlexDirection::Column)
                .width(Length::points(12.0 * 8.0))
                .height(Length::points(4.0 * 16.0));
            let opts = SegmentedOptions::new(vec![
                SegmentOptionItem::new("day", "Day"),
                SegmentOptionItem::new("week", "Week"),
                SegmentOptionItem {
                    value: "month".into(),
                    label: "Month".into(),
                    disabled: true,
                },
            ]);
            narrow_id = tx.create();
            tx.edit::<Layout>(narrow_id)
                .width(Length::points(3.0 * 8.0))
                .height(Length::points(16.0));
            tx.edit::<SegmentedControl>(narrow_id)
                .selected_index(nativeview_segmented_control::SegmentIndex(0));
            tx.set_resource(narrow_id, SegmentedControl::OPTIONS, Some(&opts));
            tx.set_children(NodeId::ROOT, &[narrow_id]);
            tx.commit_into(&mut changes);
        }

        let mut backend = TuiBackend::new(12, 4);
        register_on(&mut backend);
        backend.commit(&store, &changes).expect("commit");
        // Width 3 with brackets `[D]` shows selected option 0 ('D'), NOT dropped in favor of option 2.
        let snap = backend.snapshot_text();
        assert!(snap.contains("[D]"), "width=3 must display selected option 0, got:\n{snap}");

        // Light-mode brackets & dividers contrast against track >= 3.0:1.
        let bracket = backend.grid().get(0, 0).expect("bracket cell");
        let fg = bracket.fg.to_rgb().expect("fg rgb");
        let bg = bracket.bg.to_rgb().expect("bg rgb");
        assert!(
            contrast_ratio(
                ColorRgba::rgb(fg.0, fg.1, fg.2),
                ColorRgba::rgb(bg.0, bg.1, bg.2),
            ) >= 3.0,
            "Light segmented bracket contrast too low: fg={fg:?} bg={bg:?}"
        );

        // `cell_pointer_norm` returns valid norm for enabled option and None for disabled option.
        let sys = SegmentedControlTuiSystem;
        let bounds = CellRect::new(0, 0, 24, 1);
        assert!(sys.cell_pointer_norm(&store, narrow_id, 2, 0, bounds).is_some());
        assert!(sys.cell_pointer_norm(&store, narrow_id, 21, 0, bounds).is_none());
    }
}
