//! Skia-free vector glyph outline extraction, bounded zero-alloc outline cache, and OpenType
//! variable-font advance reconciliation powered by `cosmic_text::skrifa`.

use std::sync::Arc;

use cosmic_text::fontdb;
use cosmic_text::skrifa::instance::{Location, Size};
use cosmic_text::skrifa::outline::{DrawSettings, OutlinePen};
use cosmic_text::skrifa::{FontRef, GlyphId, MetadataProvider, Tag};
use nativeview_abi::{NvFontSetting, Xxh64Hasher};
use nativeview_tables::font_settings::{FontTag, MAX_FONT_SETTINGS};

use crate::cache::{canonical_f32, sanitize_font_weight, DEFAULT_FONT_WEIGHT};
use crate::CosmicTextEngine;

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
            .take(MAX_FONT_SETTINGS)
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
    if variations.iter().take(MAX_FONT_SETTINGS).any(|ax| ax.tag == wght && ax.value.is_finite()) {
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

    let weight = effective_outline_weight(font_weight, variations);
    let mut h = Xxh64Hasher::new(0x474C_5950);
    font_id.hash(&mut XxhHasher(&mut h));
    h.update(&glyph_id.to_le_bytes());
    h.update(&weight.to_le_bytes());
    let limited = &variations[..variations.len().min(MAX_FONT_SETTINGS)];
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
    let mut settings = [(Tag::new(b"wght"), 0.0f32); MAX_FONT_SETTINGS + 1];
    let mut len = 0usize;
    let mut has_wght = false;
    for ax in variations.iter().take(MAX_FONT_SETTINGS) {
        if !ax.value.is_finite() {
            continue;
        }
        if ax.tag == FontTag::WGHT.to_be_u32() {
            has_wght = true;
        }
        settings[len] = (Tag::from_be_bytes(ax.tag.to_be_bytes()), ax.value);
        len += 1;
    }
    if !has_wght {
        settings[len] = (Tag::new(b"wght"), f32::from(sanitize_font_weight(weight)));
        len += 1;
    }
    font_ref.axes().location(settings[..len].iter().copied())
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
        let weight = effective_outline_weight(font_weight, limited);
        let key = glyph_outline_key(font_id, glyph_id, weight, limited);
        if let Ok(mut cache) = self.outline_cache.lock()
            && let Some(entry) = cache.get_mut(&key)
            && entry.matches(font_id, glyph_id, weight, limited)
        {
            return entry.outline.as_ref().map(Arc::clone);
        }

        let (extracted, epoch) = {
            let fs = self.lock_font_system();
            let epoch = self.font_epoch();
            let outline = fs
                .db()
                .with_face_data(font_id, |bytes, face_index| {
                    extract_outline_from_bytes(bytes, face_index, glyph_id, weight, limited, key)
                })
                .flatten()
                .map(Arc::new);
            (outline, epoch)
        };

        if let Ok(mut cache) = self.outline_cache.lock()
            && self.font_epoch() == epoch
        {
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
            cache.insert(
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

    /// Convenience wrapper around [`Self::glyph_outline`] that also returns the font-unit to
    /// logical-pixel scale factor (`font_size / units_per_em`). Zero allocations on cache hit.
    #[inline]
    pub fn glyph_outline_scaled(
        &self,
        font_id: fontdb::ID,
        glyph_id: u16,
        font_size: f32,
        font_weight: u16,
        variations: &[NvFontSetting],
    ) -> Option<(Arc<GlyphOutline>, f32)> {
        let outline = self.glyph_outline(font_id, glyph_id, font_weight, variations)?;
        let scale = outline.scale_for_font_size(font_size);
        Some((outline, scale))
    }

    /// Number of live entries in the cached glyph outline LRU table.
    #[inline]
    pub fn outline_cache_len(&self) -> usize {
        self.outline_cache.lock().map(|g| g.len()).unwrap_or(0)
    }

    /// Computes per-glyph horizontal advance deltas (`varied_adv - base_adv`) in logical pixels
    /// using `skrifa` when `axes` varies a font beyond what `cosmic-text` 0.19 shapes natively
    /// (`wdth`, `opsz`, fractional/non-CSS `wght`, or custom axes).
    pub(crate) fn compute_varied_advance_deltas(
        &self,
        face_id: fontdb::ID,
        font_size: f32,
        base_weight: u16,
        axes: &[NvFontSetting],
        glyph_ids: &[u16],
        deltas_out: &mut Vec<f32>,
    ) -> bool {
        deltas_out.clear();
        if axes.is_empty() || glyph_ids.is_empty() || !font_size.is_finite() || font_size <= 0.0 {
            return false;
        }
        let fs = self.lock_font_system();
        fs.db()
            .with_face_data(face_id, |bytes, face_index| {
                let Ok(font_ref) = FontRef::from_index(bytes, face_index) else {
                    return false;
                };
                if font_ref.axes().is_empty() {
                    return false;
                }
                let size = Size::new(font_size);
                // Match `cosmic-text` 0.19's exact `Font::new` `wght` coordinate (`Weight(w)` in
                // `1..=1000` without clamping to CSS `100..=900`, which would corrupt fonts whose
                // `wght` axis uses a non-CSS range such as macOS `Skia.ttf`'s `0.48..=3.2` or
                // variable weights above `900`).
                let base_w = if base_weight == 0 {
                    DEFAULT_FONT_WEIGHT
                } else {
                    base_weight.clamp(1, 1000)
                };
                let base_loc = font_ref
                    .axes()
                    .location([(Tag::new(b"wght"), f32::from(base_w))]);
                let varied_loc = build_skrifa_location(&font_ref, base_weight, axes);
                let base_metrics = font_ref.glyph_metrics(size, &base_loc);
                let varied_metrics = font_ref.glyph_metrics(size, &varied_loc);
                deltas_out.reserve(glyph_ids.len());
                for &gid in glyph_ids {
                    let g = GlyphId::from(gid);
                    let base_w = base_metrics.advance_width(g).unwrap_or(0.0);
                    let varied_w = varied_metrics.advance_width(g).unwrap_or(base_w);
                    let d = varied_w - base_w;
                    deltas_out.push(if d.is_finite() { d } else { 0.0 });
                }
                true
            })
            .unwrap_or(false)
    }
}
