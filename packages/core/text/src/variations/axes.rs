//! Resolve one OpenType location for shaping and drawing.

use cosmic_text::skrifa::{FontRef, MetadataProvider};
use nativeview_abi::{NvFontSetting, Xxh64Hasher};
use nativeview_tables::font_settings::{FontTag, MAX_FONT_SETTINGS};

const OPSZ: u32 = FontTag::OPSZ.to_be_u32();
const WGHT: u32 = FontTag::WGHT.to_be_u32();

/// Design ranges that supply implicit coordinates for a variable face.
#[derive(Clone, Copy, Default)]
pub struct FontAxes {
    weight: Option<(f32, f32)>,
    optical: Option<(f32, f32)>,
    variable: bool,
}

impl FontAxes {
    /// Reads the axis ranges once per decoded face, ignoring invalid bounds.
    pub fn from_ranges(ranges: impl IntoIterator<Item = (u32, f32, f32)>) -> Self {
        let mut axes = Self::default();
        for (tag, min, max) in ranges {
            if min.is_finite() && max.is_finite() && min <= max {
                axes.variable = true;
                match tag {
                    WGHT => axes.weight = Some((min, max)),
                    OPSZ => axes.optical = Some((min, max)),
                    _ => {}
                }
            }
        }
        axes
    }

    pub(crate) fn read(font: &FontRef<'_>) -> Self {
        Self::from_ranges(font.axes().iter().map(|axis| {
            (
                u32::from_be_bytes(axis.tag().into_bytes()),
                axis.min_value(),
                axis.max_value(),
            )
        }))
    }

    pub(crate) fn needs_shaping(self, settings: &[NvFontSetting]) -> bool {
        self.optical.is_some() || (self.variable && !settings.is_empty())
    }

    /// CSS Fonts 4 §8.1 leaves the unit mapping to the UA. Follow Blink's
    /// AdjustedSpecifiedSize: the logical CSS pixel size directly, before device scale or
    /// transforms. Clamp only implicit settings. Explicit coordinates retain their precision
    /// and the font implementation maps them to its design space.
    pub fn resolve(
        self,
        size: f32,
        weight: u16,
        settings: &[NvFontSetting],
    ) -> impl Iterator<Item = NvFontSetting> + Clone + '_ {
        let settings = &settings[..settings.len().min(MAX_FONT_SETTINGS)];
        let coordinate = |tag: u32, min: f32, max: f32, value: f32| {
            settings
                .iter()
                .rev()
                .copied()
                .find(|s| s.tag == tag && s.value.is_finite())
                .unwrap_or_else(|| NvFontSetting {
                    tag,
                    value: value.clamp(min, max),
                })
        };
        let wght = self
            .weight
            .map(|(min, max)| coordinate(WGHT, min, max, f32::from(weight)));
        let opsz = self
            .optical
            .map(|(min, max)| coordinate(OPSZ, min, max, crate::sanitize_font_size(size)));
        let other = settings
            .iter()
            .copied()
            .filter(move |s| self.variable && s.value.is_finite() && !matches!(s.tag, OPSZ | WGHT));
        wght.into_iter().chain(opsz).chain(other)
    }
}

/// A face-local key for resolved design coordinates. Static faces have no variant.
/// Size enters only through the clamped optical coordinate. The shaping and raster caches
/// bound the number of variants separately so fractional sizes need no rounding.
pub fn variation_key(mut settings: impl Iterator<Item = NvFontSetting>) -> Option<u64> {
    let first = settings.next()?;
    let Some(second) = settings.next() else {
        return Some((u64::from(first.tag) << 32) | u64::from(first.value.to_bits()));
    };
    let mut h = Xxh64Hasher::new(0x4656_4152);
    for setting in [first, second].into_iter().chain(settings) {
        h.update_u32(setting.tag);
        h.update_u32(setting.value.to_bits());
    }
    Some(h.digest() | (1u64 << 63))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optical_size_tracks_logical_pixels_and_respects_finite_author_values() {
        let axes = FontAxes::from_ranges([(OPSZ, 8.0, 72.0)]);
        let optical = |size, settings: &[NvFontSetting]| {
            let mut location = axes.resolve(size, 400, settings);
            let value = location.next().unwrap();
            assert!(location.next().is_none());
            value.value
        };
        for size in [0.0, -1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(optical(size, &[]), crate::DEFAULT_FONT_SIZE);
        }
        assert_eq!(optical(1.0, &[]), 8.0);
        assert_eq!(optical(f32::MAX, &[]), 72.0);
        assert_eq!(optical(21.375, &[]), 21.375);
        let explicit = |value| [NvFontSetting { tag: OPSZ, value }];
        assert_eq!(optical(48.0, &explicit(12.125)), 12.125);
        assert_eq!(optical(48.0, &explicit(f32::NAN)), 48.0);
        let fixed = FontAxes::default();
        assert_eq!(
            variation_key(fixed.resolve(12.0, 400, &explicit(20.0))),
            None
        );
        let weight = FontAxes::from_ranges([(WGHT, 100.0, 900.0)]);
        assert_eq!(
            variation_key(weight.resolve(12.0, 400, &[])),
            variation_key(weight.resolve(48.0, 400, &[]))
        );
    }
}
