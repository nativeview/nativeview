//! TUI [`TuiTableSystem`] leaf adapter painting standalone [`Slider`] (`nv.slider`) controls onto
//! terminal cell grids with zero hot-path heap allocations.
//!
//! ## Registration
//!
//! ```rust,no_run
//! use nativeview_backend_tui::TuiBackend;
//!
//! let mut backend = TuiBackend::new(80, 24);
//! nativeview_slider_tui::register_on(&mut backend);
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

use std::sync::Arc;

use nativeview_backend_tui::{
    contrasting_ink, default_control_watched_slots, ensure_min_contrast, muted_glyph_color,
    rgba_to_color, CellAttrs, CellMetrics, CellRect, TuiBackend, TuiPainter, TuiTableRegistry,
    TuiTableSystem,
};
use nativeview_compositor::CompositorTableSystem;
use nativeview_layout::{LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine};
use nativeview_slider::policy::{slider_default_length, slider_fill_color};
use nativeview_slider::{
    Slider, SliderStyle, quantize_slider_ticks, slider_fill_span, slider_fraction,
    slider_neutral_fraction, slider_tick_fraction,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{has_visual_children, Interaction};

#[inline]
fn cell_off(frac: f32, span: u16, invert: bool) -> u16 {
    let clamped = if frac.is_finite() { frac.clamp(0.0, 1.0) } else { 0.0 };
    let raw = (f32::from(span) * clamped).round() as u16;
    let bounded = raw.min(span);
    if invert { span.saturating_sub(bounded) } else { bounded }
}

#[inline]
fn is_tick_cell(off: u16, span: u16, tick_count: u16, invert: bool) -> bool {
    if tick_count < 2 || span == 0 {
        return false;
    }
    let logical_off = if invert { span.saturating_sub(off) } else { off };
    let f = f32::from(logical_off) / f32::from(span);
    let intervals = f32::from(tick_count - 1);
    let idx = (f * intervals).round().clamp(0.0, intervals) as u16;
    cell_off(slider_tick_fraction(idx, tick_count), span, invert) == off
}

/// Converts a node-local cell coordinate `(local_col, local_row)` inside a `width × height`
/// slider track into a normalized `0.0..=1.0` fraction matching the painted thumb geometry.
#[inline]
pub fn slider_fraction_at_cell(
    local_col: u16,
    local_row: u16,
    width: u16,
    height: u16,
    vertical: bool,
    rtl: bool,
) -> f32 {
    if vertical {
        let span = height.saturating_sub(1);
        if span == 0 {
            return 0.0;
        }
        let clamped = local_row.min(span);
        1.0 - (f32::from(clamped) / f32::from(span))
    } else {
        let span = width.saturating_sub(1);
        if span == 0 {
            return 0.0;
        }
        let clamped = local_col.min(span);
        let raw = f32::from(clamped) / f32::from(span);
        if rtl { 1.0 - raw } else { raw }
    }
}

/// Cell-multiple [`LeafMeasureHook`] for standalone `nv.slider` nodes on terminal grids.
pub struct SliderTuiMeasureHook {
    metrics: CellMetrics,
}

impl Default for SliderTuiMeasureHook {
    fn default() -> Self {
        Self::new(CellMetrics::default())
    }
}

impl SliderTuiMeasureHook {
    /// Creates a slider measure hook aligned to `metrics`.
    #[inline]
    pub const fn new(metrics: CellMetrics) -> Self {
        Self { metrics }
    }
}

impl LeafMeasureHook for SliderTuiMeasureHook {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        if has_visual_children(ctx.store, ctx.node) {
            return None;
        }
        let row = ctx.store.try_row::<Slider>(ctx.node)?;
        let metrics = self.metrics.resolve_from_measurer(ctx.text_measurer);
        let default_len = slider_default_length();
        if row.vertical() {
            let rows = (default_len / metrics.cell_height).round().max(4.0);
            Some(Size {
                width: metrics.cell_width,
                height: rows * metrics.cell_height,
            })
        } else {
            let cols = (default_len / metrics.cell_width).round().max(6.0);
            Some(Size {
                width: cols * metrics.cell_width,
                height: metrics.cell_height,
            })
        }
    }
}

/// [`TuiTableSystem`] plugin painting standalone [`Slider`] (`nv.slider`) nodes on a terminal
/// cell grid.
#[derive(Debug, Default, Clone, Copy)]
pub struct SliderTuiSystem;

impl CompositorTableSystem for SliderTuiSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Slider::slot()
    }

    #[inline]
    fn invalidates_on_children(&self) -> bool {
        true
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        default_control_watched_slots()
    }
}

impl TuiTableSystem for SliderTuiSystem {
    fn cell_pointer_norm(
        &self,
        store: &NodeStore,
        node: NodeId,
        rel_col: i32,
        rel_row: i32,
        bounds: CellRect,
    ) -> Option<(f32, f32)> {
        if has_visual_children(store, node) || bounds.is_empty() {
            return None;
        }
        let _row = store.try_row::<Slider>(node)?;
        let clamped_col = rel_col.clamp(0, i32::from(bounds.width.saturating_sub(1))) as u16;
        let clamped_row = rel_row.clamp(0, i32::from(bounds.height.saturating_sub(1))) as u16;
        let nx = slider_fraction_at_cell(clamped_col, 0, bounds.width, bounds.height, false, false);
        let ny = 1.0 - slider_fraction_at_cell(0, clamped_row, bounds.width, bounds.height, true, false);
        Some((nx, ny))
    }

    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut TuiPainter<'_>) -> bool {
        if has_visual_children(store, node) {
            return false;
        }
        let Some(row) = store.try_row::<Slider>(node) else {
            return false;
        };
        if painter.width() == 0 || painter.height() == 0 {
            return false;
        }

        let inner = painter.content_rect(store, node);
        let core_disabled = store
            .try_row::<Interaction>(node)
            .is_some_and(|i| i.disabled());
        let disabled = row.disabled() || core_disabled;
        let focused = painter.is_focused();
        let active = painter.is_active();
        let hovered = painter.is_hovered();
        let emphasized = (focused || active) && !disabled;
        let qv = quantize_slider_ticks(
            row.value(),
            row.min(),
            row.max(),
            row.step(),
            row.tick_count(),
            row.snap_to_ticks(),
        );
        let frac = slider_fraction(qv, row.min(), row.max());
        let is_fluid = row.style() == SliderStyle::Fluid;
        let neutral_frac = slider_neutral_fraction(row.neutral_value(), row.min(), row.max());
        let (fill_f0, fill_f1) = slider_fill_span(frac, neutral_frac);
        let has_fill = (fill_f1 - fill_f0) > 1e-6;
        let tick_count = row.tick_count();
        let vertical = row.vertical();
        let is_rtl = !vertical && painter.is_rtl(store, node);
        let invert = vertical || is_rtl;

        let sample_y = inner.y.saturating_add(inner.height.saturating_sub(1) / 2);
        let cell_bg = painter.bg_rgba_at(inner.x, sample_y);
        let raw_accent = rgba_to_color(row.tint().unwrap_or_else(slider_fill_color));
        let accent = ensure_min_contrast(raw_accent, cell_bg, 3.0);
        let muted = ensure_min_contrast(
            muted_glyph_color(painter.is_dark_color_scheme()),
            cell_bg,
            3.0,
        );
        let (fill_fg, track_fg, thumb_fg) = if disabled {
            (muted, muted, muted)
        } else {
            let thumb = if emphasized {
                contrasting_ink(accent)
            } else {
                accent
            };
            (accent, muted, thumb)
        };

        let fill_attrs = if emphasized || (hovered && !disabled) {
            CellAttrs::BOLD
        } else {
            CellAttrs::NONE
        };
        let track_attrs = CellAttrs::NONE;
        let thumb_glyph = if emphasized { '◉' } else { '●' };
        let thumb_bg = if emphasized { Some(accent) } else { None };
        let thumb_attrs = if emphasized || (hovered && !disabled) {
            CellAttrs::BOLD
        } else {
            CellAttrs::NONE
        };

        let len = if vertical { inner.height } else { inner.width };
        let span = len.saturating_sub(1);
        let thumb_off = cell_off(frac, span, invert);
        let neutral_off = neutral_frac.map(|nf| cell_off(nf, span, invert));
        let fill_a = cell_off(fill_f0, span, invert);
        let fill_b = cell_off(fill_f1, span, invert);
        let (fill_lo, fill_hi) = if fill_a <= fill_b { (fill_a, fill_b) } else { (fill_b, fill_a) };
        let fixed_coord = if vertical {
            inner.x.saturating_add(inner.width.saturating_sub(1) / 2)
        } else {
            inner.y.saturating_add(inner.height.saturating_sub(1) / 2)
        };

        for d in 0..len {
            let (x, y) = if vertical {
                (fixed_coord, inner.y.saturating_add(d))
            } else {
                (inner.x.saturating_add(d), fixed_coord)
            };
            let is_neutral = neutral_off == Some(d);
            let is_tick = is_tick_cell(d, span, tick_count, invert);
            let in_fill = has_fill && d >= fill_lo && d <= fill_hi;

            if is_fluid {
                if is_neutral {
                    let fg = if in_fill && !disabled { contrasting_ink(accent) } else { fill_fg };
                    let bg = if in_fill && !disabled { Some(accent) } else { None };
                    painter.put_char(x, y, '◆', fg, bg, fill_attrs);
                } else if in_fill {
                    if is_tick && !disabled {
                        painter.put_char(x, y, '▪', contrasting_ink(accent), Some(accent), fill_attrs);
                    } else {
                        let glyph = if disabled { '▓' } else { '█' };
                        painter.put_char(x, y, glyph, fill_fg, None, fill_attrs);
                    }
                } else if is_tick {
                    painter.put_char(x, y, '▪', track_fg, None, track_attrs);
                } else {
                    let glyph = if emphasized || (hovered && !disabled) { '▒' } else { '░' };
                    painter.put_char(x, y, glyph, track_fg, None, track_attrs);
                }
            } else if d == thumb_off {
                painter.put_char(x, y, thumb_glyph, thumb_fg, thumb_bg, thumb_attrs);
            } else if is_neutral {
                painter.put_char(x, y, '◆', fill_fg, None, fill_attrs);
            } else {
                let is_filled = if neutral_frac.is_some() {
                    in_fill
                } else if invert {
                    d > thumb_off
                } else {
                    d < thumb_off
                };
                if is_filled {
                    let glyph = if vertical { '┃' } else { '━' };
                    painter.put_char(x, y, glyph, fill_fg, None, fill_attrs);
                } else if is_tick {
                    painter.put_char(x, y, '┼', track_fg, None, track_attrs);
                } else {
                    let glyph = if vertical { '│' } else { '─' };
                    painter.put_char(x, y, glyph, track_fg, None, track_attrs);
                }
            }
        }

        true
    }
}

/// Registers [`SliderTuiSystem`] on `registry`.
pub fn register(registry: &mut TuiTableRegistry) {
    registry.register(SliderTuiSystem);
}

/// Registers both [`SliderTuiSystem`] and [`SliderTuiMeasureHook`] on `backend`.
pub fn register_on<L: StoreLayoutEngine>(backend: &mut TuiBackend<L>) {
    let metrics = backend.metrics();
    backend.register_table_system(SliderTuiSystem);
    backend.register_measure_hook(Slider::slot(), Arc::new(SliderTuiMeasureHook::new(metrics)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_engine::StoreBackend;
    use nativeview_slider::SliderValue;
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::{Direction, FlexDirection, Interaction, Layout};
    use nativeview_tables::FocusModality;

    #[test]
    fn horizontal_vertical_rtl_and_focus_render_expected_glyphs() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (h_id, v_id, rtl_id);
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .flex_direction(FlexDirection::Column)
                .width(Length::points(24.0 * 8.0))
                .height(Length::points(12.0 * 16.0));

            h_id = tx.create();
            tx.edit::<Interaction>(h_id).focusable(true);
            tx.edit::<Layout>(h_id)
                .width(Length::points(11.0 * 8.0))
                .height(Length::points(16.0));
            SliderValue {
                value: 50.0,
                min: 0.0,
                max: 100.0,
                ..Default::default()
            }
            .write(&mut tx, h_id);

            rtl_id = tx.create();
            tx.edit::<Layout>(rtl_id)
                .direction(Direction::Rtl)
                .width(Length::points(11.0 * 8.0))
                .height(Length::points(16.0));
            SliderValue {
                value: 20.0,
                min: 0.0,
                max: 100.0,
                ..Default::default()
            }
            .write(&mut tx, rtl_id);

            v_id = tx.create();
            tx.edit::<Layout>(v_id)
                .width(Length::points(8.0))
                .height(Length::points(5.0 * 16.0));
            SliderValue {
                value: 50.0,
                min: 0.0,
                max: 100.0,
                vertical: true,
                ..Default::default()
            }
            .write(&mut tx, v_id);

            tx.set_children(NodeId::ROOT, &[h_id, rtl_id, v_id]);
            tx.commit_into(&mut changes);
        }

        let mut backend = TuiBackend::new(24, 12);
        register_on(&mut backend);
        backend.commit(&store, &changes).expect("commit");
        let text = backend.snapshot_text();
        assert!(text.contains("━━━━━●─────"), "expected 50% horizontal slider in:\n{text}");
        assert!(text.contains("────────●━━"), "expected 20% RTL slider in:\n{text}");
        assert!(text.contains('│') && text.contains('┃'), "expected vertical slider in:\n{text}");

        backend.set_focus(&store, Some(h_id), FocusModality::Keyboard);
        assert!(
            backend.snapshot_text().contains("━━━━━◉─────"),
            "focused slider thumb must render highlighted ◉"
        );
    }

    #[test]
    fn fraction_at_cell_maps_edges_and_orientations() {
        assert_eq!(slider_fraction_at_cell(0, 0, 11, 1, false, false), 0.0);
        assert_eq!(slider_fraction_at_cell(5, 0, 11, 1, false, false), 0.5);
        assert_eq!(slider_fraction_at_cell(10, 0, 11, 1, false, false), 1.0);
        assert_eq!(slider_fraction_at_cell(0, 0, 11, 1, false, true), 1.0);
        assert_eq!(slider_fraction_at_cell(0, 0, 1, 5, true, false), 1.0);
        assert_eq!(slider_fraction_at_cell(0, 4, 1, 5, true, false), 0.0);
    }

    #[test]
    fn narrow_widths_cell_pointer_norm_and_light_contrast() {
        use nativeview_abi::ColorRgba;
        use nativeview_backend_tui::contrast_ratio;
        use nativeview_store::Rgba;
        use nativeview_tables::tables::Visual;

        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (s_id, dis_id);
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .flex_direction(FlexDirection::Column)
                .width(Length::points(12.0 * 8.0))
                .height(Length::points(4.0 * 16.0));
            tx.edit::<Visual>(NodeId::ROOT).background(Rgba::from(ColorRgba::WHITE));

            s_id = tx.create();
            tx.edit::<Layout>(s_id)
                .width(Length::points(4.0 * 8.0))
                .height(Length::points(16.0));
            SliderValue {
                value: 0.0,
                min: 0.0,
                max: 100.0,
                ..Default::default()
            }
            .write(&mut tx, s_id);

            dis_id = tx.create();
            tx.edit::<Layout>(dis_id)
                .width(Length::points(4.0 * 8.0))
                .height(Length::points(16.0));
            SliderValue {
                value: 50.0,
                min: 0.0,
                max: 100.0,
                disabled: true,
                ..Default::default()
            }
            .write(&mut tx, dis_id);

            tx.set_children(NodeId::ROOT, &[s_id, dis_id]);
            tx.commit_into(&mut changes);
        }

        let mut backend = TuiBackend::new(12, 4);
        backend.set_default_bg(ColorRgba::WHITE);
        register_on(&mut backend);
        backend.commit(&store, &changes).expect("commit");

        // Light unfilled track and disabled track both meet >= 3.0:1 contrast on #FFFFFF.
        let track_fg = backend.grid().get(2, 0).expect("track").fg.to_rgb().expect("rgb");
        let dis_fg = backend.grid().get(2, 1).expect("disabled").fg.to_rgb().expect("rgb");
        assert!(contrast_ratio(ColorRgba::rgb(track_fg.0, track_fg.1, track_fg.2), ColorRgba::WHITE) >= 3.0);
        assert!(contrast_ratio(ColorRgba::rgb(dis_fg.0, dis_fg.1, dis_fg.2), ColorRgba::WHITE) >= 3.0);

        // `cell_pointer_norm` maps col 0 -> 0.0, col w-1 -> 1.0, and clamps dragged-past-edge coords.
        let sys = SliderTuiSystem;
        let bounds = CellRect::new(0, 0, 4, 1);
        assert_eq!(sys.cell_pointer_norm(&store, s_id, 0, 0, bounds).map(|v| v.0), Some(0.0));
        assert_eq!(sys.cell_pointer_norm(&store, s_id, 3, 0, bounds).map(|v| v.0), Some(1.0));
        assert_eq!(sys.cell_pointer_norm(&store, s_id, -2, 0, bounds).map(|v| v.0), Some(0.0));
        assert_eq!(sys.cell_pointer_norm(&store, s_id, 9, 0, bounds).map(|v| v.0), Some(1.0));
    }

    #[test]
    fn annotate_cell_pointer_norms_honors_padding_and_border_inset() {
        use nativeview_abi::{
            EventBatchBuf, EventFlags, InteractionEvent, PointerEventInput, SurfaceId, TimestampUs,
        };
        use nativeview_tables::tables::Visual;

        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let s_id = {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(12.0 * 8.0))
                .height(Length::points(4.0 * 16.0));
            let id = tx.create();
            // 10 cols wide with 1-col border + 1-col padding on each side => content cols 2..8 (width 6).
            tx.edit::<Layout>(id)
                .width(Length::points(10.0 * 8.0))
                .height(Length::points(3.0 * 16.0))
                .padding_left(Length::points(8.0))
                .padding_right(Length::points(8.0));
            tx.edit::<Visual>(id).border_width(1.0);
            SliderValue {
                value: 50.0,
                min: 0.0,
                max: 100.0,
                ..Default::default()
            }
            .write(&mut tx, id);
            tx.set_children(NodeId::ROOT, &[id]);
            tx.commit_into(&mut changes);
            id
        };

        let mut backend = TuiBackend::new(12, 4);
        register_on(&mut backend);
        backend.commit(&store, &changes).expect("commit");

        let probe = |col: u16| -> f32 {
            let mut batch = EventBatchBuf::new();
            batch.push_pointer(PointerEventInput {
                surface: SurfaceId::ROOT,
                node: s_id,
                timestamp: TimestampUs(1),
                event: InteractionEvent::PointerDown,
                x: f32::from(col) * 8.0 + 4.0,
                y: 20.0,
                pointer_id: 1,
                pointer_type: nativeview_abi::NV_POINTER_TYPE_MOUSE,
                buttons: 1,
                primary: true,
                flags: EventFlags::EMPTY,
                norm: None,
            });
            backend.annotate_cell_pointer_norms(&store, col, 1, &mut batch);
            batch
                .as_validated()
                .get(0)
                .expect("ev")
                .target_norm_x()
                .expect("norm_x")
        };
        assert_eq!(probe(2), 0.0, "leftmost content cell must map to 0.0");
        assert_eq!(probe(7), 1.0, "rightmost content cell must map to 1.0");
    }

    #[test]
    fn fluid_capsule_neutral_anchor_and_ticks_render_without_thumb() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (fluid_id, neutral_id, ticks_id);
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .flex_direction(FlexDirection::Column)
                .width(Length::points(16.0 * 8.0))
                .height(Length::points(6.0 * 16.0));

            fluid_id = tx.create();
            tx.edit::<Layout>(fluid_id)
                .width(Length::points(11.0 * 8.0))
                .height(Length::points(16.0));
            SliderValue {
                value: 50.0,
                min: 0.0,
                max: 100.0,
                style: SliderStyle::Fluid,
                ..Default::default()
            }
            .write(&mut tx, fluid_id);

            neutral_id = tx.create();
            tx.edit::<Layout>(neutral_id)
                .width(Length::points(11.0 * 8.0))
                .height(Length::points(16.0));
            SliderValue {
                value: -50.0,
                min: -100.0,
                max: 100.0,
                style: SliderStyle::Fluid,
                neutral_value: Some(0.0),
                ..Default::default()
            }
            .write(&mut tx, neutral_id);

            ticks_id = tx.create();
            tx.edit::<Layout>(ticks_id)
                .width(Length::points(11.0 * 8.0))
                .height(Length::points(16.0));
            SliderValue {
                value: 0.0,
                min: 0.0,
                max: 100.0,
                style: SliderStyle::Fluid,
                tick_count: 3,
                snap_to_ticks: true,
                ..Default::default()
            }
            .write(&mut tx, ticks_id);

            tx.set_children(NodeId::ROOT, &[fluid_id, neutral_id, ticks_id]);
            tx.commit_into(&mut changes);
        }

        let mut backend = TuiBackend::new(16, 6);
        register_on(&mut backend);
        backend.commit(&store, &changes).expect("commit");
        let text = backend.snapshot_text();
        let lines: Vec<&str> = text.lines().collect();
        assert!(
            lines[0].starts_with("██████░░░░░"),
            "fluid 50% capsule must be thumbless solid bar, got: {:?}",
            lines[0]
        );
        assert!(!lines[0].contains('●') && !lines[0].contains('◉'));
        assert!(
            lines[1].contains('◆') && lines[1].contains('█') && lines[1].contains('░'),
            "fluid neutral slider must render bidirectional fill and ◆ anchor, got: {:?}",
            lines[1]
        );
        assert!(
            lines[2].starts_with("▪░░░░▪░░░░▪"),
            "fluid slider with 3 ticks at 0% must render tick markers, got: {:?}",
            lines[2]
        );
    }
}
