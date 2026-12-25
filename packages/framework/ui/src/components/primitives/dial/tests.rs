use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, FrameId, NodeId, SurfaceId};
use nativeview_interop::traits::ReducedMotion;
use nativeview_reactive::Signal;
use nativeview_store::NodeStore;
use nativeview_svg::{Svg, SvgItem, VectorShape};
use nativeview_tables::tables::{Accessibility, Layout, Transform};
use nativeview_tables::TestIdExt;
use nativeview_view::{ReactiveSurface, Text, TraitValueScope};

use super::*;

const RED: ColorRgba = ColorRgba::rgb(255, 0, 0);
const GREEN: ColorRgba = ColorRgba::rgb(0, 200, 0);
const GRAY: ColorRgba = ColorRgba::rgb(200, 200, 200);

fn geometry(shape: DialShape, scale: DialScale) -> DialGeometry {
    DialGeometry { size: 100.0, thickness: 10.0, shape, scale }
}

/// `(stroke color, path length in commands)` of every shape.
fn strokes(shapes: &[VectorShape]) -> Vec<(ColorRgba, usize)> {
    shapes
        .iter()
        .map(|s| (s.effective_colors(None).1.expect("stroked"), s.path.len()))
        .collect()
}

#[test]
fn the_scale_touches_the_box_and_opens_at_the_bottom() {
    let arc = geometry(DialShape::Open, DialScale::Band).arc();
    assert_eq!((arc.center, arc.radius), ((50.0, 50.0), 45.0));
    let (from, to) = (arc.point_at(0.0, 0.0), arc.point_at(1.0, 0.0));
    assert!((from.1 - to.1).abs() < 1e-3 && from.0 < 50.0 && to.0 > 50.0 && from.1 > 50.0, "{from:?} {to:?}");
    let ring = geometry(DialShape::Ring, DialScale::Band).arc();
    let top = ring.point_at(0.0, 0.0);
    assert!(ring.is_closed() && (top.0 - 50.0).abs() < 1e-3 && (top.1 - 5.0).abs() < 1e-3);
}

#[test]
fn a_fill_without_length_draws_nothing_and_runs_both_ways() {
    let g = geometry(DialShape::Open, DialScale::Band);
    let red = DialPaint::Solid(RED);
    assert!(g.fill(&red, 0.0, 0.0).is_empty() && g.fill(&red, 0.5, 0.5).is_empty());
    assert!(g.fill(&DialPaint::None, 0.0, 0.7).is_empty());
    let back = g.fill(&red, 0.8, 0.2);
    assert_eq!(back.len(), 1);
    let start = g.arc().point_at(0.8, 0.0);
    assert_eq!(back[0].path[0], nativeview_svg::VectorPathCmd::MoveTo(start.0, start.1));
}

#[test]
fn the_gap_is_cut_out_of_the_scale_and_the_dot_lies_in_it() {
    let g = geometry(DialShape::Open, DialScale::Band);
    let dot = DialGap { at: 0.5, radius: 8.5, dot_paint: Some(RED.into()) };
    let picture = g.picture(g.track(&GRAY.into()), Some(dot));
    let items = picture.items();
    let [SvgItem::Clip { path, children, .. }, SvgItem::Shape(shape)] = &items[..] else { panic!("{items:?}") };
    assert_eq!(children.len(), 1);
    assert!(path.len() > 6, "box and circle");
    assert_eq!(shape.effective_colors(None).1, Some(RED));
    // Without a scale only the dot is left, without a marker only the scale.
    assert_eq!(g.picture(Vec::new(), Some(dot)).shape_count(), 1);
    assert_eq!(g.picture(g.track(&GRAY.into()), None), SvgPicture::new((0.0, 0.0, 100.0, 100.0), g.track(&GRAY.into())));
}

fn lit(g: DialGeometry, value: f32) -> usize {
    strokes(&g.fill(&GREEN.into(), 0.0, value)).iter().map(|s| s.1 / 2).sum()
}

#[test]
fn an_open_scale_lights_the_marks_up_to_the_value() {
    let g = geometry(DialShape::Open, DialScale::Dots(5));
    assert_eq!(strokes(&g.track(&GRAY.into())), [(GRAY, 10)], "five dots in one shape");
    let counts = [0.0, 0.1, 0.25, 0.49, 0.5, 1.0].map(|v| lit(g, v));
    assert_eq!(counts, [0, 1, 2, 2, 3, 5]);
    let two = DialPaint::Gradient(vec![GradientStop::new(0.0, RED), GradientStop::new(0.5, RED), GradientStop::new(0.5, GREEN)]);
    assert_eq!(strokes(&g.track(&two)), [(RED, 4), (GREEN, 6)]);
}

#[test]
fn a_ring_of_n_marks_lights_k_marks_at_k_of_n() {
    let g = geometry(DialShape::Ring, DialScale::Dots(60));
    for k in 0..=60 {
        assert_eq!(lit(g, k as f32 / 60.0), k, "{k} of 60");
    }
    assert!(geometry(DialShape::Ring, DialScale::Ticks(0)).track(&RED.into()).is_empty());
}

#[test]
fn degenerate_sizes_draw_nothing_and_invalid_angles_fall_back() {
    for (size, thickness) in [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)] {
        let g = DialGeometry { size, thickness, shape: DialShape::Ring, scale: DialScale::Band };
        assert!(g.track(&RED.into()).is_empty(), "{size} {thickness}");
        assert!(g.fill(&RED.into(), 0.0, 1.0).is_empty());
        assert_eq!(g.picture(Vec::new(), Some(DialGap { at: 0.5, radius: 8.5, dot_paint: Some(RED.into()) })).shape_count(), 0);
    }
    let odd = geometry(DialShape::Arc { start_rad: f32::NAN, sweep_rad: 1.0 }, DialScale::Band);
    assert_eq!(odd.arc(), geometry(DialShape::Open, DialScale::Band).arc());
}

struct Mounted {
    surface: ReactiveSurface,
    value: Option<Signal<f32>>,
    frame: u64,
    now_ms: u64,
}

impl Mounted {
    fn new<V: View + 'static>(reduced: bool, initial: f32, dial: impl FnOnce(Signal<f32>) -> V + 'static) -> Self {
        let out: Rc<Cell<Option<Signal<f32>>>> = Rc::default();
        let cap = Rc::clone(&out);
        let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let value = Signal::new(initial);
            cap.set(Some(value));
            TraitValueScope::<ReducedMotion, _>::new(reduced, dial(value))
        });
        let mut m = Self { surface, value: None, frame: 0, now_ms: 0 };
        m.reconcile();
        m.value = out.get();
        m
    }

    fn reconcile(&mut self) {
        self.frame += 1;
        let _ = self.surface.reconcile(FrameId(self.frame));
    }

    fn set(&mut self, v: f32) {
        let value = self.value.expect("mounted");
        self.surface.in_root_scope(|| value.set(v));
        self.reconcile();
    }

    fn store(&self) -> &NodeStore {
        self.surface.store()
    }

    fn dial(&self) -> NodeId {
        self.store().get_by_test_id("dial").expect("dial")
    }

    /// The value layer's words: they change exactly when the drawing does.
    fn drawing(&self) -> Vec<u32> {
        let layer = self.store().children(self.dial())[1];
        let row = self.store().try_row::<Svg>(layer).expect("svg");
        self.store().resource::<SvgPicture>(row.picture()).expect("picture").words().to_vec()
    }

    /// One 60 Hz frame of the surface's clock.
    fn step(&mut self) {
        self.now_ms += 16;
        self.surface.tick(self.now_ms);
        self.reconcile();
    }

    /// Runs frames until the surface asks for no more; returns the distinct drawings seen.
    fn settle(&mut self) -> Vec<Vec<u32>> {
        let mut seen = vec![self.drawing()];
        for _ in 0..2_000 {
            if self.surface.tick_demand(self.now_ms) == nativeview_engine::ext::frame::TickDemand::Idle {
                return seen;
            }
            self.step();
            let now = self.drawing();
            if seen.last() != Some(&now) {
                seen.push(now);
            }
        }
        panic!("never settled");
    }
}

fn simple(value: Signal<f32>) -> impl View {
    Dial::builder()
        .value(move || value.get())
        .max(100.0)
        .label("Battery")
        .value_text(move || format!("{:.0} percent", value.get()))
        .test_id("dial")
        .children(AnyView::new(Text(move || format!("{:.0}", value.get()))))
        .build()
}

#[test]
fn mounts_at_its_value_without_animating() {
    let mut m = Mounted::new(false, 72.0, simple);
    assert_eq!(m.settle().len(), 1);
}

#[test]
fn a_changed_value_glides_and_then_nothing_runs() {
    let mut m = Mounted::new(false, 20.0, simple);
    let before = m.drawing();
    m.set(80.0);
    assert!(m.settle().len() > 5, "several frames in between");
    let after = m.drawing();
    assert_ne!(before, after);
    assert_eq!(m.settle().len(), 1, "at rest");
    let mut fresh = Mounted::new(false, 80.0, simple);
    fresh.settle();
    assert_eq!(after, fresh.drawing(), "comes to rest exactly on the value");
}

#[test]
fn a_value_changed_in_flight_is_followed_from_where_the_dial_is() {
    let mut m = Mounted::new(false, 0.0, simple);
    m.set(100.0);
    for _ in 0..6 {
        m.step();
    }
    let midway = m.drawing();
    assert_ne!(midway, Mounted::new(true, 0.0, simple).drawing());
    m.set(10.0);
    assert_eq!(m.drawing(), midway, "no jump on the change itself");
    m.settle();
    let mut fresh = Mounted::new(false, 10.0, simple);
    fresh.settle();
    assert_eq!(m.drawing(), fresh.drawing());
}

#[test]
fn reduced_motion_moves_at_once() {
    let mut m = Mounted::new(true, 20.0, simple);
    m.set(80.0);
    let shown = m.drawing();
    assert_eq!(m.settle().len(), 1);
    assert_eq!(shown, m.drawing());
}

#[test]
fn assistive_technology_reads_one_meter_with_the_value_not_the_animation() {
    let mut m = Mounted::new(false, 20.0, simple);
    m.set(80.0);
    let store = m.store();
    let a = store.try_row::<Accessibility>(m.dial()).expect("a11y");
    assert_eq!(a.role(), Some(AriaRole::Meter));
    assert_eq!((a.label(), a.value_text()), ("Battery", "80 percent"));
    assert_eq!((a.value_min(), a.value_max(), a.value_now()), (Some(0.0), Some(100.0), Some(80.0)));
    for &child in store.children(m.dial()) {
        assert!(store.try_row::<Accessibility>(child).is_some_and(|a| a.hidden()), "layers are hidden");
    }
}

#[test]
fn invalid_readings_rest_at_the_minimum_and_are_never_read_out() {
    let zero = Mounted::new(true, 0.0, simple);
    let nan = Mounted::new(true, f32::NAN, simple);
    assert_eq!(nan.drawing(), zero.drawing());
    let now = |m: &Mounted| m.store().try_row::<Accessibility>(m.dial()).and_then(|a| a.value_now());
    assert_eq!(now(&nan), Some(0.0));
    assert_eq!(now(&Mounted::new(true, 150.0, simple)), Some(100.0), "within the range");
    let swapped = Mounted::new(true, 60.0, |v| {
        Dial::builder().value(move || v.get()).min(100.0).max(50.0).test_id("dial").build()
    });
    let a = swapped.store().try_row::<Accessibility>(swapped.dial()).expect("a11y");
    assert_eq!((a.value_min(), a.value_max(), a.value_now()), (Some(0.0), Some(1.0), Some(0.0)));
}

#[test]
fn an_overshooting_spring_never_leaves_the_scale() {
    let dial = |value: Signal<f32>| {
        Dial::builder()
            .value(move || value.get())
            .size_px(100.0)
            .thickness_px(Some(10.0))
            .marker_view(AnyView::new(Text("M")))
            .spring(Some(SpringSpec::from_damping_ratio(0.2, 0.15)))
            .test_id("dial")
            .build()
    };
    let mut m = Mounted::new(false, 0.0, dial);
    m.set(1.0);
    let end = geometry(DialShape::Open, DialScale::Band).arc().point_at(1.0, 0.0);
    let mut reached = 0;
    while m.surface.tick_demand(m.now_ms) != nativeview_engine::ext::frame::TickDemand::Idle {
        m.step();
        let rider = *m.store().children(m.dial()).last().expect("marker");
        let t = m.store().try_row::<Transform>(rider).expect("transform");
        let (x, y) = (t.translate_x() + 50.0, t.translate_y() + 50.0);
        // Past the end the marker would drop below it, into the gap at the bottom.
        assert!(y <= end.1 + 1e-2, "({x}, {y}) is past the end {end:?}");
        reached += usize::from((x - end.0).abs() < 1e-2 && (y - end.1).abs() < 1e-2);
    }
    assert!(reached > 3, "held at the end while the spring overshoots");
}

#[test]
fn a_moved_origin_glides_too() {
    let dial = |v: Signal<f32>| Dial::builder().value(0.9).origin(move || Some(v.get())).test_id("dial").build();
    let mut m = Mounted::new(false, 0.1, dial);
    m.set(0.6);
    assert!(m.settle().len() > 5);
}

#[test]
fn without_a_spring_the_dial_shows_the_value_at_once() {
    let mut m = Mounted::new(false, 0.9, |v| Dial::builder().value(move || v.get()).spring(None).test_id("dial").build());
    m.set(0.1);
    assert_eq!(m.settle().len(), 1);
}

#[test]
fn a_marker_view_rides_the_scale_and_turns_with_it() {
    let ring = |turns: bool| {
        move |value: Signal<f32>| {
            Dial::builder()
                .value(move || value.get())
                .shape(DialShape::Ring)
                .size_px(100.0)
                .thickness_px(Some(10.0))
                .marker_view(AnyView::new(Text("M")))
                .marker_turns(turns)
                .test_id("dial")
                .build()
        }
    };
    let transform = |m: &Mounted| {
        let rider = *m.store().children(m.dial()).last().expect("marker");
        let t = m.store().try_row::<Transform>(rider).expect("transform");
        (t.translate_x(), t.translate_y(), t.rotate_deg())
    };
    // A quarter of a clockwise ring: 3 o'clock, heading down.
    let m = Mounted::new(true, 0.25, ring(true));
    let (x, y, deg) = transform(&m);
    assert!((x - 45.0).abs() < 1e-2 && y.abs() < 1e-2, "{x} {y}");
    assert!((deg.rem_euclid(360.0) - 180.0).abs() < 1e-2, "{deg}");
    let (_, _, upright) = transform(&Mounted::new(true, 0.25, ring(false)));
    assert_eq!(upright, 0.0);
}

#[test]
fn the_box_keeps_its_size_in_a_tight_row() {
    let m = Mounted::new(true, 0.5, |v| Dial::builder().value(move || v.get()).size_px(58.0).test_id("dial").build());
    let layout = m.store().try_row::<Layout>(m.dial()).expect("layout");
    assert_eq!((layout.width().value(), layout.min_height().value(), layout.flex_shrink()), (58.0, 58.0, 0.0));
}

#[test]
fn the_dial_grows_with_the_system_text_size() {
    use crate::theme::{Theme, ThemeProvider};
    let width = |scale: f32| {
        let m = Mounted::new(true, 0.5, move |v| {
            let dial = Dial::builder().value(move || v.get()).size_px(100.0).test_id("dial").build();
            ThemeProvider::builder().theme(Theme::LIGHT.with_text_scale(scale)).children(AnyView::new(dial)).build()
        });
        m.store().try_row::<Layout>(m.dial()).expect("layout").width().value()
    };
    assert_eq!(width(1.0), 100.0);
    assert_eq!(width(2.0), Theme::LIGHT.with_text_scale(2.0).scaled_control_px(100.0));
    assert!(width(2.0) > 150.0);
}

#[test]
fn high_contrast_encodes_value_by_shape_and_renders_slot_free_web_svg() {
    use nativeview_backend_web::WebBackend;
    use nativeview_interop::traits::HighContrast;
    use nativeview_svg_web::SvgWebSystem;
    use crate::theme::{Theme, ThemeProvider};

    let render_dial = |hc_trait: bool, theme: Theme, scale: DialScale, no_fill: bool| {
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let mut b = Dial::builder()
                .value(70.0)
                .max(100.0)
                .size_px(100.0)
                .thickness_px(Some(10.0))
                .scale(scale)
                .test_id("dial");
            if no_fill {
                b = b.fill(DialPaint::None).marker(DialMarker::Dot);
            }
            TraitValueScope::<HighContrast, _>::new(
                hc_trait,
                ThemeProvider::builder().theme(theme).children(AnyView::new(b.build())).build(),
            )
        });
        let _ = surface.reconcile(FrameId(1));
        surface
    };

    // Normal mode: literal colors, equal stroke widths, no Svg::tint.
    let normal = render_dial(false, Theme::LIGHT, DialScale::Band, false);
    let dial_n = normal.store().get_by_test_id("dial").unwrap();
    let (track_n, fill_n) = (normal.store().children(dial_n)[0], normal.store().children(dial_n)[1]);
    let track_n_row = normal.store().try_row::<Svg>(track_n).unwrap();
    let fill_n_row = normal.store().try_row::<Svg>(fill_n).unwrap();
    assert!(track_n_row.tint().is_none() && fill_n_row.tint().is_none());
    let track_n_w = normal.store().resource::<SvgPicture>(track_n_row.picture()).unwrap().shapes().next().unwrap().stroke_width();
    let fill_n_w = normal.store().resource::<SvgPicture>(fill_n_row.picture()).unwrap().shapes().next().unwrap().stroke_width();
    assert!((track_n_w - 10.0).abs() < 1e-3 && (fill_n_w - 10.0).abs() < 1e-3);

    // High-contrast trait on a pinned light theme: thin rail vs full fill, Paint::CURRENT_COLOR + tint.
    let hc = render_dial(true, Theme::LIGHT, DialScale::Band, false);
    let dial_hc = hc.store().get_by_test_id("dial").unwrap();
    let (track_hc, fill_hc) = (hc.store().children(dial_hc)[0], hc.store().children(dial_hc)[1]);
    let track_hc_row = hc.store().try_row::<Svg>(track_hc).unwrap();
    let fill_hc_row = hc.store().try_row::<Svg>(fill_hc).unwrap();
    assert!(track_hc_row.tint().is_some() && fill_hc_row.tint().is_some());
    let track_hc_s = hc.store().resource::<SvgPicture>(track_hc_row.picture()).unwrap().shapes().next().unwrap();
    let fill_hc_s = hc.store().resource::<SvgPicture>(fill_hc_row.picture()).unwrap().shapes().next().unwrap();
    assert_eq!(track_hc_s.stroke_width(), 2.5, "thin rail under high contrast");
    assert_eq!(fill_hc_s.stroke_width(), 10.0, "full-weight fill under high contrast");
    assert_eq!(track_hc_s.stroke(), Some(Paint::CURRENT_COLOR));
    assert_eq!(fill_hc_s.stroke(), Some(Paint::CURRENT_COLOR));

    // Real WebBackend + SvgWebSystem output: currentColor var, distinct widths, zero data-slot in SVG CSS.
    let mut web = WebBackend::new();
    web.register_table_system(SvgWebSystem);
    let ssr = web.render_ssr(hc.store());
    assert!(ssr.html.contains("stroke=\"var(--nv-svg-tint,currentColor)\""), "{}", ssr.html);
    assert!(ssr.html.contains("stroke-width=\"2.5\""), "{}", ssr.html);
    assert!(ssr.html.contains("stroke-width=\"10\""), "{}", ssr.html);
    assert!(
        ssr.style_css.contains("@media (forced-colors:active){svg.nv{--nv-svg-tint:currentColor!important}}"),
        "{}",
        ssr.style_css
    );
    assert!(!ssr.style_css.contains("data-slot"), "no UI slot names in SVG CSS: {}", ssr.style_css);

    // No-fill dial (like AQI) keeps full track weight even in high-contrast theme.
    let no_fill = render_dial(false, Theme::HIGH_CONTRAST_LIGHT, DialScale::Band, true);
    let dial_nf = no_fill.store().get_by_test_id("dial").unwrap();
    let track_nf = no_fill.store().children(dial_nf)[0];
    let track_nf_pic = no_fill.store().resource::<SvgPicture>(no_fill.store().try_row::<Svg>(track_nf).unwrap().picture()).unwrap();
    assert_eq!(track_nf_pic.shapes().next().unwrap().stroke_width(), 10.0);

    // Dots scale in high contrast: small unlit dots vs full lit dots.
    let dots = render_dial(true, Theme::LIGHT, DialScale::Dots(20), false);
    let dial_d = dots.store().get_by_test_id("dial").unwrap();
    let track_d_w = dots.store().resource::<SvgPicture>(dots.store().try_row::<Svg>(dots.store().children(dial_d)[0]).unwrap().picture()).unwrap().shapes().next().unwrap().stroke_width();
    let fill_d_w = dots.store().resource::<SvgPicture>(dots.store().try_row::<Svg>(dots.store().children(dial_d)[1]).unwrap().picture()).unwrap().shapes().next().unwrap().stroke_width();
    assert!(track_d_w < fill_d_w * 0.5, "rail dots ({track_d_w}) must be clearly smaller than fill dots ({fill_d_w})");
}

#[test]
fn major_minor_ticks_and_marker_view_gap_work_in_normal_and_high_contrast() {
    use nativeview_interop::traits::HighContrast;
    use crate::theme::{Theme, ThemeProvider};

    let g = geometry(DialShape::Ring, DialScale::MajorMinorTicks { count: 12, major_every: 3 });
    let shapes = g.track_with_role(&GRAY.into(), Some(&RED.into()), DialLayerRole::Normal);
    assert_eq!(shapes.len(), 2, "minor ticks + major ticks");
    assert_eq!(shapes[0].path.len(), 16, "8 minor ticks (2 cmds each)");
    assert_eq!(shapes[1].path.len(), 8, "4 major ticks (2 cmds each)");
    assert!(shapes[1].stroke_width > shapes[0].stroke_width, "major ticks are heavier");
    assert_eq!(shapes[1].effective_colors(None).1, Some(RED));

    // marker_gap_px cuts an even-odd clip around a custom marker_view without drawing a dot.
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        TraitValueScope::<HighContrast, _>::new(
            true,
            ThemeProvider::builder()
                .theme(Theme::LIGHT)
                .children(AnyView::new(
                    Dial::builder()
                        .value(0.25)
                        .size_px(100.0)
                        .thickness_px(Some(8.0))
                        .shape(DialShape::Ring)
                        .scale(DialScale::MajorMinorTicks { count: 24, major_every: 6 })
                        .fill(DialPaint::None)
                        .marker_view(AnyView::new(Text("^")))
                        .marker_gap_px(Some(9.0))
                        .test_id("dial")
                        .build(),
                ))
                .build(),
        )
    });
    let _ = surface.reconcile(FrameId(1));
    let dial = surface.store().get_by_test_id("dial").unwrap();
    let track = surface.store().children(dial)[0];
    let fill = surface.store().children(dial)[1];
    let track_pic = surface.store().resource::<SvgPicture>(surface.store().try_row::<Svg>(track).unwrap().picture()).unwrap();
    let fill_pic = surface.store().resource::<SvgPicture>(surface.store().try_row::<Svg>(fill).unwrap().picture()).unwrap();
    assert!(
        track_pic.ops().any(|op| matches!(op, nativeview_svg::SvgStreamOp::PushClip { .. })),
        "marker_gap_px cuts a clip",
    );
    assert_eq!(track_pic.shapes().count(), 2, "minor + major ticks inside clip");
    assert_eq!(fill_pic.shapes().count(), 0, "no fill and no marker dot added for marker_view");
}
