//! Skia adapter for `nve-date-text` (`SkiaTableSystem`).
//!
//! Formats [`DateText`] rows into a fixed stack buffer (zero heap allocations) and paints glyphs
//! via `nve_backend_skia::gpu::skia_primitives::draw_bitmap_text_skia`, honoring `Typography`
//! font size, weight, alignment, and color when attached.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use core::fmt;

use nve_abi::ColorRgba;
use nve_backend_skia::gpu::skia_primitives::draw_bitmap_text_skia;
use nve_backend_skia::{PluginCanvas, SkiaTableSystem, TextAlign};
use nve_date_text::DateText;
use nve_engine::LayoutRect;
use nve_store::{NodeId, NodeStore, NveTable, TableSlot};
use nve_tables::tables::{TextAlign as TableTextAlign, Typography};
use skia_safe::Paint;

/// Stack-allocated UTF-8 scratch buffer for zero-alloc date/timer formatting.
struct StackTextBuf {
    bytes: [u8; 64],
    len: usize,
}

impl StackTextBuf {
    #[inline]
    const fn new() -> Self {
        Self {
            bytes: [0; 64],
            len: 0,
        }
    }

    #[inline]
    fn as_str(&self) -> &str {
        // SAFETY: `write_str` only copies valid UTF-8 chunks bounded at char boundaries.
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}

impl fmt::Write for StackTextBuf {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let avail = self.bytes.len().saturating_sub(self.len);
        if avail == 0 {
            return Ok(());
        }
        let mut take = s.len().min(avail);
        while take > 0 && !s.is_char_boundary(take) {
            take -= 1;
        }
        self.bytes[self.len..self.len + take].copy_from_slice(&s.as_bytes()[..take]);
        self.len += take;
        Ok(())
    }
}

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
        row.format_into_writer(now_s, &mut stack);
        let text = stack.as_str();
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
}
