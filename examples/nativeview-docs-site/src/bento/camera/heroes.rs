//! Compact Apple-style `<ModuleGuideHero>` cards for `nativeview-camera` guide pages.
//!
//! Each guide hero shares a `nativeview-motion` `layout_id` (`SharedContentMode::ClipMorph`) with
//! its corresponding tile inside `<ModuleBento id="camera" />`, so clicking any tile on
//! `/docs/modules/camera` smoothly FLIP-morphs into the destination guide header and clicking
//! `"← Camera overview"` morphs cleanly back into the bento grid.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_docs::{
    DocsRoute, navigate_to, try_use_docs_state, try_use_module_bento_transition,
    try_use_module_guide_hero_context,
};
use nativeview_motion::{NodeMotionExt, SharedContentMode, SharedElementConfig};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, FlexWrap};
use nativeview_ui::{link_href_modifier, use_theme, with_alpha, with_subtle_nav_states};
use nativeview_view::{AnyView, AriaProps, Node, Text, View, component};

use crate::bento::BentoPalette;
use crate::bento::camera::ACCENT;
use crate::bento::camera::art::{icon_af_reticle, icon_camera_lens, minimal_exposure_ruler};
use crate::bento::primitives::{TileGlow, apply_tile_surface, bento_svg_reactive};

/// Static descriptor for a `nativeview-camera` guide hero registered under `bento-hero-<id>`.
#[derive(Debug, Clone, Copy)]
pub struct CameraGuideHeroSpec {
    /// MDX `<ModuleGuideHero id="..." />` identifier.
    pub id: &'static str,
    /// Canonical shared-element `layout_id` matching the primary tile on `/docs/modules/camera`.
    pub default_layout_id: &'static str,
    /// Accessible title for the hero region.
    pub title: &'static str,
    /// Short factual headline displayed beside the emblem.
    pub headline: &'static str,
    /// Compact technical chips highlighting real `nativeview-camera` APIs covered by this guide.
    pub chips: &'static [&'static str],
    /// Surface ambient glow matching the source bento tile.
    pub glow: TileGlow,
}

/// All 6 camera guide hero cards matching `<ModuleBento id="camera" />` navigation targets.
pub const CAMERA_GUIDE_HEROES: &[CameraGuideHeroSpec] = &[
    CameraGuideHeroSpec {
        id: "camera-capture",
        default_layout_id: "bento-camera-capture",
        title: "Photo, Video & Snapshots",
        headline: "4K 60fps · ProRAW · DNG · HEIF",
        chips: &["take_photo", "take_snapshot", "start_recording", "DiskSpacePolicy"],
        glow: TileGlow::Violet,
    },
    CameraGuideHeroSpec {
        id: "camera-frames",
        default_layout_id: "bento-camera-frames",
        title: "Zero-Copy Frame Processors",
        headline: "FrameLease · P010 · NV12 · BGRA8",
        chips: &["CameraFrameProcessor", "LatestFrameSlot", "FrameBackpressureGate"],
        glow: TileGlow::Cyan,
    },
    CameraGuideHeroSpec {
        id: "camera-backends",
        default_layout_id: "bento-camera-backends",
        title: "Installation & Permissions",
        headline: "5 OS & Web Engines + MemoryCameraBackend",
        chips: &["AVFoundation", "CameraX", "PipeWire · V4L2", "Media Foundation", "Web"],
        glow: TileGlow::None,
    },
    CameraGuideHeroSpec {
        id: "camera-devices",
        default_layout_id: "bento-camera-devices",
        title: "Devices & Formats",
        headline: "13 · 24 · 48 · 120 mm Multi-Cam Selection",
        chips: &["list_devices", "select_device", "negotiate_format"],
        glow: TileGlow::None,
    },
    CameraGuideHeroSpec {
        id: "camera-preview",
        default_layout_id: "bento-camera-preview",
        title: "Preview & Coordinates",
        headline: "CameraPreviewTable · View ↔ Sensor Mapping",
        chips: &["CameraResizeMode", "CameraMirrorMode", "map_view_point_to_sensor"],
        glow: TileGlow::Amber,
    },
    CameraGuideHeroSpec {
        id: "camera-controls",
        default_layout_id: "bento-camera-controls",
        title: "Controls, 3A & Video Effects",
        headline: "f/1.78 · Smooth Zoom · Center Stage · Portrait",
        chips: &["ramp_zoom", "focus_point", "Manual 3A", "OS Video Effects"],
        glow: TileGlow::Cyan,
    },
];

/// Looks up a [`CameraGuideHeroSpec`] by `<ModuleGuideHero id="..." />`.
pub fn find_camera_guide_hero(id: &str) -> Option<&'static CameraGuideHeroSpec> {
    CAMERA_GUIDE_HEROES.iter().find(|spec| spec.id == id)
}

/// Compact Apple-style guide hero card carrying the shared-element `layout_id` and back link.
#[component]
pub fn CameraGuideHero(hero_id: &'static str) -> impl View {
    let spec = find_camera_guide_hero(hero_id).unwrap_or(&CAMERA_GUIDE_HEROES[0]);
    let docs_state = try_use_docs_state();
    let hero_ctx = try_use_module_guide_hero_context();

    let shared_layout_id = try_use_module_bento_transition()
        .and_then(|tr| tr.active_layout_id_for(spec.id))
        .unwrap_or_else(|| spec.default_layout_id.to_owned());

    let back_route = hero_ctx
        .and_then(|ctx| ctx.back_route)
        .unwrap_or_else(|| {
            docs_state.map_or_else(
                || DocsRoute::new("/docs/modules/camera"),
                |s| s.config().docs_route_for_content("/modules/camera"),
            )
        });

    let back_link = build_back_link(docs_state, back_route);
    let emblem = build_hero_emblem(spec.id);
    let chips: Vec<AnyView> = spec.chips.iter().copied().map(build_api_chip).collect();
    let glow = spec.glow;

    let card = Node::new()
        .test_id(format!("camera-guide-hero-{}", spec.id))
        .style(move || {
            let theme = use_theme();
            let st = TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .flex_col()
                .gap(12.0)
                .padding_xy(18.0, 14.0)
                .radius(20.0)
                .squircle()
                .overflow_clip()
                .position_relative();
            apply_tile_surface(st, ACCENT, glow, &theme)
        })
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(10.0),
                )
                .child(back_link)
                .child(emblem),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(10.0),
                )
                .child(Text(spec.headline).style(move || {
                    let theme = use_theme();
                    let p = BentoPalette::resolve(&theme, ACCENT);
                    TypedStyle::new()
                        .font_size(14.5)
                        .font_weight(700)
                        .letter_spacing(-0.3)
                        .color(p.ink)
                }))
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .flex_wrap(FlexWrap::Wrap)
                                .align_items(FlexAlign::Center)
                                .gap(6.0),
                        )
                        .children(chips),
                ),
        );

    if docs_state.is_some() {
        card.layout_id_with(
            &shared_layout_id,
            SharedElementConfig::new().content(SharedContentMode::ClipMorph),
        )
    } else {
        card
    }
}

fn build_back_link(
    docs_state: Option<nativeview_docs::DocsState>,
    back_route: DocsRoute,
) -> AnyView {
    let base = Node::new()
        .test_id("camera-guide-hero-back")
        .style(move || {
            let theme = use_theme();
            let p = BentoPalette::resolve(&theme, ACCENT);
            with_subtle_nav_states(
                TypedStyle::new()
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .gap(6.0)
                    .padding_xy(10.0, 5.0)
                    .radius(999.0)
                    .bg(p.chip_bg)
                    .border(1.0, p.border),
                &theme,
                false,
            )
        })
        .child(Text("← Camera overview").style(move || {
            let theme = use_theme();
            let p = BentoPalette::resolve(&theme, ACCENT);
            TypedStyle::new()
                .font_size(12.0)
                .font_weight(600)
                .color(p.accent)
        }));

    let node = if let Some(state) = docs_state {
        let href = state.config().resolve_href(back_route.as_str());
        base.aria(AriaProps::new().role(AriaRole::Link).label("Back to Camera overview"))
            .with(link_href_modifier(href))
            .on_press(move |_| navigate_to(state, back_route.clone()))
    } else {
        base
    };
    AnyView::new(node)
}

fn build_api_chip(label: &'static str) -> AnyView {
    AnyView::new(
        Node::new()
            .style(move || {
                let theme = use_theme();
                let p = BentoPalette::resolve(&theme, ACCENT);
                TypedStyle::new()
                    .padding_xy(8.0, 3.0)
                    .radius(999.0)
                    .bg(p.chip_bg)
                    .border(1.0, p.border_subtle)
            })
            .child(Text(label).style(move || {
                let theme = use_theme();
                let p = BentoPalette::resolve(&theme, ACCENT);
                TypedStyle::new()
                    .font_size(11.0)
                    .font_weight(600)
                    .font_family(theme.typography.code.family.css())
                    .color(p.ink_muted)
            })),
    )
}

fn build_hero_emblem(id: &'static str) -> AnyView {
    match id {
        "camera-capture" => AnyView::new(
            Node::new()
                .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(7.0))
                .child(Node::new().style(move || {
                    let theme = use_theme();
                    let p = BentoPalette::resolve(&theme, ACCENT);
                    TypedStyle::new().width_px(7.0).height_px(7.0).radius(999.0).bg(p.live_red)
                }))
                .child(Text("4K 60fps").style(move || {
                    let theme = use_theme();
                    let p = BentoPalette::resolve(&theme, ACCENT);
                    TypedStyle::new().font_size(13.0).font_weight(800).color(p.ink)
                }))
                .child(Text("ProRAW").style(move || {
                    let theme = use_theme();
                    let p = BentoPalette::resolve(&theme, ACCENT);
                    TypedStyle::new().font_size(12.0).font_weight(700).color(p.accent)
                })),
        ),
        "camera-frames" => AnyView::new(
            Node::new()
                .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(4.0))
                .children(vec![
                    AnyView::new(frame_swatch(90)),
                    AnyView::new(frame_swatch(150)),
                    AnyView::new(frame_swatch(225)),
                ]),
        ),
        "camera-backends" => AnyView::new(
            Node::new()
                .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(5.0))
                .children(
                    (0..5usize)
                        .map(|idx| {
                            AnyView::new(Node::new().style(move || {
                                let theme = use_theme();
                                let p = BentoPalette::resolve(&theme, ACCENT);
                                let color = match idx {
                                    0 => p.accent,
                                    1 => p.ready_green,
                                    2 => p.secondary,
                                    3 => theme.status.accent.text,
                                    _ => p.live_red,
                                };
                                TypedStyle::new().width_px(7.0).height_px(7.0).radius(999.0).bg(color)
                            }))
                        })
                        .collect::<Vec<_>>(),
                ),
        ),
        "camera-devices" => AnyView::new(
            Node::new()
                .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(6.0))
                .children(
                    ["13", "24", "48", "120"]
                        .into_iter()
                        .enumerate()
                        .map(|(i, mm)| {
                            AnyView::new(Text(mm).style(move || {
                                let theme = use_theme();
                                let p = BentoPalette::resolve(&theme, ACCENT);
                                TypedStyle::new()
                                    .font_size(12.0)
                                    .font_weight(if i == 1 { 800 } else { 600 })
                                    .color(if i == 1 { p.accent } else { p.ink_muted })
                            }))
                        })
                        .collect::<Vec<_>>(),
                ),
        ),
        "camera-preview" => AnyView::new(
            Node::new()
                .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(8.0))
                .child(bento_svg_reactive((None, Some(20.0)), 20.0, |theme| {
                    let p = BentoPalette::resolve(theme, ACCENT);
                    (icon_camera_lens(), Some(p.accent))
                }))
                .child(bento_svg_reactive((None, Some(22.0)), 20.0, |theme| {
                    let p = BentoPalette::resolve(theme, ACCENT);
                    (icon_af_reticle(), Some(p.secondary))
                })),
        ),
        _ => bento_svg_reactive((None, Some(120.0)), 22.0, |theme| {
            let p = BentoPalette::resolve(theme, ACCENT);
            (minimal_exposure_ruler(&p, 0.50), None)
        }),
    }
}

fn frame_swatch(alpha: u8) -> Node {
    Node::new().style(move || {
        let theme = use_theme();
        let p = BentoPalette::resolve(&theme, ACCENT);
        TypedStyle::new()
            .width_px(18.0)
            .height_px(13.0)
            .radius(4.0)
            .bg(with_alpha(p.secondary, alpha))
            .border(1.0, with_alpha(p.secondary, 180))
    })
}
