//! Checked-in SVG goldens (`tests/goldens/*.png`, `assert_golden!`, blessed via
//! `NV_UPDATE_GOLDENS=1`): `SvgSkiaSystem` vector pictures replayed through the renderer's
//! plugin picture cache at 1x and 2x ([INV:plugins-native-skia]).
//!
//! The icons are integer-aligned rectilinear paths with integer `xMidYMid meet` transforms at both
//! scales, so no pixel has fractional coverage and the references hold on every OS.

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_golden::{GoldenDiffConfig, RgbaImage, assert_golden};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_svg::{Svg, SvgPicture};
use nativeview_svg_skia::SvgSkiaSystem;
use nativeview_tables::tables::{FlexDirection, Layout, Visual};

const W: f32 = 80.0;
const H: f32 = 32.0;
/// A 24x24 frame (outer square clockwise, inner square counter-clockwise: a `nonzero` hole).
const FRAME: &str = "M0 0 H24 V24 H0 Z M6 6 V18 H18 V6 Z";

fn render(scale: f32) -> RgbaImage {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(W))
            .height(Length::points(H))
            .flex_direction(FlexDirection::Row);
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(15, 23, 42));
        let icon = tx.create();
        let wide = tx.create();
        tx.set_children(NodeId::ROOT, &[icon, wide]);
        // A 24x24 icon at (4, 4) and a 48x24 box whose meet transform centers the icon at x + 12.
        for (node, width, left, tint) in [
            (icon, 24.0, 4.0, Rgba::rgb(239, 68, 68)),
            (wide, 48.0, 4.0, Rgba::rgb(59, 130, 246)),
        ] {
            tx.edit::<Layout>(node)
                .width(Length::points(width))
                .height(Length::points(24.0))
                .margin_left(Length::points(left))
                .margin_top(Length::points(4.0));
            tx.edit::<Svg>(node)
                .picture(Some(&SvgPicture::from_paths(24.0, 24.0, &[FRAME])))
                .tint(Some(tint));
        }
        tx.commit_into(&mut changes);
    }
    let mut backend = SkiaBackend::new();
    backend.register_table_system(SvgSkiaSystem);
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: W,
            height: H,
            scale_factor: scale,
        },
    );
    backend.commit(&store, &changes).expect("commit");

    let (pw, ph) = ((W * scale) as u32, (H * scale) as u32);
    let mut surface = CpuSkiaSurface::new(pw, ph).expect("cpu surface");
    let (scene, registry) = backend.scene_paint_parts();
    surface
        .render_scene_cached_with_plugins(scene, scale, ColorRgba::BLACK, Some((&store, registry)))
        .expect("render");
    let mut buf = PixelBuffer::new(pw, ph);
    surface.copy_to_pixel_buffer(&mut buf).expect("readback");
    let mut colors: Vec<u32> = buf.pixels().to_vec();
    colors.sort_unstable();
    colors.dedup();
    assert_eq!(
        colors.len(),
        3,
        "@{scale}x anti-aliased pixels crept in: {colors:?}"
    );
    RgbaImage::from_rgba(pw, ph, buf.to_rgba8()).expect("tight RGBA")
}

#[test]
fn svg_frames_match_goldens_at_1x() {
    let buf = render(1.0);
    // Ring pixels carry the tint, the `nonzero` hole shows the backdrop.
    assert_eq!(buf.pixel(6, 6), Some([239, 68, 68, 255]));
    assert_eq!(buf.pixel(16, 16), Some([15, 23, 42, 255]));
    assert_golden!(
        "svg_frames_80x32",
        buf.view(),
        GoldenDiffConfig::cross_os_perceptual()
    );
}

#[test]
fn svg_frames_match_goldens_at_2x() {
    let buf = render(2.0);
    assert_eq!(buf.pixel(12, 12), Some([239, 68, 68, 255]));
    assert_eq!(buf.pixel(32, 32), Some([15, 23, 42, 255]));
    assert_golden!(
        "svg_frames_160x64",
        buf.view(),
        GoldenDiffConfig::cross_os_perceptual()
    );
}
