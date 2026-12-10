//! Reusable Apple Keynote mosaic grid, molded/obsidian tile pockets, atmospheric glows,
//! and vector geometry helpers shared across all module bentos.

use std::f32::consts::TAU;
use std::num::NonZeroU16;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_docs::{
    DocsRoute, navigate_to, try_use_docs_state, try_use_module_bento_transition,
};
use nativeview_motion::{NodeMotionExt, SharedContentMode, SharedElementConfig};
use nativeview_store::Rgba;
use nativeview_style::TypedStyle;
use nativeview_svg::{Svg, SvgPicture, VectorPathCmd};
use nativeview_tables::layout_ext::{GridTrack, GridTrackPlacement};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::{AriaRole, BoxShadow, Display, Layout, TextAlign, Typography};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{Theme, link_href_modifier, use_theme, with_alpha};
use nativeview_view::{AnyModifier, AnyView, AriaProps, Node, Text, table_effect};

use crate::bento::{BentoAccent, BentoPalette};

/// Subtle per-tile internal atmospheric wash (like Apple's green Battery glow, lilac A18 glow,
/// or sapphire lens reflection).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileGlow {
    /// Clean pure obsidian (dark) / clean molded ceramic (light).
    None,
    /// Warm optical amber / gold radial halo.
    Amber,
    /// Cool sapphire / cyan optical radial halo.
    Cyan,
    /// Subtle Apple Intelligence violet / indigo ambient wash.
    Violet,
    /// Crisp emerald / Face ID green wash.
    Emerald,
}

/// Builds an explicit 12-column × N-row Apple Keynote mosaic grid container.
///
/// On narrow viewports (`< 720pt`), collapses cleanly into a vertical stack so mobile docs remain
/// legible while desktop and `2x` marketing exports keep exact Apple mosaic tessellation.
pub fn mosaic_grid(
    test_id: &'static str,
    row_heights: Vec<f32>,
    gap: f32,
    children: Vec<AnyView>,
) -> Node {
    let cols = vec![GridTrack::minmax_zero_fr(1.0); 12];
    let rows: Vec<GridTrack> = row_heights.into_iter().map(GridTrack::px).collect();
    let mut mobile_patch = RowPatch::new();
    mobile_patch.set(Layout::DISPLAY, Display::Flex);
    let mobile_patch = mobile_patch.flex_col();

    Node::new()
        .test_id(test_id)
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .display(Display::Grid)
                .grid_cols(cols)
                .grid_rows(rows)
                .gap(gap)
                .at(MediaQuery::max_width(719), mobile_patch),
        )
        .children(children)
}

/// Applies the Apple keynote bento tile surface (gradient/glow wash, crisp hairline border, and
/// dark specular edge or light sculpted recessed pocket shadows) onto `st`.
pub fn apply_tile_surface(
    st: TypedStyle,
    accent: BentoAccent,
    glow: TileGlow,
    theme: &Theme,
) -> TypedStyle {
    let p = BentoPalette::resolve(theme, accent);
    let st = match p.glow_color(glow) {
        Some((glow_col, glow_a)) => {
            let tinted_center = blend_tint(p.tile_top, glow_col, (glow_a as f32) / 255.0);
            let mid = blend_tint(p.tile_top, glow_col, (glow_a as f32) / 510.0);
            st.radial_gradient(
                0.5,
                0.46,
                0.95,
                vec![
                    GradientStop::new(0.0, tinted_center),
                    GradientStop::new(0.55, mid),
                    GradientStop::new(1.0, p.tile_bottom),
                ],
            )
        }
        None => st.linear_gradient(
            180.0,
            vec![
                GradientStop::new(0.0, p.tile_top),
                GradientStop::new(1.0, p.tile_bottom),
            ],
        ),
    };

    if p.is_dark {
        st.border(1.0, p.border).box_shadows([
            BoxShadow::new(0.0, 1.0, 0.0, BentoPalette::shadow(p.highlight_white, 18)).inset(),
        ])
    } else {
        // Sculpted recessed pocket shadow (Apple iPhone 16e molded tray aesthetic).
        st.border(1.0, p.border).box_shadows([
            BoxShadow::new(0.0, 10.0, 22.0, BentoPalette::shadow(p.pocket_shadow, 22))
                .spread(-10.0)
                .inset(),
            BoxShadow::new(0.0, -4.0, 12.0, BentoPalette::shadow(p.highlight_white, 235))
                .spread(-4.0)
                .inset(),
            BoxShadow::new(0.0, 1.0, 2.0, BentoPalette::shadow(p.pocket_shadow, 10)),
        ])
    }
}

/// Builds one explicitly placed Apple keynote mosaic tile spanning `col_start..col_end` and
/// `row_start..row_end` (1-based CSS Grid lines).
///
/// - **Dark mode**: pitch-black `#000000` tile with razor-thin `1px` specular edge and optional
///   centered radial ambient light (Apple AirPods Pro 2 / iPhone 15 Pro keynote style).
/// - **Light mode**: sculpted recessed studio pocket (`#F5F5F8 → #ECECF0`) with genuine `inset`
///   box shadows creating soft molded 3D depth (Apple iPhone 16e / iPhone Camera keynote style).
#[allow(clippy::too_many_arguments)]
pub fn mosaic_tile(
    test_id: &'static str,
    accent: BentoAccent,
    glow: TileGlow,
    cols: (i16, i16),
    rows: (i16, i16),
    padding: f32,
    radius: f32,
    children: Vec<AnyView>,
) -> Node {
    let tile_style = move || {
        let theme = use_theme();
        let st = TypedStyle::new()
            .width_pct(100.0)
            .height_pct(100.0)
            .min_width_px(0.0)
            .min_height_px(0.0)
            .grid_column(GridTrackPlacement::range(cols.0, cols.1))
            .grid_row(GridTrackPlacement::range(rows.0, rows.1))
            .flex_col()
            .align_items(FlexAlign::Center)
            .justify_content(FlexJustify::Center)
            .gap(8.0)
            .padding(padding)
            .radius(radius)
            .squircle()
            .overflow_clip()
            .position_relative();
        apply_tile_surface(st, accent, glow, &theme)
    };

    Node::new()
        .test_id(test_id)
        .style(tile_style)
        .children(children)
}

/// Attaches docs SPA navigation, semantic `<a href>`, and `nativeview-motion` shared-element
/// projection (`SharedContentMode::ClipMorph`) onto a bento tile when mounted in docs.
///
/// `hero_id` names the destination that adopts `shared_layout_id` through
/// [`nativeview_docs::ModuleBentoTransition`]. Static Skia PNG exports (`is_marketing == true` or
/// no enclosing `DocsState`) stay pure and deterministic without links or motion projection rows.
pub fn with_docs_nav(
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
    let Some(state) = try_use_docs_state() else {
        return node;
    };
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
}

/// Clamps a text subtree to `lines` lines (inherited `Typography::max_lines`; CSS `line-clamp`
/// on web, paragraph ellipsis on Skia).
pub fn line_clamp(lines: u16) -> AnyModifier {
    AnyModifier::new(table_effect(
        move || (),
        move |tx, node, ()| {
            tx.edit::<Typography>(node).max_lines(NonZeroU16::new(lines));
        },
    ))
}

/// Centered crisp Apple keynote tile label (2–4 words max, zero paragraphs).
pub fn mosaic_label(text: &'static str, size: f32, accent: BentoAccent) -> AnyView {
    AnyView::new(Text(text).style(move || {
        let theme = use_theme();
        let p = BentoPalette::resolve(&theme, accent);
        TypedStyle::new()
            .font_size(size)
            .font_weight(600)
            .letter_spacing(-0.2)
            .text_align(TextAlign::Center)
            .color(p.ink)
    }))
}

/// Centered subtle secondary micro-caption beneath a keynote tile label.
pub fn mosaic_sublabel(text: &'static str, size: f32, accent: BentoAccent) -> AnyView {
    AnyView::new(Text(text).style(move || {
        let theme = use_theme();
        let p = BentoPalette::resolve(&theme, accent);
        TypedStyle::new()
            .font_size(size)
            .font_weight(500)
            .text_align(TextAlign::Center)
            .color(p.ink_muted)
    }))
}

/// Renders an [`SvgPicture`] natively via the `nv.svg` table (100% SSR + WASM + Skia parity).
pub fn bento_svg(picture: SvgPicture, w: f32, h: f32, tint: Option<ColorRgba>) -> AnyView {
    let tint_rgba = tint.map(|c| Rgba::new(c.r, c.g, c.b, c.a));
    AnyView::new(
        Node::new()
            .with(table_effect(
                move || (),
                move |tx, node, ()| {
                    tx.edit::<Svg>(node).picture(Some(&picture)).tint(tint_rgba);
                },
            ))
            .style(
                TypedStyle::new()
                    .width_px(w)
                    .height_px(h)
                    .flex_shrink(0.0),
            ),
    )
}

/// Renders a reactive [`SvgPicture`] whose vector geometry or tint responds to signals/theme.
pub fn bento_svg_reactive<F>(
    w_pct_or_px: (Option<f32>, Option<f32>),
    height_px: f32,
    build: F,
) -> AnyView
where
    F: Fn(&Theme) -> (SvgPicture, Option<ColorRgba>) + 'static,
{
    let (w_pct, w_px) = w_pct_or_px;
    let mut style = TypedStyle::new().height_px(height_px).flex_shrink(0.0);
    if let Some(pct) = w_pct {
        style = style.width_pct(pct);
    } else if let Some(px) = w_px {
        style = style.width_px(px);
    }
    AnyView::new(
        Node::new()
            .with(table_effect(
                move || {
                    let theme = use_theme();
                    build(&theme)
                },
                move |tx, node, (pic, tint)| {
                    let tint_rgba = tint.map(|c| Rgba::new(c.r, c.g, c.b, c.a));
                    tx.edit::<Svg>(node).picture(Some(pic)).tint(tint_rgba);
                },
            ))
            .style(style),
    )
}

/// Compact pill chip for OG/social metadata rows.
pub fn bento_chip(
    label: &'static str,
    accent: BentoAccent,
    highlighted: bool,
    on_dark_stage: bool,
) -> AnyView {
    AnyView::new(
        Node::new()
            .style(move || {
                let theme = use_theme();
                let p = BentoPalette::resolve(&theme, accent);
                let (bg, border) = if highlighted {
                    (p.accent_soft, p.accent_border)
                } else if on_dark_stage {
                    (p.stage_chip_bg, p.stage_chip_border)
                } else {
                    (p.chip_bg, p.border_subtle)
                };
                TypedStyle::new()
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .padding_xy(10.0, 5.0)
                    .radius(999.0)
                    .bg(bg)
                    .border(1.0, border)
            })
            .child(Text(label).style(move || {
                let theme = use_theme();
                let p = BentoPalette::resolve(&theme, accent);
                let fg = if highlighted {
                    if on_dark_stage { p.stage_accent } else { p.accent }
                } else if on_dark_stage {
                    p.stage_ink
                } else {
                    p.ink
                };
                TypedStyle::new()
                    .font_size(11.0)
                    .font_weight(600)
                    .color(fg)
            })),
    )
}

pub use crate::bento::blend_tint;

/// Helper building a closed circle path approximated with 4 cubic Bézier curves.
pub fn circle_cmds(cx: f32, cy: f32, r: f32) -> Vec<VectorPathCmd> {
    const K: f32 = 0.552_284_8;
    let kr = r * K;
    vec![
        VectorPathCmd::MoveTo(cx + r, cy),
        VectorPathCmd::CubicTo(cx + r, cy + kr, cx + kr, cy + r, cx, cy + r),
        VectorPathCmd::CubicTo(cx - kr, cy + r, cx - r, cy + kr, cx - r, cy),
        VectorPathCmd::CubicTo(cx - r, cy - kr, cx - kr, cy - r, cx, cy - r),
        VectorPathCmd::CubicTo(cx + kr, cy - r, cx + r, cy - kr, cx + r, cy),
        VectorPathCmd::Close,
    ]
}

/// Helper building a closed rounded rectangle path.
pub fn rounded_rect_cmds(x: f32, y: f32, w: f32, h: f32, r: f32) -> Vec<VectorPathCmd> {
    let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
    const K: f32 = 0.552_284_8;
    let kr = r * K;
    let x2 = x + w;
    let y2 = y + h;
    vec![
        VectorPathCmd::MoveTo(x + r, y),
        VectorPathCmd::LineTo(x2 - r, y),
        VectorPathCmd::CubicTo(x2 - r + kr, y, x2, y + r - kr, x2, y + r),
        VectorPathCmd::LineTo(x2, y2 - r),
        VectorPathCmd::CubicTo(x2, y2 - r + kr, x2 - r + kr, y2, x2 - r, y2),
        VectorPathCmd::LineTo(x + r, y2),
        VectorPathCmd::CubicTo(x + r - kr, y2, x, y2 - r + kr, x, y2 - r),
        VectorPathCmd::LineTo(x, y + r),
        VectorPathCmd::CubicTo(x, y + r - kr, x + r - kr, y, x + r, y),
        VectorPathCmd::Close,
    ]
}

/// Helper building a single straight line segment.
#[inline]
pub fn line_cmds(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<VectorPathCmd> {
    vec![VectorPathCmd::MoveTo(x0, y0), VectorPathCmd::LineTo(x1, y1)]
}

/// Helper building a crisp regular polygon (e.g. hexagonal aperture blades).
pub fn regular_polygon_cmds(cx: f32, cy: f32, r: f32, sides: usize, rot_deg: f32) -> Vec<VectorPathCmd> {
    let sides = sides.max(3);
    let rot = rot_deg.to_radians();
    let mut cmds = Vec::with_capacity(sides + 2);
    for i in 0..sides {
        let a = rot + TAU * (i as f32) / (sides as f32);
        let px = cx + r * a.cos();
        let py = cy + r * a.sin();
        if i == 0 {
            cmds.push(VectorPathCmd::MoveTo(px, py));
        } else {
            cmds.push(VectorPathCmd::LineTo(px, py));
        }
    }
    cmds.push(VectorPathCmd::Close);
    cmds
}

/// Subtle translucent color helper re-exported for bento artwork modules.
#[inline]
pub fn alpha(color: ColorRgba, a: u8) -> ColorRgba {
    with_alpha(color, a)
}
