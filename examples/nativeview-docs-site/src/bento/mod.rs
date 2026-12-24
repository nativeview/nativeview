//! Reusable Apple Keynote-style product bento mosaic kit for capability modules.
//!
//! One shared `nativeview-view` component tree drives:
//! - Live interactive `<ModuleBento id="..." />` sections inside `nativeview.org/docs/modules/*`
//!   (rendered with zero-JS SSR + progressive WASM hydration and automatic light/dark polarity).
//! - High-DPI (`2x` Retina) static dark, light, default, and OpenGraph social PNGs rendered
//!   headlessly through `nativeview-backend-skia` for GitHub READMEs, `crates.io`, `docs.rs`, and
//!   launch posts.

pub mod camera;
pub mod overview;
pub mod primitives;

use nativeview_abi::ColorRgba;
use nativeview_docs::{
    MODULE_BENTO_REGISTRY_PREFIX, PlaygroundMeta,
    PlaygroundRegistry,
};
use nativeview_store::Rgba;
use nativeview_ui::{Theme, with_alpha};
use nativeview_view::{AnyView, define_split_view};

use crate::bento::primitives::TileGlow;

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
    /// Supporting studio accents (indigo/violet & rose) for multi-engine badges.
    pub violet: ColorRgba,
    pub rose: ColorRgba,
    /// Semantic live recording crimson & ready emerald.
    pub live_red: ColorRgba,
    pub ready_green: ColorRgba,
    /// Dark-stage accent highlight derived from [`BentoAccent`].
    pub stage_accent: ColorRgba,
    /// Studio shadow & specular edge bases.
    pub shadow_black: ColorRgba,
    pub highlight_white: ColorRgba,
    pub pocket_shadow: ColorRgba,
    /// Sculpted hardware zoom capsule track and active button fill.
    pub capsule_track: ColorRgba,
    pub capsule_active: ColorRgba,
    /// Machined silicon die gradient & optical glow tokens (`ProRAW` tile).
    pub die_top: ColorRgba,
    pub die_mid: ColorRgba,
    pub die_bottom: ColorRgba,
    pub die_border: ColorRgba,
    pub die_glow: ColorRgba,
    /// Zero-copy `FrameLease` cascading GPU plane tokens.
    pub cascade_front_top: ColorRgba,
    pub cascade_front_mid: ColorRgba,
    pub cascade_front_bottom: ColorRgba,
    pub cascade_front_border: ColorRgba,
    pub cascade_back_top: ColorRgba,
    pub cascade_back_bottom: ColorRgba,
    pub cascade_back_border: ColorRgba,
    /// Active True Tone LED torch halo tokens layered over the SVG camera plateau.
    pub torch_core: ColorRgba,
    pub torch_mid: ColorRgba,
    pub torch_outer: ColorRgba,
    /// Obsidian dark-stage studio tokens for OpenGraph / social launch cards.
    pub stage_bg_center: ColorRgba,
    pub stage_bg_mid: ColorRgba,
    pub stage_bg_edge: ColorRgba,
    pub stage_pocket_center: ColorRgba,
    pub stage_pocket_mid: ColorRgba,
    pub stage_ink: ColorRgba,
    pub stage_ink_muted: ColorRgba,
    pub stage_border: ColorRgba,
    pub stage_chip_bg: ColorRgba,
    pub stage_chip_border: ColorRgba,
}

impl BentoPalette {
    /// Converts a palette [`ColorRgba`] with a custom alpha channel into a `BoxShadow` [`Rgba`].
    #[inline]
    pub const fn shadow(color: ColorRgba, alpha: u8) -> Rgba {
        Rgba::new(color.r, color.g, color.b, alpha)
    }

    /// Resolves the per-tile internal atmospheric wash color and strength for [`TileGlow`].
    pub const fn glow_color(&self, glow: TileGlow) -> Option<(ColorRgba, u8)> {
        match (glow, self.is_dark) {
            (TileGlow::None, _) => None,
            (TileGlow::Amber, true) => Some((ColorRgba::rgb(245, 158, 11), 34)),
            (TileGlow::Amber, false) => Some((ColorRgba::rgb(245, 158, 11), 24)),
            (TileGlow::Cyan, true) => Some((ColorRgba::rgb(56, 189, 248), 32)),
            (TileGlow::Cyan, false) => Some((ColorRgba::rgb(14, 165, 233), 22)),
            (TileGlow::Violet, true) => Some((ColorRgba::rgb(139, 92, 246), 38)),
            (TileGlow::Violet, false) => Some((ColorRgba::rgb(139, 92, 246), 24)),
            (TileGlow::Emerald, true) => Some((ColorRgba::rgb(34, 197, 94), 30)),
            (TileGlow::Emerald, false) => Some((ColorRgba::rgb(34, 197, 94), 22)),
        }
    }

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

        let shared_die_top = ColorRgba::rgb(46, 48, 58);
        let shared_die_mid = ColorRgba::rgb(20, 21, 27);
        let shared_die_bottom = ColorRgba::rgb(12, 13, 17);
        let shared_die_border = ColorRgba::rgba(251, 191, 36, 130);
        let shared_die_glow = ColorRgba::rgb(245, 158, 11);

        let shared_cascade_front_top = ColorRgba::rgba(56, 189, 248, 220);
        let shared_cascade_front_mid = ColorRgba::rgb(20, 48, 84);
        let shared_cascade_front_bottom = ColorRgba::rgb(12, 18, 34);
        let shared_cascade_front_border = ColorRgba::rgba(186, 230, 253, 210);
        let shared_cascade_back_border = ColorRgba::rgb(148, 210, 255);

        let shared_torch_core = ColorRgba::rgba(255, 253, 240, 242);
        let shared_torch_mid = ColorRgba::rgba(253, 224, 132, 175);
        let shared_torch_outer = ColorRgba::rgba(245, 158, 11, 0);

        let stage_bg_center = ColorRgba::rgb(26, 29, 44);
        let stage_bg_mid = ColorRgba::rgb(10, 11, 15);
        let stage_bg_edge = ColorRgba::rgb(2, 2, 4);
        let stage_pocket_center = ColorRgba::rgb(22, 25, 36);
        let stage_pocket_mid = ColorRgba::rgb(8, 9, 13);
        let stage_ink = ColorRgba::rgb(248, 250, 252);
        let stage_ink_muted = ColorRgba::rgb(161, 167, 179);
        let stage_border = ColorRgba::rgba(255, 255, 255, 26);
        let stage_chip_bg = ColorRgba::rgba(255, 255, 255, 18);
        let stage_chip_border = ColorRgba::rgba(255, 255, 255, 30);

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
                violet: ColorRgba::rgb(129, 140, 248),
                rose: ColorRgba::rgb(244, 114, 182),
                live_red: ColorRgba::rgb(255, 69, 58),
                ready_green: ColorRgba::rgb(48, 209, 88),
                stage_accent,
                shadow_black: ColorRgba::BLACK,
                highlight_white: ColorRgba::WHITE,
                pocket_shadow: ColorRgba::rgb(15, 23, 42),
                capsule_track: ColorRgba::rgb(24, 25, 30),
                capsule_active: ColorRgba::rgb(46, 48, 56),
                die_top: shared_die_top,
                die_mid: shared_die_mid,
                die_bottom: shared_die_bottom,
                die_border: shared_die_border,
                die_glow: shared_die_glow,
                cascade_front_top: shared_cascade_front_top,
                cascade_front_mid: shared_cascade_front_mid,
                cascade_front_bottom: shared_cascade_front_bottom,
                cascade_front_border: shared_cascade_front_border,
                cascade_back_top: ColorRgba::rgb(72, 102, 144),
                cascade_back_bottom: ColorRgba::rgb(32, 46, 72),
                cascade_back_border: shared_cascade_back_border,
                torch_core: shared_torch_core,
                torch_mid: shared_torch_mid,
                torch_outer: shared_torch_outer,
                stage_bg_center,
                stage_bg_mid,
                stage_bg_edge,
                stage_pocket_center,
                stage_pocket_mid,
                stage_ink,
                stage_ink_muted,
                stage_border,
                stage_chip_bg,
                stage_chip_border,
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
                violet: ColorRgba::rgb(99, 102, 241),
                rose: ColorRgba::rgb(219, 39, 119),
                live_red: ColorRgba::rgb(220, 38, 38),
                ready_green: ColorRgba::rgb(22, 163, 74),
                stage_accent,
                shadow_black: ColorRgba::BLACK,
                highlight_white: ColorRgba::WHITE,
                pocket_shadow: ColorRgba::rgb(15, 23, 42),
                capsule_track: ColorRgba::rgba(15, 23, 42, 20),
                capsule_active: ColorRgba::rgb(96, 98, 106),
                die_top: shared_die_top,
                die_mid: shared_die_mid,
                die_bottom: shared_die_bottom,
                die_border: shared_die_border,
                die_glow: shared_die_glow,
                cascade_front_top: shared_cascade_front_top,
                cascade_front_mid: shared_cascade_front_mid,
                cascade_front_bottom: shared_cascade_front_bottom,
                cascade_front_border: shared_cascade_front_border,
                cascade_back_top: ColorRgba::rgb(76, 112, 154),
                cascade_back_bottom: ColorRgba::rgb(28, 48, 82),
                cascade_back_border: shared_cascade_back_border,
                torch_core: shared_torch_core,
                torch_mid: shared_torch_mid,
                torch_outer: shared_torch_outer,
                stage_bg_center,
                stage_bg_mid,
                stage_bg_edge,
                stage_pocket_center,
                stage_pocket_mid,
                stage_ink,
                stage_ink_muted,
                stage_border,
                stage_chip_bg,
                stage_chip_border,
            }
        }
    }
}

/// Linearly blends `tint` into `base` by `amount` (`0.0..=1.0`).
#[inline]
pub fn blend_tint(base: ColorRgba, tint: ColorRgba, amount: f32) -> ColorRgba {
    let t = amount.clamp(0.0, 1.0);
    let mix = |a: u8, b: u8| -> u8 { ((a as f32) * (1.0 - t) + (b as f32) * t).round() as u8 };
    ColorRgba::rgba(
        mix(base.r, tint.r),
        mix(base.g, tint.g),
        mix(base.b, tint.b),
        base.a,
    )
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
}, ModuleBentoSpec {
    id: overview::OVERVIEW_BENTO_ID,
    title: "Native View modules — overview",
    description: "Three featured module showcase tiles — Camera, Motion, and Charts & GPU Canvas — followed by a compact, searchable directory of every module.",
    accent: overview::ACCENT,
    marketing_width_pt: 1280.0,
}];

/// Looks up a registered [`ModuleBentoSpec`] by module slug.
pub fn find_module_bento(id: &str) -> Option<&'static ModuleBentoSpec> {
    MODULE_BENTOS.iter().find(|spec| spec.id == id)
}

/// Bento whose OpenGraph card represents `public_route`: the module's own bento under
/// `/docs/modules/<slug>/…`, otherwise the overview card for `/docs/modules` and every other
/// module page. `None` outside `/docs/modules`.
pub fn og_bento_for_route(public_route: &str) -> Option<&'static ModuleBentoSpec> {
    let rest = public_route
        .trim_end_matches('/')
        .strip_prefix("/docs/modules")?;
    if !(rest.is_empty() || rest.starts_with('/')) {
        return None;
    }
    let slug = rest.trim_start_matches('/').split('/').next().unwrap_or_default();
    find_module_bento(slug)
        .filter(|spec| spec.id != overview::OVERVIEW_BENTO_ID)
        .or_else(|| find_module_bento(overview::OVERVIEW_BENTO_ID))
}

/// Renders the requested module bento view in the chosen [`BentoMode`].
pub fn render_module_bento(id: &str, mode: BentoMode) -> Option<AnyView> {
    match id {
        "camera" => Some(AnyView::new(camera::CameraBento::new(mode))),
        overview::OVERVIEW_BENTO_ID => {
            Some(AnyView::new(overview::ModulesOverviewBento::new(mode)))
        }
        _ => None,
    }
}

const PG_BENTO_OVERVIEW: u8 = 0;
const PG_BENTO_DIRECTORY: u8 = 1;

define_split_view!(
    pg_bento_split,
    "pg_bento",
    |kind: u8| match kind {
        PG_BENTO_OVERVIEW => AnyView::new(overview::ModulesOverviewBento::new(
            BentoMode::DocsEmbedded
        )),
        PG_BENTO_DIRECTORY => AnyView::new(overview::ModulesDirectory::new()),
        _ => AnyView::new(()),
    },
    setup: |cx| {
        #[cfg(all(target_arch = "wasm32", feature = "web"))]
        nativeview_backend_web::register_lazy_web_systems(cx, "web:pg_bento", |reg| {
            reg.register(nativeview_charts_web::ChartWebSystem)
                .register(nativeview_canvas_web::CanvasWebSystem::new());
        });
        let _ = cx;
    }
);

/// Registers the page-embedded module bentos (`bento-<id>`) in [`PlaygroundRegistry`] so
/// `<ModuleBento>` hydrates and validates identically to `<LiveDemo>`.
#[expect(clippy::expect_used, reason = "the overview is one of the built-in bentos")]
pub fn register_bento_playgrounds(reg: &mut PlaygroundRegistry) {
    // Only the overview mosaic is embedded in a page (`/docs/modules`); the camera bento is a
    // PNG / OpenGraph export.
    let spec = find_module_bento(overview::OVERVIEW_BENTO_ID).expect("overview bento spec");
    reg.register_split(
        PlaygroundMeta::new(
            format!("{MODULE_BENTO_REGISTRY_PREFIX}{}", spec.id),
            spec.title,
            "",
        )
        .with_description(spec.description),
        || pg_bento_split(PG_BENTO_OVERVIEW),
    );

    reg.register_split(
        PlaygroundMeta::new(
            format!("{MODULE_BENTO_REGISTRY_PREFIX}{}", overview::DIRECTORY_BENTO_ID),
            "Module directory",
            "",
        )
        .with_description("Every module by category, with search by name, crate, or capability."),
        || pg_bento_split(PG_BENTO_DIRECTORY),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn og_id(route: &str) -> Option<&'static str> {
        og_bento_for_route(route).map(|spec| spec.id)
    }

    #[test]
    fn og_bento_for_route_prefers_module_bento_and_falls_back_to_overview() {
        assert_eq!(og_id("/docs/modules"), Some("overview"));
        assert_eq!(og_id("/docs/modules/"), Some("overview"));
        assert_eq!(og_id("/docs/modules/camera"), Some("camera"));
        assert_eq!(og_id("/docs/modules/camera/frame-processors/"), Some("camera"));
        assert_eq!(og_id("/docs/modules/motion"), Some("overview"));
        assert_eq!(og_id("/docs/modules/motion/springs"), Some("overview"));
        assert_eq!(og_id("/docs/modules-legacy"), None, "prefix must end at a segment");
        assert_eq!(og_id("/docs/guides/routing"), None);
        assert_eq!(og_id("/"), None);
    }

    #[test]
    fn every_registered_bento_renders_in_every_mode() {
        for spec in MODULE_BENTOS {
            for mode in [BentoMode::DocsEmbedded, BentoMode::MarketingCard, BentoMode::OgSocial] {
                assert!(
                    render_module_bento(spec.id, mode).is_some(),
                    "{} has no {mode:?} view",
                    spec.id
                );
            }
        }
    }
}
