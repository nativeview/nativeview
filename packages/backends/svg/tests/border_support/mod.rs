//! One box with per-side borders, exported and rasterized, for the border tests.
#![allow(dead_code)]

use nativeview_abi::SurfaceId;
use nativeview_backend_svg::SvgBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::shape::{BoxShape, BoxShapeRes, DimCoord, PolyVertex, ShapeCmd, ShapeFillRule};
use nativeview_tables::tables::{
    BorderCornerJoin, BorderStyle, BoxBorders, CornerCurve, Direction, EdgeStripe, Layout,
    Position, Transform, Visual,
};

use crate::parity_support::rasterize_svg_rgba;

/// Room around the box, so ink outside of it is seen too.
pub(crate) const PAD: usize = 10;
pub(crate) const WHITE: [Rgba; 4] = [Rgba::WHITE; 4];
pub(crate) const DISTINCT: [Rgba; 4] =
    [Rgba::rgb(255, 0, 0), Rgba::rgb(0, 255, 0), Rgba::rgb(0, 0, 255), Rgba::rgb(255, 255, 0)];

pub(crate) struct Case {
    pub(crate) size: (f32, f32),
    pub(crate) shape: Option<BoxShape>,
    pub(crate) radius: f32,
    pub(crate) curve: CornerCurve,
    pub(crate) widths: [f32; 4],
    pub(crate) colors: [Rgba; 4],
    pub(crate) style: BorderStyle,
    pub(crate) shift: f32,
    pub(crate) origin: (f32, f32),
    /// Scroll the box back into view without changing its layout coordinates.
    pub(crate) scroll: (f32, f32),
    pub(crate) join: BorderCornerJoin,
    pub(crate) stripe: Option<EdgeStripe>,
    pub(crate) is_rtl: bool,
}

pub(crate) struct Shot {
    pub(crate) svg: String,
    pub(crate) w: usize,
    pub(crate) rgba: Vec<u8>,
}

impl Case {
    pub(crate) fn shape(w: f32, h: f32, shape: BoxShape, widths: [f32; 4]) -> Self {
        Self { shape: Some(shape), ..Self::rounded(w, h, 0., widths) }
    }

    /// Build explicitly since the regular-polygon convenience constructor caps at 64.
    pub(crate) fn polygon(count: usize, radius: f32, clockwise: bool) -> Self {
        let shape = BoxShape::polygon((0..count).map(|i| {
            let angle = std::f32::consts::TAU * i as f32 / count as f32;
            let at = |v| DimCoord::frac(0.5 + 0.5 * v);
            let sin = if clockwise { angle.sin() } else { -angle.sin() };
            PolyVertex::new(at(angle.cos()), at(sin)).with_radius(radius)
        }));
        Self::shape(160., 160., shape, [2., 4., 6., 8.]).colors(DISTINCT)
    }

    pub(crate) fn rounded(w: f32, h: f32, radius: f32, widths: [f32; 4]) -> Self {
        Self {
            size: (w, h),
            shape: None,
            radius,
            curve: CornerCurve::Circular,
            widths,
            colors: WHITE,
            style: BorderStyle::Solid,
            shift: 0.,
            origin: (PAD as f32, PAD as f32),
            scroll: (0., 0.),
            join: BorderCornerJoin::FlatClip,
            stripe: None,
            is_rtl: false,
        }
    }

    pub(crate) fn follow_curve(self) -> Self {
        Self { join: BorderCornerJoin::FollowCurve, ..self }
    }

    pub(crate) fn stripe(self, stripe: EdgeStripe) -> Self {
        Self { stripe: Some(stripe), ..self }
    }

    pub(crate) fn rtl(self) -> Self {
        Self { is_rtl: true, ..self }
    }

    pub(crate) fn colors(self, colors: [Rgba; 4]) -> Self {
        Self { colors, ..self }
    }

    pub(crate) fn pixels(&self) -> (usize, usize) {
        (self.size.0.ceil() as usize + 2 * PAD, self.size.1.ceil() as usize + 2 * PAD)
    }

    pub(crate) fn build(&self) -> (NodeStore, ChangeSet) {
        let (w, h) = self.pixels();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(w as f32)).height(Length::points(h as f32));
        let node = tx.create();
        tx.edit::<Layout>(node)
            .position(Position::Absolute)
            .inset_left(Length::points(self.origin.0 + self.scroll.0))
            .inset_top(Length::points(self.origin.1 + self.scroll.1))
            .width(Length::points(self.size.0))
            .height(Length::points(self.size.1))
            .direction(if self.is_rtl { Direction::Rtl } else { Direction::Ltr });
        let mut sides = BoxBorders::EMPTY;
        for i in 0..4 {
            sides.set_side_width(i, self.widths[i]);
            sides.set_side_color(i, self.colors[i]);
            sides.set_side_style(i, self.style);
        }
        if let Some(st) = self.stripe {
            sides.set_stripe(st);
        }
        let shape = self.shape.clone().map(BoxShapeRes);
        tx.edit::<Visual>(node)
            .border_radius(self.radius)
            .corner_curve(self.curve)
            .border_corner_join(self.join)
            .border_shape(shape.as_ref())
            .box_borders(Some(&sides));
        if self.shift != 0. || self.scroll != (0., 0.) {
            tx.edit::<Transform>(node).translate_x(self.shift - self.scroll.0).translate_y(self.shift - self.scroll.1);
        }
        tx.set_children(NodeId::ROOT, &[node]);
        tx.commit_into(&mut changes);
        (store, changes)
    }

    pub(crate) fn prepare(&self, scale_factor: f32) -> (SvgBackend, NodeStore) {
        let (w, h) = self.pixels();
        let (store, changes) = self.build();
        let mut backend = SvgBackend::new();
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport { width: w as f32, height: h as f32, scale_factor },
        );
        backend.commit(&store, &changes).expect("commit");
        (backend, store)
    }

    pub(crate) fn shoot(&self) -> Shot {
        let (w, h) = self.pixels();
        let (mut backend, store) = self.prepare(1.);
        let svg = backend.export_svg(&store);
        assert!(!svg.contains("NaN") && !svg.contains("inf"), "{svg}");
        let rgba = rasterize_svg_rgba(&svg, w as u32, h as u32);
        Shot { svg, w, rgba }
    }
}

impl Shot {
    /// Straight RGBA of the pixel at box coordinates.
    pub(crate) fn at(&self, x: i32, y: i32) -> [u8; 4] {
        let i = ((y + PAD as i32) as usize * self.w + (x + PAD as i32) as usize) * 4;
        [self.rgba[i], self.rgba[i + 1], self.rgba[i + 2], self.rgba[i + 3]]
    }

    pub(crate) fn alpha(&self, x: i32, y: i32) -> u8 {
        self.at(x, y)[3]
    }

    /// Ink in column `x` over `rows`, in pixels.
    pub(crate) fn column(&self, x: i32, rows: core::ops::Range<i32>) -> f32 {
        rows.map(|y| f32::from(self.alpha(x, y)) / 255.).sum()
    }
}

/// A 100×100 L: the upper right quarter is missing.
pub(crate) fn l_shape() -> BoxShape {
    let at = |x: f32, y: f32| (DimCoord::px(x), DimCoord::px(y));
    path(&[at(0., 0.), at(50., 0.), at(50., 50.), at(100., 50.), at(100., 100.), at(0., 100.)], ShapeFillRule::EvenOdd)
}

pub(crate) fn path(points: &[(DimCoord, DimCoord)], rule: ShapeFillRule) -> BoxShape {
    BoxShape::path_with_rule(contour(points), rule)
}

pub(crate) fn contour(points: &[(DimCoord, DimCoord)]) -> Vec<ShapeCmd> {
    let mut cmds: Vec<_> = points.iter().map(|&(x, y)| ShapeCmd::LineTo(x, y)).collect();
    cmds[0] = ShapeCmd::MoveTo(points[0].0, points[0].1);
    cmds.push(ShapeCmd::Close);
    cmds
}

pub(crate) fn alpha_deltas<'a>(a: &'a Shot, b: &'a Shot) -> impl Iterator<Item = u8> + 'a {
    assert_eq!((a.w, a.rgba.len()), (b.w, b.rgba.len()));
    let pairs = a.rgba.as_chunks::<4>().0.iter().zip(b.rgba.as_chunks::<4>().0);
    pairs.map(|(a, b)| a[3].abs_diff(b[3]))
}

/// How far two exports of the same box differ in any pixel.
pub(crate) fn difference(a: &Shot, b: &Shot) -> u8 {
    alpha_deltas(a, b).fold(0, u8::max)
}

pub(crate) fn circle_path(d: i32) -> BoxShape {
    let (r, a, b) = (d / 2, d * 9 / 40, d * 31 / 40);
    BoxShape::from_svg_path(&format!(
        "M{r} 0C{b} 0 {d} {a} {d} {r}S{b} {d} {r} {d}S0 {b} 0 {r}S{a} 0 {r} 0Z"
    ))
}


/// A responsive cubic ring, with enough independent verbs to expose per-edge path replay.
pub(crate) fn cubic_ring(count: usize, radius: f32) -> BoxShape {
    let step = std::f32::consts::TAU / count as f32;
    let offset = 4. / 3. * (step * 0.25).tan();
    let at = |i, tangent| {
        let (s, c) = (i as f32 * step).sin_cos();
        (DimCoord::frac(0.5 + radius * (c - tangent * s)), DimCoord::frac(0.5 + radius * (s + tangent * c)))
    };
    let (x, y) = at(0, 0.);
    let mut cmds = vec![ShapeCmd::MoveTo(x, y)];
    for i in 0..count {
        let (c1x, c1y) = at(i, offset);
        let (c2x, c2y) = at(i + 1, -offset);
        let (x, y) = at((i + 1) % count, 0.);
        cmds.push(ShapeCmd::CubicTo { c1x, c1y, c2x, c2y, x, y });
    }
    cmds.push(ShapeCmd::Close);
    BoxShape::path(cmds)
}

/// Four cubics per contour, 512 contours still below the engine's command cap.
pub(crate) fn nested_rings(count: usize, clockwise: bool) -> BoxShape {
    use std::fmt::Write;
    let mut path = String::new();
    for i in 1..=count {
        let r = 500. * i as f64 / count as f64;
        let k = r * 0.5523;
        let (l, h, a, b) = (500. - r, 500. + r, 500. - k, 500. + k);
        let (x, y, u, v) = if clockwise { (l, h, a, b) } else { (h, l, b, a) };
        write!(path, "M500 {l}C{v} {l} {y} {a} {y} 500C{y} {b} {v} {h} 500 {h}C{u} {h} {x} {b} {x} 500C{x} {a} {u} {l} 500 {l}Z").expect("write path");
    }
    BoxShape::from_svg_path(&path)
}

fn chord_star(n: usize) -> BoxShape {
    let points: Vec<_> = (0..n).map(|i| {
        let angle = std::f64::consts::TAU * i as f64 * (n / 2) as f64 / n as f64;
        let at = |v: f64| DimCoord::px(((500. + 499. * v) * 1000.).round() as f32 / 1000.);
        (at(angle.cos()), at(angle.sin()))
    }).collect();
    path(&points, ShapeFillRule::NonZero)
}

pub(crate) fn dense_pens() -> [(usize, &'static str, Case); 3] {
    [
        (512, "128 CW", nested_rings(128, true)),
        (512, "128 CCW", nested_rings(128, false)),
        (201, "201 chords", chord_star(201)),
    ].map(|(count, name, shape)| {
        let mut case = Case::shape(1000., 1000., shape, [1., 24., 2., 3.]);
        case.origin = (0., 0.);
        (count, name, case)
    })
}

/// Send the same documents to the browser and replace the resvg alpha samples.
pub(crate) fn chrome<'a>(shots: impl Iterator<Item = &'a mut Shot>) {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let shots: Vec<_> = shots.collect();
    let mut chrome = Command::new("node")
        .arg("tests/border_support/chrome.mjs")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("start Chrome test");
    let mut input = chrome.stdin.take().expect("SVG input");
    for (i, shot) in shots.iter().enumerate() {
        if i > 0 {
            input.write_all(&[0]).expect("delimiter");
        }
        input.write_all(shot.svg.as_bytes()).expect("SVG");
    }
    drop(input);
    let output = chrome.wait_with_output().expect("Chrome pixels");
    assert!(output.status.success());
    let mut alpha = output.stdout.into_iter();
    for shot in shots {
        for pixel in shot.rgba.as_chunks_mut::<4>().0 {
            pixel[3] = alpha.next().expect("missing Chrome pixel");
        }
    }
    assert!(alpha.next().is_none());
}
