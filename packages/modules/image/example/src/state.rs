//! Deterministic offline PNG generators, fit/sampling/tint presets, and metadata helpers shared
//! across the Skia desktop and Web `<img>` `Image` showcases.

use std::sync::OnceLock;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use nativeview_abi::ColorRgba;
use nativeview_image::{ImageFit, ImageSampling, encode_rgba_png};

/// All 5 [`ImageFit`] variants in display order.
pub const ALL_FITS: [ImageFit; 5] = [
    ImageFit::Cover,
    ImageFit::Contain,
    ImageFit::Fill,
    ImageFit::None,
    ImageFit::ScaleDown,
];

/// All 4 [`ImageSampling`] variants in display order.
pub const ALL_SAMPLINGS: [ImageSampling; 4] = [
    ImageSampling::Auto,
    ImageSampling::Nearest,
    ImageSampling::Linear,
    ImageSampling::High,
];

/// Offline procedural PNG presets covering wide, tall, pixel-art, and alpha-masked assets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImagePreset {
    /// 64x32 (2:1) four-quadrant color bands making `Cover`/`Contain`/`Fill`/`None`/`ScaleDown` obvious.
    LandscapeBands,
    /// 32x64 (1:2) vertical color bars exercising tall aspect ratios inside square/landscape viewports.
    PortraitBars,
    /// 8x8 high-contrast pixel-art gem highlighting `ImageSampling::Nearest` vs `Linear`/`High`.
    PixelSprite,
    /// 32x32 RGBA diamond badge with transparent corners exercising alpha compositing and `Image::tint`.
    AlphaBadge,
}

impl ImagePreset {
    /// Every preset in display order.
    pub const ALL: [Self; 4] = [
        Self::LandscapeBands,
        Self::PortraitBars,
        Self::PixelSprite,
        Self::AlphaBadge,
    ];

    /// Short UI button label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::LandscapeBands => "Landscape 2:1",
            Self::PortraitBars => "Portrait 1:2",
            Self::PixelSprite => "8x8 Sprite",
            Self::AlphaBadge => "Alpha Badge",
        }
    }

    /// Stable `test_id` for preset selector buttons.
    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::LandscapeBands => "preset-landscape",
            Self::PortraitBars => "preset-portrait",
            Self::PixelSprite => "preset-sprite",
            Self::AlphaBadge => "preset-alpha",
        }
    }

    /// Natural `(width, height)` in pixels.
    #[must_use]
    pub const fn natural_size(self) -> (u16, u16) {
        match self {
            Self::LandscapeBands => (64, 32),
            Self::PortraitBars => (32, 64),
            Self::PixelSprite => (8, 8),
            Self::AlphaBadge => (32, 32),
        }
    }

    /// Base human-readable `alt` description for this preset.
    #[must_use]
    pub const fn alt_subject(self) -> &'static str {
        match self {
            Self::LandscapeBands => "Landscape 2:1 color bands (64x32)",
            Self::PortraitBars => "Portrait 1:2 color bars (32x64)",
            Self::PixelSprite => "8x8 pixel-art gem sprite",
            Self::AlphaBadge => "Alpha-transparent diamond badge (32x32)",
        }
    }

    /// Returns the cached offline PNG bytes and `data:image/png;base64,...` URI for this preset.
    #[must_use]
    pub fn asset(self) -> &'static ImageAsset {
        static LANDSCAPE: OnceLock<ImageAsset> = OnceLock::new();
        static PORTRAIT: OnceLock<ImageAsset> = OnceLock::new();
        static SPRITE: OnceLock<ImageAsset> = OnceLock::new();
        static ALPHA: OnceLock<ImageAsset> = OnceLock::new();
        match self {
            Self::LandscapeBands => LANDSCAPE.get_or_init(|| build_asset(self)),
            Self::PortraitBars => PORTRAIT.get_or_init(|| build_asset(self)),
            Self::PixelSprite => SPRITE.get_or_init(|| build_asset(self)),
            Self::AlphaBadge => ALPHA.get_or_init(|| build_asset(self)),
        }
    }
}

/// Pre-encoded offline PNG asset ready for both `ImageSkiaSystem` and `ImageWebSystem`.
#[derive(Debug, Clone)]
pub struct ImageAsset {
    pub width: u16,
    pub height: u16,
    pub png_bytes: Vec<u8>,
    pub data_uri: String,
}

/// Tint presets exercising `Image::tint` (`None` vs explicit `SrcIn` RGB tints on Skia).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TintPreset {
    Original,
    Cyan,
    Amber,
    Rose,
}

impl TintPreset {
    /// Every tint preset in display order.
    pub const ALL: [Self; 4] = [Self::Original, Self::Cyan, Self::Amber, Self::Rose];

    /// Short UI button label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Original => "Original",
            Self::Cyan => "Cyan",
            Self::Amber => "Amber",
            Self::Rose => "Rose",
        }
    }

    /// Stable `test_id` for tint selector buttons.
    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::Original => "tint-original",
            Self::Cyan => "tint-cyan",
            Self::Amber => "tint-amber",
            Self::Rose => "tint-rose",
        }
    }

    /// Optional [`ColorRgba`] passed to `Image::tint`.
    #[must_use]
    pub const fn color(self) -> Option<ColorRgba> {
        match self {
            Self::Original => None,
            Self::Cyan => Some(ColorRgba::rgb(56, 189, 248)),
            Self::Amber => Some(ColorRgba::rgb(251, 191, 36)),
            Self::Rose => Some(ColorRgba::rgb(244, 63, 94)),
        }
    }
}

/// Viewport dimensions for the primary `showcase-image` node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StageShape {
    /// Wide 240x150 frame.
    Landscape,
    /// Balanced 180x180 square frame.
    Square,
    /// Tall 130x190 frame.
    Portrait,
    /// Compact 48x48 frame smaller than 64x32 (`ScaleDown` shrinks while `None` clips at 1:1).
    Compact,
}

impl StageShape {
    /// Every viewport shape in display order.
    pub const ALL: [Self; 4] = [Self::Landscape, Self::Square, Self::Portrait, Self::Compact];

    /// Short UI button label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Landscape => "240x150",
            Self::Square => "180x180",
            Self::Portrait => "130x190",
            Self::Compact => "48x48",
        }
    }

    /// Stable `test_id` for stage-shape selector buttons.
    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::Landscape => "stage-landscape",
            Self::Square => "stage-square",
            Self::Portrait => "stage-portrait",
            Self::Compact => "stage-compact",
        }
    }

    /// Logical `(width, height)` in pixels.
    #[must_use]
    pub const fn size(self) -> (f32, f32) {
        match self {
            Self::Landscape => (240.0, 150.0),
            Self::Square => (180.0, 180.0),
            Self::Portrait => (130.0, 190.0),
            Self::Compact => (48.0, 48.0),
        }
    }
}

/// Short UI label for an [`ImageFit`] variant.
#[must_use]
pub const fn fit_label(fit: ImageFit) -> &'static str {
    match fit {
        ImageFit::Cover => "Cover",
        ImageFit::Contain => "Contain",
        ImageFit::Fill => "Fill",
        ImageFit::None => "None",
        ImageFit::ScaleDown => "ScaleDown",
    }
}

/// CSS `object-fit` value emitted by `ImageWebSystem` for `fit`.
#[must_use]
pub const fn fit_css_value(fit: ImageFit) -> &'static str {
    match fit {
        ImageFit::Cover => "cover",
        ImageFit::Contain => "contain",
        ImageFit::Fill => "fill",
        ImageFit::None => "none",
        ImageFit::ScaleDown => "scale-down",
    }
}

/// Stable `test_id` for fit selector buttons.
#[must_use]
pub const fn fit_test_id(fit: ImageFit) -> &'static str {
    match fit {
        ImageFit::Cover => "fit-cover",
        ImageFit::Contain => "fit-contain",
        ImageFit::Fill => "fit-fill",
        ImageFit::None => "fit-none",
        ImageFit::ScaleDown => "fit-scale-down",
    }
}

/// Stable `test_id` for side-by-side comparison `<img>` cards.
#[must_use]
pub const fn compare_fit_test_id(fit: ImageFit) -> &'static str {
    match fit {
        ImageFit::Cover => "compare-fit-cover",
        ImageFit::Contain => "compare-fit-contain",
        ImageFit::Fill => "compare-fit-fill",
        ImageFit::None => "compare-fit-none",
        ImageFit::ScaleDown => "compare-fit-scale-down",
    }
}

/// Short UI label for an [`ImageSampling`] variant.
#[must_use]
pub const fn sampling_label(sampling: ImageSampling) -> &'static str {
    match sampling {
        ImageSampling::Auto => "Auto",
        ImageSampling::Nearest => "Nearest",
        ImageSampling::Linear => "Linear",
        ImageSampling::High => "High",
    }
}

/// Stable `test_id` for sampling selector buttons.
#[must_use]
pub const fn sampling_test_id(sampling: ImageSampling) -> &'static str {
    match sampling {
        ImageSampling::Auto => "sampling-auto",
        ImageSampling::Nearest => "sampling-nearest",
        ImageSampling::Linear => "sampling-linear",
        ImageSampling::High => "sampling-high",
    }
}

/// Composes a descriptive `alt` attribute reflecting the active preset and fit/sampling settings.
#[must_use]
pub fn format_alt_text(
    preset: ImagePreset,
    fit: ImageFit,
    sampling: ImageSampling,
    tint: TintPreset,
) -> String {
    format!(
        "{} — {} / {} / {}",
        preset.alt_subject(),
        fit_label(fit),
        sampling_label(sampling),
        tint.label()
    )
}

fn generate_rgba(preset: ImagePreset) -> (u16, u16, Vec<u8>) {
    let (w, h) = preset.natural_size();
    let mut rgba = vec![0u8; usize::from(w) * usize::from(h) * 4];
    match preset {
        ImagePreset::LandscapeBands => {
            // 64x32: bright outer coral/sky edge bands plus inner emerald/amber quadrants and a
            // crisp white center crosshair so Cover (crops outer edges), Contain (letterboxes),
            // Fill (stretches), None (1:1), and ScaleDown are unmistakably distinct.
            for y in 0..usize::from(h) {
                for x in 0..usize::from(w) {
                    let px = if x < 8 {
                        [249, 115, 22, 255] // left coral edge stripe
                    } else if x >= usize::from(w) - 8 {
                        [168, 85, 247, 255] // right violet edge stripe
                    } else if y == usize::from(h) / 2 || x == usize::from(w) / 2 {
                        [248, 250, 252, 255] // center crosshair
                    } else if y < usize::from(h) / 2 && x < usize::from(w) / 2 {
                        [16, 185, 129, 255] // top-left emerald
                    } else if y < usize::from(h) / 2 {
                        [56, 189, 248, 255] // top-right sky blue
                    } else if x < usize::from(w) / 2 {
                        [251, 191, 36, 255] // bottom-left amber
                    } else {
                        [244, 63, 94, 255] // bottom-right rose
                    };
                    let idx = (y * usize::from(w) + x) * 4;
                    rgba[idx..idx + 4].copy_from_slice(&px);
                }
            }
        }
        ImagePreset::PortraitBars => {
            // 32x64: top/bottom horizontal header/footer stripes plus 4 vertical jewel-tone bars.
            for y in 0..usize::from(h) {
                for x in 0..usize::from(w) {
                    let px = if y < 8 {
                        [250, 204, 21, 255] // top gold cap
                    } else if y >= usize::from(h) - 8 {
                        [236, 72, 153, 255] // bottom pink cap
                    } else {
                        match (x * 4) / usize::from(w) {
                            0 => [34, 211, 238, 255],
                            1 => [99, 102, 241, 255],
                            2 => [52, 211, 153, 255],
                            _ => [251, 146, 60, 255],
                        }
                    };
                    let idx = (y * usize::from(w) + x) * 4;
                    rgba[idx..idx + 4].copy_from_slice(&px);
                }
            }
        }
        ImagePreset::PixelSprite => {
            // 8x8 high-contrast pixel-art gem with sharp 1px transitions.
            #[rustfmt::skip]
            const GRID: [[u8; 8]; 8] = [
                [0, 0, 1, 1, 1, 1, 0, 0],
                [0, 1, 2, 2, 3, 3, 1, 0],
                [1, 2, 4, 2, 3, 4, 3, 1],
                [1, 2, 2, 4, 4, 3, 3, 1],
                [1, 3, 3, 4, 4, 2, 2, 1],
                [1, 3, 4, 3, 2, 4, 2, 1],
                [0, 1, 3, 3, 2, 2, 1, 0],
                [0, 0, 1, 1, 1, 1, 0, 0],
            ];
            for (y, row) in GRID.iter().enumerate() {
                for (x, &cell) in row.iter().enumerate() {
                    let px = match cell {
                        1 => [30, 41, 59, 255],
                        2 => [56, 189, 248, 255],
                        3 => [244, 63, 94, 255],
                        4 => [250, 204, 21, 255],
                        _ => [248, 250, 252, 255],
                    };
                    let idx = (y * usize::from(w) + x) * 4;
                    rgba[idx..idx + 4].copy_from_slice(&px);
                }
            }
        }
        ImagePreset::AlphaBadge => {
            // 32x32 RGBA diamond badge: transparent outside the diamond (alpha=0), solid opaque
            // white/cyan diamond inside so dark stage backdrop shows through corners and `tint`
            // recolors only the opaque silhouette.
            let half = i32::from(w) / 2;
            for y in 0..usize::from(h) {
                for x in 0..usize::from(w) {
                    let dx = (x as i32 - half).abs();
                    let dy = (y as i32 - half).abs();
                    let dist = dx + dy;
                    let px = if dist <= 6 {
                        [248, 250, 252, 255]
                    } else if dist <= 12 {
                        [226, 232, 240, 255]
                    } else if dist <= 14 {
                        [148, 163, 184, 220]
                    } else {
                        [0, 0, 0, 0]
                    };
                    let idx = (y * usize::from(w) + x) * 4;
                    rgba[idx..idx + 4].copy_from_slice(&px);
                }
            }
        }
    }
    (w, h, rgba)
}

fn build_asset(preset: ImagePreset) -> ImageAsset {
    let (width, height, rgba) = generate_rgba(preset);
    let png_bytes = encode_rgba_png(u32::from(width), u32::from(height), &rgba).unwrap_or_default();
    let mut data_uri = String::with_capacity(22 + (png_bytes.len() * 4) / 3 + 4);
    data_uri.push_str("data:image/png;base64,");
    STANDARD.encode_string(&png_bytes, &mut data_uri);
    ImageAsset {
        width,
        height,
        png_bytes,
        data_uri,
    }
}

#[cfg(test)]
mod tests {
    use nativeview_image::{
        SYNC_INLINE_DECODE_MAX_BYTES, compute_placement, decode_image_uri, peek_png_dimensions,
    };

    use super::*;

    #[test]
    fn all_presets_encode_small_sync_inline_pngs_and_round_trip() {
        for preset in ImagePreset::ALL {
            let asset = preset.asset();
            let (exp_w, exp_h) = preset.natural_size();
            assert_eq!((asset.width, asset.height), (exp_w, exp_h));
            assert!(
                !asset.png_bytes.is_empty() && asset.png_bytes.len() <= SYNC_INLINE_DECODE_MAX_BYTES,
                "{preset:?} PNG bytes ({}) must fit SYNC_INLINE_DECODE_MAX_BYTES ({SYNC_INLINE_DECODE_MAX_BYTES})",
                asset.png_bytes.len()
            );
            assert!(asset.data_uri.starts_with("data:image/png;base64,"));
            assert_eq!(
                peek_png_dimensions(&asset.png_bytes),
                Some((u32::from(exp_w), u32::from(exp_h)))
            );
            let decoded = decode_image_uri(&asset.data_uri).expect("decode generated data URI");
            assert_eq!((decoded.width(), decoded.height()), (u32::from(exp_w), u32::from(exp_h)));
        }

        // AlphaBadge corners must stay fully transparent while the center is opaque.
        let alpha = decode_image_uri(&ImagePreset::AlphaBadge.asset().data_uri).expect("alpha");
        assert_eq!(alpha.pixel_clamped(0, 0).a, 0);
        assert_eq!(alpha.pixel_clamped(16, 16).a, 255);
    }

    #[test]
    fn scale_down_vs_none_diverge_on_compact_stage() {
        let (cw, ch) = StageShape::Compact.size();
        let (nw, nh) = ImagePreset::LandscapeBands.natural_size();
        let none_p = compute_placement(0.0, 0.0, cw, ch, u32::from(nw), u32::from(nh), ImageFit::None)
            .expect("None placement");
        let sd_p = compute_placement(
            0.0,
            0.0,
            cw,
            ch,
            u32::from(nw),
            u32::from(nh),
            ImageFit::ScaleDown,
        )
        .expect("ScaleDown placement");
        assert!(
            (none_p.dst_h - 32.0).abs() < 0.01 && (sd_p.dst_h - 24.0).abs() < 0.01,
            "expected None dst_h=32 and ScaleDown dst_h=24 on 48x48, got {} vs {}",
            none_p.dst_h,
            sd_p.dst_h
        );
    }
}
