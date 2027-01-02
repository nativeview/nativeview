//! Color, thickness and offset of underlines in pixels.

use nativeview_engine::StoreBackend;
use nativeview_abi::ColorRgba;
use nativeview_backend_skia::text::CosmicTextEngine;
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{
    register_core_tables, Layout, TextContent, TextDecoration, TextDecorationStyle, Typography, Visual,
};

use super::super::damage_parity::{assert_damage_parity, setup_backend};

const W: u32 = 200;
const H: u32 = 80;

struct Scene {
    store: NodeStore,
    backend: SkiaBackend,
    surface: CpuSkiaSurface,
    text: NodeId,
    scale: f32,
}

/// White "MMMM" on black with a red underline.
fn scene(scale: f32, build: impl FnOnce(&mut nativeview_store::Transaction<'_>, NodeId)) -> Option<Scene> {
    if !CosmicTextEngine::shared().has_system_fonts() {
        return None;
    }
    register_core_tables();
    let (mut backend, surface) = setup_backend(W as f32, H as f32, scale);
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let mut tx = store.tx();
    tx.edit::<Visual>(NodeId::ROOT).background(Rgba::BLACK);
    let text = tx.create();
    tx.edit::<Typography>(text)
        .color(Rgba::WHITE)
        .font_size(20.0)
        .text_decoration(TextDecoration::UNDERLINE)
        .text_decoration_color(Some(Rgba::rgb(255, 0, 0)));
    tx.edit::<TextContent>(text).text("MMMM");
    build(&mut tx, text);
    tx.set_children(NodeId::ROOT, &[text]);
    tx.commit_into(&mut changes);
    backend.commit(&store, &changes).expect("commit");
    Some(Scene { store, backend, surface, text, scale })
}

impl Scene {
    /// The red part of each row of pixels at `x`, from 0 to 1.
    fn red_rows(&mut self, x: u32) -> Vec<f32> {
        let pixels = self.pixels();
        let red = |y| {
            let (r, g, _) = pixels.get_rgb(x, y).expect("a pixel");
            f32::from(r.saturating_sub(g)) / 255.0
        };
        (0..(H as f32 * self.scale) as u32).map(red).collect()
    }

    fn pixels(&mut self) -> PixelBuffer {
        self.surface
            .render_scene_cached_with_plugins(self.backend.scene(), self.scale, ColorRgba::BLACK, None)
            .expect("render");
        let (w, h) = ((W as f32 * self.scale) as u32, (H as f32 * self.scale) as u32);
        let mut pixels = PixelBuffer::new(w, h);
        self.surface.copy_to_pixel_buffer(&mut pixels).expect("pixels");
        pixels
    }
}

fn thickness(rows: &[f32]) -> f32 {
    rows.iter().sum()
}

fn first(rows: &[f32]) -> usize {
    rows.iter().position(|r| *r > 0.1).expect("a red line")
}

#[test]
fn the_thickness_is_that_of_the_style_at_every_density() {
    for scale in [1.0f32, 1.5, 2.0, 3.0] {
        for points in [1.0f32, 2.5, 6.0] {
            let Some(mut s) = scene(scale, |tx, id| {
                tx.edit::<Typography>(id)
                    .text_decoration_thickness(Length::points(points))
                    .text_underline_offset(Length::points(8.0));
            }) else {
                return;
            };
            let painted = thickness(&s.red_rows(20));
            assert!((painted - points * scale).abs() < 0.1, "{points}pt at {scale}: {painted} pixels");
        }
    }
}

/// An underline that crosses the text lies behind its glyphs, a strike-through lies over them.
#[test]
fn glyphs_cover_an_underline_but_not_a_strike_through() {
    for (line, covered) in [(TextDecoration::UNDERLINE, true), (TextDecoration::LINE_THROUGH, false)] {
        let Some(mut s) = scene(2.0, |tx, id| {
            tx.edit::<Typography>(id)
                .text_decoration(line)
                .text_decoration_thickness(Length::points(4.0))
                .text_underline_offset(Length::points(-8.0));
        }) else {
            return;
        };
        let pixels = s.pixels();
        let row = |y| (0..120).map(move |x| (x, y));
        let red = |at: &(u32, u32)| pixels.get_rgb(at.0, at.1).is_some_and(|(r, g, _)| r > 250 && g < 5);
        let white = |at: &(u32, u32)| pixels.get_rgb(at.0, at.1).is_some_and(|(_, g, b)| g > 250 && b > 250);
        let lines: Vec<u32> = (0..2 * H).filter(|&y| row(y).filter(red).count() > 20).collect();
        // 8 pixels, the outer ones only in part where the line does not begin on a whole pixel.
        assert!((7..=8).contains(&lines.len()), "{line:?}: {lines:?}");
        let middle = lines[lines.len() / 2];
        assert_eq!(row(middle).filter(white).count() > 8, covered, "{line:?}");
    }
}

#[test]
fn a_hairline_is_one_pixel_of_the_screen() {
    for scale in [1.0f32, 2.0] {
        for points in [0.0f32, 0.1] {
            let Some(mut s) = scene(scale, |tx, id| {
                tx.edit::<Typography>(id)
                    .text_decoration_thickness(Length::points(points))
                    .text_underline_offset(Length::points(8.0));
            }) else {
                return;
            };
            let painted = thickness(&s.red_rows(20));
            assert!((painted - 1.0).abs() < 0.1, "{points}pt at {scale}: {painted} pixels");
        }
    }
}

#[test]
fn a_double_hairline_keeps_a_gap_at_1x_and_2x() {
    for scale in [1.0f32, 2.0] {
        let Some(mut s) = scene(scale, |tx, id| {
            tx.edit::<Typography>(id)
                .text_decoration_style(TextDecorationStyle::Double)
                .text_decoration_thickness(Length::points(0.0))
                .text_underline_offset(Length::points(8.0));
        }) else {
            return;
        };
        let rows = s.red_rows(20);
        let mut bands: Vec<(usize, usize)> = Vec::new();
        let mut y = 0usize;
        while y < rows.len() {
            if rows[y] <= 0.1 { y += 1; continue; }
            let start = y;
            while y < rows.len() && rows[y] > 0.1 { y += 1; }
            bands.push((start, y));
        }
        assert_eq!(bands.len(), 2, "scale={scale}: expected 2 separated hairline bands, got {bands:?}");
        assert!(bands[1].0 > bands[0].1, "scale={scale}: bands touched/overlapped: {bands:?}");
    }
}

#[test]
fn an_offset_below_the_box_still_paints() {
    let Some(mut near) = scene(1.0, |tx, id| {
        tx.edit::<Typography>(id).text_underline_offset(Length::points(4.0));
    }) else {
        return;
    };
    let mut far = scene(1.0, |tx, id| {
        tx.edit::<Typography>(id).text_underline_offset(Length::points(34.0));
    })
    .expect("fonts");
    assert_eq!(first(&far.red_rows(20)) - first(&near.red_rows(20)), 30);
}

#[test]
fn a_moved_line_leaves_nothing_behind() {
    let Some(mut s) = scene(1.0, |tx, id| {
        tx.edit::<Layout>(id).width(Length::points(100.0));
        tx.edit::<Typography>(id)
            .text_decoration_thickness(Length::points(5.0))
            .text_underline_offset(Length::points(25.0));
    }) else {
        return;
    };
    assert_damage_parity(&mut s.surface, &s.backend, W, H, 1.0, false, "first frame");
    for (style, thickness, offset) in [
        (TextDecorationStyle::Solid, 2.0, 2.0),
        (TextDecorationStyle::Wavy, 6.0, 28.0),
        (TextDecorationStyle::Double, 4.0, 20.0),
        (TextDecorationStyle::Dotted, 1.0, -6.0),
    ] {
        let mut changes = ChangeSet::default();
        let mut tx = s.store.tx();
        tx.edit::<Typography>(s.text)
            .text_decoration_style(style)
            .text_decoration_thickness(Length::points(thickness))
            .text_underline_offset(Length::points(offset));
        tx.commit_into(&mut changes);
        s.backend.commit(&s.store, &changes).expect("commit");
        assert_damage_parity(&mut s.surface, &s.backend, W, H, 1.0, true, &format!("{style:?}"));
    }
}
