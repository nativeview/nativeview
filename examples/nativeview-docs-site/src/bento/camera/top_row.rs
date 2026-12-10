//! Top row Apple Keynote tiles (Tiles 1–4): `4K 60` video, machined `ProRAW` die,
//! cascading `FrameLease` planes, and `5 OS & Web Engines + CI`.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_docs::{
    DocsRoute, navigate_to, try_use_docs_state, try_use_module_bento_transition,
};
use nativeview_motion::{NodeMotionExt, SharedContentMode, SharedElementConfig};
use nativeview_style::TypedStyle;
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::{AriaRole, BoxShadow};
use nativeview_ui::{link_href_modifier, use_theme, with_alpha};
use nativeview_view::{AnyView, AriaProps, Node, Text};

use crate::bento::BentoPalette;
use crate::bento::camera::ACCENT;
use crate::bento::camera::art::icon_camera_lens;
use crate::bento::primitives::{
    TileGlow, bento_svg_reactive, blend_tint, mosaic_label, mosaic_sublabel, mosaic_tile,
};

/// Attaches docs SPA navigation, semantic `<a href>`, and `nativeview-motion` shared-element
/// projection (`SharedContentMode::ClipMorph`) onto a bento tile when mounted in docs.
///
/// Static Skia PNG exports (`is_marketing == true` or no enclosing `DocsState`) stay pure and
/// deterministic without links or motion projection rows.
pub(super) fn with_docs_nav(
    node: Node,
    is_marketing: bool,
    route: &'static str,
    label: &'static str,
    hero_id: &'static str,
    shared_layout_id: &'static str,
) -> Node {
    if is_marketing {
        return node;
    }
    if let Some(state) = try_use_docs_state() {
        let transition = try_use_module_bento_transition();
        let href = state.config().resolve_href(route);
        node.aria(AriaProps::new().role(AriaRole::Link).label(label))
            .with(link_href_modifier(href))
            .layout_id_with(
                shared_layout_id,
                SharedElementConfig::new().content(SharedContentMode::ClipMorph),
            )
            .on_press(move |_| {
                if let Some(tr) = transition {
                    tr.record_click(hero_id, shared_layout_id);
                }
                navigate_to(state, DocsRoute::new(route));
            })
    } else {
        node
    }
}

/// Tile 1 (`col 1..4, row 1..3`): Sculptural `4K 60` video recording monument.
pub(super) fn build_video_4k_tile(is_marketing: bool, pad: f32, radius: f32) -> Node {
    let tile = mosaic_tile(
        "camera-bento-4k",
        ACCENT,
        TileGlow::None,
        (1, 4),
        (1, 3),
        pad,
        radius,
        vec![
            AnyView::new(
                Node::new()
                    .style(
                        TypedStyle::new()
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .gap(6.0),
                    )
                    .child(Node::new().style(move || {
                        let theme = use_theme();
                        let p = BentoPalette::resolve(&theme, ACCENT);
                        TypedStyle::new()
                            .width_px(7.0)
                            .height_px(7.0)
                            .radius(999.0)
                            .bg(p.live_red)
                    }))
                    .child(Text("REC · PAUSE · RESUME").style(move || {
                        let theme = use_theme();
                        let p = BentoPalette::resolve(&theme, ACCENT);
                        TypedStyle::new()
                            .font_size(if is_marketing { 9.5 } else { 8.5 })
                            .font_weight(700)
                            .letter_spacing(1.1)
                            .color(p.ink_muted)
                    })),
            ),
            AnyView::new(
                Node::new()
                    .style(
                        TypedStyle::new()
                            .flex_row()
                            .align_items(FlexAlign::Baseline)
                            .justify_content(FlexJustify::Center)
                            .gap(6.0),
                    )
                    .child(Text("4K").style(move || {
                        let theme = use_theme();
                        let p = BentoPalette::resolve(&theme, ACCENT);
                        TypedStyle::new()
                            .font_size(if is_marketing { 62.0 } else { 42.0 })
                            .font_weight(800)
                            .letter_spacing(-2.4)
                            .line_height_ratio(0.95)
                            .color(p.ink)
                    }))
                    .child(Text("60fps").style(move || {
                        let theme = use_theme();
                        let p = BentoPalette::resolve(&theme, ACCENT);
                        TypedStyle::new()
                            .font_size(if is_marketing { 24.0 } else { 17.0 })
                            .font_weight(700)
                            .letter_spacing(-0.6)
                            .color(p.accent)
                    })),
            ),
            mosaic_sublabel(
                "DiskSpacePolicy video",
                if is_marketing { 12.0 } else { 10.5 },
                ACCENT,
            ),
        ],
    );
    with_docs_nav(
        tile,
        is_marketing,
        "/docs/modules/camera/capture-photo-and-video",
        "Photo, Snapshot and Video Capture guide",
        "camera-capture",
        "bento-camera-capture",
    )
}

/// Tile 2 (`col 4..7, row 1..3`): Apple Silicon `A18 / H2`-inspired machined `ProRAW` die.
pub(super) fn build_proraw_chip_tile(is_marketing: bool, pad: f32, radius: f32) -> Node {
    let die_sz = if is_marketing { 96.0 } else { 70.0 };
    let die = AnyView::new(
        Node::new()
            .style(move || {
                let theme = use_theme();
                let p = BentoPalette::resolve(&theme, ACCENT);
                TypedStyle::new()
                    .width_px(die_sz)
                    .height_px(die_sz)
                    .radius(if is_marketing { 20.0 } else { 15.0 })
                    .squircle()
                    .flex_col()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::Center)
                    .gap(5.0)
                    .linear_gradient(
                        135.0,
                        vec![
                            GradientStop::new(0.0, p.die_top),
                            GradientStop::new(0.45, p.die_mid),
                            GradientStop::new(1.0, p.die_bottom),
                        ],
                    )
                    .border(1.2, p.die_border)
                    .box_shadows([
                        BoxShadow::new(
                            0.0,
                            0.0,
                            if is_marketing { 30.0 } else { 18.0 },
                            BentoPalette::shadow(p.die_glow, if p.is_dark { 85 } else { 65 }),
                        ),
                        BoxShadow::new(0.0, 10.0, 20.0, BentoPalette::shadow(p.shadow_black, 110)),
                        BoxShadow::new(
                            0.0,
                            1.5,
                            2.0,
                            BentoPalette::shadow(p.highlight_white, 70),
                        )
                        .inset(),
                    ])
            })
            .child(bento_svg_reactive(
                (None, Some(if is_marketing { 22.0 } else { 16.0 })),
                if is_marketing { 22.0 } else { 16.0 },
                |theme| {
                    let p = BentoPalette::resolve(theme, ACCENT);
                    (icon_camera_lens(), Some(p.stage_accent))
                },
            ))
            .child(Text("ProRAW").style(move || {
                let theme = use_theme();
                let p = BentoPalette::resolve(&theme, ACCENT);
                TypedStyle::new()
                    .font_size(if is_marketing { 17.5 } else { 13.0 })
                    .font_weight(800)
                    .letter_spacing(-0.4)
                    .color(p.stage_ink)
            })),
    );

    let tile = mosaic_tile(
        "camera-bento-proraw",
        ACCENT,
        TileGlow::Violet,
        (4, 7),
        (1, 3),
        pad,
        radius,
        vec![
            die,
            mosaic_label(
                "ProRAW · DNG · HEIF",
                if is_marketing { 12.5 } else { 10.5 },
                ACCENT,
            ),
        ],
    );
    with_docs_nav(
        tile,
        is_marketing,
        "/docs/modules/camera/capture-photo-and-video",
        "Apple ProRAW, DNG and HEIF capture guide",
        "camera-capture",
        "bento-camera-proraw",
    )
}

/// Tile 3 (`col 7..10, row 1..3`): `Photonic Engine`-inspired cascading zero-copy `FrameLease` stack.
pub(super) fn build_frame_cascade_tile(is_marketing: bool, pad: f32, radius: f32) -> Node {
    let sc = if is_marketing { 1.0 } else { 0.72 };
    let stack_w = 186.0 * sc;
    let stack_h = 98.0 * sc;
    let card_w = 88.0 * sc;
    let card_h = 62.0 * sc;

    let planes: Vec<AnyView> = (0..5usize)
        .map(|i| {
            let fi = i as f32;
            let left = (10.0 + fi * 21.0) * sc;
            let top = (26.0 - fi * 5.5) * sc;
            let is_front = i == 4;
            AnyView::new(
                Node::new().style(move || {
                    let theme = use_theme();
                    let p = BentoPalette::resolve(&theme, ACCENT);
                    let mut st = TypedStyle::new()
                        .position_absolute()
                        .inset_left_px(left)
                        .inset_top_px(top)
                        .width_px(card_w)
                        .height_px(card_h)
                        .radius(12.0 * sc)
                        .squircle();
                    if is_front {
                        st = st
                            .linear_gradient(
                                135.0,
                                vec![
                                    GradientStop::new(0.0, p.cascade_front_top),
                                    GradientStop::new(0.55, p.cascade_front_mid),
                                    GradientStop::new(1.0, p.cascade_front_bottom),
                                ],
                            )
                            .border(1.4, p.cascade_front_border)
                            .box_shadows([BoxShadow::new(
                                0.0,
                                8.0 * sc,
                                18.0 * sc,
                                BentoPalette::shadow(p.shadow_black, 120),
                            )]);
                    } else {
                        let depth_t = (i as f32) / 3.0;
                        let depth_a = (if p.is_dark { 134 } else { 114 } + i * 24) as u8;
                        let fill =
                            with_alpha(blend_tint(p.cascade_back_bottom, p.cascade_back_top, depth_t), depth_a);
                        st = st
                            .bg(fill)
                            .border(
                                1.0,
                                with_alpha(p.cascade_back_border, 65 + (i as u8) * 20),
                            )
                            .box_shadows([BoxShadow::new(
                                0.0,
                                4.0 * sc,
                                10.0 * sc,
                                BentoPalette::shadow(p.shadow_black, 65),
                            )]);
                    }
                    st
                }),
            )
        })
        .collect();

    let cascade = AnyView::new(
        Node::new()
            .style(
                TypedStyle::new()
                    .width_px(stack_w)
                    .height_px(stack_h)
                    .position_relative(),
            )
            .children(planes),
    );

    let tile = mosaic_tile(
        "camera-bento-frames",
        ACCENT,
        TileGlow::Cyan,
        (7, 10),
        (1, 3),
        pad,
        radius,
        vec![
            cascade,
            mosaic_label(
                "Zero-copy FrameLease",
                if is_marketing { 13.5 } else { 11.0 },
                ACCENT,
            ),
            mosaic_sublabel(
                "GPU planes · LatestFrameSlot",
                if is_marketing { 11.0 } else { 9.5 },
                ACCENT,
            ),
        ],
    );
    with_docs_nav(
        tile,
        is_marketing,
        "/docs/modules/camera/frame-processors",
        "Zero-copy Frame Processors guide",
        "camera-frames",
        "bento-camera-frames",
    )
}

/// Tile 4 (`col 10..13, row 1..3`): 5 OS & Web Camera Engines + `MemoryCameraBackend` CI.
pub(super) fn build_engines_tile(is_marketing: bool, pad: f32, radius: f32) -> Node {
    let engines: [&str; 5] = [
        "AVFoundation",
        "CameraX / 2",
        "PipeWire · V4L2",
        "Media Foundation",
        "getUserMedia",
    ];

    let rows: Vec<AnyView> = engines
        .into_iter()
        .enumerate()
        .map(|(idx, name)| {
            AnyView::new(
                Node::new()
                    .style(move || {
                        let theme = use_theme();
                        let p = BentoPalette::resolve(&theme, ACCENT);
                        TypedStyle::new()
                            .width_pct(100.0)
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .gap(8.0)
                            .padding_xy(10.0, if is_marketing { 4.2 } else { 3.0 })
                            .radius(8.0)
                            .bg(p.chip_bg)
                    })
                    .child(Node::new().style(move || {
                        let theme = use_theme();
                        let p = BentoPalette::resolve(&theme, ACCENT);
                        let dot = match idx {
                            0 => p.stage_accent,
                            1 => p.ready_green,
                            2 => p.secondary,
                            3 => p.violet,
                            _ => p.rose,
                        };
                        TypedStyle::new()
                            .width_px(6.0)
                            .height_px(6.0)
                            .radius(999.0)
                            .bg(dot)
                    }))
                    .child(Text(name).style(move || {
                        let theme = use_theme();
                        let p = BentoPalette::resolve(&theme, ACCENT);
                        TypedStyle::new()
                            .font_size(if is_marketing { 11.0 } else { 9.5 })
                            .font_weight(600)
                            .color(p.ink)
                    })),
            )
        })
        .collect();

    let tile = mosaic_tile(
        "camera-bento-backends",
        ACCENT,
        TileGlow::None,
        (10, 13),
        (1, 3),
        pad,
        radius,
        vec![
            AnyView::new(
                Node::new()
                    .style(TypedStyle::new().width_pct(100.0).flex_col().gap(4.0))
                    .children(rows),
            ),
            mosaic_sublabel(
                "+ MemoryCameraBackend CI",
                if is_marketing { 10.5 } else { 9.0 },
                ACCENT,
            ),
        ],
    );
    with_docs_nav(
        tile,
        is_marketing,
        "/docs/modules/camera/getting-started",
        "Installation, Permissions and Platforms guide",
        "camera-backends",
        "bento-camera-backends",
    )
}
