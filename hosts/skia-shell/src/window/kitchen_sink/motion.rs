//! Skia `DesktopSession` dogfooding of the Kitchen Sink Motion section's animation card: the
//! `Presence` card exits and re-enters, the tab pill (one in-place shared element) flies between
//! tabs, and the `MotionValue` spring puck and `Timeline` bars play through the shell's
//! `MotionValueHook` on an isolated `MotionValues` arena. Set `NV_KS_QA_DIR=<dir>` to also write
//! PNGs of the card for visual review.

use nativeview_abi::{ColorRgba, NodeId, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_engine::{LayoutRect, Viewport};
use nativeview_tables::TestIdExt;

use super::super::{write_pixel_buffer_png, DesktopSession, DesktopSessionTestExt, RuntimeAppDesktopBridge};
use super::e2e::{click_test_id, ensure_visible_in_viewport};

type Session = DesktopSession<RuntimeAppDesktopBridge<ReactiveRuntimeApp>>;

const DT: f32 = 1.0 / 60.0;

fn session() -> Session {
    // Isolate this test's `MotionValues` arena from parallel `skia-shell` tests whose
    // `MotionValueHook::after_commit` / `tick_animations` also touch `MotionValues::global()`.
    let motion_values = nativeview_motion::MotionValues::new();
    let app = nativeview_example_kitchen_sink_app::create_surface_with_motion_values(
        SurfaceId::ROOT,
        motion_values,
    );
    let mut session = DesktopSession::new(
        RuntimeAppDesktopBridge::new(app),
        SurfaceId::ROOT,
        Viewport { width: 1280.0, height: 1600.0, scale_factor: 1.0 },
        ColorRgba::BLACK,
        false,
    );
    session.attach_shell_capabilities_with_motion(motion_values);
    session.render_and_rasterize().expect("initial rasterize");
    click_test_id(&mut session, "ks-nav-motion");
    let _ = ensure_visible_in_viewport(&mut session, "ks-animation-card");
    settle(&mut session);
    session
}

/// Advances `frames` fixed 1/60 s steps, committing app updates (settled exits) every frame.
fn frames(s: &mut Session, frames: u32) {
    for _ in 0..frames {
        let _ = s.tick_animations_dt(DT);
        s.ingest_frame().expect("frame");
    }
    // Only the last one is looked at, and painting is nearly all the time a frame takes here.
    s.render_and_rasterize().expect("frame");
}

/// 1.5 s of frames: every finite animation of the card has ended (the `animate-spin` and pulse
/// tiles loop forever, so the session never idles on this section).
fn settle(s: &mut Session) {
    frames(s, 90);
}

fn node(s: &Session, id: &str) -> Option<NodeId> {
    s.store().find_by_test_id(id)
}

fn rect(s: &Session, id: &str) -> LayoutRect {
    let n = node(s, id).unwrap_or_else(|| panic!("{id}"));
    s.backend().layout_tree().scene().visual_rect_of(s.store(), n).unwrap_or_else(|| panic!("{id} rect"))
}

fn center_x(r: LayoutRect) -> f32 {
    r.x + r.width / 2.0
}

/// Painted center x of the run of `color` pixels on row `y` between `x0` and `x1` (an in-place
/// projection flight is applied at paint time, so it is read from pixels).
fn painted_run_center(s: &mut Session, y: f32, x0: f32, x1: f32, color: [u8; 3]) -> Option<f32> {
    let px = s.render_and_rasterize().expect("rasterize");
    let (w, rgba) = (px.width() as usize, px.to_rgba8());
    let hit = |x: usize| {
        let i = ((y as usize) * w + x) * 4;
        rgba[i..i + 3].iter().zip(color).all(|(&a, b)| a.abs_diff(b) <= 10)
    };
    let xs: Vec<usize> = (x0 as usize..x1 as usize).filter(|&x| hit(x)).collect();
    Some((*xs.first()? + *xs.last()?) as f32 / 2.0)
}

fn pixel(s: &mut Session, x: f32, y: f32) -> [u8; 3] {
    let px = s.render_and_rasterize().expect("rasterize");
    let rgba = px.to_rgba8();
    let i = ((y as usize) * px.width() as usize + x as usize) * 4;
    [rgba[i], rgba[i + 1], rgba[i + 2]]
}

/// The painted transform of `id` (motion value bindings resolve at paint time).
fn painted(s: &Session, id: &str) -> (f32, f32) {
    let n = node(s, id).unwrap_or_else(|| panic!("{id}"));
    s.backend()
        .scene()
        .local_transform_for_node(n)
        .map_or((0.0, 1.0), |t| (t.translate_x, t.scale_y))
}

fn save_png(s: &mut Session, name: &str) {
    let Some(dir) = std::env::var_os("NV_KS_QA_DIR").filter(|d| !d.is_empty()) else {
        return;
    };
    s.render_and_rasterize().expect("rasterize for QA");
    write_pixel_buffer_png(s.pixel_buffer(), &std::path::Path::new(&dir).join(name)).expect("write QA png");
}

#[test]
fn kitchen_sink_skia_animation_card_presence_tab_pill_and_motion_values() {
    let mut s = session();
    save_png(&mut s, "skia-kitchen-sink-motion-card.png");

    // Presence: hiding keeps the card mounted while it exits, then unmounts it; showing it again
    // enters a new one.
    let card = node(&s, "ks-anim-presence-card").expect("presence card");
    click_test_id(&mut s, "ks-anim-presence-toggle");
    frames(&mut s, 4);
    assert_eq!(node(&s, "ks-anim-presence-card"), Some(card), "still mounted while exiting");
    settle(&mut s);
    assert!(node(&s, "ks-anim-presence-card").is_none(), "unmounted after the exit");
    click_test_id(&mut s, "ks-anim-presence-toggle");
    frames(&mut s, 2);
    assert!(node(&s, "ks-anim-presence-card").is_some());
    settle(&mut s);

    // Tab pill: one shared element flies from the first tab to the third.
    let tabs: Vec<f32> = (0..3).map(|i| center_x(rect(&s, &format!("ks-anim-tab-{i}")))).collect();
    let bar = rect(&s, "ks-anim-tabs");
    // Sample the pill just below its label.
    let y = bar.y + bar.height / 2.0 + 8.0;
    let accent = pixel(&mut s, tabs[0], y);
    let pill_x = |s: &mut Session| painted_run_center(s, y, bar.x, bar.x + bar.width, accent).expect("pill painted");
    assert!((pill_x(&mut s) - tabs[0]).abs() < 2.0);
    click_test_id(&mut s, "ks-anim-tab-2");
    frames(&mut s, 4);
    save_png(&mut s, "skia-kitchen-sink-motion-pill.png");
    let mid = pill_x(&mut s);
    assert!(mid > tabs[0] + 2.0 && mid < tabs[2] - 2.0, "the pill is in flight: {mid} in {tabs:?}");
    settle(&mut s);
    assert!((pill_x(&mut s) - tabs[2]).abs() < 2.0, "rests on the third tab");

    // Motion values: the Timeline raises the bars (staggered) and settles them back; the spring
    // puck travels to the end of its track.
    click_test_id(&mut s, "ks-anim-timeline");
    frames(&mut s, 12);
    let (_, first) = painted(&s, "ks-anim-bar-0");
    let (_, last) = painted(&s, "ks-anim-bar-5");
    assert!(first > last + 0.05 && first > 0.3, "staggered rise: {first} vs {last}");
    save_png(&mut s, "skia-kitchen-sink-motion-timeline.png");
    // Rise (stagger + bouncy springs), pause, and staggered settle take about 2 s.
    frames(&mut s, 180);
    assert!((painted(&s, "ks-anim-bar-0").1 - 0.25).abs() < 1e-3, "back at rest");
    click_test_id(&mut s, "ks-anim-spring");
    settle(&mut s);
    assert!((painted(&s, "ks-anim-puck").0 - 192.0).abs() < 1e-2, "the puck rests at the end");
}
