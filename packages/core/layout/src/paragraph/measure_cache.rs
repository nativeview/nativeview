//! Bounded, zero-allocation steady-state content-keyed cache for paragraph measurements.
//!
//! Taffy probes each text node multiple times per layout pass (`MinContent`, `MaxContent`,
//! `Definite(w)`) and sibling nodes often share identical text and typography. Caching by
//! `(paragraph_layout_hash, canonical_max_width_bits, text_len)` avoids redundant cross-FFI
//! text-shaping calls with **0 heap allocations** on both cache hits and misses.

use std::sync::Mutex;

use nativeview_abi::{xxh64, NvTextParagraphView, TextRunFlags, Xxh64Hasher};

use super::measure::{paragraph_run_variations, paragraph_runs, paragraph_text_str, run_font_family};

const CACHE_SETS: usize = 1024;
const CACHE_SET_MASK: usize = CACHE_SETS - 1;

#[derive(Clone, Copy, Default)]
struct CacheSlot {
    /// Non-zero 64-bit layout hash (`0` = empty slot; real hash `0` is mapped to `1`).
    para_hash: u64,
    /// Canonical `max_width.to_bits()` (`f32::INFINITY` when unconstrained, `+0.0` for `-0.0`).
    max_width_bits: u32,
    /// Secondary collision guard: paragraph UTF-8 byte length.
    text_len: u32,
    width: f32,
    height: f32,
}

#[derive(Clone, Copy, Default)]
struct CacheSet {
    ways: [CacheSlot; 2],
    next_evict: u8,
}

/// 2-way set-associative bounded cache of 2,048 paragraph measurement entries (48 KiB fixed
/// allocation at construction; 0 heap allocations on every lookup, hit, miss, or clear).
pub struct ParagraphMeasureCache {
    sets: Mutex<Box<[CacheSet; CACHE_SETS]>>,
}

impl Default for ParagraphMeasureCache {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl ParagraphMeasureCache {
    /// Allocates an empty 2,048-entry measurement cache.
    pub fn new() -> Self {
        let boxed: Box<[CacheSet; CACHE_SETS]> = vec![CacheSet::default(); CACHE_SETS]
            .into_boxed_slice()
            .try_into()
            .unwrap_or_else(|_| unreachable!("fixed length matches CACHE_SETS"));
        Self {
            sets: Mutex::new(boxed),
        }
    }

    /// Clears all cached entries without reallocating.
    pub fn clear(&self) {
        if let Ok(mut sets) = self.sets.lock() {
            sets.fill(CacheSet::default());
        }
    }

    /// Looks up `(para_hash, max_width)` or computes it via `measure` outside the cache lock.
    #[inline]
    pub fn get_or_measure(
        &self,
        paragraph: &NvTextParagraphView,
        max_width: f32,
        layout_hash: Option<u64>,
        measure: impl FnOnce() -> (f32, f32),
    ) -> (f32, f32) {
        let raw_hash = layout_hash.unwrap_or_else(|| paragraph_view_layout_hash(paragraph));
        let tag = if raw_hash == 0 { 1 } else { raw_hash };
        let mw_bits = canonical_max_width_bits(max_width);
        let text_len = paragraph.text.len as u32;
        let set_idx = bucket_index(tag, mw_bits);

        if let Ok(sets) = self.sets.lock() {
            let set = &sets[set_idx];
            for slot in &set.ways {
                if slot.para_hash == tag
                    && slot.max_width_bits == mw_bits
                    && slot.text_len == text_len
                {
                    return (slot.width, slot.height);
                }
            }
        }

        let (w, h) = measure();

        if let Ok(mut sets) = self.sets.lock() {
            let set = &mut sets[set_idx];
            let target = if set.ways[0].para_hash == 0 || (set.ways[0].para_hash == tag && set.ways[0].max_width_bits == mw_bits && set.ways[0].text_len == text_len) {
                0
            } else if set.ways[1].para_hash == 0 || (set.ways[1].para_hash == tag && set.ways[1].max_width_bits == mw_bits && set.ways[1].text_len == text_len) {
                1
            } else {
                let idx = (set.next_evict & 1) as usize;
                set.next_evict = set.next_evict.wrapping_add(1);
                idx
            };
            set.ways[target] = CacheSlot {
                para_hash: tag,
                max_width_bits: mw_bits,
                text_len,
                width: w,
                height: h,
            };
        }
        (w, h)
    }
}

#[inline]
fn canonical_max_width_bits(max_width: f32) -> u32 {
    if !max_width.is_finite() {
        f32::INFINITY.to_bits()
    } else if max_width == 0.0 {
        0.0f32.to_bits()
    } else {
        max_width.to_bits()
    }
}

#[inline]
fn bucket_index(para_hash: u64, max_width_bits: u32) -> usize {
    let mixed = para_hash ^ u64::from(max_width_bits).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    ((mixed ^ (mixed >> 32)) as usize) & CACHE_SET_MASK
}

/// Computes a zero-allocation `xxh64` content hash of all layout-affecting fields of `paragraph`.
pub fn paragraph_view_layout_hash(paragraph: &NvTextParagraphView) -> u64 {
    let text_bytes = paragraph_text_str(paragraph).as_bytes();
    let runs = paragraph_runs(paragraph);
    let mut lh = Xxh64Hasher::new(0x5041_5241_4C41_5931);
    lh.update(&paragraph.max_lines.to_le_bytes());
    lh.update(&[
        paragraph.white_space,
        paragraph.word_break,
        paragraph.overflow_wrap,
        paragraph.base_direction,
    ]);
    lh.update_u64(text_bytes.len() as u64);
    lh.update(text_bytes);
    lh.update_u64(runs.len() as u64);
    for r in runs {
        let fam = run_font_family(paragraph, r);
        let fam_hash = if fam.is_empty() {
            0u64
        } else {
            xxh64(fam.as_bytes(), 0)
        };
        lh.update(&r.text_len.raw().to_le_bytes());
        lh.update(&r.font_size.to_bits().to_le_bytes());
        lh.update(&r.letter_spacing.to_bits().to_le_bytes());
        lh.update(&r.line_height.to_bits().to_le_bytes());
        lh.update_u64(fam_hash);
        lh.update(&r.font_weight.to_le_bytes());
        lh.update(&[
            r.line_height_unit,
            r.font_style,
            r.vertical_align,
            r.run_flags.raw() & TextRunFlags::NOWRAP.raw(),
        ]);
        lh.update(&r.font_variations.to_le_bytes());
        for ax in paragraph_run_variations(paragraph, r) {
            lh.update(&ax.tag.to_le_bytes());
            lh.update(&ax.value.to_bits().to_le_bytes());
        }
    }
    lh.digest()
}
