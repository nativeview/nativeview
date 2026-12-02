//! Skia adapter for `nve-date-text` (`SkiaTableSystem`).
//!
//! Formats [`DateText`] rows into a fixed stack buffer (zero heap allocations) and paints glyphs
//! via `nve_backend_skia::gpu::skia_primitives::draw_bitmap_text_skia`, honoring `Typography`
//! font size, weight, alignment, and color when attached.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use nve_abi::ColorRgba;
use nve_backend_skia::gpu::skia_primitives::draw_bitmap_text_skia;
use nve_backend_skia::{PluginCanvas, SkiaTableSystem, TextAlign};
use nve_date_text::{DateText, StackTextBuf};
use nve_engine::LayoutRect;
use nve_store::{NodeId, NodeStore, NveTable, TableSlot};
use nve_tables::tables::{TextAlign as TableTextAlign, Typography};
use skia_safe::Paint;

/// `SkiaTableSystem` plugin painting [`DateText`] (`nve.date_text`) strings natively via Skia.
#[derive(Debug, Default, Clone, Copy)]
pub struct DateTextSkiaSystem {
    pinned_epoch_s: Option<i64>,
}

impl DateTextSkiaSystem {
    /// Creates a plugin reading the system wall clock at paint time.
    #[inline]
    pub const fn new() -> Self {
        Self {
            pinned_epoch_s: None,
        }
    }

    /// Creates a plugin pinned to `epoch_s` for deterministic rendering and tests.
    #[inline]
    pub const fn with_fixed_now(epoch_s: i64) -> Self {
        Self {
            pinned_epoch_s: Some(epoch_s),
        }
    }
}

impl SkiaTableSystem for DateTextSkiaSystem {
    fn slot(&self) -> TableSlot {
        DateText::slot()
    }

    fn composites_src_over(&self) -> bool {
        true
    }

    fn watches_slot(&self, slot: TableSlot) -> bool {
        slot == Typography::slot()
    }

    fn is_time_varying(&self, store: &NodeStore, node: NodeId) -> bool {
        store
            .try_row::<DateText>(node)
            .is_some_and(|row| row.is_time_varying())
    }

    fn paint(&self, store: &NodeStore, node: NodeId, target: &PluginCanvas<'_>) -> bool {
        let Some(row) = store.try_row::<DateText>(node) else {
            return false;
        };
        let (w, h) = (target.width(), target.height());
        if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
            return false;
        }

        let now_s = self.pinned_epoch_s.unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs() as i64)
        });
        let mut stack = StackTextBuf::new();
        let text = row.resolve_str(now_s, &mut stack);
        if text.is_empty() {
            return false;
        }

        let (font_size, font_weight, align, color) =
            if let Some(typo) = store.try_row::<Typography>(node) {
                let fs = if typo.font_size().is_finite() && typo.font_size() > 0.0 {
                    typo.font_size()
                } else {
                    (h * 0.65).clamp(10.0, 28.0)
                };
                let mapped_align = match typo.text_align() {
                    TableTextAlign::Center => TextAlign::Center,
                    TableTextAlign::Right => TextAlign::Right,
                    _ => TextAlign::Left,
                };
                (
                    fs,
                    typo.font_weight(),
                    mapped_align,
                    ColorRgba::from(typo.color()),
                )
            } else {
                (
                    (h * 0.65).clamp(10.0, 28.0),
                    400,
                    TextAlign::Left,
                    ColorRgba::from(target.inherited_text_color()),
                )
            };

        let mut paint = Paint::default();
        draw_bitmap_text_skia(
            target.canvas(),
            &mut paint,
            LayoutRect {
                x: 0.0,
                y: 0.0,
                width: w,
                height: h,
            },
            text,
            font_size,
            font_weight,
            align,
            color,
        );
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nve_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer};
    use nve_date_text::DateTextMode;
    use nve_store::{ChangeSet, Rgba};
    use skia_safe::Color;

    nve_test_support::install_counting_allocator!();

    #[test]
    fn date_text_skia_paints_formatted_countdown_with_zero_allocs() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let n = tx.create();
        tx.edit::<DateText>(n)
            .start_epoch_s(1000)
            .target_epoch_s(1090)
            .mode(DateTextMode::BoundedCountdown);
        tx.set_children(NodeId::ROOT, &[n]);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let sys = DateTextSkiaSystem::with_fixed_now(1030);
        let mut surf = CpuSkiaSurface::new_with_scale(80, 24, 1.0).expect("cpu surface");
        surf.canvas().clear(Color::BLACK);
        let target = PluginCanvas::new(surf.canvas(), 80.0, 24.0, Rgba::WHITE);
        let (painted, allocs) = nve_test_support::count_allocs(|| sys.paint(&store, n, &target));
        assert!(painted);
        assert_eq!(allocs, 0, "date-text Skia paint must be 0-alloc");

        let mut buf = PixelBuffer::new(80, 24);
        surf.copy_to_pixel_buffer(&mut buf).expect("readback");
        let lit_pixels = (0..80u32)
            .flat_map(|x| (0..24u32).map(move |y| (x, y)))
            .filter(|&(x, y)| buf.get_rgb(x, y).is_some_and(|(r, g, b)| r > 200 && g > 200 && b > 200))
            .count();
        assert!(lit_pixels > 10, "expected visible white glyph pixels, got {lit_pixels}");
    }

    #[test]
    fn date_text_skia_honors_typography_watches_slot_and_untruncated_long_fallback() {
        let long_fallback = format!("{}END", ".".repeat(70));
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let styled = tx.create();
        let long_fb_node = tx.create();
        tx.edit::<DateText>(styled)
            .target_epoch_s(1_709_215_509)
            .mode(DateTextMode::Date);
        tx.edit::<Typography>(styled)
            .font_size(14.0)
            .font_weight(700)
            .text_align(TableTextAlign::Center)
            .color(Rgba::rgb(255, 0, 0));
        tx.edit::<DateText>(long_fb_node)
            .mode(DateTextMode::Timer)
            .fallback(&long_fallback);
        tx.set_children(NodeId::ROOT, &[styled, long_fb_node]);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let sys = DateTextSkiaSystem::with_fixed_now(1000);
        assert!(sys.watches_slot(Typography::slot()));
        assert!(!sys.is_time_varying(&store, styled), "static Date mode caches cleanly");
        assert!(!sys.is_time_varying(&store, long_fb_node), "static fallback caches cleanly");

        // Styled node honors Typography color (red) instead of inherited white text color.
        let mut surf = CpuSkiaSurface::new_with_scale(140, 28, 1.0).expect("cpu surface");
        surf.canvas().clear(Color::BLACK);
        let target = PluginCanvas::new(surf.canvas(), 140.0, 28.0, Rgba::WHITE);
        let (painted, allocs) = nve_test_support::count_allocs(|| sys.paint(&store, styled, &target));
        assert!(painted);
        assert_eq!(allocs, 0);
        let mut buf = PixelBuffer::new(140, 28);
        surf.copy_to_pixel_buffer(&mut buf).expect("readback");
        let red_pixels = (0..140u32)
            .flat_map(|x| (0..28u32).map(move |y| (x, y)))
            .filter(|&(x, y)| buf.get_rgb(x, y).is_some_and(|(r, g, b)| r > 200 && g < 40 && b < 40))
            .count();
        assert!(red_pixels > 10, "expected red Typography glyphs, got {red_pixels}");

        // > 64 B fallback borrows verbatim (zero truncation) and paints with 0 allocs onto a wide canvas.
        let mut wide = CpuSkiaSurface::new_with_scale(800, 20, 1.0).expect("wide cpu surface");
        wide.canvas().clear(Color::BLACK);
        let wide_target = PluginCanvas::new(wide.canvas(), 800.0, 20.0, Rgba::WHITE);
        let (fb_painted, fb_allocs) =
            nve_test_support::count_allocs(|| sys.paint(&store, long_fb_node, &wide_target));
        assert!(fb_painted);
        assert_eq!(fb_allocs, 0);
        let mut wide_buf = PixelBuffer::new(800, 20);
        wide.copy_to_pixel_buffer(&mut wide_buf).expect("readback");
        // Verify glyphs painted past x=500 (past 64 chars at ~8px/char -> proves "END" wasn't truncated!).
        let tail_lit = (500..800u32)
            .flat_map(|x| (0..20u32).map(move |y| (x, y)))
            .filter(|&(x, y)| wide_buf.get_rgb(x, y).is_some_and(|(r, g, b)| r > 200 && g > 200 && b > 200))
            .count();
        assert!(tail_lit > 10, "expected untruncated >64 B fallback tail pixels past x=500, got {tail_lit}");
    }
}
