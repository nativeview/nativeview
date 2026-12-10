//! Apple Keynote-style 12-tile product bento mosaic for `nativeview-camera`.
//!
//! One single `nativeview-view` component powers:
//! - Live interactive navigation mosaic inside `nativeview.org/docs/modules/camera`
//!   (each tile links & navigates directly to its corresponding camera guide page)
//! - Full `1280×736 pt @ 2x` (`2560×1472 px`) dark & light marketing PNGs via Skia
//! - `1200×630 pt @ 2x` (`2400×1260 px`) OpenGraph & social launch card

pub mod art;
pub mod heroes;
pub(crate) mod lens;
mod main_rows;
mod og;
mod top_row;

use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_ui::use_theme;
use nativeview_view::{AnyView, Node, View, component};

use crate::bento::camera::main_rows::{
    build_center_stage_tile, build_centerpiece_lens_tile, build_exposure_ruler_tile,
    build_focal_tower_tile, build_focus_reticle_tile, build_p010_tile, build_portrait_tile,
    build_zoom_capsule_tile,
};
use crate::bento::camera::og::CameraOgSocialCard;
use crate::bento::camera::top_row::{
    build_engines_tile, build_frame_cascade_tile, build_proraw_chip_tile, build_video_4k_tile,
};
use crate::bento::overview::{CAMERA_ENTRY_HERO, adopt_overview_entry};
use crate::bento::primitives::mosaic_grid;
use crate::bento::{BentoAccent, BentoMode, BentoPalette};

pub(crate) const ACCENT: BentoAccent = BentoAccent::OpticalAmber;

/// Interactive lens/zoom presets `(zoom_label, focal_mm, aperture, shutter_iso, ruler_pos)`.
pub(crate) const ZOOM_PRESETS: [(&str, &str, &str, &str, f32); 4] = [
    (".5", "13", "f/2.2", "ISO 80 · 1/160s", 0.24),
    ("1×", "24", "f/1.78", "ISO 64 · 1/250s", 0.50),
    ("2×", "48", "f/1.78", "ISO 100 · 1/320s", 0.68),
    ("5×", "120", "f/2.8", "ISO 200 · 1/500s", 0.84),
];

/// Interactive tap-to-focus presets `(view_x, view_y)` in normalized `[0.0, 1.0]` space.
pub(crate) const FOCUS_PRESETS: [(f32, f32); 3] = [(0.50, 0.44), (0.34, 0.40), (0.64, 0.50)];

/// Computes normalized `[0.0, 1.0]` sensor coordinates for `resolve_preview_transform(90, 0, false, Auto)`
/// + `map_view_point_to_sensor` (`Cover` crop of `1920×1080` onto `390×844`).
#[inline]
pub(crate) fn map_demo_view_to_sensor_norm(vx: f32, vy: f32) -> (f32, f32) {
    let visible_w = (390.0_f32 / 844.0) / (1080.0 / 1920.0);
    let portrait_x = (0.5 - visible_w * 0.5) + vx.clamp(0.0, 1.0) * visible_w;
    let portrait_y = vy.clamp(0.0, 1.0);
    (portrait_y.clamp(0.0, 1.0), (1.0 - portrait_x).clamp(0.0, 1.0))
}

#[derive(Clone, Copy)]
pub(crate) struct CameraSignals {
    pub zoom_idx: LocalSignal<usize>,
    pub focus_idx: LocalSignal<usize>,
    pub torch_on: LocalSignal<bool>,
    pub center_stage: LocalSignal<bool>,
    pub portrait_on: LocalSignal<bool>,
}

/// Interactive & static Apple Keynote 12-tile mosaic for `nativeview-camera`.
#[component]
pub fn CameraBento(mode: BentoMode) -> impl View {
    if mode == BentoMode::OgSocial {
        return AnyView::new(CameraOgSocialCard::new());
    }

    let sig = CameraSignals {
        zoom_idx: LocalSignal::new(1usize),
        focus_idx: LocalSignal::new(0usize),
        torch_on: LocalSignal::new(false),
        center_stage: LocalSignal::new(true),
        portrait_on: LocalSignal::new(true),
    };

    let is_marketing = mode == BentoMode::MarketingCard;
    let gap = if is_marketing { 12.0 } else { 9.0 };
    let radius = if is_marketing { 26.0 } else { 20.0 };
    let pad = if is_marketing { 16.0 } else { 11.0 };

    // 12-column × 6-row Apple keynote mosaic proportions (~16:9 widescreen).
    let row_heights = if is_marketing {
        vec![92.0, 92.0, 114.0, 108.0, 108.0, 134.0]
    } else {
        vec![70.0, 70.0, 88.0, 84.0, 84.0, 106.0]
    };

    let grid = mosaic_grid(
        "camera-bento-grid",
        row_heights,
        gap,
        vec![
            AnyView::new(build_video_4k_tile(is_marketing, pad, radius)),
            AnyView::new(build_proraw_chip_tile(is_marketing, pad, radius)),
            AnyView::new(build_frame_cascade_tile(is_marketing, pad, radius)),
            AnyView::new(build_engines_tile(is_marketing, pad, radius)),
            AnyView::new(build_focal_tower_tile(sig, is_marketing, pad, radius)),
            AnyView::new(build_centerpiece_lens_tile(sig, is_marketing, pad, radius)),
            AnyView::new(build_zoom_capsule_tile(sig, is_marketing, pad, radius)),
            AnyView::new(build_center_stage_tile(sig, is_marketing, pad, radius)),
            AnyView::new(build_portrait_tile(sig, is_marketing, pad, radius)),
            AnyView::new(build_p010_tile(is_marketing, pad, radius)),
            AnyView::new(build_exposure_ruler_tile(sig, is_marketing, pad, radius)),
            AnyView::new(build_focus_reticle_tile(sig, is_marketing, pad, radius)),
        ],
    );

    let root = Node::new()
        .test_id(if is_marketing {
            "camera-bento-marketing"
        } else {
            "camera-bento-root"
        });
    let root = if is_marketing {
        root
    } else {
        adopt_overview_entry(root, CAMERA_ENTRY_HERO)
    };
    AnyView::new(
        root
            .style(move || {
                let theme = use_theme();
                let p = BentoPalette::resolve(&theme, ACCENT);
                let mut st = TypedStyle::new()
                    .width_pct(100.0)
                    .flex_col()
                    .bg(p.canvas)
                    .padding(if is_marketing { 14.0 } else { 10.0 });
                if !is_marketing {
                    st = st.radius(24.0).squircle();
                }
                st
            })
            .child(grid),
    )
}
