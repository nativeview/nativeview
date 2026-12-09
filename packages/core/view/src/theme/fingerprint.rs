//! Zero-allocation XXH64 theme content fingerprinting, bit-exact equality helpers, and the inline
//! [`ThemeEpochLedger`] preventing stale cache hits and nested toggle thrashing.

use nativeview_hash::Xxh64Hasher;
use nativeview_style::{StyleEnv, ThemeStyleCache, ThemeValues, TokenValue};

/// Fixed-capacity inline ledger mapping `(epoch, content_hash)` entries live in a `ScopedTheme`'s
/// `ThemeStyleCache`: reuses stable epochs across repeated toggles (e.g. nested `ThemeOverride`
/// light/dark flips) and clears the cache whenever a reused `epoch` carries modified token content.
pub(super) struct ThemeEpochLedger {
    entries: [(u64, u64); 8],
    len: usize,
}

impl ThemeEpochLedger {
    pub(super) const fn new() -> Self {
        Self {
            entries: [(0, 0); 8],
            len: 0,
        }
    }

    pub(super) fn reconcile(&mut self, next: &mut ThemeValues, cache: &ThemeStyleCache) {
        let hash = theme_content_hash(next);
        for &(epoch, saved_hash) in &self.entries[..self.len] {
            if saved_hash == hash {
                next.epoch = epoch;
                return;
            }
        }
        let epoch_collides = self.entries[..self.len]
            .iter()
            .any(|&(epoch, _)| epoch == next.epoch);
        if epoch_collides || self.len >= self.entries.len() {
            cache.clear();
            self.entries[0] = (next.epoch, hash);
            self.len = 1;
        } else {
            self.entries[self.len] = (next.epoch, hash);
            self.len += 1;
        }
    }
}

#[inline]
pub(super) fn style_env_bits_eq(a: &StyleEnv, b: &StyleEnv) -> bool {
    a.platform == b.platform
        && a.is_rtl == b.is_rtl
        && a.reduced_motion == b.reduced_motion
        && a.coarse_pointer == b.coarse_pointer
        && a.safe_insets[0].to_bits() == b.safe_insets[0].to_bits()
        && a.safe_insets[1].to_bits() == b.safe_insets[1].to_bits()
        && a.safe_insets[2].to_bits() == b.safe_insets[2].to_bits()
        && a.safe_insets[3].to_bits() == b.safe_insets[3].to_bits()
        && a.keyboard_bottom.to_bits() == b.keyboard_bottom.to_bits()
        && a.dpr.to_bits() == b.dpr.to_bits()
        && a.text_scale.to_bits() == b.text_scale.to_bits()
        && a.density_scale.to_bits() == b.density_scale.to_bits()
}

#[inline]
pub(super) fn opt_style_env_bits_eq(a: Option<StyleEnv>, b: Option<StyleEnv>) -> bool {
    match (a, b) {
        (Some(x), Some(y)) => style_env_bits_eq(&x, &y),
        (None, None) => true,
        _ => false,
    }
}

/// Compares two [`ThemeValues`] by resolved token content, ignoring `epoch`, so reactive
/// `ScopedTheme` wrappers do not churn downstream effects when an equivalent theme is recomputed.
pub(super) fn theme_values_content_eq(a: &ThemeValues, b: &ThemeValues) -> bool {
    a.is_dark == b.is_dark
        && a.high_contrast == b.high_contrast
        && a.spacing_unit.to_bits() == b.spacing_unit.to_bits()
        && a.base_radius.to_bits() == b.base_radius.to_bits()
        && a.colors == b.colors
        && a.radii
            .iter()
            .zip(b.radii.iter())
            .all(|(x, y)| x.to_bits() == y.to_bits())
        && a.text_sizes
            .iter()
            .zip(b.text_sizes.iter())
            .all(|((s1, l1), (s2, l2))| s1.to_bits() == s2.to_bits() && l1.to_bits() == l2.to_bits())
        && a.font_sans == b.font_sans
        && a.font_serif == b.font_serif
        && a.font_mono == b.font_mono
        && a.shadows == b.shadows
        && a.custom == b.custom
}

fn hash_str(h: &mut Xxh64Hasher, s: &str) {
    h.update_u64(s.len() as u64);
    h.update(s.as_bytes());
}

fn hash_shadows(h: &mut Xxh64Hasher, shadows: &[nativeview_tables::tables::BoxShadow]) {
    h.update_u64(shadows.len() as u64);
    for sh in shadows {
        h.update_u32(sh.offset_x.to_bits());
        h.update_u32(sh.offset_y.to_bits());
        h.update_u32(sh.blur_radius.to_bits());
        h.update_u32(sh.spread_radius.to_bits());
        h.update(&[sh.color.r(), sh.color.g(), sh.color.b(), sh.color.a(), u8::from(sh.inset)]);
    }
}

fn theme_content_hash(t: &ThemeValues) -> u64 {
    let mut h = Xxh64Hasher::new(0x4E56_5448_454D_0001);
    h.update(&[u8::from(t.is_dark), u8::from(t.high_contrast)]);
    h.update_u32(t.spacing_unit.to_bits());
    h.update_u32(t.base_radius.to_bits());
    for c in &t.colors {
        h.update(&[c.r, c.g, c.b, c.a]);
    }
    for r in &t.radii {
        h.update_u32(r.to_bits());
    }
    for &(sz, lh) in &t.text_sizes {
        h.update_u32(sz.to_bits());
        h.update_u32(lh.to_bits());
    }
    hash_str(&mut h, &t.font_sans);
    hash_str(&mut h, &t.font_serif);
    hash_str(&mut h, &t.font_mono);
    for sh in &t.shadows {
        hash_shadows(&mut h, sh);
    }
    if let Some(ref map) = t.custom {
        h.update_u64(map.len() as u64);
        for (id, val) in map.iter() {
            h.update_u64(id.raw());
            match val {
                TokenValue::Color(c) => h.update(&[1, c.r, c.g, c.b, c.a]),
                TokenValue::Length(v) => {
                    h.update(&[2]);
                    h.update_u32(v.to_bits());
                }
                TokenValue::FontFamily(f) => {
                    h.update(&[3]);
                    hash_str(&mut h, f);
                }
                TokenValue::Shadow(sh) => {
                    h.update(&[4]);
                    hash_shadows(&mut h, sh);
                }
            }
        }
    } else {
        h.update_u64(0);
    }
    h.digest()
}
