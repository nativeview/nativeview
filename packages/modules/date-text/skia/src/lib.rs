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

    fn watched_slots(&self) -> nve_store::TableSet {
        nve_store::TableSet(Typography::slot().bit())
    }

    fn watches_slot(&self, slot: TableSlot) -> bool {
        slot == Typography::slot()
    }

    fn may_be_time_varying(&self) -> bool {
        true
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
mod tests;
