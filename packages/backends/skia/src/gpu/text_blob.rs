//! Unified `CosmicTextEngine` -> Skia `TextBlob` assembly and variable-font `wght` axis
//! typeface caching (`--features skia`).
//!
//! Eliminates `PREFERRED_SANS_FAMILIES` and `canvas.draw_str`: every text op (and HUD banner)
//! uses the exact `cosmic-text` HarfBuzz glyph IDs and logical `(x, y)` coordinates, materialized
//! once into a position- and color-independent `skia_safe::TextBlob` cached in `SlabLru`.

use nve_abi::Xxh64Hasher;
use skia_safe::font::Edging;
use skia_safe::font_arguments::{variation_position::Coordinate, VariationPosition};
use skia_safe::{Font, FontArguments, FontHinting, FontMgr, Point, TextBlob, TextBlobBuilder, Typeface};

use crate::slab_lru::SlabLru;
use crate::text::{CosmicTextEngine, SkiaShapedRuns, TextAlign};
use crate::text_cache::{sanitize_font_size, sanitize_font_weight};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct TypefaceCacheKey {
    pub(crate) face_id: cosmic_text::fontdb::ID,
    pub(crate) weight: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct TextBlobKey {
    pub(crate) hash: u64,
    pub(crate) text_len: u32,
    pub(crate) font_size_bits: u32,
    pub(crate) font_weight: u16,
    pub(crate) text_align: TextAlign,
    pub(crate) wrap_width_bits: u32,
    pub(crate) align_width_bits: u32,
}

#[derive(Debug)]
pub(crate) struct CachedTextBlob {
    pub(crate) text: String,
    pub(crate) blob: Option<TextBlob>,
}

#[inline]
pub(crate) fn make_text_blob_key(
    text: &str,
    font_size: f32,
    font_weight: u16,
    text_align: TextAlign,
    wrap_width: Option<f32>,
    align_width: f32,
) -> (TextBlobKey, f32, u16, Option<f32>, f32) {
    let fs = sanitize_font_size(font_size);
    let weight = sanitize_font_weight(font_weight);
    let aw_quantized = if text_align == TextAlign::Left {
        0.0f32
    } else {
        (align_width * 4.0).round() * 0.25
    };
    let ww = wrap_width.filter(|w| w.is_finite() && *w > 0.0);
    let fs_bits = fs.to_bits();
    let ww_bits = ww.map_or(u32::MAX, f32::to_bits);
    let aw_bits = aw_quantized.to_bits();
    let mut h = Xxh64Hasher::new(0);
    h.update(text.as_bytes());
    h.update(&[0xFD, text_align.as_u8()]);
    h.update(&weight.to_le_bytes());
    h.update_u32(fs_bits);
    h.update_u32(ww_bits);
    h.update_u32(aw_bits);
    let key = TextBlobKey {
        hash: h.digest(),
        text_len: text.len() as u32,
        font_size_bits: fs_bits,
        font_weight: weight,
        text_align,
        wrap_width_bits: ww_bits,
        align_width_bits: aw_bits,
    };
    (key, fs, weight, ww, aw_quantized)
}

pub(crate) fn resolve_typeface(
    font_mgr: &FontMgr,
    text_engine: &CosmicTextEngine,
    cache: &mut SlabLru<TypefaceCacheKey, Typeface>,
    face_id: cosmic_text::fontdb::ID,
    weight: u16,
    hits: &mut u64,
    misses: &mut u64,
) -> Option<Typeface> {
    let key = TypefaceCacheKey { face_id, weight };
    if let Some(tf) = cache.get_mut(&key) {
        *hits = hits.saturating_add(1);
        return Some(tf.clone());
    }
    *misses = misses.saturating_add(1);

    let (mut typeface, raw_bytes_len) =
        text_engine.with_face_bytes(face_id, |bytes, face_index| {
            font_mgr
                .new_from_bytes(bytes, Some(face_index))
                .map(|tf| (tf, bytes.len()))
        })??;

    // Apply the OpenType `wght` variation axis for variable fonts (e.g. macOS `.AppleSystemUIFont` /
    // SFNS.ttf) so requested CSS weights render with exact bold/semibold/light stroke thickness.
    if let Some(params) = typeface.variation_design_parameters()
        && let Some(param) = params.iter().find(|p| p.tag == Coordinate::wght)
    {
        let clamped = (weight as f32).clamp(param.min, param.max);
        let coords = [Coordinate {
            axis: Coordinate::wght,
            value: clamped,
        }];
        let pos = VariationPosition {
            coordinates: &coords,
        };
        let args = FontArguments::new().set_variation_design_position(pos);
        if let Some(varied) = typeface.clone_with_arguments(&args) {
            typeface = varied;
        }
    }

    let est_bytes = raw_bytes_len.clamp(4096, 512 * 1024);
    cache.insert(key, typeface.clone(), est_bytes);
    Some(typeface)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn get_or_build_text_blob(
    font_mgr: &FontMgr,
    text_engine: &CosmicTextEngine,
    typefaces: &mut SlabLru<TypefaceCacheKey, Typeface>,
    text_blobs: &mut SlabLru<TextBlobKey, CachedTextBlob>,
    shaped_scratch: &mut SkiaShapedRuns,
    text: &str,
    font_size: f32,
    font_weight: u16,
    text_align: TextAlign,
    wrap_width: Option<f32>,
    align_width: f32,
    blob_hits: &mut u64,
    blob_misses: &mut u64,
    typeface_hits: &mut u64,
    typeface_misses: &mut u64,
) -> Option<TextBlob> {
    if text.is_empty() {
        return None;
    }
    let (key, fs, weight, ww, aw) =
        make_text_blob_key(text, font_size, font_weight, text_align, wrap_width, align_width);

    if let Some(entry) = text_blobs.get_mut(&key)
        && entry.text == text
    {
        *blob_hits = blob_hits.saturating_add(1);
        return entry.blob.clone();
    }
    *blob_misses = blob_misses.saturating_add(1);

    let has_fonts = text_engine.shape_for_skia_runs(
        text,
        fs,
        weight,
        text_align,
        ww,
        aw,
        shaped_scratch,
    );

    let blob = if has_fonts && !shaped_scratch.glyphs.is_empty() {
        let mut builder = TextBlobBuilder::new();
        let glyphs = &shaped_scratch.glyphs;
        let mut i = 0usize;
        while i < glyphs.len() {
            let run_font_id = glyphs[i].font_id;
            let run_fs_bits = glyphs[i].font_size.to_bits();
            let mut j = i + 1;
            while j < glyphs.len()
                && glyphs[j].font_id == run_font_id
                && glyphs[j].font_size.to_bits() == run_fs_bits
            {
                j += 1;
            }
            let run_slice = &glyphs[i..j];
            if let Some(tf) = resolve_typeface(
                font_mgr,
                text_engine,
                typefaces,
                run_font_id,
                weight,
                typeface_hits,
                typeface_misses,
            ) {
                let mut font = Font::from_typeface(tf, glyphs[i].font_size);
                font.set_subpixel(true);
                font.set_edging(Edging::SubpixelAntiAlias);
                font.set_hinting(FontHinting::Slight);
                let (dst_glyphs, dst_pos) = builder.alloc_run_pos(&font, run_slice.len(), None);
                for (k, g) in run_slice.iter().enumerate() {
                    dst_glyphs[k] = g.glyph_id;
                    dst_pos[k] = Point::new(g.x, g.y);
                }
            }
            i = j;
        }
        builder.make()
    } else {
        None
    };

    let est_bytes = 128 + text.len() + shaped_scratch.glyphs.len() * 16;
    text_blobs.insert(
        key,
        CachedTextBlob {
            text: text.to_owned(),
            blob: blob.clone(),
        },
        est_bytes,
    );
    blob
}
