//! [`PlatformLook`]: OS design-language presets (Apple HIG, Material 3, Fluent, Adwaita) layered
//! over any resolved [`Theme`] via [`Theme::with_platform_look`].
//!
//! A look owns the neutral tint of every surface/text/border role, the surface layering, hairline
//! strength, corner radii, elevation shadows, motion curves, and the platform's default accent.
//! Lightness steps stay those of the shared neutral scale, so every look keeps the contrast
//! contract verified by `tests/suite/theme/contrast.rs`.

use nativeview_abi::ColorRgba;
use nativeview_physics::{CubicBezier, SpringSpec};
use nativeview_store::Rgba;
use nativeview_tables::tables::BoxShadow;

use super::lch::{with_alpha, Oklch};
use super::presets::Theme;
use super::scale::{polarity_profile, Accent, Polarity, Scale, NEUTRAL_HUE};
use super::skin::Skin;
use super::tokens::{Elevation, Motion, Radius, Spacing, Surface};

/// Operating-system design language applied on top of a [`Theme`].
///
/// # Examples
///
/// ```
/// use nativeview_ui::{PlatformLook, Theme};
///
/// let fluent = Theme::DARK.with_platform_look(PlatformLook::Fluent);
/// assert_eq!(fluent.look, PlatformLook::Fluent);
/// assert!(fluent.radius.lg < Theme::DARK.with_platform_look(PlatformLook::Apple).radius.lg);
/// ```
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_abi::ReprEnum)]
#[repr_enum(fallback = Auto)]
pub enum PlatformLook {
    /// The brand's own Native View tokens.
    #[default]
    Auto = 0,
    /// Apple Human Interface Guidelines: cool grays, grouped canvas, large concentric radii.
    Apple = 1,
    /// Material 3: accent-tinted tonal surface containers and large expressive shapes.
    Material = 2,
    /// Windows Fluent: pure neutral mica layers, 4–8 px radii, defined 1 px strokes.
    Fluent = 3,
    /// GNOME Adwaita: warm-gray charcoal surfaces and 6–12 px radii.
    Adwaita = 4,
    /// Terminal cell grid: sharp zero-radius geometry, flat elevation, crisp borders, compact
    /// cell-aligned spacing, and instant transitions.
    Terminal = 5,
}

/// Surface material preference for floating navigation chrome (`Toolbar`, `TabList`, `Sheet`,
/// `BottomSheet`) across platforms.
///
/// Individual components can still opt in explicitly via their `Glass` variant, and any generic
/// `Node` can attach `nv.glass` via `NodeGlassExt` / `glass_modifier`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_abi::ReprEnum)]
#[repr_enum(fallback = Platform)]
pub enum ChromeMaterial {
    /// Follow the active [`PlatformLook`]: enables Liquid Glass automatically on
    /// [`PlatformLook::Apple`] (in standard contrast) and keeps opaque surfaces elsewhere.
    #[default]
    Platform = 0,
    /// Opt in to Liquid Glass chrome on every supported platform (disabled automatically in
    /// high-contrast mode to preserve WCAG AAA contrast).
    Glass = 1,
    /// Keep standard opaque surfaces on every platform, including Apple.
    Flat = 2,
}

impl ChromeMaterial {
    /// Short control label (`Platform` / `Glass` / `Flat`).
    pub const fn label(self) -> &'static str {
        match self {
            Self::Platform => "Platform",
            Self::Glass => "Glass",
            Self::Flat => "Flat",
        }
    }

    /// Stable lowercase token for persistence, URLs, and DOM attributes.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Platform => "platform",
            Self::Glass => "glass",
            Self::Flat => "flat",
        }
    }

    /// Inverse of [`Self::as_str`].
    pub fn parse(token: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.as_str() == token)
    }
}

/// Neutral scale tint: `chroma = base_chroma × scale + add` at `hue`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct NeutralTint {
    pub hue: f32,
    pub chroma_scale: f32,
    pub chroma_add: f32,
}

impl NeutralTint {
    pub(crate) const DEFAULT: Self = Self { hue: NEUTRAL_HUE, chroma_scale: 1.0, chroma_add: 0.0 };

    /// The tinted chroma for an untinted neutral chroma `base`.
    pub(crate) const fn chroma(self, base: f32) -> f32 {
        base * self.chroma_scale + self.chroma_add
    }
}

/// Surface layering in standard-contrast light mode (dark modes keep the luminance ladder).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LightLayering {
    /// Tinted canvas (step 1) under white content surfaces.
    WhiteOnTint,
    /// Grouped gray canvas (step 2) under white content surfaces (HIG grouped / Fluent mica).
    WhiteOnGray,
    /// Tonal containers: tinted base (step 1), raised and overlay containers at step 2, recessed
    /// wells and filled controls a half step deeper ([`tonal_well`]).
    Tonal,
}

/// Everything a non-`Auto` look sets.
struct LookSpec {
    tint: NeutralTint,
    layering: LightLayering,
    /// Hairline alpha `(light subtle, light default, dark subtle, dark default)`.
    hairline: [u8; 4],
    radius: Radius,
    accent: Accent,
    light: Elevation,
    dark: Elevation,
    motion: Motion,
    spacing: Option<Spacing>,
}

const fn shadow(y: f32, blur: f32, alpha: u8) -> Option<BoxShadow> {
    Some(BoxShadow::new(0.0, y, blur, Rgba::new(0, 0, 0, alpha)))
}

const APPLE: LookSpec = LookSpec {
    tint: NeutralTint { hue: 275.0, chroma_scale: 1.0, chroma_add: 0.003 },
    layering: LightLayering::WhiteOnGray,
    hairline: [0x0f, 0x1a, 0x0e, 0x17],
    radius: Radius { sm: 6.0, md: 10.0, lg: 14.0, xl: 20.0, full: 999.0 },
    accent: Accent::new(256.0, 0.21, 0.55),
    light: Elevation {
        raised: shadow(1.0, 3.0, 0x0f),
        overlay: shadow(10.0, 30.0, 0x24),
        modal: shadow(22.0, 70.0, 0x33),
    },
    dark: Elevation { raised: None, overlay: shadow(10.0, 30.0, 0x80), modal: shadow(22.0, 70.0, 0x99) },
    motion: Motion {
        fast_ms: 120,
        base_ms: 200,
        slow_ms: 350,
        ease_out: CubicBezier::new(0.25, 0.1, 0.25, 1.0),
        ease_in_out: CubicBezier::new(0.42, 0.0, 0.58, 1.0),
        drag: SpringSpec::from_raw(380.0, 36.0, 1.0),
    },
    spacing: None,
};

const MATERIAL: LookSpec = LookSpec {
    tint: NeutralTint { hue: 296.0, chroma_scale: 1.2, chroma_add: 0.008 },
    layering: LightLayering::Tonal,
    hairline: [0x14, 0x24, 0x12, 0x1e],
    radius: Radius { sm: 8.0, md: 12.0, lg: 16.0, xl: 28.0, full: 999.0 },
    accent: Accent::new(296.0, 0.14, 0.5),
    light: Elevation {
        raised: shadow(1.0, 2.0, 0x12),
        overlay: shadow(4.0, 12.0, 0x24),
        modal: shadow(8.0, 24.0, 0x30),
    },
    dark: Elevation { raised: None, overlay: shadow(4.0, 12.0, 0x73), modal: shadow(8.0, 24.0, 0x8c) },
    motion: Motion {
        fast_ms: 100,
        base_ms: 200,
        slow_ms: 400,
        ease_out: CubicBezier::new(0.05, 0.7, 0.1, 1.0),
        ease_in_out: CubicBezier::new(0.2, 0.0, 0.0, 1.0),
        drag: SpringSpec::from_raw(500.0, 40.0, 1.0),
    },
    spacing: None,
};

const FLUENT: LookSpec = LookSpec {
    tint: NeutralTint { hue: NEUTRAL_HUE, chroma_scale: 0.0, chroma_add: 0.0 },
    layering: LightLayering::WhiteOnGray,
    hairline: [0x17, 0x29, 0x14, 0x22],
    radius: Radius { sm: 4.0, md: 4.0, lg: 8.0, xl: 8.0, full: 999.0 },
    accent: Accent::new(250.0, 0.16, 0.53),
    light: Elevation {
        raised: shadow(1.0, 2.0, 0x24),
        overlay: shadow(8.0, 16.0, 0x24),
        modal: shadow(32.0, 64.0, 0x3d),
    },
    dark: Elevation { raised: None, overlay: shadow(8.0, 16.0, 0x6b), modal: shadow(32.0, 64.0, 0x8f) },
    motion: Motion {
        fast_ms: 100,
        base_ms: 167,
        slow_ms: 300,
        ease_out: CubicBezier::new(0.1, 0.9, 0.2, 1.0),
        ease_in_out: CubicBezier::new(0.8, 0.0, 0.2, 1.0),
        drag: SpringSpec::from_raw(600.0, 49.0, 1.0),
    },
    spacing: None,
};

const ADWAITA: LookSpec = LookSpec {
    tint: NeutralTint { hue: 70.0, chroma_scale: 0.5, chroma_add: 0.003 },
    layering: LightLayering::WhiteOnTint,
    hairline: [0x12, 0x20, 0x12, 0x1c],
    radius: Radius { sm: 6.0, md: 8.0, lg: 12.0, xl: 14.0, full: 999.0 },
    accent: Accent::new(258.0, 0.16, 0.53),
    light: Elevation {
        raised: shadow(1.0, 3.0, 0x17),
        overlay: shadow(2.0, 8.0, 0x26),
        modal: shadow(4.0, 24.0, 0x38),
    },
    dark: Elevation { raised: None, overlay: shadow(2.0, 8.0, 0x80), modal: shadow(4.0, 24.0, 0x99) },
    motion: Motion {
        fast_ms: 100,
        base_ms: 200,
        slow_ms: 250,
        ease_out: CubicBezier::new(0.33, 1.0, 0.68, 1.0),
        ease_in_out: CubicBezier::new(0.65, 0.0, 0.35, 1.0),
        drag: SpringSpec::from_raw(450.0, 42.0, 1.0),
    },
    spacing: None,
};

const TERMINAL: LookSpec = LookSpec {
    tint: NeutralTint { hue: 215.0, chroma_scale: 0.35, chroma_add: 0.002 },
    layering: LightLayering::WhiteOnTint,
    hairline: [0x40, 0x66, 0x38, 0x5c],
    radius: Radius { sm: 0.0, md: 0.0, lg: 0.0, xl: 0.0, full: 0.0 },
    accent: Accent::CYAN,
    light: Elevation::FLAT,
    dark: Elevation::FLAT,
    motion: Motion {
        fast_ms: 0,
        base_ms: 0,
        slow_ms: 0,
        ease_out: CubicBezier::new(0.0, 0.0, 1.0, 1.0),
        ease_in_out: CubicBezier::new(0.0, 0.0, 1.0, 1.0),
        drag: SpringSpec::from_raw(1000.0, 63.3, 1.0),
    },
    spacing: Some(Spacing::TERMINAL),
};

impl PlatformLook {
    /// Control label (`Auto` / `Apple` / `Material` / `Fluent` / `Adwaita` / `Terminal`).
    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Apple => "Apple",
            Self::Material => "Material",
            Self::Fluent => "Fluent",
            Self::Adwaita => "Adwaita",
            Self::Terminal => "Terminal",
        }
    }

    /// Stable lowercase token for persistence, URLs, and DOM attributes.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Apple => "apple",
            Self::Material => "material",
            Self::Fluent => "fluent",
            Self::Adwaita => "adwaita",
            Self::Terminal => "terminal",
        }
    }

    /// Inverse of [`Self::as_str`].
    pub fn parse(token: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|look| look.as_str() == token)
    }

    pub(super) const fn spacing_override(self) -> Option<Spacing> {
        match self.spec() {
            Some(spec) => spec.spacing,
            None => None,
        }
    }

    const fn spec(self) -> Option<&'static LookSpec> {
        match self {
            Self::Auto => None,
            Self::Apple => Some(&APPLE),
            Self::Material => Some(&MATERIAL),
            Self::Fluent => Some(&FLUENT),
            Self::Adwaita => Some(&ADWAITA),
            Self::Terminal => Some(&TERMINAL),
        }
    }
}

impl Theme {
    /// Re-derives every look-owned token for `look`: neutral surface/text/border tints, surface
    /// layering, hairlines, radii, elevation, motion, and the platform accent. Polarity, brand,
    /// typography, density, and text scale are kept. [`PlatformLook::Auto`] restores the brand
    /// preset's tokens; call [`Self::with_accent`] afterwards to override the platform accent.
    pub const fn with_platform_look(self, look: PlatformLook) -> Self {
        let polarity = self.polarity;
        let Some(spec) = look.spec() else {
            let reference = Theme::preset(polarity, self.skin);
            let mut t = self.with_neutral_roles(&reference);
            t.look = PlatformLook::Auto;
            t.elevation = reference.elevation;
            t.motion = reference.motion;
            t.spacing = t.base_spacing().scaled(t.text_scale);
            // Skins (Editorial, Shadcn) may hand-tune accent roles, so copy them verbatim.
            t.accent = reference.accent;
            t.status.accent = reference.status.accent;
            t.text.link = reference.text.link;
            t.text.on_accent = reference.text.on_accent;
            t.border.focus = reference.border.focus;
            #[cfg(feature = "charts")]
            {
                t.charts.focus = reference.charts.focus;
            }
            t.state.selected = reference.state.selected;
            return t.with_radius(reference.base_radius());
        };
        let reference = Theme::build_on(polarity, Skin::Precision, spec.tint);
        let n = Scale::neutral_tinted(polarity, spec.tint);
        let mut t = self.with_neutral_roles(&reference);
        t.look = look;
        if matches!(polarity, Polarity::Light) {
            t.surface = light_surface(spec.layering, spec.tint, &n, reference.surface);
            #[cfg(feature = "charts")]
            {
                t.charts.bg = super::presets::to_rgba(t.surface.base);
                t.charts.surface = super::presets::to_rgba(t.surface.raised);
            }
        }
        if !polarity.is_high_contrast() {
            let ink = t.text.primary;
            let (subtle, default) = if polarity.is_dark() {
                (spec.hairline[2], spec.hairline[3])
            } else {
                (spec.hairline[0], spec.hairline[1])
            };
            t.border.subtle = with_alpha(ink, subtle);
            t.border.default = with_alpha(ink, default);
            #[cfg(feature = "charts")]
            {
                t.charts.grid = super::presets::to_rgba(t.border.default);
            }
        }
        t.elevation = if polarity.is_high_contrast() {
            Elevation::FLAT
        } else if polarity.is_dark() {
            spec.dark
        } else {
            spec.light
        };
        t.motion = spec.motion;
        t.spacing = t.base_spacing().scaled(t.text_scale);
        t.with_radius(spec.radius).with_accent(spec.accent)
    }

    /// Sets the theme-wide [`ChromeMaterial`] preference (`Platform`, `Glass`, or `Flat`).
    pub const fn with_chrome_material(mut self, material: ChromeMaterial) -> Self {
        self.chrome_material = material;
        self
    }

    /// Returns `true` when floating chrome (`Toolbar`, `TabList`, `Sheet`, `BottomSheet`) should
    /// use Liquid Glass material by default for this theme.
    ///
    /// Always returns `false` in high-contrast polarities so WCAG AAA legibility is preserved.
    pub const fn prefers_glass_chrome(self) -> bool {
        if self.polarity.is_high_contrast() {
            return false;
        }
        match self.chrome_material {
            ChromeMaterial::Platform => matches!(self.look, PlatformLook::Apple),
            ChromeMaterial::Glass => true,
            ChromeMaterial::Flat => false,
        }
    }
}

/// The light neutral halfway (in OKLCH) between Radix steps 2 and 3 tinted by `tint`: one tone
/// below the step-2 containers while secondary text on it keeps 7:1.
const fn tonal_well(tint: NeutralTint) -> ColorRgba {
    let p = polarity_profile(Polarity::Light);
    let l = (p.neutral_l[1] + p.neutral_l[2]) * 0.5;
    let c = (p.neutral_c[1] + p.neutral_c[2]) * 0.5;
    Oklch::new(l, tint.chroma(c), tint.hue).to_srgb()
}

const fn light_surface(layering: LightLayering, tint: NeutralTint, n: &Scale, s: Surface) -> Surface {
    let white = ColorRgba::WHITE;
    match layering {
        LightLayering::WhiteOnTint => s,
        LightLayering::WhiteOnGray => Surface { canvas: n.step::<2>(), base: white, raised: white, overlay: white, ..s },
        LightLayering::Tonal => Surface {
            canvas: n.step::<1>(),
            base: n.step::<1>(),
            raised: n.step::<2>(),
            overlay: n.step::<2>(),
            sunken: tonal_well(tint),
            subtle: tonal_well(tint),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::UiDensity;

    #[test]
    fn terminal_look_preserves_terminal_spacing_across_density_and_text_scale() {
        let base = Theme::DARK.with_platform_look(PlatformLook::Terminal);
        assert_eq!(base.spacing, Spacing::TERMINAL);

        let compact = base.with_density(UiDensity::Compact);
        assert_eq!(compact.density, UiDensity::Compact);
        assert_eq!(compact.spacing, Spacing::TERMINAL);

        let spacious = base.with_density(UiDensity::Spacious);
        assert_eq!(spacious.density, UiDensity::Spacious);
        assert_eq!(spacious.spacing, Spacing::TERMINAL);

        let scaled = compact.with_text_scale(1.5);
        assert_eq!(scaled.spacing, Spacing::TERMINAL.scaled(1.5));

        let restored = compact.with_platform_look(PlatformLook::Auto);
        assert_eq!(restored.spacing, Spacing::for_density(UiDensity::Compact));
    }

    #[test]
    fn chrome_material_prefers_glass_on_apple_or_explicit_opt_in_only() {
        let auto = Theme::LIGHT;
        assert_eq!(auto.chrome_material, ChromeMaterial::Platform);
        assert!(!auto.prefers_glass_chrome());
        assert!(auto.with_platform_look(PlatformLook::Apple).prefers_glass_chrome());
        assert!(!auto.with_platform_look(PlatformLook::Material).prefers_glass_chrome());
        assert!(auto.with_chrome_material(ChromeMaterial::Glass).prefers_glass_chrome());
        assert!(!auto
            .with_platform_look(PlatformLook::Apple)
            .with_chrome_material(ChromeMaterial::Flat)
            .prefers_glass_chrome());
        assert!(!Theme::HIGH_CONTRAST_DARK
            .with_platform_look(PlatformLook::Apple)
            .with_chrome_material(ChromeMaterial::Glass)
            .prefers_glass_chrome());
    }

    #[cfg(all(feature = "glass", feature = "button", feature = "overlays"))]
    #[test]
    fn reactive_chrome_material_attaches_and_detaches_nv_glass_rows() {
        use nativeview_abi::{FrameId, SurfaceId};
        use nativeview_backend_headless::HeadlessBackend;
        use nativeview_glass::Glass;
        use nativeview_reactive::LocalSignal;
        use nativeview_view::{view, ReactiveSurface};

        use crate::{
            Button, ButtonVariant, Sheet, SheetVariant, TabList, TabTrigger, TabsRoot,
            ThemeProvider, Toolbar, ToolbarVariant,
        };

        let handle: std::rc::Rc<core::cell::Cell<Option<LocalSignal<ChromeMaterial>>>> =
            std::rc::Rc::new(core::cell::Cell::new(None));
        let handle_in = std::rc::Rc::clone(&handle);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let material = LocalSignal::new(ChromeMaterial::Glass);
            let sheet_open = LocalSignal::new(true);
            handle_in.set(Some(material));
            view! {
                ThemeProvider(theme: move || Theme::DARK.with_chrome_material(material.get())) {
                    Toolbar(test_id: "tb", variant: ToolbarVariant::Surface) {
                        Button(test_id: "gbtn", variant: ButtonVariant::Glass) { "Action" }
                    }
                    TabsRoot(default_value: "a") {
                        TabList(test_id: "tl") {
                            TabTrigger(value: "a") { "A" }
                        }
                    }
                    Sheet(
                        open: move || sheet_open.get(),
                        test_id: "sh",
                        variant: SheetVariant::Surface,
                        title: "Info",
                    ) {
                        "Body"
                    }
                }
            }
        });
        let mut backend = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut backend).unwrap();
        let glass_count_on = surface
            .store()
            .live_nodes()
            .filter(|&id| surface.store().has::<Glass>(id))
            .count();
        assert_eq!(glass_count_on, 4, "Toolbar, Button::Glass, TabList, and Sheet should all carry nv.glass");

        surface
            .runtime()
            .run(|| handle.get().unwrap().set(ChromeMaterial::Flat));
        surface.commit_to(FrameId(2), &mut backend).unwrap();
        let glass_count_flat = surface
            .store()
            .live_nodes()
            .filter(|&id| surface.store().has::<Glass>(id))
            .count();
        assert_eq!(glass_count_flat, 1, "Only explicit ButtonVariant::Glass remains when ChromeMaterial::Flat");
    }

    #[cfg(all(feature = "glass", feature = "button"))]
    #[test]
    fn a_button_keeps_the_glass_its_caller_gives_it() {
        use nativeview_abi::{FrameId, SurfaceId};
        use nativeview_backend_headless::HeadlessBackend;
        use nativeview_glass::{glass_modifier, Glass, GlassSpec, GlassVariant};
        use nativeview_reactive::LocalSignal;
        use nativeview_view::{view, ModifierList, ReactiveSurface};

        use crate::{Button, ButtonVariant, IconButton};

        let handle: std::rc::Rc<core::cell::Cell<Option<LocalSignal<GlassSpec>>>> = Default::default();
        let handle_in = std::rc::Rc::clone(&handle);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let glass = LocalSignal::new(GlassSpec::clear());
            handle_in.set(Some(glass));
            let own = move || ModifierList::new().with(glass_modifier(move || Some(glass.get())));
            view! {
                IconButton(accessibility_label: "Ghost", with: own())
                IconButton(accessibility_label: "Glass", variant: ButtonVariant::Glass, with: own())
                IconButton(
                    accessibility_label: "Fixed",
                    with: ModifierList::new().with(glass_modifier(Some(GlassSpec::clear()))),
                )
                Button(with: own) { "Text" }
                IconButton(accessibility_label: "None")
            }
        });
        let mut backend = HeadlessBackend::new();
        let variants = |surface: &ReactiveSurface| {
            let store = surface.store();
            store.live_nodes().filter_map(|id| store.try_row::<Glass>(id)).map(|row| row.variant()).collect::<Vec<_>>()
        };
        surface.commit_to(FrameId(1), &mut backend).unwrap();
        assert_eq!(variants(&surface), [GlassVariant::Clear; 4]);

        surface.runtime().run(|| handle.get().unwrap().set(GlassSpec::regular()));
        surface.commit_to(FrameId(2), &mut backend).unwrap();
        let now = variants(&surface);
        assert_eq!(now.iter().filter(|v| **v == GlassVariant::Regular).count(), 3, "{now:?}");
    }
}
