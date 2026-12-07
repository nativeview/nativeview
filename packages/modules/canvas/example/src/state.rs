//! Reactive scene parameters, palette definitions, and zoom presets for the Canvas showcase.

use nativeview_abi::ColorRgba;

/// Supported zoom percentages cycled by the interactive Zoom control.
pub const ZOOM_LEVELS: [u16; 3] = [75, 100, 125];

/// Interactive vector scenes selectable in the showcase toolbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShowcaseScene {
    Primitives,
    Telemetry,
    ClipStack,
    Parity96,
}

impl ShowcaseScene {
    pub const ALL: [Self; 4] = [
        Self::Primitives,
        Self::Telemetry,
        Self::ClipStack,
        Self::Parity96,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Primitives => "Primitives",
            Self::Telemetry => "Telemetry",
            Self::ClipStack => "Clip Stack",
            Self::Parity96 => "Parity 96x96",
        }
    }

    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::Primitives => "scene-btn-primitives",
            Self::Telemetry => "scene-btn-telemetry",
            Self::ClipStack => "scene-btn-clip",
            Self::Parity96 => "scene-btn-parity",
        }
    }
}

/// Color palettes selectable in the showcase toolbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShowcasePalette {
    Ocean,
    Sunset,
    Forest,
}

/// Resolved RGBA colors for one [`ShowcasePalette`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaletteColors {
    pub backdrop: ColorRgba,
    pub surface: ColorRgba,
    pub grid: ColorRgba,
    pub primary: ColorRgba,
    pub secondary: ColorRgba,
    pub accent: ColorRgba,
    pub wash: ColorRgba,
}

impl ShowcasePalette {
    pub const ALL: [Self; 3] = [Self::Ocean, Self::Sunset, Self::Forest];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Ocean => "Ocean",
            Self::Sunset => "Sunset",
            Self::Forest => "Forest",
        }
    }

    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::Ocean => "palette-btn-ocean",
            Self::Sunset => "palette-btn-sunset",
            Self::Forest => "palette-btn-forest",
        }
    }

    #[must_use]
    pub const fn colors(self) -> PaletteColors {
        match self {
            Self::Ocean => PaletteColors {
                backdrop: ColorRgba::rgb(13, 21, 36),
                surface: ColorRgba::rgb(22, 34, 56),
                grid: ColorRgba::rgba(148, 163, 184, 56),
                primary: ColorRgba::rgb(56, 189, 248),
                secondary: ColorRgba::rgb(99, 102, 241),
                accent: ColorRgba::rgb(250, 204, 21),
                wash: ColorRgba::rgba(56, 189, 248, 76),
            },
            Self::Sunset => PaletteColors {
                backdrop: ColorRgba::rgb(28, 15, 29),
                surface: ColorRgba::rgb(49, 23, 46),
                grid: ColorRgba::rgba(251, 146, 60, 56),
                primary: ColorRgba::rgb(249, 115, 22),
                secondary: ColorRgba::rgb(236, 72, 153),
                accent: ColorRgba::rgb(253, 224, 71),
                wash: ColorRgba::rgba(236, 72, 153, 84),
            },
            Self::Forest => PaletteColors {
                backdrop: ColorRgba::rgb(11, 27, 23),
                surface: ColorRgba::rgb(19, 46, 38),
                grid: ColorRgba::rgba(110, 231, 183, 52),
                primary: ColorRgba::rgb(16, 185, 129),
                secondary: ColorRgba::rgb(45, 212, 191),
                accent: ColorRgba::rgb(163, 230, 53),
                wash: ColorRgba::rgba(16, 185, 129, 78),
            },
        }
    }
}

/// Complete immutable snapshot of interactive scene controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SceneParams {
    pub scene: ShowcaseScene,
    pub palette: ShowcasePalette,
    pub clip_enabled: bool,
    pub zoom_percent: u16,
    pub phase_step: u32,
}

impl Default for SceneParams {
    fn default() -> Self {
        Self {
            scene: ShowcaseScene::Primitives,
            palette: ShowcasePalette::Ocean,
            clip_enabled: false,
            zoom_percent: 100,
            phase_step: 0,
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
