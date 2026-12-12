//! Compile-time Lucide SVG icons for Kitchen Sink v2 shell chrome and section navigation.

use nativeview_abi::ColorRgba;
use nativeview_style::TypedStyle;
use nativeview_svg::SvgPicture;
use nativeview_svg_macros::svg_picture;
use nativeview_ui::{use_theme, Icon, IconSize, IconSource, Theme};
use nativeview_view::View;

use crate::state::GallerySection;

pub const HOUSE: SvgPicture = svg_picture!("assets/icons/house.svg");
pub const SLIDERS: SvgPicture = svg_picture!("assets/icons/sliders-horizontal.svg");
pub const CIRCLE_CHECK: SvgPicture = svg_picture!("assets/icons/circle-check.svg");
pub const BELL: SvgPicture = svg_picture!("assets/icons/bell.svg");
pub const CODE: SvgPicture = svg_picture!("assets/icons/code.svg");
pub const CAMERA: SvgPicture = svg_picture!("assets/icons/camera.svg");
pub const PENCIL: SvgPicture = svg_picture!("assets/icons/pencil.svg");
pub const FILE_TEXT: SvgPicture = svg_picture!("assets/icons/file-text.svg");
pub const PANEL_LEFT: SvgPicture = svg_picture!("assets/icons/panel-left.svg");
pub const MENU: SvgPicture = svg_picture!("assets/icons/menu.svg");
pub const MONITOR: SvgPicture = svg_picture!("assets/icons/monitor.svg");
pub const SUN: SvgPicture = svg_picture!("assets/icons/sun.svg");
pub const MOON: SvgPicture = svg_picture!("assets/icons/moon.svg");
pub const CHEVRON_RIGHT: SvgPicture = svg_picture!("assets/icons/chevron-right.svg");
pub const CHECK: SvgPicture = svg_picture!("assets/icons/check.svg");

/// Returns the Lucide icon picture for a gallery navigation section.
pub const fn section_icon(section: GallerySection) -> SvgPicture {
    match section {
        GallerySection::Overview => HOUSE,
        GallerySection::Forms => SLIDERS,
        GallerySection::Selection => CIRCLE_CHECK,
        GallerySection::Overlays => BELL,
        GallerySection::Layout => CODE,
        GallerySection::Motion => CAMERA,
        GallerySection::Vector => PENCIL,
        GallerySection::Markdown => FILE_TEXT,
    }
}

/// Decorative Lucide vector icon tinted reactively from the active [`Theme`].
pub fn ks_icon(
    picture: SvgPicture,
    px: f32,
    color: impl Fn(&Theme) -> ColorRgba + 'static,
) -> impl View {
    Icon::new(IconSource::Picture {
        picture,
        mirror_rtl: false,
    })
    .size(IconSize::Px(px))
    .nv_style(move || {
        let theme = use_theme();
        Some(TypedStyle::new().color(color(&theme)).flex_shrink(0.0))
    })
}
