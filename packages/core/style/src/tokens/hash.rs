//! Single-source zero-allocation XXH64 content hashing, derived cache epochs, and typed custom
//! token lookups for [`ThemeValues`].

use std::sync::Arc;

use nativeview_abi::num::canonical_f32_bits;
use nativeview_abi::Xxh64Hasher;
use nativeview_tables::paint::BackgroundFill;
use nativeview_tables::tables::{BoxShadow, TextTransform};

use super::{BorderStyle, LineHeight, SemanticRadius, ThemeValues, TokenId, TokenValue};

#[inline]
fn hash_str(h: &mut Xxh64Hasher, s: &str) {
    h.update_u64(s.len() as u64);
    h.update(s.as_bytes());
}

#[inline]
fn hash_shadows(h: &mut Xxh64Hasher, shadows: &[BoxShadow]) {
    h.update_u64(shadows.len() as u64);
    for sh in shadows {
        h.update_u32(canonical_f32_bits(sh.offset_x));
        h.update_u32(canonical_f32_bits(sh.offset_y));
        h.update_u32(canonical_f32_bits(sh.blur_radius));
        h.update_u32(canonical_f32_bits(sh.spread_radius));
        h.update(&[
            sh.color.r(),
            sh.color.g(),
            sh.color.b(),
            sh.color.a(),
            u8::from(sh.inset),
        ]);
    }
}

#[inline]
fn hash_token_value(h: &mut Xxh64Hasher, val: &TokenValue) {
    match val {
        TokenValue::Color(c) => h.update(&[1, c.r, c.g, c.b, c.a]),
        TokenValue::Length(v) => {
            h.update(&[2]);
            h.update_u32(canonical_f32_bits(*v));
        }
        TokenValue::FontFamily(f) => {
            h.update(&[3]);
            hash_str(h, f);
        }
        TokenValue::Shadow(sh) => {
            h.update(&[4]);
            hash_shadows(h, sh);
        }
        TokenValue::BackgroundFill(fill) => {
            h.update(&[5]);
            fill.hash_into(h);
        }
        TokenValue::BorderStyle(bs) => h.update(&[6, *bs as u8]),
        TokenValue::TextTransform(tt) => h.update(&[7, *tt as u8]),
        TokenValue::FontWeight(w) => {
            h.update(&[8]);
            h.update_u32(u32::from(*w));
        }
        TokenValue::LineHeight(lh) => match *lh {
            LineHeight::Auto => h.update(&[9, 0]),
            LineHeight::Ratio(r) => {
                h.update(&[9, 1]);
                h.update_u32(canonical_f32_bits(r));
            }
            LineHeight::Px(px) => {
                h.update(&[9, 2]);
                h.update_u32(canonical_f32_bits(px));
            }
        },
        TokenValue::RadiusScale(radii) => {
            h.update(&[10]);
            for &r in radii {
                h.update_u32(canonical_f32_bits(r));
            }
        }
    }
}

impl ThemeValues {
    /// Computes a deterministic, zero-allocation XXH64 hash over every resolved token field
    /// (polarity, spacing, radii, colors, typography scale, full font stacks, all shadow layers,
    /// and all custom [`TokenValue`] entries), ignoring [`Self::epoch`].
    pub fn content_hash(&self) -> u64 {
        let mut h = Xxh64Hasher::new(0x4E56_5448_454D_0001);
        h.update(&[u8::from(self.is_dark), u8::from(self.high_contrast)]);
        h.update_u32(canonical_f32_bits(self.spacing_unit));
        h.update_u32(canonical_f32_bits(self.base_radius));
        for c in &self.colors {
            h.update(&[c.r, c.g, c.b, c.a]);
        }
        for &r in &self.radii {
            h.update_u32(canonical_f32_bits(r));
        }
        for &(sz, lh) in &self.text_sizes {
            h.update_u32(canonical_f32_bits(sz));
            h.update_u32(canonical_f32_bits(lh));
        }
        hash_str(&mut h, &self.font_sans);
        hash_str(&mut h, &self.font_serif);
        hash_str(&mut h, &self.font_mono);
        for sh in &self.shadows {
            hash_shadows(&mut h, sh);
        }
        if let Some(ref map) = self.custom {
            h.update_u64(map.len() as u64);
            for (id, val) in map.iter() {
                h.update_u64(id.raw());
                hash_token_value(&mut h, val);
            }
        } else {
            h.update_u64(0);
        }
        h.digest()
    }

    /// Computes a deterministic non-reserved cache epoch from [`Self::content_hash`].
    ///
    /// Sets bit 63 so derived epochs never collide with built-in preset epochs (`1..=4`) or
    /// monotonic override epochs (`16..`).
    #[inline]
    pub fn derived_epoch(&self) -> u64 {
        self.content_hash() | (1u64 << 63)
    }

    /// Looks up a custom [`TokenValue::BackgroundFill`] by [`TokenId`] with zero heap allocations.
    #[inline]
    pub fn custom_background_fill(&self, id: TokenId) -> Option<&Arc<BackgroundFill>> {
        match self.custom_token(id)? {
            TokenValue::BackgroundFill(fill) => Some(fill),
            _ => None,
        }
    }

    /// Looks up a custom [`TokenValue::BorderStyle`] by [`TokenId`] with zero heap allocations.
    #[inline]
    pub fn custom_border_style(&self, id: TokenId) -> Option<BorderStyle> {
        match self.custom_token(id)? {
            TokenValue::BorderStyle(bs) => Some(*bs),
            _ => None,
        }
    }

    /// Looks up a custom [`TokenValue::TextTransform`] by [`TokenId`] with zero heap allocations.
    #[inline]
    pub fn custom_text_transform(&self, id: TokenId) -> Option<TextTransform> {
        match self.custom_token(id)? {
            TokenValue::TextTransform(tt) => Some(*tt),
            _ => None,
        }
    }

    /// Looks up a custom [`TokenValue::FontWeight`] by [`TokenId`] with zero heap allocations.
    #[inline]
    pub fn custom_font_weight(&self, id: TokenId) -> Option<u16> {
        match self.custom_token(id)? {
            TokenValue::FontWeight(w) => Some(*w),
            _ => None,
        }
    }

    /// Looks up a custom [`TokenValue::LineHeight`] by [`TokenId`] with zero heap allocations.
    #[inline]
    pub fn custom_line_height(&self, id: TokenId) -> Option<LineHeight> {
        match self.custom_token(id)? {
            TokenValue::LineHeight(lh) => Some(*lh),
            _ => None,
        }
    }

    /// Looks up a custom [`TokenValue::RadiusScale`] by [`TokenId`] with zero heap allocations.
    #[inline]
    pub fn custom_radius_scale(&self, id: TokenId) -> Option<[f32; SemanticRadius::COUNT]> {
        match self.custom_token(id)? {
            TokenValue::RadiusScale(scale) => Some(*scale),
            _ => None,
        }
    }
}
