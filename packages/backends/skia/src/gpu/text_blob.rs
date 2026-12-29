//! Unified `CosmicTextEngine` -> Skia `TextBlob` assembly and zero-copy mmap base + inline
//! bounded variable-font typeface caching.
//!
//! Eliminates `PREFERRED_SANS_FAMILIES` and `canvas.draw_str`: every text op (and HUD banner)
//! uses the exact `cosmic-text` HarfBuzz glyph IDs and logical `(x, y)` coordinates, materialized
//! once into a position- and color-independent `skia_safe::TextBlob` cached in `SlabLru`.

use std::hash::{Hash, Hasher};
use std::sync::Arc;

use nativeview_abi::Xxh64Hasher;
use skia_safe::font::Edging;
use nativeview_abi::NvFontSetting;
use nativeview_tables::font_settings::MAX_FONT_SETTINGS;
use nativeview_text::{FontAxes, MAX_VARIANTS_PER_FACE, variation_key};
use skia_safe::font_arguments::{variation_position::Coordinate, VariationPosition};
use skia_safe::{
    Data, Font, FontArguments, FontHinting, FontMgr, FourByteTag, Point, TextBlob,
    TextBlobBuilder, Typeface,
};

use nativeview_store::lru::{FastBuildHasher, IdentityU64BuildHasher, SlabLru};
use crate::text::{CosmicTextEngine, ShapedRuns, TextAlign};
use crate::text_cache::{FontFaceSource, TextLayoutParams};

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

/// Base font-face entry cached once per `fontdb::ID` with inline bounded design locations
/// so evicting a base face drops its variants simultaneously without pinning evicted `SkData`.
pub(crate) struct BaseTypefaceEntry {
    pub(crate) typeface: Option<Typeface>,
    axes: FontAxes,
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
    pub(crate) monospace: bool,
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

/// Shared borrowed context for resolving and caching Skia [`Typeface`] instances.
pub(crate) struct TypefaceResolveCtx<'a> {
    pub(crate) font_mgr: &'a FontMgr,
    pub(crate) text_engine: &'a CosmicTextEngine,
    pub(crate) base_typefaces: &'a mut SlabLru<cosmic_text::fontdb::ID, BaseTypefaceEntry, FastBuildHasher>,
    pub(crate) hits: &'a mut u64,
    pub(crate) misses: &'a mut u64,
}

/// Font face, size, weight, and OpenType variation axes for one shaped glyph run.
#[derive(Clone, Copy)]
pub(crate) struct GlyphRunSpec<'a> {
    pub(crate) font_id: cosmic_text::fontdb::ID,
    pub(crate) font_size: f32,
    pub(crate) weight: u16,
    pub(crate) axes: &'a [NvFontSetting],
}

/// Shared borrowed context for looking up or populating cached `TextBlob` entries.
pub(crate) struct TextBlobCacheCtx<'a> {
    pub(crate) typefaces: TypefaceResolveCtx<'a>,
    pub(crate) text_blobs: &'a mut SlabLru<TextBlobKey, CachedTextBlob, IdentityU64BuildHasher>,
    pub(crate) shaped_scratch: &'a mut ShapedRuns,
    pub(crate) blob_hits: &'a mut u64,
    pub(crate) blob_misses: &'a mut u64,
}

#[inline]
pub(crate) fn make_text_blob_key(text: &str, params: TextLayoutParams) -> TextBlobKey {
    let fs_bits = params.font_size_bits();
    let ww_bits = params.wrap_width_bits();
    let aw_bits = params.align_width_bits();
    let mut h = Xxh64Hasher::new(0);
    h.update(text.as_bytes());
    h.update(&[0xFD, params.text_align as u8]);
    h.update(&params.font_weight.to_le_bytes());
    h.update(&[u8::from(params.monospace)]);
    h.update_u32(fs_bits);
    h.update_u32(ww_bits);
    h.update_u32(aw_bits);
    TextBlobKey {
        hash: h.digest(),
        text_len: text.len() as u32,
        font_size_bits: fs_bits,
        font_weight: params.font_weight,
        monospace: params.monospace,
        text_align: params.text_align,
        wrap_width_bits: ww_bits,
        align_width_bits: aw_bits,
    }
}

fn derive_variation_variant(base_tf: &Typeface, settings: impl Iterator<Item = NvFontSetting>) -> Typeface {
    let mut coords = [Coordinate::default(); MAX_FONT_SETTINGS + 2];
    let mut len = 0;
    for (slot, setting) in coords.iter_mut().zip(settings) {
        *slot = Coordinate { axis: FourByteTag::from(setting.tag), value: setting.value };
        len += 1;
    }
    let pos = VariationPosition { coordinates: &coords[..len] };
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

impl BaseTypefaceEntry {
    fn resolve(&mut self, size: f32, weight: u16, axes: &[NvFontSetting]) -> Option<(Typeface, bool)> {
        let base = self.typeface.as_ref()?;
        let location = self.axes.resolve(size, weight, axes);
        let Some(key) = variation_key(location.clone()) else {
            return Some((base.clone(), true));
        };
        if let Some(pos) = self.variants.iter().position(|(k, _)| *k == key) {
            self.variants[pos..].rotate_left(1);
            return self.variants.last().map(|(_, tf)| (tf.clone(), true));
        }
        let varied = derive_variation_variant(base, location);
        if self.variants.len() == MAX_VARIANTS_PER_FACE { self.variants.remove(0); }
        self.variants.push((key, varied.clone()));
        Some((varied, false))
    }
}

pub(crate) fn resolve_typeface_with_variations(
    ctx: &mut TypefaceResolveCtx<'_>,
    face_id: cosmic_text::fontdb::ID,
    size: f32,
    weight: u16,
    axes: &[NvFontSetting],
) -> Option<(Typeface, bool)> {
    if let Some(entry) = ctx.base_typefaces.get_mut(&face_id) {
        let result = entry.resolve(size, weight, axes);
        if result.as_ref().is_none_or(|(_, hit)| *hit) {
            *ctx.hits = ctx.hits.saturating_add(1);
        } else {
            *ctx.misses = ctx.misses.saturating_add(1);
        }
        return result.map(|(tf, _)| (tf, entry.embedded_bitmaps));
    }
    *ctx.misses = ctx.misses.saturating_add(1);
    let loaded = ctx.text_engine.resolve_face_source(face_id)
        .and_then(|src| decode_typeface_source(ctx.font_mgr, ctx.text_engine, face_id, src));
    let (typeface, raw_bytes, backing) = match loaded {
        Some((tf, len, mmap)) => (Some(tf), len.max(1), if mmap { TypefaceBacking::Mmap } else { TypefaceBacking::Heap }),
        None => (None, FAILED_TYPEFACE_BYTES, TypefaceBacking::Failed),
    };
    let charge = if backing == TypefaceBacking::Mmap { 0 } else { raw_bytes.min(ctx.base_typefaces.max_bytes()) };
    let embedded_bitmaps = typeface.as_ref().is_some_and(has_bitmap_color_tables);
    let params = typeface.as_ref().and_then(Typeface::variation_design_parameters);
    let mut entry = BaseTypefaceEntry {
        typeface, backing, raw_bytes, embedded_bitmaps, variants: Vec::new(),
        axes: FontAxes::from_ranges(params.iter().flatten().map(|a| (*a.tag, a.min, a.max))),
    };
    let result = entry.resolve(size, weight, axes);
    ctx.base_typefaces.insert(face_id, entry, charge);
    result.map(|(tf, _)| (tf, embedded_bitmaps))
}

/// Resolves the face, configures Skia font flags (applying any OpenType variable-font `axes`),
/// and appends one shaped glyph run to `builder`.
pub(crate) fn append_glyph_run<T>(
    builder: &mut TextBlobBuilder,
    ctx: &mut TypefaceResolveCtx<'_>,
    spec: GlyphRunSpec<'_>,
    run_slice: &[T],
    glyph_pos: impl Fn(&T) -> (u16, f32, f32),
) -> Option<()> {
    let (tf, embedded_bitmaps) =
        resolve_typeface_with_variations(ctx, spec.font_id, spec.font_size, spec.weight, spec.axes)?;
    let font = configure_skia_font(tf, spec.font_size, embedded_bitmaps);
    let (dst_glyphs, dst_pos) = builder.alloc_run_pos(&font, run_slice.len(), None);
    for (k, g) in run_slice.iter().enumerate() {
        let (gid, x, y) = glyph_pos(g);
        dst_glyphs[k] = gid;
        dst_pos[k] = Point::new(x, y);
    }
    Some(())
}

fn assemble_text_blob_with_family(
    ctx: &mut TypefaceResolveCtx<'_>,
    shaped_scratch: &mut ShapedRuns,
    text: &str,
    params: TextLayoutParams,
    font_family: &str,
) -> Option<TextBlob> {
    if !ctx
        .text_engine
        .shape_runs_with_family(text, params, font_family, shaped_scratch)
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
            &mut builder,
            ctx,
            GlyphRunSpec {
                font_id: run_font_id,
                font_size: glyphs[i].font_size,
                weight: params.font_weight,
                axes: &[],
            },
            &glyphs[i..j],
            |g| (g.glyph_id.raw(), g.x, g.y),
        )?;
        i = j;
    }
    builder.make()
}

/// Builds a transient `TextBlob` with an optional CSS `font-family` stack without inserting into
/// `text_blobs` or altering text-blob cache telemetry (used for HUD banners and plugin text drawing).
pub(crate) fn build_transient_text_blob_with_family(
    ctx: &mut TypefaceResolveCtx<'_>,
    shaped_scratch: &mut ShapedRuns,
    text: &str,
    params: TextLayoutParams,
    font_family: &str,
) -> Option<TextBlob> {
    if text.is_empty() { return None; }
    assemble_text_blob_with_family(ctx, shaped_scratch, text, params, font_family)
}

pub(crate) fn get_or_build_text_blob(
    ctx: &mut TextBlobCacheCtx<'_>,
    text: &str,
    params: TextLayoutParams,
) -> Option<TextBlob> {
    if text.is_empty() { return None; }
    let key = make_text_blob_key(text, params);
    if let Some(entry) = ctx.text_blobs.get_mut(&key) && entry.text == text {
        *ctx.blob_hits = ctx.blob_hits.saturating_add(1);
        return entry.blob.clone();
    }
    *ctx.blob_misses = ctx.blob_misses.saturating_add(1);
    let blob = assemble_text_blob_with_family(
        &mut ctx.typefaces,
        ctx.shaped_scratch,
        text,
        params,
        "",
    );
    // Always cache the resulting entry (including `None` when any run's face failed) so broken
    // fonts never trigger per-frame HarfBuzz shaping or mmap retry storms.
    let est_bytes = 128 + text.len() + ctx.shaped_scratch.glyphs.len() * 16;
    ctx.text_blobs.insert(key, CachedTextBlob { text: text.to_owned(), blob: blob.clone() }, est_bytes);
    blob
}

#[cfg(test)]
mod variable_font_tests {
    use super::*;
    use nativeview_tables::font_settings::FontTag;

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
            NvFontSetting { tag: FontTag::WGHT.to_be_u32(), value: 1.0 },
            NvFontSetting { tag: FontTag::WDTH.to_be_u32(), value: 0.7 },
        ];
        let wide = [
            NvFontSetting { tag: FontTag::WGHT.to_be_u32(), value: 2.5 },
            NvFontSetting { tag: FontTag::WDTH.to_be_u32(), value: 1.25 },
        ];
        let tf_narrow = derive_variation_variant(&base, narrow.into_iter());
        let tf_wide = derive_variation_variant(&base, wide.into_iter());
        let f_narrow = configure_skia_font(tf_narrow, 32.0, false);
        let f_wide = configure_skia_font(tf_wide, 32.0, false);
        let (w_narrow, _) = f_narrow.measure_str("NativeView", None);
        let (w_wide, _) = f_wide.measure_str("NativeView", None);
        assert!(
            w_wide > w_narrow + 5.0,
            "variable font 'wdth'/'wght' axes must widen measured glyphs: narrow={w_narrow}, wide={w_wide}"
        );
        assert_ne!(
            variation_key(narrow.into_iter()),
            variation_key(wide.into_iter())
        );
    }

    /// San Francisco has other glyphs for small and for large sizes, and 28 is what it has by default.
    #[test]
    fn a_glyph_is_as_wide_as_the_place_it_was_given() {
        let Ok(bytes) = std::fs::read("/System/Library/Fonts/SFNS.ttf") else {
            return;
        };
        let mut db = cosmic_text::fontdb::Database::new();
        db.load_font_data(bytes);
        let engine = CosmicTextEngine::with_locale_and_db("en-US", db);
        let font_mgr = FontMgr::new();
        let mut base_typefaces = SlabLru::with_initial_capacity_and_hasher(4, 1 << 26, 4, FastBuildHasher);
        let (mut hits, mut misses) = (0, 0);
        let mut ctx = TypefaceResolveCtx {
            font_mgr: &font_mgr, text_engine: &engine, base_typefaces: &mut base_typefaces, hits: &mut hits, misses: &mut misses,
        };
        let mut widths = |text: &str, size: f32, weight: u16, axes: &[NvFontSetting]| {
            let mut shaped = ShapedRuns::default();
            let params = TextLayoutParams::new(size, weight, TextAlign::Left, None, 0.0);
            assert!(engine.shape_runs_with_family(text, params, "", &mut shaped));
            let glyph = shaped.glyphs[0];
            let (typeface, _) = resolve_typeface_with_variations(&mut ctx, glyph.font_id, size, weight, axes).unwrap();
            let mut drawn = [0.0];
            configure_skia_font(typeface, size, false).get_widths(&[glyph.glyph_id.raw()], &mut drawn);
            (shaped.glyphs[1].x - glyph.x, drawn[0])
        };
        for size in [11.0, 12.0, 13.0, 20.0, 48.0] {
            for weight in [400, 500, 700] {
                for text in ["\u{2026}\u{2026}", "nn", "oo"] {
                    let (given, drawn) = widths(text, size, weight, &[]);
                    assert!((given - drawn).abs() < size * 0.01, "{text} at {size} in {weight}: {drawn} in {given}");
                }
            }
        }

        let display = [NvFontSetting { tag: FontTag::OPSZ.to_be_u32(), value: 48.0 }];
        let (given, drawn) = widths("……", 12.0, 400, &display);
        assert!(given > drawn + 1.0, "{drawn} in {given}");
    }

    #[cfg(target_os = "macos")]
    fn with_test_face(path: &str, check: impl FnOnce(&mut TypefaceResolveCtx<'_>, cosmic_text::fontdb::ID)) {
        let mut db = cosmic_text::fontdb::Database::new();
        db.load_font_file(path).unwrap();
        let id = db.faces().next().unwrap().id;
        let engine = CosmicTextEngine::with_locale_and_db("en-US", db);
        let mut cache = SlabLru::with_initial_capacity_and_hasher(4, 1 << 26, 4, FastBuildHasher);
        let (mut hits, mut misses) = (0, 0);
        let mut ctx = TypefaceResolveCtx {
            font_mgr: &FontMgr::new(), text_engine: &engine, base_typefaces: &mut cache,
            hits: &mut hits, misses: &mut misses,
        };
        check(&mut ctx, id);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn optical_size_matches_explicit_sf_pixels_and_bounds_the_face_cache() {
        use skia_safe::{Color, Paint, surfaces};
        let draw = |blob: &TextBlob| {
            let mut surface = surfaces::raster_n32_premul((320, 80)).unwrap();
            surface.canvas().clear(Color::WHITE).draw_text_blob(blob, (2.0, 2.0), &Paint::default());
            let bytes = surface.peek_pixels().unwrap().bytes().unwrap().to_vec();
            assert!(bytes.iter().any(|&v| v < 200));
            bytes
        };
        with_test_face("/System/Library/Fonts/SFNS.ttf", |ctx, id| {
            for (size, other) in [(12.0, 48.0), (48.0, 12.0)] {
                let mut shaped = ShapedRuns::default();
                let params = TextLayoutParams::new(size, 400, TextAlign::Left, None, 0.0);
                let auto = assemble_text_blob_with_family(ctx, &mut shaped, "Vino……", params, "").unwrap();
                let (tf, _) = resolve_typeface_with_variations(ctx, id, size, 400, &[]).unwrap();
                let axes = tf.variation_design_parameters().unwrap();
                let axis = axes.iter().find(|a| a.tag == Coordinate::opsz).unwrap();
                let expected = size.clamp(axis.min, axis.max);
                let position = tf.variation_design_position().unwrap();
                let actual = position.iter().find(|v| v.axis == Coordinate::opsz).unwrap().value;
                assert!((actual - expected).abs() < 0.01, "opsz={actual}, expected {expected}");
                let mut explicit = |value| {
                    let setting = [NvFontSetting { tag: FontTag::OPSZ.to_be_u32(), value }];
                    let mut builder = TextBlobBuilder::new();
                    append_glyph_run(
                        &mut builder, ctx,
                        GlyphRunSpec { font_id: id, font_size: size, weight: 400, axes: &setting },
                        &shaped.glyphs, |g| (g.glyph_id.raw(), g.x, g.y),
                    ).unwrap();
                    draw(&builder.make().unwrap())
                };
                let pixels = draw(&auto);
                assert!(pixels == explicit(expected), "auto and explicit differ at {size}px");
                assert!(pixels != explicit(other), "override had no pixel effect at {size}px");
            }
            for step in 0..128 {
                resolve_typeface_with_variations(ctx, id, 18.0 + step as f32 / 10.0, 400, &[]).unwrap();
            }
            assert_eq!(ctx.base_typefaces.peek(&id).unwrap().variants.len(), MAX_VARIANTS_PER_FACE);
        });
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn optical_size_leaves_static_faces_unvaried_across_sizes() {
        with_test_face("/System/Library/Fonts/Supplemental/Arial.ttf", |ctx, id| {
            for size in [12.0, 48.0, 17.125] {
                resolve_typeface_with_variations(ctx, id, size, 400, &[]).unwrap();
            }
            assert!(ctx.base_typefaces.peek(&id).unwrap().variants.is_empty());
            assert_eq!((*ctx.hits, *ctx.misses), (2, 1));
        });
    }
}
