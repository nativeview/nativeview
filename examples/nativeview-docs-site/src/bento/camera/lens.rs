//! Sculptural machined multi-element Pro Camera Plateau rendered from compile-time baked
//! Figma-grade `.svg` illustrations (`nativeview_svg_macros::svg_picture!`), with a live
//! reactive True Tone torch halo overlay layered cleanly over the flash optic.

use nativeview_abi::ColorRgba;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_svg::SvgPicture;
use nativeview_svg_macros::svg_picture;
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::{BoxShadow, Display};
use nativeview_ui::use_theme;
use nativeview_view::{AnyView, Node};

use crate::bento::BentoPalette;
use crate::bento::camera::ACCENT;
use crate::bento::primitives::bento_svg;

/// Machined dark-titanium Pro Camera Plateau (`320×276` viewBox with full 3σ grounded drop shadow).
pub const PLATEAU_DARK: SvgPicture =
    svg_picture!("assets/bento/camera/camera-plateau-dark.svg");

/// Machined natural-silver-titanium Pro Camera Plateau (`320×276` viewBox with full 3σ grounded shadow).
pub const PLATEAU_LIGHT: SvgPicture =
    svg_picture!("assets/bento/camera/camera-plateau-light.svg");

const VIEW_W: f32 = 320.0;
const VIEW_H: f32 = 276.0;
const FLASH_CX: f32 = 228.0;
const FLASH_CY: f32 = 68.0;
const FLASH_HALO_D: f32 = 31.0;

/// Renders the compile-time baked Pro Camera Plateau SVG scaled cleanly by `scale`
/// (`0.98` for 1280pt keynote mosaic; `0.72` for docs embed; `1.12` for OG).
///
/// When `force_dark` is `true` (e.g. fixed obsidian OpenGraph stage), renders only
/// [`PLATEAU_DARK`]; otherwise mounts both polarity variants toggled via `Display::Flex` /
/// `Display::None` so 4-polarity zero-JS static SSR, WASM hydration, and Skia exports all show
/// the matching titanium finish with zero DOM rewrites on theme switches.
///
/// When `torch_on` is provided and active, illuminates a warm radial True Tone halo right over
/// the upper-right flash optic.
pub(crate) fn camera_plateau_hardware(
    scale: f32,
    torch_on: Option<LocalSignal<bool>>,
    force_dark: bool,
) -> AnyView {
    let w = VIEW_W * scale;
    let h = VIEW_H * scale;
    let halo_d = FLASH_HALO_D * scale;
    let halo_left = FLASH_CX * scale - halo_d * 0.5;
    let halo_top = FLASH_CY * scale - halo_d * 0.5;

    let mut root = Node::new().style(
        TypedStyle::new()
            .width_px(w)
            .height_px(h)
            .position_relative()
            .flex_shrink(0.0),
    );

    if force_dark {
        root = root.child(bento_svg(PLATEAU_DARK.clone(), w, h, None));
    } else {
        root = root
            .child(
                Node::new()
                    .style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .position_absolute()
                            .inset_top_px(0.0)
                            .inset_left_px(0.0)
                            .width_px(w)
                            .height_px(h)
                            .display(if theme.polarity.is_dark() {
                                Display::Flex
                            } else {
                                Display::None
                            })
                    })
                    .child(bento_svg(PLATEAU_DARK.clone(), w, h, None)),
            )
            .child(
                Node::new()
                    .style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .position_absolute()
                            .inset_top_px(0.0)
                            .inset_left_px(0.0)
                            .width_px(w)
                            .height_px(h)
                            .display(if theme.polarity.is_dark() {
                                Display::None
                            } else {
                                Display::Flex
                            })
                    })
                    .child(bento_svg(PLATEAU_LIGHT.clone(), w, h, None)),
            );
    }

    if let Some(torch_sig) = torch_on {
        root = root.child(Node::new().style(move || {
            let theme = use_theme();
            let p = BentoPalette::resolve(&theme, ACCENT);
            let active = torch_sig.get();
            let mut st = TypedStyle::new()
                .position_absolute()
                .inset_left_px(halo_left)
                .inset_top_px(halo_top)
                .width_px(halo_d)
                .height_px(halo_d)
                .radius(999.0);
            if active {
                st = st
                    .radial_gradient(
                        0.5,
                        0.5,
                        0.55,
                        vec![
                            GradientStop::new(0.0, p.torch_core),
                            GradientStop::new(0.36, p.torch_mid),
                            GradientStop::new(1.0, p.torch_outer),
                        ],
                    )
                    .box_shadows([BoxShadow::new(
                        0.0,
                        0.0,
                        28.0 * scale,
                        BentoPalette::shadow(p.stage_accent, 210),
                    )]);
            } else {
                st = st.bg(ColorRgba::TRANSPARENT);
            }
            st
        }));
    }

    AnyView::new(root)
}
