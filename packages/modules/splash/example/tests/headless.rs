//! Headless verification of the Cove Splash showcase:
//! - Splash phase renders 3 shared-element `layout_id` nodes scoped under `cove-splash`.
//! - `SplashHandoff` calls `prevent_auto_hide` once and `hide(Instant)` idempotently once.
//! - Live `SplashMetrics` (`has_icon_rect == true`) aligns the splash fan box to `(icon_x, icon_y)`.
//! - Pressing `cove-enter-btn` transitions to the stacked wallet home screen with matching
//!   `layout_id`s, and `cove-replay-btn` / mode buttons reset cleanly.
//! - `assets/cove-cards.svg` parses with `usvg` and rasterizes via `tiny-skia` cleanly, and
//!   `nativeview.toml` declares valid `[app.splash]` fields.
#![cfg(not(target_arch = "wasm32"))]

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{FrameId, Key64, SurfaceId, SurfaceToken};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_skia_desktop::press_test_id;
use nativeview_backend_web_runtime::{DirectOpsEntry, WebDirectState};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::{RuntimeApp as _, StoreBackend, Viewport};
use nativeview_motion::projection::read_layout_projection;
use nativeview_splash::{
    box_splash_host_ops, validate_image_width_dp, MemorySplash, SplashBackend as _, SplashExit,
    SplashMetrics, SplashState,
};
use nativeview_splash_showcase::cards::{
    CARD_ID_EVERYDAY, CARD_ID_SAVINGS, CARD_ID_TRAVEL, LAYOUT_GROUP_NAME,
};
use nativeview_splash_showcase::create_splash_surface;
use nativeview_store::{Length, NodeId, NodeStore};
use nativeview_tables::tables::{Layout, TextContent};
use nativeview_tables::TestIdExt;

fn collect_text(store: &NodeStore, id: NodeId) -> String {
    let mut out = String::new();
    if let Some(tc) = store.try_row::<TextContent>(id) {
        out.push_str(tc.text());
    }
    for &child in store.children(id) {
        out.push_str(&collect_text(store, child));
    }
    out
}

fn expected_scoped_key(card_id: &str) -> Key64 {
    Key64::of(LAYOUT_GROUP_NAME).combine(Key64::of(card_id))
}

fn assert_layout_id(store: &NodeStore, test_id: &str, expected_card_id: &str) {
    let node = store
        .get_by_test_id(test_id)
        .expect("expected shared card node with test_id to be mounted");
    let proj = read_layout_projection(store, node)
        .expect("shared card node must carry a LayoutProjection");
    assert_eq!(
        proj.layout_id,
        expected_scoped_key(expected_card_id),
        "node `{test_id}` must carry scoped layout_id `{expected_card_id}`"
    );
}

#[test]
fn headless_splash_handoff_shared_elements_and_replay_lifecycle() {
    let expected_metrics = SplashMetrics {
        visible: true,
        has_icon_rect: true,
        icon_x: 150.0,
        icon_y: 310.0,
        icon_width: 112.0,
        icon_height: 112.0,
        viewport_width: 412.0,
        viewport_height: 844.0,
    };
    let mem = Arc::new(MemorySplash::with_metrics(expected_metrics));
    let ops: Vec<Box<dyn DirectOpsEntry>> = vec![Box::new(box_splash_host_ops(Arc::clone(&mem)))];
    let direct = WebDirectState::new(SurfaceToken::new(SurfaceId::ROOT, 1), ops);

    let mut app = ReactiveRuntimeApp::new(create_splash_surface());
    app.bind_direct_host(Some(direct.direct_env()));

    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 412.0,
            height: 844.0,
            scale_factor: 1.0,
        },
    );

    // Frame 1: Splash screen mounts, calls prevent_auto_hide once, and arms a post-paint
    // ViewFrameTick to dismiss the OS splash with hide(Instant) after Frame 1 paints.
    app.surface_mut().commit_to(FrameId(1), &mut backend).expect("frame 1");

    assert!(mem.auto_hide_prevented());
    assert_eq!(mem.prevent_auto_hide_calls(), 1);
    assert_eq!(mem.state(), Ok(SplashState::Visible));
    assert_eq!(mem.hide_calls(), 0);
    assert_eq!(app.surface().tick_demand(0), TickDemand::NextFrame);

    assert!(app.surface_mut().tick(16));
    assert_eq!(mem.state(), Ok(SplashState::Hidden));
    assert_eq!(mem.hide_calls(), 1);
    assert_eq!(mem.last_exit(), Some(SplashExit::instant()));
    assert_eq!(app.surface().tick_demand(16), TickDemand::Idle);

    let store = app.surface().store();
    assert!(store.get_by_test_id("cove-splash-screen").is_ok());
    assert!(store.get_by_test_id("cove-home-screen").is_err());
    assert_layout_id(store, "cove-splash-card-everyday", CARD_ID_EVERYDAY);
    assert_layout_id(store, "cove-splash-card-savings", CARD_ID_SAVINGS);
    assert_layout_id(store, "cove-splash-card-travel", CARD_ID_TRAVEL);

    // Verify fan container uses live OS icon coordinates when `has_icon_rect == true`.
    let fan_node = store.get_by_test_id("cove-splash-fan").expect("splash fan node");
    let fan_layout = store.try_row::<Layout>(fan_node).expect("fan layout row");
    assert_eq!(fan_layout.inset_left(), Length::points(150.0));
    assert_eq!(fan_layout.inset_top(), Length::points(310.0));

    // Frame 2: Press `cove-enter-btn` -> transitions to stacked wallet home screen with matching
    // shared-element `layout_id`s and without calling `hide` again.
    press_test_id(app.surface_mut(), "cove-enter-btn").expect("press enter");
    app.surface_mut().commit_to(FrameId(2), &mut backend).expect("frame 2");
    assert_eq!(app.surface().tick_demand(32), TickDemand::Idle);

    let store = app.surface().store();
    assert!(store.get_by_test_id("cove-home-screen").is_ok());
    assert!(store.get_by_test_id("cove-splash-screen").is_err());
    assert_layout_id(store, "cove-card-everyday", CARD_ID_EVERYDAY);
    assert_layout_id(store, "cove-card-savings", CARD_ID_SAVINGS);
    assert_layout_id(store, "cove-card-travel", CARD_ID_TRAVEL);
    assert_eq!(mem.hide_calls(), 1, "SplashHandoff hide must stay strictly idempotent");

    let diag_node = store
        .get_by_test_id("cove-splash-state")
        .expect("splash diagnostics readout");
    let diag_text = collect_text(store, diag_node);
    assert!(
        diag_text.contains("Splash: Hidden") && diag_text.contains("Instant"),
        "unexpected diagnostics text: {diag_text}"
    );

    // Frame 3: Press `cove-replay-btn` -> resets cleanly back to splash screen.
    press_test_id(app.surface_mut(), "cove-replay-btn").expect("press replay");
    app.surface_mut().commit_to(FrameId(3), &mut backend).expect("frame 3");

    let store = app.surface().store();
    assert!(store.get_by_test_id("cove-splash-screen").is_ok());
    assert_layout_id(store, "cove-splash-card-everyday", CARD_ID_EVERYDAY);
    assert_layout_id(store, "cove-splash-card-savings", CARD_ID_SAVINGS);
    assert_layout_id(store, "cove-splash-card-travel", CARD_ID_TRAVEL);
    assert_eq!(mem.hide_calls(), 1);

    // Frame 4: Re-enter and exercise Fade mode selection -> replays back to splash with Fade mode.
    press_test_id(app.surface_mut(), "cove-enter-btn").expect("re-enter");
    app.surface_mut().commit_to(FrameId(4), &mut backend).expect("frame 4");
    press_test_id(app.surface_mut(), "cove-mode-fade").expect("select fade");
    app.surface_mut().commit_to(FrameId(5), &mut backend).expect("frame 5");
    assert!(app.surface().store().get_by_test_id("cove-splash-screen").is_ok());

    press_test_id(app.surface_mut(), "cove-enter-btn").expect("re-enter after fade");
    app.surface_mut().commit_to(FrameId(6), &mut backend).expect("frame 6");
    let diag_after = collect_text(
        app.surface().store(),
        app.surface()
            .store()
            .get_by_test_id("cove-splash-state")
            .expect("diag readout"),
    );
    assert!(
        diag_after.contains("Fade 240ms"),
        "expected diagnostics to show Fade 240ms, got: {diag_after}"
    );
}

#[test]
fn cove_cards_svg_parses_and_rasterizes_through_usvg_and_tiny_skia() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let svg_path = manifest_dir.join("assets/cove-cards.svg");
    let raw = std::fs::read(&svg_path).expect("read assets/cove-cards.svg");
    let tree = usvg::Tree::from_data(&raw, &usvg::Options::default(), &usvg::Resolvers::default())
        .expect("parse assets/cove-cards.svg with usvg");

    assert_eq!(tree.size().width().round() as u32, 112);
    assert_eq!(tree.size().height().round() as u32, 112);

    // Rasterize paths cleanly into a 224x224 (2x) tiny-skia Pixmap and confirm non-empty artwork
    // with pearl, coral, yellow, and dark circle pigments.
    let mut pixmap = tiny_skia::Pixmap::new(224, 224).expect("allocate 224x224 pixmap");
    let scale_ts = tiny_skia::Transform::from_scale(2.0, 2.0);
    render_group(tree.root(), scale_ts, &mut pixmap);

    let data = pixmap.data();
    let mut non_transparent = 0usize;
    let mut has_yellow = false;
    let mut has_coral = false;
    let mut has_pearl = false;
    let mut has_dark_dot = false;
    for &px in data.as_chunks::<4>().0 {
        let (r, g, b, a) = (px[0], px[1], px[2], px[3]);
        if a > 200 {
            non_transparent += 1;
            if r > 235 && g > 195 && b < 110 {
                has_yellow = true;
            }
            if r > 235 && g > 140 && g < 210 && b > 100 && b < 185 {
                has_coral = true;
            }
            if r > 235 && g > 235 && b > 235 {
                has_pearl = true;
            }
            if r < 45 && g < 55 && b < 70 {
                has_dark_dot = true;
            }
        }
    }

    assert!(non_transparent > 5_000, "expected substantial rasterized SVG coverage, got {non_transparent}");
    assert!(has_pearl, "rasterized SVG must include pearl Everyday card pixels");
    assert!(has_coral, "rasterized SVG must include coral Savings card pixels");
    assert!(has_yellow, "rasterized SVG must include golden yellow Travel card pixels");
    assert!(has_dark_dot, "rasterized SVG must include dark dual-circle mark pixels");

    // Verify nativeview.toml splash fields match contract constraints.
    let toml_src = std::fs::read_to_string(manifest_dir.join("nativeview.toml"))
        .expect("read nativeview.toml");
    assert!(toml_src.contains("background = \"#1D42FF\""));
    assert!(toml_src.contains("dark_background = \"#1128A8\""));
    assert!(toml_src.contains("image = \"assets/cove-cards.svg\""));
    assert!(toml_src.contains("image_width = 112"));
    assert!(toml_src.contains("hold = \"manual\""));
    assert!(validate_image_width_dp(112).is_ok());
}

fn to_ts(t: usvg::Transform) -> tiny_skia::Transform {
    tiny_skia::Transform::from_row(t.sx, t.ky, t.kx, t.sy, t.tx, t.ty)
}

fn convert_path(path: &usvg::tiny_skia_path::Path) -> Option<tiny_skia::Path> {
    let mut pb = tiny_skia::PathBuilder::new();
    for seg in path.segments() {
        match seg {
            usvg::tiny_skia_path::PathSegment::MoveTo(p) => pb.move_to(p.x, p.y),
            usvg::tiny_skia_path::PathSegment::LineTo(p) => pb.line_to(p.x, p.y),
            usvg::tiny_skia_path::PathSegment::QuadTo(p1, p2) => pb.quad_to(p1.x, p1.y, p2.x, p2.y),
            usvg::tiny_skia_path::PathSegment::CubicTo(p1, p2, p3) => {
                pb.cubic_to(p1.x, p1.y, p2.x, p2.y, p3.x, p3.y)
            }
            usvg::tiny_skia_path::PathSegment::Close => pb.close(),
        }
    }
    pb.finish()
}

fn build_paint(paint: &usvg::Paint, opacity: f32) -> Option<tiny_skia::Paint<'static>> {
    let mut p = tiny_skia::Paint { anti_alias: true, ..tiny_skia::Paint::default() };
    match paint {
        usvg::Paint::Color(c) => {
            p.set_color_rgba8(c.red, c.green, c.blue, (opacity * 255.0).round() as u8);
            Some(p)
        }
        usvg::Paint::LinearGradient(g) => {
            let stops: Vec<_> = g
                .stops()
                .iter()
                .map(|s| {
                    let c = s.color();
                    let a = (s.opacity().get() * opacity * 255.0).round() as u8;
                    tiny_skia::GradientStop::new(
                        s.offset().get(),
                        tiny_skia::Color::from_rgba8(c.red, c.green, c.blue, a),
                    )
                })
                .collect();
            p.shader = tiny_skia::LinearGradient::new(
                tiny_skia::Point::from_xy(g.x1(), g.y1()),
                tiny_skia::Point::from_xy(g.x2(), g.y2()),
                stops,
                tiny_skia::SpreadMode::Pad,
                to_ts(g.transform()),
            )?;
            Some(p)
        }
        _ => None,
    }
}

fn render_group(group: &usvg::Group, parent_ts: tiny_skia::Transform, pm: &mut tiny_skia::Pixmap) {
    let ts = parent_ts.pre_concat(to_ts(group.transform()));
    for child in group.children() {
        match child {
            usvg::Node::Group(g) => render_group(g, ts, pm),
            usvg::Node::Path(p) if p.is_visible() => {
                if let Some(sk_path) = convert_path(p.data()) {
                    if let Some(fill) = p.fill()
                        && let Some(paint) = build_paint(fill.paint(), fill.opacity().get())
                    {
                        pm.fill_path(&sk_path, &paint, tiny_skia::FillRule::Winding, ts, None);
                    }
                    if let Some(st) = p.stroke()
                        && let Some(paint) = build_paint(st.paint(), st.opacity().get())
                    {
                        let stroke = tiny_skia::Stroke {
                            width: st.width().get(),
                            ..tiny_skia::Stroke::default()
                        };
                        pm.stroke_path(&sk_path, &paint, &stroke, ts, None);
                    }
                }
            }
            _ => {}
        }
    }
}
