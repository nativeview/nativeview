//! Zero-allocation XXH64 theme content fingerprinting, bit-exact equality helpers, and the inline
//! [`ThemeEpochLedger`] preventing stale cache hits and nested toggle thrashing.

use nativeview_style::{StyleEnv, ThemeStyleCache, ThemeValues};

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
        let hash = next.content_hash();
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
