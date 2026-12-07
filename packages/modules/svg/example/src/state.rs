//! Reactive scene parameters, tint presets, RTL toggle state, and zoom levels for the SVG showcase.

use nativeview_abi::ColorRgba;
use nativeview_store::Rgba;

/// Supported zoom percentages cycled by the interactive Zoom control.
pub const ZOOM_LEVELS: [u16; 3] = [75, 100, 125];

/// Distinct inherited text color applied on the SVG frame so `ShowcaseTint::Inherited`
/// (`Svg::tint = None`) produces a visibly distinct `currentColor` render.
pub const INHERITED_TEXT_COLOR: ColorRgba = ColorRgba::rgb(250, 204, 21);

/// Interactive vector SVG scenes selectable in the showcase toolbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShowcaseScene {
    IconsTint,
    BezierFillRules,
    TransformsClip,
    RtlMirroring,
}

impl ShowcaseScene {
    pub const ALL: [Self; 4] = [
        Self::IconsTint,
        Self::BezierFillRules,
        Self::TransformsClip,
        Self::RtlMirroring,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::IconsTint => "Icons & Tint",
            Self::BezierFillRules => "Bezier & FillRules",
            Self::TransformsClip => "Transforms & Clip",
            Self::RtlMirroring => "RTL Mirroring",
        }
    }

    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::IconsTint => "scene-btn-icons",
            Self::BezierFillRules => "scene-btn-bezier",
            Self::TransformsClip => "scene-btn-transforms",
            Self::RtlMirroring => "scene-btn-rtl",
        }
    }

    /// Whether this scene uses directional artwork that mirrors horizontally under RTL layouts.
    #[must_use]
    pub const fn mirror_directional(self) -> bool {
        matches!(self, Self::RtlMirroring)
    }
}

/// Tint presets selectable in the showcase toolbar (`Inherited` sets `Svg::tint = None`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShowcaseTint {
    Ocean,
    Sunset,
    Forest,
    Inherited,
}

impl ShowcaseTint {
    pub const ALL: [Self; 4] = [Self::Ocean, Self::Sunset, Self::Forest, Self::Inherited];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Ocean => "Ocean",
            Self::Sunset => "Sunset",
            Self::Forest => "Forest",
            Self::Inherited => "Inherited",
        }
    }

    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::Ocean => "tint-btn-ocean",
            Self::Sunset => "tint-btn-sunset",
            Self::Forest => "tint-btn-forest",
            Self::Inherited => "tint-btn-inherited",
        }
    }

    #[must_use]
    pub const fn rgba(self) -> Option<Rgba> {
        match self {
            Self::Ocean => Some(Rgba::rgb(56, 189, 248)),
            Self::Sunset => Some(Rgba::rgb(249, 115, 22)),
            Self::Forest => Some(Rgba::rgb(16, 185, 129)),
            Self::Inherited => None,
        }
    }
}

/// Complete immutable snapshot of interactive SVG showcase controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SceneParams {
    pub scene: ShowcaseScene,
    pub tint: ShowcaseTint,
    pub is_rtl: bool,
    pub zoom_percent: u16,
}

impl Default for SceneParams {
    fn default() -> Self {
        Self {
            scene: ShowcaseScene::IconsTint,
            tint: ShowcaseTint::Ocean,
            is_rtl: false,
            zoom_percent: 100,
        }
    }
}

impl SceneParams {
    /// Returns the next zoom percentage in [`ZOOM_LEVELS`].
    #[must_use]
    pub const fn next_zoom(current: u16) -> u16 {
        match current {
            75 => 100,
            100 => 125,
            _ => 75,
        }
    }

    #[must_use]
    pub fn zoom_scale(self) -> f32 {
        f32::from(self.zoom_percent) / 100.0
    }
}
