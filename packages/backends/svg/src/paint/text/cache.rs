//! Shaped-text cache retained across warm SVG exports.

use nativeview_compositor::SceneParagraph;
use nativeview_hash::xxh64;
use nativeview_tables::tables::TextAlign;
use nativeview_text::{
    wrap_width_from_rect, CosmicTextEngine, ShapedParagraph, ShapedRuns, TextLayoutParams,
};
use rustc_hash::FxHashMap;

const MAX_SHAPED_CACHE_ENTRIES: usize = 512;

struct CachedPlainRuns {
    text: String,
    font_size_bits: u32,
    font_weight: u16,
    text_align: TextAlign,
    width_bits: u32,
    runs: ShapedRuns,
}

struct CachedParagraphRuns {
    paint_hash: u64,
    width_bits: u32,
    shaped: ShapedParagraph,
}

/// Reusable shaped-text cache retained across warm exports on [`super::super::SvgDocumentBuffers`].
#[derive(Default)]
pub(crate) struct TextShapingCache {
    font_epoch: u64,
    plain: FxHashMap<u64, CachedPlainRuns>,
    paragraphs: FxHashMap<u64, CachedParagraphRuns>,
}

impl TextShapingCache {
    /// Drops all cached shaped runs (used when switching [`CosmicTextEngine`] instances).
    pub(crate) fn clear(&mut self) {
        self.font_epoch = 0;
        self.plain.clear();
        self.paragraphs.clear();
    }

    #[inline]
    fn sync_epoch(&mut self, epoch: u64) {
        if self.font_epoch != epoch {
            self.font_epoch = epoch;
            self.plain.clear();
            self.paragraphs.clear();
        }
    }

    pub(super) fn get_or_shape_plain(
        &mut self,
        engine: &CosmicTextEngine,
        text: &str,
        font_size: f32,
        font_weight: u16,
        text_align: TextAlign,
        box_width: f32,
    ) -> &ShapedRuns {
        self.sync_epoch(engine.font_epoch());
        let wrap_width = wrap_width_from_rect(box_width);
        let params = TextLayoutParams::new(font_size, font_weight, text_align, wrap_width, box_width);
        let width_bits = nativeview_abi::num::canonical_f32_bits(box_width);
        let fs_bits = params.font_size_bits();
        let key = plain_cache_key(text, fs_bits, params.font_weight, params.text_align, width_bits);

        let hit = self.plain.get(&key).is_some_and(|e| {
            e.font_size_bits == fs_bits
                && e.font_weight == params.font_weight
                && e.text_align == params.text_align
                && e.width_bits == width_bits
                && e.text == text
        });
        if !hit {
            if self.plain.len() >= MAX_SHAPED_CACHE_ENTRIES && !self.plain.contains_key(&key) {
                self.plain.clear();
            }
            let mut runs = ShapedRuns::default();
            let _ = engine.shape_runs_params(text, params, &mut runs);
            self.plain.insert(
                key,
                CachedPlainRuns {
                    text: text.to_owned(),
                    font_size_bits: fs_bits,
                    font_weight: params.font_weight,
                    text_align: params.text_align,
                    width_bits,
                    runs,
                },
            );
        }
        &self.plain[&key].runs
    }

    pub(super) fn get_or_shape_paragraph(
        &mut self,
        engine: &CosmicTextEngine,
        para: &SceneParagraph,
        box_width: f32,
    ) -> Option<&ShapedParagraph> {
        self.sync_epoch(engine.font_epoch());
        let width_bits = nativeview_abi::num::canonical_f32_bits(box_width);
        let key = paragraph_cache_key(para.paint_hash, width_bits);

        let hit = self
            .paragraphs
            .get(&key)
            .is_some_and(|e| e.paint_hash == para.paint_hash && e.width_bits == width_bits);
        if !hit {
            if self.paragraphs.len() >= MAX_SHAPED_CACHE_ENTRIES
                && !self.paragraphs.contains_key(&key)
            {
                self.paragraphs.clear();
            }
            let mut shaped = ShapedParagraph::default();
            if !engine.shape_paragraph(para, box_width, &mut shaped) {
                return None;
            }
            self.paragraphs.insert(
                key,
                CachedParagraphRuns {
                    paint_hash: para.paint_hash,
                    width_bits,
                    shaped,
                },
            );
        }
        self.paragraphs.get(&key).map(|e| &e.shaped)
    }
}

#[inline]
fn plain_cache_key(
    text: &str,
    font_size_bits: u32,
    font_weight: u16,
    text_align: TextAlign,
    width_bits: u32,
) -> u64 {
    let mut meta = [0u8; 11];
    meta[0..4].copy_from_slice(&font_size_bits.to_le_bytes());
    meta[4..8].copy_from_slice(&width_bits.to_le_bytes());
    meta[8..10].copy_from_slice(&font_weight.to_le_bytes());
    meta[10] = text_align as u8;
    let seed = xxh64(&meta, 0x5458_544B);
    xxh64(text.as_bytes(), seed)
}

#[inline]
fn paragraph_cache_key(paint_hash: u64, width_bits: u32) -> u64 {
    let mut buf = [0u8; 12];
    buf[0..8].copy_from_slice(&paint_hash.to_le_bytes());
    buf[8..12].copy_from_slice(&width_bits.to_le_bytes());
    xxh64(&buf, 0x5041_524B)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn text_shaping_cache_canonicalizes_nan_payloads_and_signed_zeros() {
        let engine = nativeview_export_fonts::bundled_export_text_engine();
        let mut cache = TextShapingCache::default();
        let nan_a = f32::from_bits(0x7fc0_0001);
        let nan_b = f32::from_bits(0x7fc0_0002);
        let _ = cache.get_or_shape_plain(&engine, "abc", 14., 400, TextAlign::Left, 0.0);
        let _ = cache.get_or_shape_plain(&engine, "abc", 14., 400, TextAlign::Left, -0.0);
        let _ = cache.get_or_shape_plain(&engine, "abc", 14., 400, TextAlign::Left, nan_a);
        let _ = cache.get_or_shape_plain(&engine, "abc", 14., 400, TextAlign::Left, nan_b);
        let _ = cache.get_or_shape_plain(&engine, "abc", 14., 400, TextAlign::Left, f32::INFINITY);
        assert_eq!(cache.plain.len(), 1, "all canonical-zero widths must share one cache entry");
    }
}
