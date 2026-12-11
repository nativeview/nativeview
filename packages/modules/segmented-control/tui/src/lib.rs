//! TUI [`TuiTableSystem`] leaf adapter painting standalone [`SegmentedControl`]
//! (`nv.segmented_control`) controls onto terminal cell grids with zero hot-path allocations.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{
    str_display_width, BorderGlyphs, CellAttrs, CellMetrics, CellRect, TuiBackend, TuiPainter,
    TuiTableRegistry, TuiTableSystem,
};
use nativeview_compositor::CompositorTableSystem;
use nativeview_layout::{LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine};
use nativeview_segmented_control::policy::{
    segmented_control_accent_color, segmented_control_border_color, segmented_control_pill_color,
    segmented_control_text_color, segmented_control_track_color,
};
use nativeview_segmented_control::{
    read_segmented_options, segment_index_from_norm, SegmentedControl, MAX_SEGMENTS,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{has_visual_children, Interaction, Layout, Typography, Visual};

#[inline]
fn contrasting_ink(bg: ColorRgba) -> ColorRgba {
    let luma = (u32::from(bg.r) * 299 + u32::from(bg.g) * 587 + u32::from(bg.b) * 114) / 1000;
    if luma >= 150 {
        ColorRgba::rgb(0x0F, 0x17, 0x2A)
    } else {
        ColorRgba::WHITE
    }
}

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
        let total_cols = match read_segmented_options(ctx.store, row.options()) {
            Some(view) if !view.is_empty() => {
                let count = view.len().min(MAX_SEGMENTS);
                let mut max_seg = 3usize;
                for opt in view.iter().take(count) {
                    max_seg = max_seg.max(str_display_width(opt.label, true));
                }
                // Equal-width segments `(max_seg + 2)` + `(count - 1)` dividers + `2` outer brackets.
                count * (max_seg + 2) + count.saturating_sub(1) + 2
            }
            _ => 8,
        };
        Some(Size {
            width: (total_cols as f32) * self.metrics.cell_width,
            height: self.metrics.cell_height,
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
        TableSet(
            Visual::slot().bit()
                | Typography::slot().bit()
                | Interaction::slot().bit()
                | Layout::slot().bit(),
        )
    }
}

impl TuiTableSystem for SegmentedControlTuiSystem {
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
        let is_dark = painter.is_dark_color_scheme();
        let is_rtl = painter.is_rtl(store, node);

        let track_bg = ColorRgba::from_u32(segmented_control_track_color(is_dark).to_word());
        let border_fg = ColorRgba::from_u32(segmented_control_border_color(is_dark).to_word());
        let base_text = ColorRgba::from_u32(segmented_control_text_color(is_dark).to_word());
        let accent = ColorRgba::from_u32(
            row.tint()
                .unwrap_or_else(|| segmented_control_accent_color(is_dark))
                .to_word(),
        );
        let pill_bg = match row.tint() {
            Some(t) => ColorRgba::from_u32(t.to_word()),
            None if focused => accent,
            None => ColorRgba::from_u32(segmented_control_pill_color(is_dark).to_word()),
        };

        let has_explicit_bg = store
            .try_row::<Visual>(node)
            .is_some_and(|v| v.background().a() > 0 || !v.background_fill().is_none());
        if !has_explicit_bg {
            painter.fill_all(track_bg);
        }

        let bordered_box = h >= 3 && w >= 4;
        let (inner_x, inner_y, inner_w, inner_h) = if bordered_box {
            let frame_color = if focused && !disabled { accent } else { border_fg };
            let frame_glyphs = if focused && !disabled {
                BorderGlyphs::HEAVY
            } else {
                BorderGlyphs::ROUNDED
            };
            let frame_attrs = if disabled {
                CellAttrs::DIM
            } else if focused {
                CellAttrs::BOLD
            } else {
                CellAttrs::NONE
            };
            painter.stroke_border(CellRect::new(0, 0, w, h), frame_glyphs, frame_color, frame_attrs);
            (1u16, 1u16, w - 2, h - 2)
        } else if w >= 3 {
            let bracket_color = if focused && !disabled { accent } else { border_fg };
            let bracket_attrs = if disabled {
                CellAttrs::DIM
            } else if focused {
                CellAttrs::BOLD
            } else {
                CellAttrs::NONE
            };
            let row_y = h.saturating_sub(1) / 2;
            painter.put_char(0, row_y, '[', bracket_color, None, bracket_attrs);
            painter.put_char(w - 1, row_y, ']', bracket_color, None, bracket_attrs);
            (1u16, row_y, w - 2, 1u16)
        } else {
            (0u16, 0u16, w, h)
        };

        let Some(view) = read_segmented_options(store, row.options()) else {
            return true;
        };
        let count = view.len().min(MAX_SEGMENTS);
        if count == 0 || inner_w == 0 {
            return true;
        }

        let raw_sel = row.selected_index();
        let selected_idx = (raw_sel >= 0 && (raw_sel as usize) < count).then_some(raw_sel as usize);
        let visual_slot = |idx: usize| -> usize { if is_rtl { count - 1 - idx } else { idx } };
        let selected_vis = selected_idx.map(visual_slot);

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
            let div_attrs = if disabled {
                CellAttrs::DIM
            } else {
                CellAttrs::NONE
            };
            for boundary in 1..count {
                let (next_x, _) = seg_bounds(boundary);
                let div_x = next_x.saturating_sub(1);
                let touches_active =
                    selected_vis.is_some_and(|v| v == boundary || v + 1 == boundary);
                let div_fg = if touches_active && focused && !disabled {
                    accent
                } else {
                    border_fg
                };
                for dy in 0..inner_h {
                    painter.put_char(div_x, inner_y + dy, '│', div_fg, None, div_attrs);
                }
            }
        }

        // Paint each segment's fill and centered label.
        for (i, opt) in view.iter().take(count).enumerate() {
            let vis_i = visual_slot(i);
            let (sx, sw) = seg_bounds(vis_i);
            if sw == 0 {
                continue;
            }
            let seg_rect = CellRect::new(sx, inner_y, sw, inner_h);
            let is_selected = selected_idx == Some(i);
            let opt_disabled = disabled || opt.disabled;

            if is_selected && !disabled {
                painter.fill_rect(seg_rect, pill_bg);
            }

            let fg = if opt_disabled {
                border_fg
            } else if is_selected {
                contrasting_ink(pill_bg)
            } else {
                base_text
            };
            let mut attrs = if opt_disabled {
                CellAttrs::DIM
            } else if is_selected {
                CellAttrs::BOLD
            } else {
                CellAttrs::NONE
            };
            if is_selected && focused && !opt_disabled {
                attrs = attrs.union(CellAttrs::REVERSE);
            }
            if !opt.label.is_empty() {
                painter.draw_text_centered(seg_rect, opt.label, fg, attrs);
            }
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
            tx.edit::<SegmentedControl>(ltr_id).selected_index(1);
            tx.set_resource(ltr_id, SegmentedControl::OPTIONS, Some(&opts));

            rtl_id = tx.create();
            tx.edit::<Layout>(rtl_id).direction(Direction::Rtl);
            tx.edit::<SegmentedControl>(rtl_id).selected_index(0);
            tx.set_resource(rtl_id, SegmentedControl::OPTIONS, Some(&opts));

            bordered_id = tx.create();
            tx.edit::<Layout>(bordered_id)
                .width(Length::points(24.0 * 8.0))
                .height(Length::points(3.0 * 16.0));
            tx.edit::<SegmentedControl>(bordered_id).selected_index(0);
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

        // Focus adds REVERSE to the active segment label.
        backend.set_focus(&store, Some(ltr_id), FocusModality::Keyboard);
        let row0_has_reverse = (0..36).any(|x| {
            backend
                .grid()
                .get(x, 0)
                .is_some_and(|c| c.attrs.contains(CellAttrs::REVERSE))
        });
        assert!(row0_has_reverse, "focused active segment must highlight with REVERSE");
    }
}
