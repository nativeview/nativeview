//! Reusable Apple Keynote-style product bento mosaic kit for capability modules.
//!
//! One shared `nativeview-view` component tree drives:
//! - Live interactive `<ModuleBento id="..." />` sections inside `nativeview.org/docs/modules/*`
//!   (rendered with zero-JS SSR + progressive WASM hydration and automatic light/dark polarity).
//! - High-DPI (`2x` Retina) static dark, light, default, and OpenGraph social PNGs rendered
//!   headlessly through `nativeview-backend-skia` for GitHub READMEs, `crates.io`, `docs.rs`, and
//!   launch posts.

pub mod camera;
pub mod primitives;

use nativeview_abi::ColorRgba;
use nativeview_docs::{
    MODULE_BENTO_REGISTRY_PREFIX, MODULE_GUIDE_HERO_REGISTRY_PREFIX, PlaygroundMeta,
    PlaygroundRegistry,
};
use nativeview_ui::{Theme, with_alpha};
use nativeview_view::AnyView;

/// Presentation context controlling framing and aspect ratio of a module bento mosaic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BentoMode {
    /// Frameless responsive mosaic embedded directly inside a `/docs/modules/<slug>` article.
    DocsEmbedded,
    /// Full `1280pt` widescreen Apple keynote mosaic for `2x` Retina dark/light PNG exports.
    MarketingCard,
    /// Fixed `1200×630` widescreen composition for social cards and `og:image`.
    OgSocial,
}

/// Curated per-module accent family mapped to WCAG-checked dark & light optical colors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BentoAccent {
    /// Warm Apple Camera amber + optical sapphire cyan (`camera`, `video`, `tv`).
    OpticalAmber,
    /// Electric cyan + cobalt (`charts`, `canvas`, `svg`).
    CobaltCyan,
    /// Studio violet + indigo (`motion`, `blur`, `shader`).
    StudioViolet,
    /// Emerald + titanium (`secure-store`, `filesystem`, `storage`, `haptics`).
    EmeraldCore,
}

/// Resolved light/dark Apple keynote surface, pocket shadow, border, and accent tokens.
#[derive(Debug, Clone, Copy)]
pub struct BentoPalette {
    pub is_dark: bool,
    /// Outer grid frame / gutter backdrop (`#151517` dark carbon vs `#FFFFFF` pure studio white).
    pub canvas: ColorRgba,
    /// Primary tile surface (`#020204` pitch black in dark vs `#F4F4F7` sculpted ceramic in light).
    pub tile_top: ColorRgba,
    pub tile_bottom: ColorRgba,
    /// Subtle nested pill / hardware bar surface.
    pub chip_bg: ColorRgba,
    /// Crisp outer tile hairline border.
    pub border: ColorRgba,
    pub border_subtle: ColorRgba,
    /// Primary sculptural display ink.
    pub ink: ColorRgba,
    /// Secondary label ink (WCAG AA compliant).
    pub ink_muted: ColorRgba,
    /// Tertiary caption ink (WCAG AA compliant).
    pub ink_subtle: ColorRgba,
    /// Module primary accent text / highlight.
    pub accent: ColorRgba,
    /// Module accent solid fill (WCAG AA with `on_accent`).
    pub accent_solid: ColorRgba,
    pub on_accent: ColorRgba,
    pub accent_soft: ColorRgba,
    pub accent_border: ColorRgba,
    /// Secondary optical highlight (sapphire/cyan).
    pub secondary: ColorRgba,
    pub secondary_soft: ColorRgba,
    /// Semantic live recording crimson & ready emerald.
    pub live_red: ColorRgba,
    pub ready_green: ColorRgba,
    /// Dark-stage accent highlight derived from [`BentoAccent`].
    pub stage_accent: ColorRgba,
}

impl BentoPalette {
    /// Resolves Apple keynote bento tokens from the active `nativeview-ui` theme polarity + accent.
    pub fn resolve(theme: &Theme, accent_kind: BentoAccent) -> Self {
        let is_dark = theme.polarity.is_dark();
        let stage_accent = match accent_kind {
            BentoAccent::OpticalAmber => ColorRgba::rgb(251, 191, 36),
            BentoAccent::CobaltCyan => ColorRgba::rgb(56, 189, 248),
            BentoAccent::StudioViolet => ColorRgba::rgb(192, 132, 252),
            BentoAccent::EmeraldCore => ColorRgba::rgb(52, 211, 153),
        };

        let (accent, accent_solid, on_accent, secondary) = match (accent_kind, is_dark) {
            (BentoAccent::OpticalAmber, true) => (
                ColorRgba::rgb(251, 191, 36),
                ColorRgba::rgb(245, 158, 11),
                ColorRgba::rgb(10, 8, 4),
                ColorRgba::rgb(56, 189, 248),
            ),
            (BentoAccent::OpticalAmber, false) => (
                ColorRgba::rgb(161, 74, 8),
                ColorRgba::rgb(180, 83, 9),
                ColorRgba::WHITE,
                ColorRgba::rgb(2, 132, 199),
            ),
            (BentoAccent::CobaltCyan, true) => (
                ColorRgba::rgb(56, 189, 248),
                ColorRgba::rgb(14, 165, 233),
                ColorRgba::rgb(6, 12, 18),
                ColorRgba::rgb(129, 140, 248),
            ),
            (BentoAccent::CobaltCyan, false) => (
                ColorRgba::rgb(3, 105, 161),
                ColorRgba::rgb(3, 105, 161),
                ColorRgba::WHITE,
                ColorRgba::rgb(79, 70, 229),
            ),
            (BentoAccent::StudioViolet, true) => (
                ColorRgba::rgb(192, 132, 252),
                ColorRgba::rgb(147, 51, 234),
                ColorRgba::WHITE,
                ColorRgba::rgb(56, 189, 248),
            ),
            (BentoAccent::StudioViolet, false) => (
                ColorRgba::rgb(126, 34, 206),
                ColorRgba::rgb(126, 34, 206),
                ColorRgba::WHITE,
                ColorRgba::rgb(2, 132, 199),
            ),
            (BentoAccent::EmeraldCore, true) => (
                ColorRgba::rgb(52, 211, 153),
                ColorRgba::rgb(16, 185, 129),
                ColorRgba::rgb(4, 18, 12),
                ColorRgba::rgb(56, 189, 248),
            ),
            (BentoAccent::EmeraldCore, false) => (
                ColorRgba::rgb(4, 120, 87),
                ColorRgba::rgb(4, 120, 87),
                ColorRgba::WHITE,
                ColorRgba::rgb(2, 132, 199),
            ),
        };

        if is_dark {
            // Apple AirPods Pro 2 / iPhone 15 Pro dark mosaic: pitch-black tiles on #141416 grid.
            Self {
                is_dark: true,
                canvas: ColorRgba::rgb(20, 20, 23),
                tile_top: ColorRgba::rgb(4, 4, 6),
                tile_bottom: ColorRgba::rgb(0, 0, 2),
                chip_bg: ColorRgba::rgba(255, 255, 255, 16),
                border: ColorRgba::rgba(255, 255, 255, 18),
                border_subtle: ColorRgba::rgba(255, 255, 255, 12),
                ink: ColorRgba::rgb(245, 245, 247),
                ink_muted: ColorRgba::rgb(161, 161, 170),
                ink_subtle: ColorRgba::rgb(138, 138, 148),
                accent,
                accent_solid,
                on_accent,
                accent_soft: with_alpha(accent_solid, 32),
                accent_border: with_alpha(accent, 92),
                secondary,
                secondary_soft: with_alpha(secondary, 28),
                live_red: ColorRgba::rgb(255, 69, 58),
                ready_green: ColorRgba::rgb(48, 209, 88),
                stage_accent,
            }
        } else {
            // Apple iPhone 16e / iPhone Camera light mosaic: molded sculpted pockets on pure white.
            Self {
                is_dark: false,
                canvas: ColorRgba::rgb(255, 255, 255),
                tile_top: ColorRgba::rgb(245, 245, 248),
                tile_bottom: ColorRgba::rgb(236, 236, 241),
                chip_bg: ColorRgba::rgba(15, 23, 42, 11),
                border: ColorRgba::rgba(15, 23, 42, 12),
                border_subtle: ColorRgba::rgba(15, 23, 42, 14),
                ink: ColorRgba::rgb(29, 29, 31),
                ink_muted: ColorRgba::rgb(81, 81, 88),
                ink_subtle: ColorRgba::rgb(96, 96, 104),
                accent,
                accent_solid,
                on_accent,
                accent_soft: with_alpha(accent_solid, 22),
                accent_border: with_alpha(accent_solid, 70),
                secondary,
                secondary_soft: with_alpha(secondary, 20),
                live_red: ColorRgba::rgb(220, 38, 38),
                ready_green: ColorRgba::rgb(22, 163, 74),
                stage_accent,
            }
        }
    }
}

/// Static descriptor for a registered module bento showcase.
#[derive(Debug, Clone, Copy)]
pub struct ModuleBentoSpec {
    /// Module slug matching `packages/modules/<slug>` and `<ModuleBento id="<slug>" />`.
    pub id: &'static str,
    /// Human-readable title for accessibility and metadata.
    pub title: &'static str,
    /// Short description of the module bento.
    pub description: &'static str,
    /// Module accent family for palette & exporter canvas resolution.
    pub accent: BentoAccent,
    /// Logical width (pt) used for standalone `2x` marketing PNG exports.
    pub marketing_width_pt: f32,
}

/// All registered capability module bentos (add new Tier-1/Tier-2 modules here).
pub const MODULE_BENTOS: &[ModuleBentoSpec] = &[ModuleBentoSpec {
    id: "camera",
    title: "nativeview-camera — Apple-Style Camera Feature Bento",
    description: "Apple keynote-style feature mosaic for nativeview-camera: sculptural multi-lens centerpiece, 4K 60fps capture, Apple ProRAW, zero-copy FrameLease, smooth ramp_zoom, OS video effects, manual 3A controls, and 5 OS/web engines plus MemoryCameraBackend.",
    accent: BentoAccent::OpticalAmber,
    marketing_width_pt: 1280.0,
}];

/// Looks up a registered [`ModuleBentoSpec`] by module slug.
pub fn find_module_bento(id: &str) -> Option<&'static ModuleBentoSpec> {
    MODULE_BENTOS.iter().find(|spec| spec.id == id)
}

/// Renders the requested module bento view in the chosen [`BentoMode`].
pub fn render_module_bento(id: &str, mode: BentoMode) -> Option<AnyView> {
    match id {
        "camera" => Some(AnyView::new(camera::CameraBento::new(mode))),
        _ => None,
    }
}

/// Registers every module bento (`bento-<id>`) and guide hero (`bento-hero-<id>`) in
/// [`PlaygroundRegistry`] so `<ModuleBento>` and `<ModuleGuideHero>` hydrate and validate
/// identically to `<LiveDemo>`.
pub fn register_bento_playgrounds(reg: &mut PlaygroundRegistry) {
    for spec in MODULE_BENTOS {
        let id = spec.id;
        reg.register(
            PlaygroundMeta::new(
                format!("{MODULE_BENTO_REGISTRY_PREFIX}{id}"),
                spec.title,
                "",
            )
            .with_description(spec.description),
            move || {
                render_module_bento(id, BentoMode::DocsEmbedded)
                    .unwrap_or_else(|| AnyView::new(nativeview_view::Node::new()))
            },
        );
    }

    for hero in camera::heroes::CAMERA_GUIDE_HEROES {
        let hero_id = hero.id;
        reg.register(
            PlaygroundMeta::new(
                format!("{MODULE_GUIDE_HERO_REGISTRY_PREFIX}{hero_id}"),
                hero.title,
                "",
            )
            .with_description(hero.headline),
            move || AnyView::new(camera::heroes::CameraGuideHero::new(hero_id)),
        );
    }
}
