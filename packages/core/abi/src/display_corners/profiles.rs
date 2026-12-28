//! Pure `const fn` hardware display corner profiles and single-source [`DISPLAY_CORNERS_POLICY`]
//! (`nv_policy!`) for Apple, Windows, and Android devices.

use crate::policy::{PolicyConsumer, PolicyHome, PolicyLang};

use super::{f32_abs, f32_max, f32_min, DisplayCornerRadii};

crate::nv_policy! {
    /// Hardware display and OS window corner-radius tables shared across Rust (`nativeview-abi`),
    /// C/C++/ObjC (`host-cxx`), Swift (`host-swift`), and Dart (`host-dart`). Corner radii are
    /// stored in hundredths of a logical point (`radius_x100`) so every host language reads exact
    /// values from one generated source (`[INV:host-policy-single-source]`).
    pub policy DISPLAY_CORNERS_POLICY = "display-corners" in PolicyHome::Core, consumers [
        PolicyConsumer { lang: PolicyLang::C, path: "packages/core/host-cxx/include/nv/host/environment.hpp" },
        PolicyConsumer { lang: PolicyLang::Swift, path: "packages/core/host-swift/Sources/NativeViewHost/runtime/Environment.swift" },
        PolicyConsumer { lang: PolicyLang::Dart, path: "packages/core/host-dart/lib/src/runtime/environment.dart" },
    ];
    /// Flat triplets `[short_pt, long_pt, radius_x100]` for symmetric iPhone displays:
    /// 16/17/18 Pro & Air (`62.0`), 14 Pro/15/16 (`55.0`), 12/13 Pro Max & 14 Plus (`53.33`),
    /// 12/13/14/16e/17e (`47.33`), XR/11 (`41.5`; `@3x` XS Max / 11 Pro Max uses `375x812`'s
    /// `39.0`), X/XS/11 Pro (`39.0`; 12/13 mini disambiguated via [`IPHONE_MINI_SPEC`]), Duo inner
    /// (`50.0`), and square home-button iPhones (`0.0`).
    pub const IPHONE_CORNER_TABLE: [u16; 42] = [
        402, 874, 6200,
        440, 956, 6200,
        420, 912, 6200,
        393, 852, 5500,
        430, 932, 5500,
        428, 926, 5333,
        390, 844, 4733,
        414, 896, 4150,
        375, 812, 3900,
        669, 951, 5000,
        414, 736, 0,
        375, 667, 0,
        320, 568, 0,
        320, 480, 0,
    ];
    /// Asymmetric iPhone Duo cover display spec `[short_pt, long_pt, hinge_x100, outer_x100]`.
    pub const IPHONE_DUO_COVER_SPEC: [u16; 4] = [466, 678, 800, 5600];
    /// iPhone 12/13 mini disambiguation spec `[short_pt, long_pt, notch_threshold_pt, mini_radius_x100]`.
    pub const IPHONE_MINI_SPEC: [u16; 4] = [375, 812, 46, 4400];
    /// Flat triplets `[short_x10, long_x10, radius_x100]` for Apple Watch case sizes (38–49mm).
    /// Dimensions are scaled by 10 (tenths of a logical point) so every non-zero entry stays well
    /// above 8-bit byte tables (`> 0xFF`).
    pub const APPLE_WATCH_CORNER_TABLE: [u16; 27] = [
        1360, 1700, 0,    // 38mm Series 1-3 (rectangular)
        1560, 1950, 0,    // 42mm Series 1-3 (rectangular)
        1620, 1970, 3400, // 40mm Series 4-SE
        1760, 2150, 4000, // 41mm Series 7-9
        1840, 2240, 3800, // 44mm Series 4-SE
        1870, 2230, 4500, // 42mm Series 10
        1980, 2420, 4300, // 45mm Series 7-9
        2080, 2480, 4900, // 46mm Series 10
        2050, 2510, 4600, // 49mm Ultra 1-2
    ];
    /// Platform window corner specs `[ipad_r_x100, ipad_min_short_pt, macos_tahoe_r_x100, macos_legacy_r_x100, win11_round_r_x100, win11_small_r_x100]`.
    pub const PLATFORM_WINDOW_CORNERS_X100: [u16; 6] = [1800, 700, 1600, 1000, 800, 400];
}

#[inline]
const fn lookup_triplet_x100(table: &[u16], short: i32, long: i32) -> Option<u16> {
    let mut i = 0;
    while i + 2 < table.len() {
        if table[i] as i32 == short && table[i + 1] as i32 == long {
            return Some(table[i + 2]);
        }
        i += 3;
    }
    None
}

#[inline]
const fn iphone_radius_for(short: i32, long: i32) -> f32 {
    match lookup_triplet_x100(&IPHONE_CORNER_TABLE, short, long) {
        Some(v) => v as f32 / 100.0,
        None => 0.0,
    }
}

impl DisplayCornerRadii {
    /// iPhone 16 Pro / 17 / 17 Pro / 18 Pro / Pro Max / Air display corners (`62.0` pt continuous).
    #[inline]
    #[must_use]
    pub const fn iphone_16_pro() -> Self {
        Self::uniform(iphone_radius_for(402, 874), true)
    }

    /// iPhone 14 Pro / 15 / 15 Pro / 16 / Plus / Pro Max display corners (`55.0` pt continuous).
    #[inline]
    #[must_use]
    pub const fn iphone_15() -> Self {
        Self::uniform(iphone_radius_for(393, 852), true)
    }

    /// iPhone 12 / 13 / 14 / 16e / 17e display corners (`47.33` pt continuous).
    #[inline]
    #[must_use]
    pub const fn iphone_14() -> Self {
        Self::uniform(iphone_radius_for(390, 844), true)
    }

    /// iPhone 12 mini / 13 mini display corners (`44.0` pt continuous).
    #[inline]
    #[must_use]
    pub const fn iphone_13_mini() -> Self {
        Self::uniform(IPHONE_MINI_SPEC[3] as f32 / 100.0, true)
    }

    /// iPhone X / XS / XS Max / 11 Pro / 11 Pro Max display corners (`39.0` pt continuous).
    #[inline]
    #[must_use]
    pub const fn iphone_x() -> Self {
        Self::uniform(iphone_radius_for(375, 812), true)
    }

    /// iPhone XR / 11 display corners (`41.5` pt continuous).
    #[inline]
    #[must_use]
    pub const fn iphone_11() -> Self {
        Self::uniform(iphone_radius_for(414, 896), true)
    }

    /// Asymmetric iPhone Duo cover display corners.
    ///
    /// - Portrait: `[8.0, 56.0, 56.0, 8.0]` continuous (left hinge `8.0`, right outer `56.0`).
    /// - Landscape (`!mirrored`): `[56.0, 56.0, 8.0, 8.0]` continuous.
    /// - Landscape (`mirrored`): `[8.0, 8.0, 56.0, 56.0]` continuous.
    #[inline]
    #[must_use]
    pub const fn iphone_duo_cover(landscape: bool, mirrored: bool) -> Self {
        let hinge = IPHONE_DUO_COVER_SPEC[2] as f32 / 100.0;
        let outer = IPHONE_DUO_COVER_SPEC[3] as f32 / 100.0;
        if !landscape {
            Self::new(hinge, outer, outer, hinge, true)
        } else if !mirrored {
            Self::new(outer, outer, hinge, hinge, true)
        } else {
            Self::new(hinge, hinge, outer, outer, true)
        }
    }

    /// iPhone Duo inner foldable display corners (`50.0` pt continuous).
    #[inline]
    #[must_use]
    pub const fn iphone_duo_inner() -> Self {
        Self::uniform(iphone_radius_for(669, 951), true)
    }

    /// iPhone Duo Split View window corners (`34.0` pt continuous).
    #[inline]
    #[must_use]
    pub const fn iphone_duo_split_view() -> Self {
        Self::uniform(34.0, true)
    }

    /// Modern edge-to-edge iPad Pro / Air / mini display corners (`18.0` pt continuous).
    #[inline]
    #[must_use]
    pub const fn ipad_pro() -> Self {
        Self::uniform(PLATFORM_WINDOW_CORNERS_X100[0] as f32 / 100.0, true)
    }

    /// macOS window corner profile (`16.0` pt on macOS Tahoe, `10.0` pt on earlier releases;
    /// continuous curvature). When `!full_size_content`, top corners are masked to `0.0` below the
    /// standard titlebar.
    #[inline]
    #[must_use]
    pub const fn macos_window(tahoe: bool, full_size_content: bool) -> Self {
        let r = PLATFORM_WINDOW_CORNERS_X100[if tahoe { 2 } else { 3 }] as f32 / 100.0;
        if full_size_content {
            Self::new(r, r, r, r, true)
        } else {
            Self::new(0.0, 0.0, r, r, true)
        }
    }

    /// Windows 11 DWM rounded window profile (`4.0` pt small / `8.0` pt standard, circular).
    #[inline]
    #[must_use]
    pub const fn windows_11_window(small: bool) -> Self {
        Self::uniform(
            PLATFORM_WINDOW_CORNERS_X100[if small { 5 } else { 4 }] as f32 / 100.0,
            false,
        )
    }

    /// Android Pixel hardware display corner profile (`42.0` dp circular).
    #[inline]
    #[must_use]
    pub const fn android_pixel() -> Self {
        Self::uniform(42.0, false)
    }

    /// Infers an iPhone's hardware display corner radii from its logical `(width, height)`,
    /// scale factor (`dpr`), and maximum notch safe-area inset (`notch_inset`, i.e.
    /// `max(safe_area.top, max(safe_area.left, safe_area.right))` so landscape `375x812@3` iPhone
    /// 12/13 mini (`> 46.0` -> `44.0` pt) matches portrait and disambiguates from iPhone X/XS/11
    /// Pro (`39.0` pt)).
    ///
    /// Orientation-invariant for standard slabs (`short = min(w, h)`, `long = max(w, h)`);
    /// preserves landscape orientation for the asymmetric iPhone Duo cover screen (`466x678@3`).
    #[inline]
    #[must_use]
    pub const fn from_iphone_screen(width: f32, height: f32, dpr: f32, notch_inset: f32) -> Option<Self> {
        if !width.is_finite()
            || !height.is_finite()
            || !dpr.is_finite()
            || width <= 0.0
            || height <= 0.0
            || dpr <= 0.0
        {
            return None;
        }
        let short = f32_min(width, height);
        let long = f32_max(width, height);
        let si = (short + 0.5) as i32;
        let li = (long + 0.5) as i32;
        let di = (dpr + 0.5) as i32;
        if f32_abs(short - si as f32) > 0.5
            || f32_abs(long - li as f32) > 0.5
            || f32_abs(dpr - di as f32) > 0.05
        {
            return None;
        }
        if si == IPHONE_DUO_COVER_SPEC[0] as i32 && li == IPHONE_DUO_COVER_SPEC[1] as i32 && di == 3 {
            return Some(Self::iphone_duo_cover(width > height, false));
        }
        if si == IPHONE_MINI_SPEC[0] as i32
            && li == IPHONE_MINI_SPEC[1] as i32
            && di == 3
            && notch_inset.is_finite()
            && notch_inset > IPHONE_MINI_SPEC[2] as f32
        {
            return Some(Self::iphone_13_mini());
        }
        let Some(rx100) = lookup_triplet_x100(&IPHONE_CORNER_TABLE, si, li) else {
            return None;
        };
        let dpr_ok = match (si, li) {
            (414, 896) => {
                if di == 3 {
                    return Some(Self::iphone_x());
                }
                di == 2
            }
            (320, 480) => di == 1 || di == 2,
            (320, 568) | (375, 667) => di == 2,
            _ => di == 3,
        };
        if !dpr_ok {
            return None;
        }
        if rx100 == 0 {
            Some(Self::ZERO)
        } else {
            Some(Self::uniform(rx100 as f32 / 100.0, true))
        }
    }

    /// Infers an Apple Watch's hardware display corner radii from its logical `(width, height)`
    /// point dimensions using [`APPLE_WATCH_CORNER_TABLE`]. Returns [`DisplayCornerRadii::ZERO`]
    /// for rectangular Series 1–3 models, unrecognized dimensions, or non-positive/non-finite
    /// inputs.
    #[inline]
    #[must_use]
    pub const fn from_apple_watch_screen(width: f32, height: f32) -> Self {
        if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
            return Self::ZERO;
        }
        let short = f32_min(width, height);
        let long = f32_max(width, height);
        let mut i = 0;
        while i + 2 < APPLE_WATCH_CORNER_TABLE.len() {
            let sw = APPLE_WATCH_CORNER_TABLE[i] as f32 / 10.0;
            let lh = APPLE_WATCH_CORNER_TABLE[i + 1] as f32 / 10.0;
            if f32_abs(short - sw) <= 1.0 && f32_abs(long - lh) <= 1.0 {
                let rx100 = APPLE_WATCH_CORNER_TABLE[i + 2];
                return if rx100 > 0 {
                    Self::uniform(rx100 as f32 / 100.0, true)
                } else {
                    Self::ZERO
                };
            }
            i += 3;
        }
        Self::ZERO
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hardware_presets_and_window_profiles() {
        assert_eq!(DISPLAY_CORNERS_POLICY.constants.len(), 5);
        assert_eq!(DISPLAY_CORNERS_POLICY.consumers.len(), 3);
        assert_eq!(DisplayCornerRadii::iphone_16_pro(), DisplayCornerRadii::uniform(62.0, true));
        assert_eq!(DisplayCornerRadii::iphone_15(), DisplayCornerRadii::uniform(55.0, true));
        assert_eq!(DisplayCornerRadii::iphone_14(), DisplayCornerRadii::uniform(47.33, true));
        assert_eq!(DisplayCornerRadii::iphone_13_mini(), DisplayCornerRadii::uniform(44.0, true));
        assert_eq!(DisplayCornerRadii::iphone_x(), DisplayCornerRadii::uniform(39.0, true));
        assert_eq!(DisplayCornerRadii::iphone_11(), DisplayCornerRadii::uniform(41.5, true));

        assert_eq!(
            DisplayCornerRadii::iphone_duo_cover(false, false),
            DisplayCornerRadii::new(8.0, 56.0, 56.0, 8.0, true)
        );
        assert_eq!(
            DisplayCornerRadii::iphone_duo_cover(true, false),
            DisplayCornerRadii::new(56.0, 56.0, 8.0, 8.0, true)
        );
        assert_eq!(
            DisplayCornerRadii::iphone_duo_cover(true, true),
            DisplayCornerRadii::new(8.0, 8.0, 56.0, 56.0, true)
        );
        assert_eq!(DisplayCornerRadii::iphone_duo_inner(), DisplayCornerRadii::uniform(50.0, true));
        assert_eq!(DisplayCornerRadii::iphone_duo_split_view(), DisplayCornerRadii::uniform(34.0, true));
        assert_eq!(DisplayCornerRadii::ipad_pro(), DisplayCornerRadii::uniform(18.0, true));

        assert_eq!(
            DisplayCornerRadii::macos_window(true, true),
            DisplayCornerRadii::uniform(16.0, true)
        );
        assert_eq!(
            DisplayCornerRadii::macos_window(true, false),
            DisplayCornerRadii::new(0.0, 0.0, 16.0, 16.0, true)
        );
        assert_eq!(
            DisplayCornerRadii::macos_window(false, true),
            DisplayCornerRadii::uniform(10.0, true)
        );
        assert_eq!(
            DisplayCornerRadii::macos_window(false, false),
            DisplayCornerRadii::new(0.0, 0.0, 10.0, 10.0, true)
        );
        assert_eq!(DisplayCornerRadii::windows_11_window(false), DisplayCornerRadii::uniform(8.0, false));
        assert_eq!(DisplayCornerRadii::windows_11_window(true), DisplayCornerRadii::uniform(4.0, false));
        assert_eq!(DisplayCornerRadii::android_pixel(), DisplayCornerRadii::uniform(42.0, false));
    }

    #[test]
    fn from_iphone_screen_covers_all_generations_orientation_and_disambiguation() {
        // Orientation invariance on standard slabs
        assert_eq!(
            DisplayCornerRadii::from_iphone_screen(402.0, 874.0, 3.0, 62.0),
            Some(DisplayCornerRadii::iphone_16_pro())
        );
        assert_eq!(
            DisplayCornerRadii::from_iphone_screen(874.0, 402.0, 3.0, 0.0),
            Some(DisplayCornerRadii::iphone_16_pro())
        );
        assert_eq!(
            DisplayCornerRadii::from_iphone_screen(420.0, 912.0, 3.0, 68.0),
            Some(DisplayCornerRadii::iphone_16_pro())
        );
        assert_eq!(
            DisplayCornerRadii::from_iphone_screen(440.0, 956.0, 3.0, 62.0),
            Some(DisplayCornerRadii::iphone_16_pro())
        );
        assert_eq!(
            DisplayCornerRadii::from_iphone_screen(393.0, 852.0, 3.0, 59.0),
            Some(DisplayCornerRadii::iphone_15())
        );
        assert_eq!(
            DisplayCornerRadii::from_iphone_screen(430.0, 932.0, 3.0, 59.0),
            Some(DisplayCornerRadii::iphone_15())
        );
        assert_eq!(
            DisplayCornerRadii::from_iphone_screen(428.0, 926.0, 3.0, 47.0),
            Some(DisplayCornerRadii::uniform(53.33, true))
        );
        assert_eq!(
            DisplayCornerRadii::from_iphone_screen(390.0, 844.0, 3.0, 47.0),
            Some(DisplayCornerRadii::iphone_14())
        );
        // 11 Pro vs 12/13 mini disambiguation via notch_inset (portrait and landscape)
        assert_eq!(
            DisplayCornerRadii::from_iphone_screen(375.0, 812.0, 3.0, 50.0),
            Some(DisplayCornerRadii::iphone_13_mini())
        );
        assert_eq!(
            DisplayCornerRadii::from_iphone_screen(812.0, 375.0, 3.0, 50.0),
            Some(DisplayCornerRadii::iphone_13_mini())
        );
        assert_eq!(
            DisplayCornerRadii::from_iphone_screen(375.0, 812.0, 3.0, 44.0),
            Some(DisplayCornerRadii::iphone_x())
        );
        assert_eq!(
            DisplayCornerRadii::from_iphone_screen(375.0, 812.0, 3.0, f32::NAN),
            Some(DisplayCornerRadii::iphone_x())
        );
        assert_eq!(
            DisplayCornerRadii::from_iphone_screen(414.0, 896.0, 3.0, 44.0),
            Some(DisplayCornerRadii::iphone_x())
        );
        assert_eq!(
            DisplayCornerRadii::from_iphone_screen(414.0, 896.0, 2.0, 48.0),
            Some(DisplayCornerRadii::iphone_11())
        );
        // Classic square-corner models
        for (w, h, dpr) in [(320.0, 480.0, 1.0), (320.0, 480.0, 2.0), (320.0, 568.0, 2.0), (375.0, 667.0, 2.0), (414.0, 736.0, 3.0)] {
            assert_eq!(DisplayCornerRadii::from_iphone_screen(w, h, dpr, 20.0), Some(DisplayCornerRadii::ZERO));
        }
        // Duo cover portrait & landscape + inner
        assert_eq!(
            DisplayCornerRadii::from_iphone_screen(466.0, 678.0, 3.0, 0.0),
            Some(DisplayCornerRadii::iphone_duo_cover(false, false))
        );
        assert_eq!(
            DisplayCornerRadii::from_iphone_screen(678.0, 466.0, 3.0, 0.0),
            Some(DisplayCornerRadii::iphone_duo_cover(true, false))
        );
        assert_eq!(
            DisplayCornerRadii::from_iphone_screen(669.0, 951.0, 3.0, 0.0),
            Some(DisplayCornerRadii::iphone_duo_inner())
        );
        // Unknown / invalid screens
        assert_eq!(DisplayCornerRadii::from_iphone_screen(1024.0, 1366.0, 2.0, 24.0), None);
        assert_eq!(DisplayCornerRadii::from_iphone_screen(f32::NAN, 852.0, 3.0, 0.0), None);
        assert_eq!(DisplayCornerRadii::from_iphone_screen(-393.0, 852.0, 3.0, 0.0), None);
    }

    #[test]
    fn from_apple_watch_screen_covers_all_case_sizes() {
        assert_eq!(DisplayCornerRadii::from_apple_watch_screen(136.0, 170.0), DisplayCornerRadii::ZERO);
        assert_eq!(DisplayCornerRadii::from_apple_watch_screen(156.0, 195.0), DisplayCornerRadii::ZERO);
        assert_eq!(DisplayCornerRadii::from_apple_watch_screen(162.0, 197.0), DisplayCornerRadii::uniform(34.0, true));
        assert_eq!(DisplayCornerRadii::from_apple_watch_screen(176.0, 215.0), DisplayCornerRadii::uniform(40.0, true));
        assert_eq!(DisplayCornerRadii::from_apple_watch_screen(184.0, 224.0), DisplayCornerRadii::uniform(38.0, true));
        assert_eq!(DisplayCornerRadii::from_apple_watch_screen(187.0, 223.0), DisplayCornerRadii::uniform(45.0, true));
        assert_eq!(DisplayCornerRadii::from_apple_watch_screen(198.0, 242.0), DisplayCornerRadii::uniform(43.0, true));
        assert_eq!(DisplayCornerRadii::from_apple_watch_screen(208.0, 248.0), DisplayCornerRadii::uniform(49.0, true));
        assert_eq!(DisplayCornerRadii::from_apple_watch_screen(205.0, 251.0), DisplayCornerRadii::uniform(46.0, true));
        assert_eq!(DisplayCornerRadii::from_apple_watch_screen(251.0, 205.0), DisplayCornerRadii::uniform(46.0, true));
        assert_eq!(DisplayCornerRadii::from_apple_watch_screen(0.0, 170.0), DisplayCornerRadii::ZERO);
        assert_eq!(DisplayCornerRadii::from_apple_watch_screen(f32::NAN, 251.0), DisplayCornerRadii::ZERO);
    }
}
