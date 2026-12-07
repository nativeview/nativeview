//! Unified `CosmicTextEngine` -> Skia `TextBlob` assembly and zero-copy mmap base + inline
//! variable-font `wght` variant typeface caching.
//!
//! Eliminates `PREFERRED_SANS_FAMILIES` and `canvas.draw_str`: every text op (and HUD banner)
//! uses the exact `cosmic-text` HarfBuzz glyph IDs and logical `(x, y)` coordinates, materialized
//! once into a position- and color-independent `skia_safe::TextBlob` cached in `SlabLru`.

use std::hash::{Hash, Hasher};
use std::sync::Arc;

use nativeview_abi::Xxh64Hasher;
use skia_safe::font::Edging;
use nativeview_tables::font_variation::{FontAxisTag, FontVariationAxis, MAX_FONT_VARIATION_AXES};
use skia_safe::font_arguments::{variation_position::Coordinate, VariationPosition};
use skia_safe::{
    Data, Font, FontArguments, FontHinting, FontMgr, FourByteTag, Point, TextBlob,
    TextBlobBuilder, Typeface,
};

use nativeview_store::lru::{FastBuildHasher, IdentityU64BuildHasher, SlabLru};
use crate::text::{CosmicTextEngine, SkiaShapedRuns, TextAlign};
use crate::text_cache::{FontFaceSource, TextLayoutParams};

/// Maximum number of variable-weight `wght` variants retained inline per base [`Typeface`].
pub(crate) const MAX_VARIANTS_PER_FACE: usize = 16;
/// Byte budget charged to `base_typefaces` for a cached negative (failed) typeface entry.
pub(crate) const FAILED_TYPEFACE_BYTES: usize = 64;

/// Thin `AsRef<[u8]> + Send + 'static` owner passed to `skia_safe::Data::new_with_owner` so Skia
/// borrows `fontdb`'s existing `Arc<Mmap>` (`SharedFile`) or `Arc<Vec<u8>>` (`Binary`) with zero
/// byte copies, zero double-mmap, and zero TOCTOU path races.
struct SharedFontBytes(Arc<dyn AsRef<[u8]> + Send + Sync>);

impl AsRef<[u8]> for SharedFontBytes {
    #[inline]
    fn as_ref(&self) -> &[u8] {
        (*self.0).as_ref()
    }
}

/// How a cached base [`Typeface`] was backed when decoded into Skia.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypefaceBacking {
    /// Zero-copy OS `mmap` via `Data::new_with_owner` (`fontdb::Source::SharedFile`) or
    /// `SkData::MakeFromFileName` (`fontdb::Source::File`).
    Mmap,
    /// In-memory heap font buffer (`fontdb::Source::Binary`, zero-copy pinned via
    /// `Data::new_with_owner` and bounded by `MAX_COPIED_TYPEFACE_BYTES`).
    Heap,
    /// Cached negative entry after font decoding failed (prevents per-frame retry storms).
    Failed,
}

/// Base font-face entry cached once per `fontdb::ID` with inline bounded variable-`wght` variants
/// so evicting a base face drops its variants simultaneously without pinning evicted `SkData`.
pub(crate) struct BaseTypefaceEntry {
    pub(crate) typeface: Option<Typeface>,
    pub(crate) wght_range: Option<(f32, f32)>,
    pub(crate) variants: Vec<(u64, Typeface)>,
    pub(crate) backing: TypefaceBacking,
    /// `true` when the face contains bitmap color emoji tables (`CBDT`/`sbix`) requiring
    /// `Font::set_embedded_bitmaps(true)` (vector `COLR`/`SVG ` stay unhinted vector outlines).
    pub(crate) embedded_bitmaps: bool,
    /// Exact font data byte length reported in `RendererCacheStats::typeface_bytes` (even when
    /// mmap faces charge `0` bytes toward `MAX_COPIED_TYPEFACE_BYTES`).
    pub(crate) raw_bytes: usize,
}

const BITMAP_COLOR_FONT_TAGS: [u32; 2] = [
    u32::from_be_bytes(*b"CBDT"),
    u32::from_be_bytes(*b"sbix"),
];

#[inline]
fn has_bitmap_color_tables(tf: &Typeface) -> bool {
    tf.read_table_tags()
        .is_some_and(|tags| tags.iter().any(|t| BITMAP_COLOR_FONT_TAGS.contains(t)))
}

/// Configures a Skia [`Font`] for a shaped run: unhinted grayscale AA for cross-OS metric parity,
/// plus embedded bitmaps enabled strictly for bitmap color emoji tables (`CBDT`/`sbix`).
#[inline]
pub(crate) fn configure_skia_font(tf: Typeface, font_size: f32, embedded_bitmaps: bool) -> Font {
    let mut font = Font::from_typeface(tf, font_size);
    font.set_subpixel(true);
    font.set_edging(Edging::AntiAlias);
    font.set_hinting(FontHinting::None);
    if embedded_bitmaps {
        font.set_embedded_bitmaps(true);
    }
    font
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TextBlobKey {
    pub(crate) hash: u64,
    pub(crate) text_len: u32,
    pub(crate) font_size_bits: u32,
    pub(crate) font_weight: u16,
    pub(crate) text_align: TextAlign,
    pub(crate) wrap_width_bits: u32,
    pub(crate) align_width_bits: u32,
}

impl Hash for TextBlobKey {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u64(self.hash);
    }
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
) -> (TextBlobKey, TextLayoutParams) {
    let params = TextLayoutParams::new(font_size, font_weight, text_align, wrap_width, align_width);
    let fs_bits = params.font_size_bits();
    let ww_bits = params.wrap_width_bits();
    let aw_bits = params.align_width_bits();
    let mut h = Xxh64Hasher::new(0);
    h.update(text.as_bytes());
    h.update(&[0xFD, params.text_align as u8]);
    h.update(&params.font_weight.to_le_bytes());
    h.update_u32(fs_bits);
    h.update_u32(ww_bits);
    h.update_u32(aw_bits);
    let key = TextBlobKey {
        hash: h.digest(),
        text_len: text.len() as u32,
        font_size_bits: fs_bits,
        font_weight: params.font_weight,
        text_align: params.text_align,
        wrap_width_bits: ww_bits,
        align_width_bits: aw_bits,
    };
    (key, params)
}

#[inline]
fn derive_wght_variant(base_tf: &Typeface, clamped_wght: f32) -> Typeface {
    let coords = [Coordinate {
        axis: Coordinate::wght,
        value: clamped_wght,
    }];
    let pos = VariationPosition {
        coordinates: &coords,
    };
    let args = FontArguments::new().set_variation_design_position(pos);
    base_tf
        .clone_with_arguments(&args)
        .unwrap_or_else(|| base_tf.clone())
}

fn variations_variant_key(weight: u16, axes: &[FontVariationAxis]) -> u64 {
    let mut h = Xxh64Hasher::new(0x4656_4152);
    h.update(&weight.to_le_bytes());
    for ax in axes {
        h.update_u32(ax.tag.to_be_u32());
        h.update_u32(ax.value.to_bits());
    }
    h.digest() | (1u64 << 63)
}

fn derive_variation_variant(
    base_tf: &Typeface,
    weight: u16,
    wght_range: Option<(f32, f32)>,
    axes: &[FontVariationAxis],
) -> Typeface {
    let params = base_tf.variation_design_parameters();
    let mut coords = [Coordinate { axis: Coordinate::wght, value: 0.0 }; MAX_FONT_VARIATION_AXES + 1];
    let mut len = 0usize;
    let mut has_wght = false;
    for ax in axes.iter().take(MAX_FONT_VARIATION_AXES) {
        if !ax.value.is_finite() {
            continue;
        }
        let tag = FourByteTag::from(ax.tag.to_be_u32());
        let clamped = params
            .as_deref()
            .and_then(|ps| {
                ps.iter()
                    .find(|p| p.tag == tag && p.min.is_finite() && p.max.is_finite() && p.min <= p.max)
            })
            .map_or(ax.value, |p| ax.value.clamp(p.min, p.max));
        if ax.tag == FontAxisTag::WGHT {
            has_wght = true;
        }
        coords[len] = Coordinate { axis: tag, value: clamped };
        len += 1;
    }
    if !has_wght
        && let Some((min_w, max_w)) = wght_range
    {
        coords[len] = Coordinate {
            axis: Coordinate::wght,
            value: (weight as f32).clamp(min_w, max_w),
        };
        len += 1;
    }
    if len == 0 {
        return base_tf.clone();
    }
    let pos = VariationPosition { coordinates: &coords[..len] };
    let args = FontArguments::new().set_variation_design_position(pos);
    base_tf
        .clone_with_arguments(&args)
        .unwrap_or_else(|| base_tf.clone())
}

/// Computes per-glyph horizontal advance deltas (`varied_adv - base_adv`) on `face_id` when
/// `axes` varies a font beyond what `cosmic-text` 0.19 shapes natively (`wdth`, `opsz`,
/// fractional/non-CSS `wght`, or custom axes).
pub(crate) fn compute_varied_advance_deltas(
    text_engine: &CosmicTextEngine,
    face_id: cosmic_text::fontdb::ID,
    font_size: f32,
    base_weight: u16,
    axes: &[FontVariationAxis],
    glyph_ids: &[u16],
    deltas_out: &mut Vec<f32>,
) -> bool {
    deltas_out.clear();
    if axes.is_empty() || glyph_ids.is_empty() {
        return false;
    }
    let Some(src) = text_engine.resolve_face_source(face_id) else {
        return false;
    };
    let fm = FontMgr::new();
    let Some((base_tf, _, _)) = decode_typeface_source(&fm, text_engine, face_id, src) else {
        return false;
    };
    let wght_range = base_tf.variation_design_parameters().and_then(|ps| {
        ps.iter()
            .find(|p| p.tag == Coordinate::wght && p.min.is_finite() && p.max.is_finite() && p.min <= p.max)
            .map(|p| (p.min, p.max))
    });
    let base_shaped_tf = match wght_range {
        Some((min_w, max_w)) => derive_wght_variant(&base_tf, (base_weight as f32).clamp(min_w, max_w)),
        None => base_tf.clone(),
    };
    let varied_tf = derive_variation_variant(&base_tf, base_weight, wght_range, axes);
    let base_font = configure_skia_font(base_shaped_tf, font_size, false);
    let varied_font = configure_skia_font(varied_tf, font_size, false);
    let mut base_w = vec![0.0f32; glyph_ids.len()];
    let mut varied_w = vec![0.0f32; glyph_ids.len()];
    base_font.get_widths(glyph_ids, &mut base_w);
    varied_font.get_widths(glyph_ids, &mut varied_w);
    deltas_out.reserve(glyph_ids.len());
    for (v, b) in varied_w.iter().zip(&base_w) {
        let d = v - b;
        deltas_out.push(if d.is_finite() { d } else { 0.0 });
    }
    true
}

fn decode_typeface_source(
    font_mgr: &FontMgr,
    text_engine: &CosmicTextEngine,
    face_id: cosmic_text::fontdb::ID,
    src: FontFaceSource,
) -> Option<(Typeface, usize, bool)> {
    let (data, face_index, is_mmap) = match src {
        FontFaceSource::File { path, face_index } => (Data::from_filename(&path)?, face_index, true),
        FontFaceSource::Shared { data, face_index, is_mmap } => (Data::new_with_owner(SharedFontBytes(data)), face_index, is_mmap),
    };
    let len = data.len();
    if let Some(tf) = font_mgr.new_from_data(data.clone(), Some(face_index)) {
        return Some((tf, len, is_mmap));
    }
    if face_index == 0 { return None; }
    // macOS CoreText `SkFontMgr::new_from_data` rejects TTC `face_index > 0`. For OS-backed mmap
    // TTCs, try zero-copy OS matching verified by `post_script_name` + `maxp.numGlyphs`; for
    // custom `Source::Binary` TTCs (or any OS mismatch), extract a standalone SFNT sub-face.
    if is_mmap && let Some((families, ps_name, weight, width, slant_code)) = text_engine.resolve_ttc_match_info(face_id) {
        let expected_glyphs = nativeview_resources::sfnt_glyph_count(data.as_bytes(), face_index);
        let slant = match slant_code {
            1 => skia_safe::font_style::Slant::Italic,
            2 => skia_safe::font_style::Slant::Oblique,
            _ => skia_safe::font_style::Slant::Upright,
        };
        let style = skia_safe::FontStyle::new(
            skia_safe::font_style::Weight::from(i32::from(weight)),
            skia_safe::font_style::Width::from(i32::from(width)),
            slant,
        );
        let matched = families.iter().filter(|fam| !fam.contains('\0')).find_map(|fam| {
            let tf = font_mgr.match_family_style(fam, style)?;
            let ps_ok = ps_name.is_empty() || tf.post_script_name().as_deref() == Some(ps_name.as_str());
            let glyphs_ok = expected_glyphs.is_none_or(|n| tf.count_glyphs() == n);
            (ps_ok && glyphs_ok).then_some(tf)
        });
        if let Some(tf) = matched {
            return Some((tf, len, true));
        }
    }
    let sfnt = nativeview_resources::extract_ttc_face(data.as_bytes(), face_index)?;
    let sfnt_len = sfnt.len();
    let tf = font_mgr.new_from_data(Data::new_with_owner(sfnt), Some(0))?;
    Some((tf, sfnt_len, false))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_typeface_with_variations(
    font_mgr: &FontMgr,
    text_engine: &CosmicTextEngine,
    base_typefaces: &mut SlabLru<cosmic_text::fontdb::ID, BaseTypefaceEntry, FastBuildHasher>,
    face_id: cosmic_text::fontdb::ID,
    weight: u16,
    axes: &[FontVariationAxis],
    hits: &mut u64,
    misses: &mut u64,
) -> Option<(Typeface, bool)> {
    if let Some(entry) = base_typefaces.get_mut(&face_id) {
        let Some(base_tf) = entry.typeface.as_ref() else {
            *hits = hits.saturating_add(1);
            return None;
        };
        let embedded_bitmaps = entry.embedded_bitmaps;
        if axes.is_empty() {
            let Some((min_w, max_w)) = entry.wght_range else {
                *hits = hits.saturating_add(1);
                return Some((base_tf.clone(), embedded_bitmaps));
            };
            let clamped = (weight as f32).clamp(min_w, max_w);
            let key = u64::from(clamped.to_bits());
            if let Some(pos) = entry.variants.iter().position(|(k, _)| *k == key) {
                entry.variants[pos..].rotate_left(1);
                *hits = hits.saturating_add(1);
                return entry.variants.last().map(|(_, tf)| (tf.clone(), embedded_bitmaps));
            }
            *misses = misses.saturating_add(1);
            let varied = derive_wght_variant(base_tf, clamped);
            if entry.variants.len() >= MAX_VARIANTS_PER_FACE { entry.variants.remove(0); }
            entry.variants.push((key, varied.clone()));
            return Some((varied, embedded_bitmaps));
        }
        let key = variations_variant_key(weight, axes);
        if let Some(pos) = entry.variants.iter().position(|(k, _)| *k == key) {
            entry.variants[pos..].rotate_left(1);
            *hits = hits.saturating_add(1);
            return entry.variants.last().map(|(_, tf)| (tf.clone(), embedded_bitmaps));
        }
        *misses = misses.saturating_add(1);
        let varied = derive_variation_variant(base_tf, weight, entry.wght_range, axes);
        if entry.variants.len() >= MAX_VARIANTS_PER_FACE { entry.variants.remove(0); }
        entry.variants.push((key, varied.clone()));
        return Some((varied, embedded_bitmaps));
    }

    *misses = misses.saturating_add(1);
    let loaded = text_engine
        .resolve_face_source(face_id)
        .and_then(|src| decode_typeface_source(font_mgr, text_engine, face_id, src));

    let Some((base_tf, raw_bytes_len, is_mmap)) = loaded else {
        let failed_charge = FAILED_TYPEFACE_BYTES.min(base_typefaces.max_bytes());
        base_typefaces.insert(
            face_id,
            BaseTypefaceEntry {
                typeface: None, wght_range: None, variants: Vec::new(),
                backing: TypefaceBacking::Failed, embedded_bitmaps: false, raw_bytes: FAILED_TYPEFACE_BYTES,
            },
            failed_charge,
        );
        return None;
    };

    let embedded_bitmaps = has_bitmap_color_tables(&base_tf);
    let wght_range = base_tf.variation_design_parameters().and_then(|params| {
        params.iter().find(|p| p.tag == Coordinate::wght)
            .filter(|p| p.min.is_finite() && p.max.is_finite() && p.min < p.max)
            .map(|p| (p.min, p.max))
    });
    let (result_tf, variants) = if !axes.is_empty() {
        let varied = derive_variation_variant(&base_tf, weight, wght_range, axes);
        (varied.clone(), vec![(variations_variant_key(weight, axes), varied)])
    } else if let Some((min_w, max_w)) = wght_range {
        let clamped = (weight as f32).clamp(min_w, max_w);
        let varied = derive_wght_variant(&base_tf, clamped);
        (varied.clone(), vec![(u64::from(clamped.to_bits()), varied)])
    } else {
        (base_tf.clone(), Vec::new())
    };

    let raw_bytes = raw_bytes_len.max(1);
    let (backing, heap_budget_bytes) = if is_mmap {
        (TypefaceBacking::Mmap, 0)
    } else {
        (TypefaceBacking::Heap, raw_bytes.min(base_typefaces.max_bytes()))
    };
    base_typefaces.insert(
        face_id,
        BaseTypefaceEntry { typeface: Some(base_tf), wght_range, variants, backing, embedded_bitmaps, raw_bytes },
        heap_budget_bytes,
    );
    Some((result_tf, embedded_bitmaps))
}

/// Resolves the face, configures Skia font flags, and appends one shaped glyph run to `builder`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn append_glyph_run<T>(
    builder: &mut TextBlobBuilder,
    font_mgr: &FontMgr,
    text_engine: &CosmicTextEngine,
    base_typefaces: &mut SlabLru<cosmic_text::fontdb::ID, BaseTypefaceEntry, FastBuildHasher>,
    font_id: cosmic_text::fontdb::ID,
    font_size: f32,
    weight: u16,
    run_slice: &[T],
    glyph_pos: impl Fn(&T) -> (u16, f32, f32),
    typeface_hits: &mut u64,
    typeface_misses: &mut u64,
) -> Option<()> {
    append_glyph_run_with_variations(
        builder, font_mgr, text_engine, base_typefaces, font_id, font_size, weight, &[],
        run_slice, glyph_pos, typeface_hits, typeface_misses,
    )
}

/// Like [`append_glyph_run`], applying explicit OpenType variable-font `axes` via Skia `VariationPosition`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn append_glyph_run_with_variations<T>(
    builder: &mut TextBlobBuilder,
    font_mgr: &FontMgr,
    text_engine: &CosmicTextEngine,
    base_typefaces: &mut SlabLru<cosmic_text::fontdb::ID, BaseTypefaceEntry, FastBuildHasher>,
    font_id: cosmic_text::fontdb::ID,
    font_size: f32,
    weight: u16,
    axes: &[FontVariationAxis],
    run_slice: &[T],
    glyph_pos: impl Fn(&T) -> (u16, f32, f32),
    typeface_hits: &mut u64,
    typeface_misses: &mut u64,
) -> Option<()> {
    let (tf, embedded_bitmaps) = resolve_typeface_with_variations(
        font_mgr, text_engine, base_typefaces, font_id, weight, axes, typeface_hits, typeface_misses,
    )?;
    let font = configure_skia_font(tf, font_size, embedded_bitmaps);
    let (dst_glyphs, dst_pos) = builder.alloc_run_pos(&font, run_slice.len(), None);
    for (k, g) in run_slice.iter().enumerate() {
        let (gid, x, y) = glyph_pos(g);
        dst_glyphs[k] = gid;
        dst_pos[k] = Point::new(x, y);
    }
    Some(())
}

#[allow(clippy::too_many_arguments)]
fn assemble_text_blob_with_family(
    font_mgr: &FontMgr, text_engine: &CosmicTextEngine,
    base_typefaces: &mut SlabLru<cosmic_text::fontdb::ID, BaseTypefaceEntry, FastBuildHasher>,
    shaped_scratch: &mut SkiaShapedRuns, text: &str, params: TextLayoutParams, font_family: &str,
    typeface_hits: &mut u64, typeface_misses: &mut u64,
) -> Option<TextBlob> {
    if !text_engine.shape_for_skia_runs_with_family(text, params, font_family, shaped_scratch)
        || shaped_scratch.glyphs.is_empty()
    {
        return None;
    }
    let mut builder = TextBlobBuilder::new();
    let glyphs = &shaped_scratch.glyphs;
    let mut i = 0usize;
    while i < glyphs.len() {
        let (run_font_id, run_fs_bits) = (glyphs[i].font_id, glyphs[i].font_size.to_bits());
        let mut j = i + 1;
        while j < glyphs.len() && glyphs[j].font_id == run_font_id && glyphs[j].font_size.to_bits() == run_fs_bits {
            j += 1;
        }
        append_glyph_run(
            &mut builder, font_mgr, text_engine, base_typefaces, run_font_id, glyphs[i].font_size,
            params.font_weight, &glyphs[i..j], |g| (g.glyph_id, g.x, g.y), typeface_hits, typeface_misses,
        )?;
        i = j;
    }
    builder.make()
}

/// Builds a transient `TextBlob` with an optional CSS `font-family` stack without inserting into
/// `text_blobs` or altering text-blob cache telemetry (used for HUD banners and plugin text drawing).
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_transient_text_blob_with_family(
    font_mgr: &FontMgr, text_engine: &CosmicTextEngine,
    base_typefaces: &mut SlabLru<cosmic_text::fontdb::ID, BaseTypefaceEntry, FastBuildHasher>,
    shaped_scratch: &mut SkiaShapedRuns, text: &str, font_size: f32, font_weight: u16,
    monospace: bool, font_family: &str, text_align: TextAlign, wrap_width: Option<f32>, align_width: f32,
    typeface_hits: &mut u64, typeface_misses: &mut u64,
) -> Option<TextBlob> {
    if text.is_empty() { return None; }
    let params = TextLayoutParams::new(font_size, font_weight, text_align, wrap_width, align_width).with_monospace(monospace);
    assemble_text_blob_with_family(font_mgr, text_engine, base_typefaces, shaped_scratch, text, params, font_family, typeface_hits, typeface_misses)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn get_or_build_text_blob(
    font_mgr: &FontMgr, text_engine: &CosmicTextEngine,
    base_typefaces: &mut SlabLru<cosmic_text::fontdb::ID, BaseTypefaceEntry, FastBuildHasher>,
    text_blobs: &mut SlabLru<TextBlobKey, CachedTextBlob, IdentityU64BuildHasher>,
    shaped_scratch: &mut SkiaShapedRuns, text: &str, font_size: f32, font_weight: u16,
    text_align: TextAlign, wrap_width: Option<f32>, align_width: f32,
    blob_hits: &mut u64, blob_misses: &mut u64, typeface_hits: &mut u64, typeface_misses: &mut u64,
) -> Option<TextBlob> {
    if text.is_empty() { return None; }
    let (key, params) = make_text_blob_key(text, font_size, font_weight, text_align, wrap_width, align_width);
    if let Some(entry) = text_blobs.get_mut(&key) && entry.text == text {
        *blob_hits = blob_hits.saturating_add(1);
        return entry.blob.clone();
    }
    *blob_misses = blob_misses.saturating_add(1);
    let blob = assemble_text_blob_with_family(font_mgr, text_engine, base_typefaces, shaped_scratch, text, params, "", typeface_hits, typeface_misses);
    // Always cache the resulting entry (including `None` when any run's face failed) so broken
    // fonts never trigger per-frame HarfBuzz shaping or mmap retry storms.
    let est_bytes = 128 + text.len() + shaped_scratch.glyphs.len() * 16;
    text_blobs.insert(key, CachedTextBlob { text: text.to_owned(), blob: blob.clone() }, est_bytes);
    blob
}

#[cfg(test)]
mod variable_font_tests {
    use super::*;

    #[test]
    fn derive_variation_variant_applies_multi_axis_coordinates_on_variable_font() {
        let path = "/System/Library/Fonts/Supplemental/Skia.ttf";
        let Some(data) = Data::from_filename(path) else {
            return;
        };
        let fm = FontMgr::new();
        let Some(base) = fm.new_from_data(data, Some(0)) else {
            return;
        };
        let Some(params) = base.variation_design_parameters() else {
            return;
        };
        if params.len() < 2 {
            return;
        }
        let narrow = [
            FontVariationAxis::new(FontAxisTag::WGHT, 1.0).unwrap(),
            FontVariationAxis::new(FontAxisTag::WDTH, 0.7).unwrap(),
        ];
        let wide = [
            FontVariationAxis::new(FontAxisTag::WGHT, 2.5).unwrap(),
            FontVariationAxis::new(FontAxisTag::WDTH, 1.25).unwrap(),
        ];
        let tf_narrow = derive_variation_variant(&base, 400, None, &narrow);
        let tf_wide = derive_variation_variant(&base, 400, None, &wide);
        let f_narrow = configure_skia_font(tf_narrow, 32.0, false);
        let f_wide = configure_skia_font(tf_wide, 32.0, false);
        let (w_narrow, _) = f_narrow.measure_str("NativeView", None);
        let (w_wide, _) = f_wide.measure_str("NativeView", None);
        assert!(
            w_wide > w_narrow + 5.0,
            "variable font 'wdth'/'wght' axes must widen measured glyphs: narrow={w_narrow}, wide={w_wide}"
        );
        assert_ne!(
            variations_variant_key(400, &narrow),
            variations_variant_key(400, &wide)
        );
    }
}
