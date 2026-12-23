//! TUI [`TuiTableSystem`] leaf adapter for `nativeview-glass` (`nv.glass`).
//!
//! Runs in [`PluginPaintPhase::BeforeBackground`], sampling the underlying terminal cell
//! backgrounds, applying a zero-allocation separable blur + luminous glass wash + optional tint +
//! subtle top-left specular rim brightening so terminal UIs preserve crisp glass card contrast.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![warn(missing_docs)]

use std::sync::{Arc, Mutex};

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{
    apply_opacity, blend_over, rgba_to_color, CellRect, ScratchLease, TuiBackend, TuiPainter,
    TuiTableRegistry, TuiTableSystem,
};
use nativeview_compositor::{CompositorTableSystem, PluginPaintPhase};
use nativeview_glass::{Glass, GLASS_FLAG_INTERACTIVE};
use nativeview_layout::StoreLayoutEngine;
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{Layout, Visual};

const DARK_GLASS_BASE: ColorRgba = ColorRgba::rgb(28, 34, 46);
const LIGHT_GLASS_BASE: ColorRgba = ColorRgba::rgb(246, 249, 255);
const SPECULAR_RIM_COLOR: ColorRgba = ColorRgba::rgb(255, 255, 255);

#[derive(Default)]
struct GlassScratch {
    src: Vec<ColorRgba>,
    horiz: Vec<ColorRgba>,
}

/// [`TuiTableSystem`] rendering [`Glass`] (`nv.glass`) onto terminal cell grids with zero
/// steady-state heap allocations.
#[derive(Clone, Default)]
pub struct GlassTuiSystem {
    scratch: Arc<Mutex<GlassScratch>>,
}

impl GlassTuiSystem {
    /// Creates a new [`GlassTuiSystem`] with reusable scratch buffers.
    #[must_use]
    pub fn new() -> Self {
        Self {
            scratch: Arc::new(Mutex::new(GlassScratch::default())),
        }
    }
}

#[inline]
fn avg_span_h(src: &[ColorRgba], row_off: usize, x: usize, w: usize, radius: usize) -> ColorRgba {
    let x0 = x.saturating_sub(radius);
    let x1 = (x + radius + 1).min(w);
    let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
    for c in &src[row_off + x0..row_off + x1] {
        r += u32::from(c.r);
        g += u32::from(c.g);
        b += u32::from(c.b);
    }
    let count = (x1 - x0).max(1) as u32;
    let half = count / 2;
    ColorRgba::rgba(
        ((r + half) / count) as u8,
        ((g + half) / count) as u8,
        ((b + half) / count) as u8,
        255,
    )
}

#[inline]
fn avg_span_v(horiz: &[ColorRgba], x: usize, y: usize, w: usize, h: usize, radius: usize) -> ColorRgba {
    let y0 = y.saturating_sub(radius);
    let y1 = (y + radius + 1).min(h);
    let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
    for yy in y0..y1 {
        let c = horiz[yy * w + x];
        r += u32::from(c.r);
        g += u32::from(c.g);
        b += u32::from(c.b);
    }
    let count = (y1 - y0).max(1) as u32;
    let half = count / 2;
    ColorRgba::rgba(
        ((r + half) / count) as u8,
        ((g + half) / count) as u8,
        ((b + half) / count) as u8,
        255,
    )
}

impl CompositorTableSystem for GlassTuiSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Glass::slot()
    }

    #[inline]
    fn paint_phase(&self) -> PluginPaintPhase {
        PluginPaintPhase::BeforeBackground
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        TableSet(Visual::slot().bit() | Layout::slot().bit())
    }
}

impl TuiTableSystem for GlassTuiSystem {
    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut TuiPainter<'_>) -> bool {
        let Some(row) = store.try_row::<Glass>(node) else {
            return false;
        };
        let variant = row.variant();
        if variant.is_container() {
            return false;
        }
        let (w, h) = (painter.width(), painter.height());
        if w == 0 || h == 0 || painter.opacity() <= 0.001 {
            return false;
        }

        let interactive = (row.glass_flags() & GLASS_FLAG_INTERACTIVE) != 0;
        let optics = variant.resolve_optics(row.refraction(), row.specular(), interactive);
        let tint = variant.effective_tint(row.tint()).map(rgba_to_color);

        let clip = painter.clip();
        if clip.is_empty() {
            return false;
        }
        let (ox, oy) = painter.origin();
        let gx0 = ox.max(i32::from(clip.x));
        let gy0 = oy.max(i32::from(clip.y));
        let gx1 = ox.saturating_add(i32::from(w)).min(i32::from(clip.right()));
        let gy1 = oy.saturating_add(i32::from(h)).min(i32::from(clip.bottom()));
        if gx1 <= gx0 || gy1 <= gy0 {
            return false;
        }
        let lx0 = (gx0 - ox) as u16;
        let ly0 = (gy0 - oy) as u16;
        let vw = (gx1 - gx0) as u16;
        let vh = (gy1 - gy0) as u16;
        let uw = usize::from(vw);
        let uh = usize::from(vh);
        let total = uw.saturating_mul(uh);
        let cell_radius = ((optics.blur_sigma / 8.0).round() as usize).clamp(1, 3);
        let wash = apply_opacity(
            if painter.is_dark_color_scheme() {
                DARK_GLASS_BASE
            } else {
                LIGHT_GLASS_BASE
            },
            (optics.base_tint_alpha + 0.14).clamp(0.08, 0.55),
        );
        let rim = apply_opacity(SPECULAR_RIM_COLOR, (optics.specular * 0.24).clamp(0.0, 0.35));

        let mut lease = ScratchLease::take(&self.scratch);
        let scratch: &mut GlassScratch = &mut lease;
        scratch.src.clear();
        let src_cap = scratch.src.capacity();
        scratch.src.reserve(total.saturating_sub(src_cap));
        for y in 0..vh {
            for x in 0..vw {
                let bg = painter.bg_rgba_at(lx0 + x, ly0 + y);
                scratch.src.push(bg);
            }
        }
        scratch.horiz.clear();
        let horiz_cap = scratch.horiz.capacity();
        scratch.horiz.reserve(total.saturating_sub(horiz_cap));
        for y in 0..uh {
            let row_off = y * uw;
            for x in 0..uw {
                scratch
                    .horiz
                    .push(avg_span_h(&scratch.src, row_off, x, uw, cell_radius));
            }
        }
        let opacity = painter.opacity();
        for y in 0..uh {
            let ly = ly0 + y as u16;
            let on_top_or_bottom = ly == 0 || ly + 1 == h;
            for x in 0..uw {
                let lx = lx0 + x as u16;
                let blurred = avg_span_v(&scratch.horiz, x, y, uw, uh, cell_radius);
                let mut color = blend_over(wash, blurred);
                if let Some(t) = tint {
                    color = blend_over(t, color);
                }
                if on_top_or_bottom || lx == 0 || lx + 1 == w {
                    color = blend_over(rim, color);
                }
                let final_c = if opacity < 0.999 {
                    blend_over(apply_opacity(color, opacity), scratch.src[y * uw + x])
                } else {
                    color
                };
                painter.fill_rect(CellRect::new(lx, ly, 1, 1), final_c);
            }
        }
        true
    }
}

/// Registers [`GlassTuiSystem`] on a [`TuiTableRegistry`].
#[inline]
pub fn register(registry: &mut TuiTableRegistry) {
    registry.register(GlassTuiSystem::new());
}

/// Registers [`GlassTuiSystem`] directly on a [`TuiBackend`].
#[inline]
pub fn register_on<E: StoreLayoutEngine>(backend: &mut TuiBackend<E>) {
    backend.register_table_system(GlassTuiSystem::new());
}

#[cfg(test)]
mod tests {
    use nativeview_backend_tui::TuiBackend;
    use nativeview_engine::StoreBackend;
    use nativeview_glass::GlassSpec;
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
    use nativeview_tables::tables::{register_core_tables, Layout, Position, Visual};

    use super::*;

    #[test]
    fn tui_glass_paints_frosted_backdrop_and_rim() {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut backend = TuiBackend::new(40, 12);
        register_on(&mut backend);

        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(320.0))
            .height(Length::points(192.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(20, 80, 180));
        let card = tx.create();
        tx.edit::<Layout>(card)
            .position(Position::Absolute)
            .inset_left(Length::points(40.0))
            .inset_top(Length::points(32.0))
            .width(Length::points(160.0))
            .height(Length::points(96.0));
        GlassSpec::regular().interactive(true).apply_to(&mut tx, card);
        tx.set_children(NodeId::ROOT, &[card]);
        let mut cs = ChangeSet::default();
        tx.commit_into(&mut cs);
        backend.commit(&store, &cs).unwrap();
        backend.paint_with_store(&store);
        let inside = backend.grid().cell_bg_rgba(8, 3);
        let outside = backend.grid().cell_bg_rgba(1, 1);
        assert_ne!(inside, outside, "TUI glass must alter backdrop cells inside the glass box");
    }
}
