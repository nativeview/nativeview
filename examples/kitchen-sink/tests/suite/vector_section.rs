//! The Kitchen Sink's Vector Graphics section end to end: every `nv.svg` node realizes a parsed
//! picture at its intended size, theme tones drive the icon tint, fill rules / `meet` letterboxing
//! show in real Skia pixels, and the web backend emits the matching inline `<svg>` markup.
#![expect(clippy::panic, reason = "shared test helpers name the failing node in their message")]

use super::common;

use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
use nativeview_backend_web::WebBackend;
use nativeview_engine::{LayoutRect, StoreBackend, Viewport};
use nativeview_example_kitchen_sink_app::create_surface;
use nativeview_store::{NodeId, Rgba};
use nativeview_svg::{FillRule, Paint, Svg, SvgPicture};
use nativeview_tables::TestIdExt;

const ICONS: [&str; 10] =
    ["house", "search", "settings", "heart", "bell", "sun", "moon", "camera", "circle-check", "arrow-right"];

struct Gallery {
    app: ReactiveRuntimeApp,
    headless: HeadlessBackend,
    skia: SkiaBackend,
    web: WebBackend,
    frame: u64,
}

impl Gallery {
    fn new() -> Self {
        let mut skia = SkiaBackend::new();
        common::register_all_skia_systems(&mut skia);
        let mut web = WebBackend::new();
        common::register_all_web_systems(&mut web);
        let mut g = Self { app: create_surface(SurfaceId::ROOT), headless: HeadlessBackend::new(), skia, web, frame: 0 };
        // Tall enough that the whole section is on screen without scrolling.
        let vp = Viewport { width: 1440.0, height: 2400.0, scale_factor: 1.0 };
        g.headless.set_viewport(SurfaceId::ROOT, vp);
        g.skia.set_viewport(SurfaceId::ROOT, vp);
        g.web.set_viewport(SurfaceId::ROOT, vp);
        g.commit();
        g
    }

    fn commit(&mut self) {
        self.frame += 1;
        self.app.reconcile(FrameId(self.frame));
        let store = self.app.surface().store();
        let changes = self.app.surface().last_changes();
        self.headless.commit(store, changes).expect("headless");
        self.skia.commit(store, changes).expect("skia");
        self.web.commit(store, changes).expect("web");
    }

    fn press(&mut self, test_id: &str) {
        common::dispatch_press(&mut self.app, &self.headless, test_id, self.frame + 1);
        self.commit();
    }

    fn node(&self, test_id: &str) -> NodeId {
        self.app.surface().store().get_by_test_id(test_id).unwrap_or_else(|e| panic!("no node {test_id}: {e:?}"))
    }

    /// `(picture, tint, layout rect)` of the `nv.svg` node `test_id`.
    fn svg(&self, test_id: &str) -> (SvgPicture, Option<Rgba>, LayoutRect) {
        let store = self.app.surface().store();
        let node = self.node(test_id);
        let row = store.try_row::<Svg>(node).unwrap_or_else(|| panic!("{test_id} has no nv.svg row"));
        let pic = store.resource::<SvgPicture>(row.picture()).unwrap_or_else(|| panic!("{test_id} has no picture"));
        let rect = self.skia.layout_of(node).unwrap_or_else(|| panic!("{test_id} not laid out"));
        (pic.to_owned(), row.tint(), rect)
    }

    fn pixels(&self) -> PixelBuffer {
        let mut buf = PixelBuffer::new(1440, 2400);
        self.skia.rasterize_with_store(self.app.surface().store(), &mut buf, ColorRgba::BLACK);
        buf
    }
}

fn at(buf: &PixelBuffer, r: LayoutRect, fx: f32, fy: f32) -> (u8, u8, u8) {
    let (x, y) = ((r.x + r.width * fx) as u32, (r.y + r.height * fy) as u32);
    buf.get_rgb(x, y).unwrap_or_else(|| panic!("({x}, {y}) outside the raster"))
}

/// The inline `<svg ...>...</svg>` the web backend rendered for `test_id`.
fn inline_svg<'a>(html: &'a str, test_id: &str) -> &'a str {
    let attr = format!("data-testid=\"{test_id}\"");
    let at = html.find(&attr).unwrap_or_else(|| panic!("no {test_id} in the web html"));
    let start = html[..at].rfind("<svg").unwrap_or_else(|| panic!("{test_id} is not an <svg>"));
    let end = html[start..].find("</svg>").map_or(html.len(), |e| start + e);
    assert!(start + html[start..].find('>').unwrap_or(0) > at, "{test_id}: test id outside the <svg> tag");
    &html[start..end]
}

fn every_svg_test_id() -> Vec<(String, f32, f32)> {
    let mut ids: Vec<(String, f32, f32)> = ICONS.iter().map(|n| (format!("ks-svg-icon-{n}"), 24.0, 24.0)).collect();
    for tone in ["accent", "success", "warning", "danger", "info"] {
        ids.push((format!("ks-svg-tone-heart-{tone}"), 28.0, 28.0));
    }
    for tone in ["text", "accent", "success"] {
        ids.push((format!("ks-svg-mixed-{tone}"), 40.0, 40.0));
    }
    ids.extend([("ks-svg-tint-own".into(), 120.0, 80.0), ("ks-svg-tint-accent".into(), 120.0, 80.0)]);
    for rule in ["nonzero", "evenodd"] {
        ids.push((format!("ks-svg-star-{rule}"), 72.0, 72.0));
        ids.push((format!("ks-svg-rings-{rule}"), 72.0, 72.0));
    }
    for id in ["round-caps", "quadratic", "cubic"] {
        ids.push((format!("ks-svg-{id}"), 128.0, 92.0));
    }
    for size in [16.0f32, 20.0, 24.0, 32.0, 48.0, 64.0] {
        ids.push((format!("ks-svg-size-{size}"), size, size));
    }
    ids.extend([
        ("ks-svg-meet-wide".into(), 168.0, 56.0),
        ("ks-svg-meet-tall".into(), 56.0, 112.0),
        ("ks-svg-meet-square".into(), 96.0, 96.0),
    ]);
    ids
}

#[test]
fn every_svg_node_realizes_a_parsed_picture_at_its_size() {
    let mut g = Gallery::new();
    assert!(g.app.surface().store().get_by_test_id("ks-svg-icon-house").is_err(), "section mounts lazily");
    g.press("ks-nav-vector");
    let ids = every_svg_test_id();
    assert_eq!(ids.len(), 36);
    for (id, w, h) in &ids {
        let (pic, _, rect) = g.svg(id);
        let shapes = pic.shapes();
        assert!(shapes.iter().all(|s| !s.path.is_empty()) && !shapes.is_empty(), "{id}: empty picture");
        assert_eq!((rect.width, rect.height), (*w, *h), "{id}: layout size");
    }
    // Upstream Lucide files: all on a 24x24 viewBox with 2-unit strokes and no fill.
    for name in ICONS {
        let (pic, ..) = g.svg(&format!("ks-svg-icon-{name}"));
        let shapes = pic.shapes();
        assert_eq!(pic.view_box, (0.0, 0.0, 24.0, 24.0), "{name}");
        assert!(shapes.iter().all(|s| s.fill.is_none() && s.stroke.is_some() && s.stroke_width == 2.0), "{name}");
    }
    // Fill rules reach the picture.
    for (rule, want) in [("nonzero", FillRule::NonZero), ("evenodd", FillRule::EvenOdd)] {
        for kind in ["star", "rings"] {
            let (pic, ..) = g.svg(&format!("ks-svg-{kind}-{rule}"));
            assert!(pic.shapes().iter().all(|s| s.fill_rule == want), "{kind} {rule}");
        }
    }
}

#[test]
fn theme_tones_drive_icon_tints_and_untinted_pictures_keep_their_colors() {
    let mut g = Gallery::new();
    g.press("ks-nav-vector");
    let tint_of = |g: &Gallery, id: &str| g.svg(id).1;
    assert_eq!(tint_of(&g, "ks-svg-tint-own"), None);
    assert!(tint_of(&g, "ks-svg-tint-accent").is_some());
    for id in ["ks-svg-round-caps", "ks-svg-quadratic", "ks-svg-cubic", "ks-svg-meet-wide"] {
        assert_eq!(tint_of(&g, id), None, "{id} paints its own colors");
    }
    let text_tint = tint_of(&g, "ks-svg-icon-house").expect("theme text tint");
    let accent = tint_of(&g, "ks-svg-tone-heart-accent").expect("accent");
    let danger = tint_of(&g, "ks-svg-tone-heart-danger").expect("danger");
    assert_ne!(accent, danger);
    for (tone, want) in [("accent", accent), ("danger", danger), ("text", text_tint)] {
        g.press(&format!("ks-svg-tone-{tone}"));
        for name in ICONS {
            assert_eq!(tint_of(&g, &format!("ks-svg-icon-{name}")), Some(want), "{tone}: {name}");
        }
        let ssr = g.web.render_ssr(g.app.surface().store());
        let ColorRgba { r, g: gr, b, .. } = want.into();
        let color_decl = format!("--nv-svg-tint:#{r:02x}{gr:02x}{b:02x};");
        assert!(ssr.style_css.contains(&color_decl), "{tone}: missing {color_decl} in {}", ssr.style_css);
        for name in ICONS {
            let svg = inline_svg(&ssr.html, &format!("ks-svg-icon-{name}"));
            assert!(
                svg.contains("<path")
                    && svg.contains("stroke=\"var(--nv-svg-tint,currentColor)\"")
                    && !svg.contains("stroke=\"#"),
                "{tone}: {name} web strokes should use var(--nv-svg-tint,currentColor): {svg}"
            );
        }
    }
    // Theme toggle inside Workbench flips the theme-text tint (Dark <-> Light).
    g.press("ks-workbench-toggle");
    g.press("ks-theme-toggle");
    assert_ne!(tint_of(&g, "ks-svg-icon-house"), Some(text_tint));
}

#[test]
fn tint_reaches_only_current_color_paints() {
    let mut g = Gallery::new();
    g.press("ks-nav-vector");
    let ssr = g.web.render_ssr(g.app.surface().store());
    let html = &ssr.html;
    let (pic, ..) = g.svg("ks-svg-mixed-accent");
    let paints: Vec<_> = pic.shapes().iter().map(|s| (s.fill, s.stroke)).collect();
    assert_eq!(
        paints,
        [
            (None, Some(Paint::CURRENT_COLOR)),
            (Some(Paint::CurrentColor { alpha: 64 }), Some(Paint::CURRENT_COLOR)),
            (Some(Paint::Color(ColorRgba::rgb(0xef, 0x44, 0x44))), None),
        ]
    );
    for tone in ["text", "accent", "success"] {
        let (_, tint, _) = g.svg(&format!("ks-svg-mixed-{tone}"));
        let ColorRgba { r, g: gr, b, .. } = tint.expect("tinted").into();
        let color_decl = format!("--nv-svg-tint:#{r:02x}{gr:02x}{b:02x};");
        assert!(ssr.style_css.contains(&color_decl), "{tone}: missing {color_decl} in {}", ssr.style_css);
        let svg = inline_svg(html, &format!("ks-svg-mixed-{tone}"));
        assert_eq!(svg.matches("stroke=\"var(--nv-svg-tint,currentColor)\"").count(), 2, "{tone} outline: {svg}");
        assert!(
            svg.contains("fill=\"var(--nv-svg-tint,currentColor)\" fill-opacity=\"0.25"),
            "{tone} body keeps its opacity: {svg}"
        );
        assert!(svg.contains("fill=\"#ef4444\""), "{tone}: the fixed badge stays red: {svg}");
    }
    // A picture without currentColor ignores the tint: same web output as untinted.
    let own = inline_svg(html, "ks-svg-tint-own");
    let tinted = inline_svg(html, "ks-svg-tint-accent");
    assert_eq!(own[own.find('>').unwrap_or(0)..], tinted[tinted.find('>').unwrap_or(0)..]);
}

#[test]
fn skia_pixels_show_fill_rules_and_meet_letterboxing() {
    let mut g = Gallery::new();
    g.press("ks-nav-vector");
    let buf = g.pixels();
    // Corner of each 72x72 tile is outside both shapes: the card background.
    for kind in ["star", "rings"] {
        let (_, _, nonzero) = g.svg(&format!("ks-svg-{kind}-nonzero"));
        let (_, _, evenodd) = g.svg(&format!("ks-svg-{kind}-evenodd"));
        let bg = at(&buf, nonzero, 0.02, 0.02);
        assert_eq!(at(&buf, evenodd, 0.02, 0.02), bg);
        // The doubly-enclosed center: filled under nonzero, a hole under evenodd.
        assert_ne!(at(&buf, nonzero, 0.5, 0.52), bg, "{kind}: nonzero center filled");
        assert_eq!(at(&buf, evenodd, 0.5, 0.52), bg, "{kind}: evenodd center empty");
        // Singly-enclosed regions are filled under both rules (the same tint).
        let (fx, fy) = if kind == "star" { (0.5, 0.15) } else { (0.18, 0.5) };
        assert_ne!(at(&buf, nonzero, fx, fy), bg, "{kind}: nonzero body");
        assert_eq!(at(&buf, evenodd, fx, fy), at(&buf, nonzero, fx, fy), "{kind}: evenodd body");
    }
    // 3:2 picture in a 3:1 box: scaled to the height and centered, empty side bands.
    let (_, _, wide) = g.svg("ks-svg-meet-wide");
    let frame_bg = at(&buf, wide, 0.03, 0.5);
    assert_eq!(at(&buf, wide, 0.97, 0.5), frame_bg, "right band empty");
    assert_ne!(at(&buf, wide, 0.5, 0.95), frame_bg, "centered hills drawn");
    // 3:2 picture in a 1:2 box: scaled to the width, empty bands above and below.
    let (_, _, tall) = g.svg("ks-svg-meet-tall");
    assert_eq!(at(&buf, tall, 0.5, 0.1), frame_bg, "top band empty");
    assert_eq!(at(&buf, tall, 0.5, 0.9), frame_bg, "bottom band empty");
    assert_ne!(at(&buf, tall, 0.5, 0.66), frame_bg, "centered hills drawn");
}

#[test]
fn web_emits_inline_svg_for_every_node() {
    let mut g = Gallery::new();
    g.press("ks-nav-vector");
    let html = g.web.render_html(g.app.surface().store());
    assert!(
        html.matches("<svg").count() >= every_svg_test_id().len(),
        "expected at least one inline <svg> per vector demo node (plus shell Lucide icons)"
    );
    for (tid, _, _) in every_svg_test_id() {
        let svg = inline_svg(&html, &tid);
        assert!(svg.starts_with("<svg"), "expected inline <svg> for {tid}");
    }
    for needle in [
        r#"viewBox="0 0 24 24""#,
        r#"viewBox="0 0 96 64""#,
        r#"viewBox="0 0 140 100""#,
        r#"fill-rule="evenodd""#,
        r#"stroke-linecap="round""#,
    ] {
        assert!(html.contains(needle), "missing {needle}");
    }
}
