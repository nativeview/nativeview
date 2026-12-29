//! Skia-free vector glyph outline extraction, bounded zero-alloc outline cache, and variable-font
//! locations powered by `cosmic_text::skrifa`.

use std::sync::{Arc, MutexGuard};

use cosmic_text::fontdb;
use cosmic_text::skrifa::instance::{Location, Size};
use cosmic_text::skrifa::outline::{DrawSettings, OutlinePen};
use cosmic_text::skrifa::{FontRef, GlyphId, MetadataProvider, Tag};
use nativeview_abi::{NvFontSetting, Xxh64Hasher};
use nativeview_tables::font_settings::{FontTag, MAX_FONT_SETTINGS};

use crate::cache::{canonical_f32, sanitize_font_weight};
use crate::{CosmicTextEngine, FontAxes};
use nativeview_store::lru::{FastBuildHasher, IdentityU64BuildHasher, SlabLru};

pub(crate) const MAX_OUTLINE_CACHE_ENTRIES: usize = 4096;
pub(crate) const MAX_OUTLINE_CACHE_BYTES: usize = 4 * 1024 * 1024;

/// Single vector path command in unscaled font-unit coordinates (Y-up, standard OpenType em
/// space). To transform into Y-down logical pixel / SVG coordinates at `font_size`, apply
/// `scale = outline.scale_for_font_size(font_size)` as `scale(scale, -scale)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum OutlineCommand {
    /// Move current point to `(x, y)`.
    MoveTo {
        /// Horizontal coordinate in font units.
        x: f32,
        /// Vertical coordinate in font units (Y-up).
        y: f32,
    },
    /// Straight line from current point to `(x, y)`.
    LineTo {
        /// Destination X coordinate in font units.
        x: f32,
        /// Destination Y coordinate in font units (Y-up).
        y: f32,
    },
    /// Quadratic Bézier curve with control point `(cx, cy)` to `(x, y)`.
    QuadTo {
        /// Control point X coordinate in font units.
        cx: f32,
        /// Control point Y coordinate in font units (Y-up).
        cy: f32,
        /// End point X coordinate in font units.
        x: f32,
        /// End point Y coordinate in font units (Y-up).
        y: f32,
    },
    /// Cubic Bézier curve with control points `(cx0, cy0)`, `(cx1, cy1)` to `(x, y)`.
    CurveTo {
        /// First control point X coordinate in font units.
        cx0: f32,
        /// First control point Y coordinate in font units (Y-up).
        cy0: f32,
        /// Second control point X coordinate in font units.
        cx1: f32,
        /// Second control point Y coordinate in font units (Y-up).
        cy1: f32,
        /// End point X coordinate in font units.
        x: f32,
        /// End point Y coordinate in font units (Y-up).
        y: f32,
    },
    /// Close the current contour.
    Close,
}

/// Cached vector outline of one glyph in unscaled font units.
///
/// Storing outlines in font units with `units_per_em` lets vector backends (such as SVG) emit
/// one `<path id="g-{key:x}">` per unique `(font_id, glyph_id, font_weight, variations)` in
/// `<defs>` and reuse it across arbitrary font sizes via `<use>` transforms.
#[derive(Debug, Clone, PartialEq)]
pub struct GlyphOutline {
    /// Font's `head.unitsPerEm` value.
    pub units_per_em: u16,
    /// Stable 64-bit deduplication key for `(font_id, glyph_id, font_weight, variations)`.
    pub key: u64,
    /// Path commands in unscaled font units (Y-up). Empty for whitespace glyphs.
    pub commands: Box<[OutlineCommand]>,
}

impl GlyphOutline {
    /// Returns the scale factor mapping font-unit coordinates to logical pixels at `font_size`
    /// (`font_size / units_per_em`).
    #[inline]
    pub fn scale_for_font_size(&self, font_size: f32) -> f32 {
        if self.units_per_em == 0 || !font_size.is_finite() || font_size <= 0.0 {
            0.0
        } else {
            font_size / f32::from(self.units_per_em)
        }
    }

    /// Returns `true` when this glyph contains zero contour commands (e.g. space).
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }
}

/// Keep the face metadata with the outlines that depend on it. The shaper's smaller
/// working set can turn over without forcing a warm outline hit through the font mutex.
pub(crate) struct OutlineCache {
    epoch: u64,
    pub(crate) entries: SlabLru<u64, CachedOutlineEntry, IdentityU64BuildHasher>,
    pub(crate) axes: SlabLru<fontdb::ID, FontAxes, FastBuildHasher>,
}

impl Default for OutlineCache {
    fn default() -> Self {
        Self {
            epoch: 0,
            entries: SlabLru::with_initial_capacity_and_hasher(
                MAX_OUTLINE_CACHE_ENTRIES, MAX_OUTLINE_CACHE_BYTES, 256, IdentityU64BuildHasher,
            ),
            axes: SlabLru::bounded_with_hasher(MAX_OUTLINE_CACHE_ENTRIES, FastBuildHasher),
        }
    }
}

impl OutlineCache {
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.axes.clear();
    }
}

#[derive(Debug, Clone)]
pub(crate) struct CachedOutlineEntry {
    font_id: fontdb::ID,
    glyph_id: u16,
    font_weight: u16,
    variations: Box<[NvFontSetting]>,
    outline: Option<Arc<GlyphOutline>>,
}

#[inline]
fn canonical_variation(ax: NvFontSetting) -> Option<NvFontSetting> {
    ax.value.is_finite().then(|| NvFontSetting {
        tag: ax.tag,
        value: canonical_f32(ax.value),
    })
}

impl CachedOutlineEntry {
    #[inline]
    fn matches(
        &self,
        font_id: fontdb::ID,
        glyph_id: u16,
        font_weight: u16,
        variations: &[NvFontSetting],
    ) -> bool {
        if self.font_id != font_id || self.glyph_id != glyph_id || self.font_weight != font_weight {
            return false;
        }
        let mut canonical_iter = variations
            .iter()
            .copied()
            .filter_map(canonical_variation);
        for &stored in &self.variations {
            let Some(cand) = canonical_iter.next() else {
                return false;
            };
            if stored.tag != cand.tag || stored.value.to_bits() != cand.value.to_bits() {
                return false;
            }
        }
        canonical_iter.next().is_none()
    }
}

struct VecOutlinePen {
    commands: Vec<OutlineCommand>,
}

impl OutlinePen for VecOutlinePen {
    #[inline]
    fn move_to(&mut self, x: f32, y: f32) {
        self.commands.push(OutlineCommand::MoveTo { x, y });
    }

    #[inline]
    fn line_to(&mut self, x: f32, y: f32) {
        self.commands.push(OutlineCommand::LineTo { x, y });
    }

    #[inline]
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.commands.push(OutlineCommand::QuadTo { cx: cx0, cy: cy0, x, y });
    }

    #[inline]
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.commands.push(OutlineCommand::CurveTo { cx0, cy0, cx1, cy1, x, y });
    }

    #[inline]
    fn close(&mut self) {
        self.commands.push(OutlineCommand::Close);
    }
}

/// Weight that actually shapes the outline: `0` when `variations` carries a finite `wght` axis
/// (which overrides `font_weight` in [`build_skrifa_location`]), else the sanitized CSS weight.
#[inline]
fn effective_outline_weight(font_weight: u16, variations: &[NvFontSetting]) -> u16 {
    let wght = FontTag::WGHT.to_be_u32();
    if variations.iter().any(|ax| ax.tag == wght && ax.value.is_finite()) {
        0
    } else {
        sanitize_font_weight(font_weight)
    }
}

/// Computes the stable 64-bit deduplication key for a glyph outline request
/// `(font_id, glyph_id, font_weight, variations)` with zero heap allocations.
#[inline]
pub fn glyph_outline_key(
    font_id: fontdb::ID,
    glyph_id: u16,
    font_weight: u16,
    variations: &[NvFontSetting],
) -> u64 {
    let limited = &variations[..variations.len().min(MAX_FONT_SETTINGS)];
    outline_key(font_id, glyph_id, effective_outline_weight(font_weight, limited), limited)
}

fn outline_key(font_id: fontdb::ID, glyph_id: u16, weight: u16, limited: &[NvFontSetting]) -> u64 {
    use std::hash::{Hash, Hasher};

    struct XxhHasher<'a>(&'a mut Xxh64Hasher);
    impl Hasher for XxhHasher<'_> {
        #[inline]
        fn finish(&self) -> u64 {
            self.0.digest()
        }
        #[inline]
        fn write(&mut self, bytes: &[u8]) {
            self.0.update(bytes);
        }
    }

    let mut h = Xxh64Hasher::new(0x474C_5950);
    font_id.hash(&mut XxhHasher(&mut h));
    h.update(&glyph_id.to_le_bytes());
    h.update(&weight.to_le_bytes());
    let finite_count = limited.iter().filter(|ax| ax.value.is_finite()).count();
    h.update_u32(finite_count as u32);
    for ax in limited.iter().copied().filter_map(canonical_variation) {
        h.update_u32(ax.tag);
        h.update_u32(ax.value.to_bits());
    }
    h.digest()
}

fn build_skrifa_location(
    font_ref: &FontRef<'_>,
    weight: u16,
    variations: &[NvFontSetting],
) -> Location {
    let explicit = variations.iter().filter(|s| s.value.is_finite())
        .map(|s| (Tag::from_be_bytes(s.tag.to_be_bytes()), s.value));
    let implicit = (weight != 0).then_some((Tag::new(b"wght"), f32::from(weight)));
    font_ref.axes().location(explicit.chain(implicit))
}

fn extract_outline_from_bytes(
    bytes: &[u8],
    face_index: u32,
    glyph_id: u16,
    weight: u16,
    variations: &[NvFontSetting],
    key: u64,
) -> Option<GlyphOutline> {
    let font_ref = FontRef::from_index(bytes, face_index).ok()?;
    let location = build_skrifa_location(&font_ref, weight, variations);
    let units_per_em = font_ref.metrics(Size::unscaled(), &location).units_per_em;
    if units_per_em == 0 {
        return None;
    }
    let outline_glyph = font_ref.outline_glyphs().get(GlyphId::from(glyph_id))?;
    let mut pen = VecOutlinePen { commands: Vec::new() };
    outline_glyph
        .draw(DrawSettings::unhinted(Size::unscaled(), &location), &mut pen)
        .ok()?;
    Some(GlyphOutline {
        units_per_em,
        key,
        commands: pen.commands.into_boxed_slice(),
    })
}

impl CosmicTextEngine {
    fn lock_outlines(&self) -> MutexGuard<'_, OutlineCache> {
        let mut cache = self.outline_cache.lock().unwrap_or_else(|e| e.into_inner());
        let epoch = self.font_epoch();
        if cache.epoch != epoch {
            cache.clear();
            cache.epoch = epoch;
        }
        cache
    }

    /// Extracts or returns the cached unscaled vector [`GlyphOutline`] for
    /// `(font_id, glyph_id, font_weight, variations)`.
    ///
    /// - Cache hits perform zero heap allocations (`Arc::clone` from the bounded LRU cache).
    /// - Returns `None` when the face cannot be decoded or the glyph has no vector outline
    ///   (for example, bitmap-only color emoji tables).
    /// - Returns `Some(outline)` with `outline.commands.is_empty()` for valid outline glyphs
    ///   that have no contours (such as space).
    pub fn glyph_outline(
        &self,
        font_id: fontdb::ID,
        glyph_id: u16,
        font_weight: u16,
        variations: &[NvFontSetting],
    ) -> Option<Arc<GlyphOutline>> {
        let limited = &variations[..variations.len().min(MAX_FONT_SETTINGS)];
        self.outline_at(font_id, glyph_id, font_weight, limited, None)
    }

    fn outline_at(
        &self, font_id: fontdb::ID, glyph_id: u16, font_weight: u16,
        author: &[NvFontSetting], size: Option<f32>,
    ) -> Option<Arc<GlyphOutline>> {
        let mut cache = self.lock_outlines();
        let mut settings = [NvFontSetting::default(); MAX_FONT_SETTINGS + 2];
        let limited = if let Some(size) = size {
            let axes = if let Some(&known) = cache.axes.get(&font_id) {
                known
            } else {
                // Never wait on font_system while holding outline_cache.
                drop(cache);
                let system = self.lock_font_system();
                let axes = FontAxes::read(system.db(), font_id)?;
                cache = self.lock_outlines();
                cache.axes.insert(font_id, axes, 0);
                axes
            };
            let mut len = 0;
            for setting in axes.resolve(size, font_weight, author) {
                settings[len] = setting;
                len += 1;
            }
            &settings[..len]
        } else {
            author
        };
        let weight = effective_outline_weight(font_weight, limited);
        let key = outline_key(font_id, glyph_id, weight, limited);
        if let Some(entry) = cache.entries.get(&key)
            && entry.matches(font_id, glyph_id, weight, limited)
        {
            return entry.outline.as_ref().map(Arc::clone);
        }
        let epoch = cache.epoch;
        drop(cache);

        let extracted = {
            let fs = self.lock_font_system();
            fs
                .db()
                .with_face_data(font_id, |bytes, face_index| {
                    extract_outline_from_bytes(bytes, face_index, glyph_id, weight, limited, key)
                })
                .flatten()
                .map(Arc::new)
        };

        let mut cache = self.lock_outlines();
        if cache.epoch == epoch {
            let stored_vars: Box<[NvFontSetting]> = limited
                .iter()
                .copied()
                .filter_map(canonical_variation)
                .collect::<Vec<_>>()
                .into_boxed_slice();
            let cmd_bytes = extracted
                .as_ref()
                .map_or(0, |o| o.commands.len() * std::mem::size_of::<OutlineCommand>());
            let est_bytes = 96
                + stored_vars.len() * std::mem::size_of::<NvFontSetting>()
                + cmd_bytes;
            cache.entries.insert(
                key,
                CachedOutlineEntry {
                    font_id,
                    glyph_id,
                    font_weight: weight,
                    variations: stored_vars,
                    outline: extracted.as_ref().map(Arc::clone),
                },
                est_bytes,
            );
        }
        extracted
    }

    /// Returns the outline at the same optical size and weight used for shaping, plus
    /// its font-unit to logical-pixel scale. Warm hits use only the outline mutex and
    /// allocate nothing, including when shaping has evicted the face.
    #[inline]
    pub fn glyph_outline_scaled(
        &self,
        font_id: fontdb::ID,
        glyph_id: u16,
        font_size: f32,
        font_weight: u16,
        variations: &[NvFontSetting],
    ) -> Option<(Arc<GlyphOutline>, f32)> {
        let outline = self.outline_at(font_id, glyph_id, font_weight, variations, Some(font_size))?;
        let scale = outline.scale_for_font_size(font_size);
        Some((outline, scale))
    }

    /// Number of live entries in the cached glyph outline LRU table.
    #[inline]
    pub fn outline_cache_len(&self) -> usize {
        self.lock_outlines().entries.len()
    }
}
