//! Kitchen Sink v2 enum presets: chrome mode, accent palette, gallery sections/groups,
//! density, locale/RTL, dynamic type text scale, and spring presets.

use nativeview_abi::ColorRgba;
use nativeview_i18n::{Currency, LocaleId};
use nativeview_motion::SpringSpec;
use nativeview_tables::LayoutDirection;
use nativeview_ui::{Accent, ThemeMode, UiDensity};

/// Next mode of the theme cycle button: Auto -> Light -> Dark -> Auto.
pub const fn next_theme_mode(mode: ThemeMode) -> ThemeMode {
    match mode {
        ThemeMode::System => ThemeMode::Light,
        ThemeMode::Light => ThemeMode::Dark,
        ThemeMode::Dark => ThemeMode::System,
    }
}

/// Parses a `NV_THEME` / `theme` prop token (`auto` | `system` | `light` | `dark`).
pub fn parse_theme_mode(raw: &str) -> Option<ThemeMode> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("auto") || s.eq_ignore_ascii_case("system") {
        Some(ThemeMode::System)
    } else if s.eq_ignore_ascii_case("light") {
        Some(ThemeMode::Light)
    } else if s.eq_ignore_ascii_case("dark") {
        Some(ThemeMode::Dark)
    } else {
        None
    }
}

/// Shell chrome presentation mode (`NV_CHROME` env var or `chrome` prop).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, nativeview_abi::ReprEnum)]
#[repr(u8)]
pub enum ChromeMode {
    /// Full gallery shell: 44 px topbar, collapsible sidebar / mobile drawer, and gallery canvas.
    #[default]
    Full = 0,
    /// Chrome-free demo stage only (hides topbar and sidebar for captures and embedded docs islands).
    Minimal = 1,
}

impl ChromeMode {
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Minimal => "minimal",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("full") || s.eq_ignore_ascii_case("default") {
            Some(Self::Full)
        } else if ["minimal", "min", "bare", "none", "stage"]
            .iter()
            .any(|tok| s.eq_ignore_ascii_case(tok))
        {
            Some(Self::Minimal)
        } else {
            None
        }
    }
}

/// Curated OKLCH accent overrides offered in the Workbench popover.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, nativeview_abi::ReprEnum)]
#[repr(u8)]
pub enum AccentPreset {
    #[default]
    Default = 0,
    Cyan = 1,
    Violet = 2,
    Green = 3,
    Amber = 4,
    Red = 5,
}

impl AccentPreset {
    #[inline]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Cyan => "cyan",
            Self::Violet => "violet",
            Self::Green => "green",
            Self::Amber => "amber",
            Self::Red => "red",
        }
    }

    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Default => "Cobalt",
            Self::Cyan => "Cyan",
            Self::Violet => "Violet",
            Self::Green => "Green",
            Self::Amber => "Amber",
            Self::Red => "Red",
        }
    }

    #[inline]
    pub const fn accent(self) -> Option<Accent> {
        match self {
            Self::Default => None,
            Self::Cyan => Some(Accent::CYAN),
            Self::Violet => Some(Accent::VIOLET),
            Self::Green => Some(Accent::GREEN),
            Self::Amber => Some(Accent::AMBER),
            Self::Red => Some(Accent::RED),
        }
    }

    #[inline]
    pub const fn resolved_accent(self) -> Accent {
        match self.accent() {
            Some(accent) => accent,
            None => Accent::COBALT,
        }
    }

    #[inline]
    pub const fn swatch_color(self) -> ColorRgba {
        self.resolved_accent().srgb()
    }

    /// Contrasting checkmark ink over [`Self::swatch_color`] derived from the OKLCH solid
    /// lightness: dark ink (`#0B0F19`) on bright swatches (Cyan/Violet/Green/Amber), white on
    /// deeper swatches (Cobalt/Red).
    #[inline]
    pub const fn swatch_ink(self) -> ColorRgba {
        if self.resolved_accent().solid_l >= 0.65 {
            ColorRgba::rgb(11, 15, 25)
        } else {
            ColorRgba::WHITE
        }
    }
}

/// Quiet sidebar navigation groups organizing the Kitchen Sink sections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GalleryGroup {
    Foundations,
    Structure,
    MediaProse,
}

impl GalleryGroup {
    pub const ALL: [Self; 3] = [Self::Foundations, Self::Structure, Self::MediaProse];

    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Foundations => "Foundations",
            Self::Structure => "Structure",
            Self::MediaProse => "Media & Prose",
        }
    }

    #[inline]
    pub const fn sections(self) -> &'static [GallerySection] {
        match self {
            Self::Foundations => &[
                GallerySection::Overview,
                GallerySection::Forms,
                GallerySection::Selection,
            ],
            Self::Structure => &[GallerySection::Overlays, GallerySection::Layout],
            Self::MediaProse => &[
                GallerySection::Motion,
                GallerySection::Vector,
                GallerySection::Markdown,
            ],
        }
    }
}

/// Gallery navigation sections covering every `nativeview-ui` component and engine primitive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, nativeview_abi::ReprEnum)]
#[repr(u8)]
pub enum GallerySection {
    #[default]
    Overview = 0,
    Forms = 1,
    Selection = 2,
    Overlays = 3,
    Layout = 4,
    Motion = 5,
    Vector = 6,
    Markdown = 7,
}

impl GallerySection {
    #[inline]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Overview => "overview",
            Self::Forms => "forms",
            Self::Selection => "selection",
            Self::Overlays => "overlays",
            Self::Layout => "layout",
            Self::Motion => "motion",
            Self::Vector => "vector",
            Self::Markdown => "markdown",
        }
    }

    /// Resolves a section slug (canonical `id` or demo alias such as `camera`, `drag-drop`,
    /// `virtualization`) used by `NV_DEMO` and `set_props("demo" | "section")`.
    #[inline]
    pub fn from_id(id: &str) -> Option<Self> {
        const ALIASES: [(&str, GallerySection); 23] = [
            ("overview", GallerySection::Overview),
            ("primitives", GallerySection::Overview),
            ("forms", GallerySection::Forms),
            ("inputs", GallerySection::Forms),
            ("selection", GallerySection::Selection),
            ("dates", GallerySection::Selection),
            ("i18n", GallerySection::Selection),
            ("overlays", GallerySection::Overlays),
            ("feedback", GallerySection::Overlays),
            ("dialogs", GallerySection::Overlays),
            ("layout", GallerySection::Layout),
            ("drag-drop", GallerySection::Layout),
            ("drag_drop", GallerySection::Layout),
            ("virtualization", GallerySection::Layout),
            ("virtual-list", GallerySection::Layout),
            ("motion", GallerySection::Motion),
            ("camera", GallerySection::Motion),
            ("animation", GallerySection::Motion),
            ("canvas", GallerySection::Motion),
            ("vector", GallerySection::Vector),
            ("svg", GallerySection::Vector),
            ("icons", GallerySection::Vector),
            ("markdown", GallerySection::Markdown),
        ];
        let s = id.trim();
        if s.eq_ignore_ascii_case("prose") || s.eq_ignore_ascii_case("rich-text") {
            return Some(Self::Markdown);
        }
        ALIASES
            .iter()
            .find_map(|&(slug, sec)| s.eq_ignore_ascii_case(slug).then_some(sec))
    }

    #[inline]
    pub const fn group(self) -> GalleryGroup {
        match self {
            Self::Overview | Self::Forms | Self::Selection => GalleryGroup::Foundations,
            Self::Overlays | Self::Layout => GalleryGroup::Structure,
            Self::Motion | Self::Vector | Self::Markdown => GalleryGroup::MediaProse,
        }
    }

    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview & Primitives",
            Self::Forms => "Inputs & Forms",
            Self::Selection => "Selection & Dates",
            Self::Overlays => "Overlays & Feedback",
            Self::Layout => "Layout & Virtualization",
            Self::Motion => "Motion, Graphics & Resilience",
            Self::Vector => "Vector Graphics (SVG)",
            Self::Markdown => "Markdown & Rich Text",
        }
    }

    #[inline]
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Forms => "Forms",
            Self::Selection => "Dates",
            Self::Overlays => "Overlays",
            Self::Layout => "Layout",
            Self::Motion => "Motion",
            Self::Vector => "SVG",
            Self::Markdown => "Markdown",
        }
    }

    #[inline]
    pub const fn keywords(self) -> &'static str {
        match self {
            Self::Overview => "overview primitives counter button iconbutton badge card separator row col stack scaledrow dynamic type text scale reflow hover active focus cursor uiprovider themestudio preset code nv1 oklch recipe",
            Self::Forms => "inputs forms input autofill inputmode otp checkbox tristate switch radio radiogroup slider range rangeslider select typeahead tooltip formstate validation password undoredostack history notes native nativebutton nativeswitch nativecheckbox nativeslider nativeprogress nativeselect nativedatepicker nativesegmentedcontrol segmentedcontrol nativecolorpicker colorpicker progress field numberfield scrubarea pininput taginput combobox dropzone primitives",
            Self::Selection => "selection dates combobox multi tags datepicker daterangepicker calendar locale i18n icu plural currency number rtl selectionarea paragraph copy",
            Self::Overlays => "overlays feedback dialog modal popover placement positioning dropdown menu tooltip toast bottomsheet detent peek half full desktop tray context contextmenu submenu checkbox deferred preview adaptive",
            Self::Layout => "layout virtualization splitpane tabs tablist tabtrigger tabpanel virtuallist fenwick 1000 rows keyboardavoidingview drag drop draggable dropzone files",
            Self::Motion => "motion graphics resilience camera preview photo video recording spring snappy gentle bouncy stiff transition reduced canvas draw1 sparkline bar chart errorboundary fallback retry",
            Self::Vector => "vector svg icons markup lucide path fill rule nonzero evenodd stroke round caps curves quadratic cubic bezier arc tint currentcolor theme viewbox meet aspect",
            Self::Markdown => "markdown rich text commonmark gfm mdx prose table code fence syntax highlight task list checklist blockquote editor markdowninput toolbar mention split preview stats words recipe theme",
        }
    }

    #[inline]
    pub const fn badge_count(self) -> &'static str {
        match self {
            Self::Overview => "8",
            Self::Forms => "19",
            Self::Selection => "4",
            Self::Overlays => "8",
            Self::Layout => "4",
            Self::Motion => "4",
            Self::Vector => "5",
            Self::Markdown => "2",
        }
    }

    #[inline]
    pub const fn next(self) -> Self {
        Self::ALL[(self as usize + 1) % Self::ALL.len()]
    }

    #[inline]
    pub const fn prev(self) -> Self {
        let len = Self::ALL.len();
        Self::ALL[(self as usize + len - 1) % len]
    }
}

/// Interactive `UiDensity` selector preset (canonical alias of [`UiDensity`]).
pub type DensityPreset = UiDensity;

#[inline]
pub const fn density_label(density: UiDensity) -> &'static str {
    match density {
        UiDensity::Compact => "Compact",
        UiDensity::Comfortable => "Comfortable",
        UiDensity::Spacious => "Spacious",
    }
}

#[inline]
pub const fn density_id(density: UiDensity) -> &'static str {
    match density {
        UiDensity::Compact => "compact",
        UiDensity::Comfortable => "comfortable",
        UiDensity::Spacious => "spacious",
    }
}

/// Next density preset: Compact -> Comfortable -> Spacious -> Compact.
#[inline]
pub const fn next_density(density: UiDensity) -> UiDensity {
    match density {
        UiDensity::Compact => UiDensity::Comfortable,
        UiDensity::Comfortable => UiDensity::Spacious,
        UiDensity::Spacious => UiDensity::Compact,
    }
}

/// Supported live `nativeview-i18n` locales in the Workbench.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, nativeview_abi::ReprEnum)]
#[repr(u8)]
pub enum LocalePreset {
    #[default]
    EnUs = 0,
    DeDe = 1,
    ArEg = 2,
    JaJp = 3,
}

impl LocalePreset {
    #[inline]
    pub const fn tag(self) -> &'static str {
        match self {
            Self::EnUs => "en-US",
            Self::DeDe => "de-DE",
            Self::ArEg => "ar-EG",
            Self::JaJp => "ja-JP",
        }
    }

    #[inline]
    pub const fn layout_direction(self) -> LayoutDirection {
        match self {
            Self::ArEg => LayoutDirection::Rtl,
            Self::EnUs | Self::DeDe | Self::JaJp => LayoutDirection::Ltr,
        }
    }

    #[inline]
    pub const fn is_rtl(self) -> bool {
        self.layout_direction().is_rtl()
    }

    #[inline]
    pub fn locale_id(self) -> LocaleId {
        LocaleId::parse(self.tag()).unwrap_or_else(|_| LocaleId::en_us())
    }

    #[inline]
    pub const fn currency(self) -> Currency {
        [Currency::Usd, Currency::Eur, Currency::Usd, Currency::Jpy][self as usize]
    }

    #[inline]
    pub const fn currency_amount(self) -> f64 {
        match self {
            Self::EnUs => 1_249.50,
            Self::DeDe => 1_149.90,
            Self::ArEg => 4_850.25,
            Self::JaJp => 184_500.0,
        }
    }

    #[inline]
    pub const fn week_note(self) -> &'static str {
        match self {
            Self::EnUs => "Sunday start · MM/DD/YYYY · LTR",
            Self::DeDe => "Monday start · DD.MM.YYYY · LTR",
            Self::ArEg => "Saturday start · RTL",
            Self::JaJp => "Sunday start · YYYY/MM/DD · LTR",
        }
    }

    #[inline]
    pub const fn next(self) -> Self {
        Self::ALL[(self as usize + 1) % Self::ALL.len()]
    }
}

/// Interactive Dynamic Type scale preset (`100%` / `150%` / `200%` / `300%`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, nativeview_abi::ReprEnum)]
#[repr(u8)]
pub enum TextScalePreset {
    #[default]
    Scale100 = 0,
    Scale150 = 1,
    Scale200 = 2,
    Scale300 = 3,
}

impl TextScalePreset {
    #[inline]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Scale100 => "100",
            Self::Scale150 => "150",
            Self::Scale200 => "200",
            Self::Scale300 => "300",
        }
    }

    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Scale100 => "100%",
            Self::Scale150 => "150%",
            Self::Scale200 => "200%",
            Self::Scale300 => "300%",
        }
    }

    #[inline]
    pub const fn scale(self) -> f32 {
        match self {
            Self::Scale100 => 1.0,
            Self::Scale150 => 1.5,
            Self::Scale200 => 2.0,
            Self::Scale300 => 3.0,
        }
    }
}

/// Interactive `SpringSpec` preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, nativeview_abi::ReprEnum)]
#[repr(u8)]
pub enum SpringPreset {
    #[default]
    Snappy = 0,
    Gentle = 1,
    Bouncy = 2,
    Stiff = 3,
}

impl SpringPreset {
    #[inline]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Snappy => "snappy",
            Self::Gentle => "gentle",
            Self::Bouncy => "bouncy",
            Self::Stiff => "stiff",
        }
    }

    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Snappy => "Snappy",
            Self::Gentle => "Gentle",
            Self::Bouncy => "Bouncy",
            Self::Stiff => "Stiff",
        }
    }

    #[inline]
    pub const fn spec(self) -> SpringSpec {
        match self {
            Self::Snappy => SpringSpec::snappy(),
            Self::Gentle => SpringSpec::gentle(),
            Self::Bouncy => SpringSpec::bouncy(),
            Self::Stiff => SpringSpec::stiff(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accent_swatch_ink_matches_oklch_lightness_contrast() {
        let dark_ink = ColorRgba::rgb(11, 15, 25);
        assert_eq!(AccentPreset::Default.swatch_ink(), ColorRgba::WHITE);
        assert_eq!(AccentPreset::Red.swatch_ink(), ColorRgba::WHITE);
        assert_eq!(AccentPreset::Cyan.swatch_ink(), dark_ink);
        assert_eq!(AccentPreset::Violet.swatch_ink(), dark_ink);
        assert_eq!(AccentPreset::Green.swatch_ink(), dark_ink);
        assert_eq!(AccentPreset::Amber.swatch_ink(), dark_ink);
    }
}
