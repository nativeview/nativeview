//! Pure state, material metadata, intensity presets, tint presets, and vivid backdrop layers
//! for the standalone Blur showcase.

use nativeview_abi::ColorRgba;
use nativeview_blur::BlurMaterial;
use nativeview_store::Rgba;

/// Ordered list of all six [`BlurMaterial`] variants exercised in the showcase.
pub const ALL_MATERIALS: [BlurMaterial; 6] = [
    BlurMaterial::UltraThin,
    BlurMaterial::Thin,
    BlurMaterial::Regular,
    BlurMaterial::Thick,
    BlurMaterial::Chrome,
    BlurMaterial::SystemMaterial,
];

/// Human-readable display label for a [`BlurMaterial`].
#[must_use]
pub const fn material_label(material: BlurMaterial) -> &'static str {
    match material {
        BlurMaterial::UltraThin => "Ultra Thin",
        BlurMaterial::Thin => "Thin",
        BlurMaterial::Regular => "Regular",
        BlurMaterial::Thick => "Thick",
        BlurMaterial::Chrome => "Chrome",
        BlurMaterial::SystemMaterial => "System",
    }
}

/// Stable `test_id` for each [`BlurMaterial`] button.
#[must_use]
pub const fn material_test_id(material: BlurMaterial) -> &'static str {
    match material {
        BlurMaterial::UltraThin => "material-ultra-thin",
        BlurMaterial::Thin => "material-thin",
        BlurMaterial::Regular => "material-regular",
        BlurMaterial::Thick => "material-thick",
        BlurMaterial::Chrome => "material-chrome",
        BlurMaterial::SystemMaterial => "material-system",
    }
}

/// Cycles to the next [`BlurMaterial`] in [`ALL_MATERIALS`].
#[must_use]
pub const fn next_material(material: BlurMaterial) -> BlurMaterial {
    match material {
        BlurMaterial::UltraThin => BlurMaterial::Thin,
        BlurMaterial::Thin => BlurMaterial::Regular,
        BlurMaterial::Regular => BlurMaterial::Thick,
        BlurMaterial::Thick => BlurMaterial::Chrome,
        BlurMaterial::Chrome => BlurMaterial::SystemMaterial,
        BlurMaterial::SystemMaterial => BlurMaterial::UltraThin,
    }
}

/// Blur intensity presets (`0.25`, `0.6`, `1.0`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlurIntensity {
    Subtle,
    Balanced,
    Full,
}

impl BlurIntensity {
    pub const ALL: [Self; 3] = [Self::Subtle, Self::Balanced, Self::Full];

    #[must_use]
    pub const fn factor(self) -> f32 {
        match self {
            Self::Subtle => 0.25,
            Self::Balanced => 0.6,
            Self::Full => 1.0,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Subtle => "25%",
            Self::Balanced => "60%",
            Self::Full => "100%",
        }
    }

    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::Subtle => "intensity-low",
            Self::Balanced => "intensity-mid",
            Self::Full => "intensity-full",
        }
    }
}

/// Tint overlay presets applied to `BlurSurface::tint`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlurTint {
    None,
    FrostedLight,
    DeepIndigo,
    WarmAmber,
}

impl BlurTint {
    pub const ALL: [Self; 4] = [
        Self::None,
        Self::FrostedLight,
        Self::DeepIndigo,
        Self::WarmAmber,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::FrostedLight => "Frosted Light",
            Self::DeepIndigo => "Deep Indigo",
            Self::WarmAmber => "Warm Amber",
        }
    }

    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::None => "tint-none",
            Self::FrostedLight => "tint-frosted",
            Self::DeepIndigo => "tint-indigo",
            Self::WarmAmber => "tint-amber",
        }
    }

    #[must_use]
    pub const fn rgba(self) -> Option<Rgba> {
        match self {
            Self::None => None,
            Self::FrostedLight => Some(Rgba::new(241, 245, 249, 46)),
            Self::DeepIndigo => Some(Rgba::new(49, 46, 129, 112)),
            Self::WarmAmber => Some(Rgba::new(217, 119, 6, 84)),
        }
    }
}

/// Computes the CSS blur radius in logical px for the given material and intensity preset.
#[must_use]
pub fn effective_blur_px(material: BlurMaterial, intensity: BlurIntensity) -> f32 {
    (material.css_blur_px() * intensity.factor()).max(0.0)
}

/// Vivid geometric backdrop layer specification placed behind the `<BlurSurface>` card.
#[derive(Debug, Clone, Copy)]
pub struct BackdropLayer {
    pub left_px: f32,
    pub top_px: f32,
    pub width_px: f32,
    pub height_px: f32,
    pub radius_px: f32,
    pub color: ColorRgba,
}

/// Multi-color layered backdrop shapes behind the glass card so backdrop blur stays unmistakably visible.
pub const BACKDROP_LAYERS: [BackdropLayer; 5] = [
    BackdropLayer {
        left_px: 28.0,
        top_px: 18.0,
        width_px: 170.0,
        height_px: 170.0,
        radius_px: 85.0,
        color: ColorRgba::rgb(6, 182, 212),
    },
    BackdropLayer {
        left_px: 185.0,
        top_px: 64.0,
        width_px: 200.0,
        height_px: 130.0,
        radius_px: 28.0,
        color: ColorRgba::rgb(236, 72, 153),
    },
    BackdropLayer {
        left_px: 360.0,
        top_px: 14.0,
        width_px: 180.0,
        height_px: 180.0,
        radius_px: 90.0,
        color: ColorRgba::rgb(245, 158, 11),
    },
    BackdropLayer {
        left_px: 495.0,
        top_px: 82.0,
        width_px: 175.0,
        height_px: 120.0,
        radius_px: 32.0,
        color: ColorRgba::rgb(99, 102, 241),
    },
    BackdropLayer {
        left_px: 112.0,
        top_px: 152.0,
        width_px: 460.0,
        height_px: 36.0,
        radius_px: 18.0,
        color: ColorRgba::rgb(16, 185, 129),
    },
];

/// Crisp high-contrast foreground text color for the glass card content.
pub const GLASS_CARD_BORDER: ColorRgba = ColorRgba::rgba(255, 255, 255, 96);
pub const GLASS_CARD_TEXT: ColorRgba = ColorRgba::rgb(248, 250, 252);
pub const GLASS_CARD_SUBTEXT: ColorRgba = ColorRgba::rgb(226, 232, 240);
