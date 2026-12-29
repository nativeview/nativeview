//! Resolve one OpenType location for shaping and drawing.

use cosmic_text::fontdb;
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

    pub(crate) fn read(db: &fontdb::Database, id: fontdb::ID) -> Option<Self> {
        db.with_face_data(id, |bytes, index| {
            let font = FontRef::from_index(bytes, index).ok()?;
            Some(Self::from_ranges(font.axes().iter().map(|axis| {
                (
                    u32::from_be_bytes(axis.tag().into_bytes()),
                    axis.min_value(),
                    axis.max_value(),
                )
            })))
        })?
    }

    pub(crate) fn weight(self, requested: u16) -> Option<f32> {
        let (min, max) = self.weight?;
        Some(f32::from(crate::sanitize_font_weight(requested)).clamp(min, max))
    }

    pub(crate) fn needs_shaping(self, settings: &[NvFontSetting]) -> bool {
        self.optical.is_some() || (self.variable && !settings.is_empty())
    }

    /// CSS Fonts 4 §8.1 leaves the unit mapping to the UA. Follow Blink's
    /// AdjustedSpecifiedSize: the logical CSS pixel size directly, before device scale or
    /// transforms. The last finite author setting wins. Use the same supported design
    /// coordinates for the cache key and each renderer.
    pub fn resolve(
        self,
        size: f32,
        weight: u16,
        settings: &[NvFontSetting],
    ) -> impl Iterator<Item = NvFontSetting> + Clone + '_ {
        let settings = &settings[..settings.len().min(MAX_FONT_SETTINGS)];
        let coordinate = |tag: u32, (min, max): (f32, f32), fallback: f32| {
            let value = settings
                .iter()
                .rev()
                .find(|s| s.tag == tag && s.value.is_finite())
                .map_or(fallback, |s| s.value);
            NvFontSetting {
                tag,
                value: value.clamp(min, max),
            }
        };
        let wght = self
            .weight
            .map(|range| coordinate(WGHT, range, f32::from(crate::sanitize_font_weight(weight))));
        let opsz = self
            .optical
            .map(|range| coordinate(OPSZ, range, crate::sanitize_font_size(size)));
        let other = settings
            .iter()
            .copied()
            .enumerate()
            .filter_map(move |(i, s)| {
                (self.variable
                    && s.value.is_finite()
                    && !matches!(s.tag, OPSZ | WGHT)
                    && !settings[i + 1..]
                        .iter()
                        .any(|later| later.tag == s.tag && later.value.is_finite()))
                .then_some(s)
            });
        wght.into_iter().chain(opsz).chain(other)
    }
}

/// A face-local key for resolved design coordinates. Static faces have no variant.
/// Size enters only through the clamped optical coordinate. The shaping and raster caches
/// bound the number of variants separately so fractional sizes need no rounding.
pub fn variation_key(mut settings: impl Iterator<Item = NvFontSetting>) -> Option<u64> {
    let first = settings.next()?;
    let Some(second) = settings.next() else {
        return Some(
            (u64::from(first.tag) << 32) | u64::from(crate::canonical_f32(first.value).to_bits()),
        );
    };
    let mut h = Xxh64Hasher::new(0x4656_4152);
    for setting in [first, second].into_iter().chain(settings) {
        h.update_u32(setting.tag);
        h.update_u32(crate::canonical_f32(setting.value).to_bits());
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

    #[test]
    fn resolved_locations_share_keys_after_clamping_deduplication_and_zero_normalization() {
        let axes = FontAxes::from_ranges([(WGHT, 300.0, 800.0), (OPSZ, 14.0, 32.0)]);
        let key = |size, weight, settings: &[NvFontSetting]| {
            variation_key(axes.resolve(size, weight, settings))
        };
        let axis = |tag, value| NvFontSetting { tag, value };
        let slnt = FontTag::SLNT.to_be_u32();
        assert_eq!(key(12.0, 0, &[]), key(14.0, 400, &[]));
        assert_eq!(
            key(48.0, 900, &[]),
            key(16.0, 100, &[axis(WGHT, 1000.0), axis(OPSZ, 200.0)])
        );
        assert_eq!(
            key(12.0, 100, &[]),
            key(48.0, 900, &[axis(WGHT, 1.0), axis(OPSZ, 0.0)])
        );
        let custom = [axis(slnt, 5.0), axis(slnt, -0.0), axis(slnt, f32::NAN)];
        assert_eq!(key(18.0, 400, &custom), key(18.0, 400, &[axis(slnt, 0.0)]));
        assert_eq!(
            variation_key([axis(slnt, -0.0)].into_iter()),
            variation_key([axis(slnt, 0.0)].into_iter())
        );
    }
}
