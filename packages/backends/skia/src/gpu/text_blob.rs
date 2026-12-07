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
use skia_safe::font_arguments::{variation_position::Coordinate, VariationPosition};
use skia_safe::{
    Data, Font, FontArguments, FontHinting, FontMgr, Point, TextBlob, TextBlobBuilder, Typeface,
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
    pub(crate) variants: Vec<(u32, Typeface)>,
    pub(crate) backing: TypefaceBacking,
    /// `true` when the face contains color emoji/vector tables (`COLR`/`CBDT`/`sbix`/`SVG `).
    pub(crate) is_color_font: bool,
    /// Exact font data byte length reported in `RendererCacheStats::typeface_bytes` (even when
    /// mmap faces charge `0` bytes toward `MAX_COPIED_TYPEFACE_BYTES`).
    pub(crate) raw_bytes: usize,
}

const COLOR_FONT_TAGS: [u32; 4] = [
    u32::from_be_bytes(*b"COLR"),
    u32::from_be_bytes(*b"CBDT"),
    u32::from_be_bytes(*b"sbix"),
    u32::from_be_bytes(*b"SVG "),
];

#[inline]
fn has_color_font_tables(tf: &Typeface) -> bool {
    tf.read_table_tags()
        .is_some_and(|tags| tags.iter().any(|t| COLOR_FONT_TAGS.contains(t)))
}

/// Configures a Skia [`Font`] for a shaped run: unhinted grayscale AA for cross-OS metric parity,
/// plus embedded color bitmaps enabled specifically for color emoji faces (`sbix`/`CBDT`/`COLR`).
#[inline]
pub(crate) fn configure_skia_font(tf: Typeface, font_size: f32, is_color: bool) -> Font {
    let mut font = Font::from_typeface(tf, font_size);
    font.set_subpixel(true);
    font.set_edging(Edging::AntiAlias);
    font.set_hinting(FontHinting::None);
    if is_color {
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
    if let Some(tf) = font_mgr.new_from_data(data, Some(face_index)) {
        return Some((tf, len, is_mmap));
    }
    if face_index == 0 { return None; }
    // macOS CoreText `SkFontMgr::new_from_data` rejects TTC `face_index > 0`; match the OS
    // collection face directly by family/weight/width/slant (0 heap copy, exact glyph table).
    let (families, weight, width, slant_code) = text_engine.resolve_ttc_match_info(face_id)?;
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
    families.iter().find_map(|fam| font_mgr.match_family_style(fam, style)).map(|tf| (tf, len, true))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_typeface(
    font_mgr: &FontMgr,
    text_engine: &CosmicTextEngine,
    base_typefaces: &mut SlabLru<cosmic_text::fontdb::ID, BaseTypefaceEntry, FastBuildHasher>,
    face_id: cosmic_text::fontdb::ID,
    weight: u16,
    hits: &mut u64,
    misses: &mut u64,
) -> Option<(Typeface, bool)> {
    if let Some(entry) = base_typefaces.get_mut(&face_id) {
        let Some(base_tf) = entry.typeface.as_ref() else {
            *hits = hits.saturating_add(1);
            return None;
        };
        let is_color = entry.is_color_font;
        let Some((min_w, max_w)) = entry.wght_range else {
            *hits = hits.saturating_add(1);
            return Some((base_tf.clone(), is_color));
        };
        let clamped = (weight as f32).clamp(min_w, max_w);
        let wght_bits = clamped.to_bits();
        if let Some(pos) = entry.variants.iter().position(|(b, _)| *b == wght_bits) {
            entry.variants[pos..].rotate_left(1);
            *hits = hits.saturating_add(1);
            return entry.variants.last().map(|(_, tf)| (tf.clone(), is_color));
        }
        *misses = misses.saturating_add(1);
        let varied = derive_wght_variant(base_tf, clamped);
        if entry.variants.len() >= MAX_VARIANTS_PER_FACE { entry.variants.remove(0); }
        entry.variants.push((wght_bits, varied.clone()));
        return Some((varied, is_color));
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
                backing: TypefaceBacking::Failed, is_color_font: false, raw_bytes: FAILED_TYPEFACE_BYTES,
            },
            failed_charge,
        );
        return None;
    };

    let is_color_font = has_color_font_tables(&base_tf);
    let wght_range = base_tf.variation_design_parameters().and_then(|params| {
        params.iter().find(|p| p.tag == Coordinate::wght)
            .filter(|p| p.min.is_finite() && p.max.is_finite() && p.min < p.max)
            .map(|p| (p.min, p.max))
    });
    let (result_tf, variants) = if let Some((min_w, max_w)) = wght_range {
        let clamped = (weight as f32).clamp(min_w, max_w);
        let varied = derive_wght_variant(&base_tf, clamped);
        (varied.clone(), vec![(clamped.to_bits(), varied)])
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
        BaseTypefaceEntry { typeface: Some(base_tf), wght_range, variants, backing, is_color_font, raw_bytes },
        heap_budget_bytes,
    );
    Some((result_tf, is_color_font))
}

#[allow(clippy::too_many_arguments)]
fn assemble_text_blob_with_family(
    font_mgr: &FontMgr,
    text_engine: &CosmicTextEngine,
    base_typefaces: &mut SlabLru<cosmic_text::fontdb::ID, BaseTypefaceEntry, FastBuildHasher>,
    shaped_scratch: &mut SkiaShapedRuns,
    text: &str,
    params: TextLayoutParams,
    font_family: &str,
    typeface_hits: &mut u64,
    typeface_misses: &mut u64,
) -> Option<TextBlob> {
    let has_fonts = text_engine.shape_for_skia_runs_with_family(text, params, font_family, shaped_scratch);
    if !has_fonts || shaped_scratch.glyphs.is_empty() {
        return None;
    }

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
        let (tf, is_color) = resolve_typeface(
            font_mgr,
            text_engine,
            base_typefaces,
            run_font_id,
            params.font_weight,
            typeface_hits,
            typeface_misses,
        )?;
        let font = configure_skia_font(tf, glyphs[i].font_size, is_color);
        let (dst_glyphs, dst_pos) = builder.alloc_run_pos(&font, run_slice.len(), None);
        for (k, g) in run_slice.iter().enumerate() {
            dst_glyphs[k] = g.glyph_id;
            dst_pos[k] = Point::new(g.x, g.y);
        }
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
    let params = TextLayoutParams::new(font_size, font_weight, text_align, wrap_width, align_width)
        .with_monospace(monospace);
    assemble_text_blob_with_family(
        font_mgr, text_engine, base_typefaces, shaped_scratch, text, params, font_family,
        typeface_hits, typeface_misses,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn get_or_build_text_blob(
    font_mgr: &FontMgr,
    text_engine: &CosmicTextEngine,
    base_typefaces: &mut SlabLru<cosmic_text::fontdb::ID, BaseTypefaceEntry, FastBuildHasher>,
    text_blobs: &mut SlabLru<TextBlobKey, CachedTextBlob, IdentityU64BuildHasher>,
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
    let (key, params) =
        make_text_blob_key(text, font_size, font_weight, text_align, wrap_width, align_width);

    if let Some(entry) = text_blobs.get_mut(&key)
        && entry.text == text
    {
        *blob_hits = blob_hits.saturating_add(1);
        return entry.blob.clone();
    }
    *blob_misses = blob_misses.saturating_add(1);

    let blob = assemble_text_blob_with_family(
        font_mgr,
        text_engine,
        base_typefaces,
        shaped_scratch,
        text,
        params,
        "",
        typeface_hits,
        typeface_misses,
    );

    // Always cache the resulting entry (including `None` when any run's face failed) so broken
    // fonts never trigger per-frame HarfBuzz shaping or mmap retry storms.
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
