//! Integration tests for Kitchen Sink's `ScrollSnapShowcase` across Skia + `PlatformScrollPhysics`
//! and Web SSR: verifies horizontal carousel & vertical picker snap settling, live 0-based
//! `on_scroll_snap` index readouts, `Mandatory`/`Proximity` + `Normal`/`Always` toggles, and
//! `Scroll::AXES` derivation when `on_scroll_snap` is attached alongside `overflow-x: auto`.

use nativeview_abi::{EventBatchBuf, FrameId, NodeId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_web::WebBackend;
use nativeview_engine::{RuntimeApp, StoreBackend, Viewport};
use nativeview_example_kitchen_sink_app::create_surface;
use nativeview_layout::{
    ScrollGestureEnd, ScrollInputKind, ScrollPhysicsEngine, ScrollTouchPhase,
};
use nativeview_scroll_physics::PlatformScrollPhysics;
use nativeview_tables::TestIdExt;

use crate::common::{press_test_id, register_all_skia_systems, register_all_web_systems, text_of};

fn open_layout_skia(vp: Viewport) -> (nativeview_app::ReactiveRuntimeApp, SkiaBackend) {
    let mut app = create_surface(SurfaceId::ROOT);
    let mut skia = SkiaBackend::new();
    register_all_skia_systems(&mut skia);
    let mut physics = PlatformScrollPhysics::apple();
    physics.set_synthetic_momentum(true);
    skia.set_scroll_physics(Box::new(physics));
    skia.set_viewport(SurfaceId::ROOT, vp);
    app.commit_to(FrameId(1), &mut skia)
        .expect("initial skia commit");

    let nav_id = app
        .surface()
        .store()
        .get_by_test_id("ks-nav-layout")
        .expect("ks-nav-layout mounted");
    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::ROOT, nav_id, TimestampUs(2_000), 10.0, 10.0);
    app.dispatch_events(batch.as_validated());
    app.commit_to(FrameId(2), &mut skia)
        .expect("layout skia commit");
    (app, skia)
}

fn fling_skia_container(
    app: &mut nativeview_app::ReactiveRuntimeApp,
    skia: &mut SkiaBackend,
    container: NodeId,
    initial_delta: (f32, f32),
    release_velocity: (f32, f32),
    ts: u64,
    frame: u64,
) {
    let mut batch = EventBatchBuf::with_capacity(8, 0);
    {
        let store = app.surface().store();
        skia.clear_physics_snapped_nodes();
        skia.apply_scroll_chain(
            store,
            container,
            initial_delta.0,
            initial_delta.1,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Started,
                timestamp_ms: 100,
            },
        );
        skia.apply_scroll_chain(
            store,
            container,
            initial_delta.0,
            initial_delta.1,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Moved,
                timestamp_ms: 116,
            },
        );
        skia.layout_tree_mut().scene_mut().end_scroll_gesture(
            store,
            132,
            ScrollGestureEnd {
                cancelled: false,
                release_velocity: Some(release_velocity),
            },
        );
        for _ in 0..240 {
            let (active, _) = skia.step_scroll_physics(store, 1.0 / 60.0);
            if !active {
                break;
            }
        }
        let snapped: Vec<NodeId> = skia.last_physics_snapped_nodes().to_vec();
        assert!(
            snapped.contains(&container),
            "expected {container:?} in snapped nodes {snapped:?}"
        );
        skia.layout_tree().scene().push_scroll_snap_events(
            store,
            SurfaceId::ROOT,
            TimestampUs(ts),
            &snapped,
            false,
            &mut batch,
        );
    }
    app.dispatch_events(batch.as_validated());
    app.commit_to(FrameId(frame), skia)
        .expect("snap commit");
}

#[test]
fn scroll_snap_showcase_skia_fling_settles_and_updates_readouts() {
    let vp = Viewport {
        width: 1280.0,
        height: 900.0,
        scale_factor: 1.0,
    };
    let (mut app, mut skia) = open_layout_skia(vp);

    let carousel = app
        .surface()
        .store()
        .get_by_test_id("ks-snap-carousel")
        .expect("ks-snap-carousel mounted");
    let picker = app
        .surface()
        .store()
        .get_by_test_id("ks-snap-picker")
        .expect("ks-snap-picker mounted");

    assert_eq!(text_of(&app, "ks-snap-carousel-readout"), "Card 1 / 6");
    assert_eq!(
        text_of(&app, "ks-snap-picker-readout"),
        "Selected: 08:00 AM (1 / 8)"
    );

    // Fling the horizontal carousel forward via SkiaBackend + PlatformScrollPhysics.
    fling_skia_container(&mut app, &mut skia, carousel, (20.0, 0.0), (1_100.0, 0.0), 10_000, 3);
    let settled_card_text = text_of(&app, "ks-snap-carousel-readout");
    assert!(
        settled_card_text != "Card 1 / 6"
            && settled_card_text.starts_with("Card ")
            && settled_card_text.ends_with(" / 6"),
        "expected carousel fling to snap past Card 1, got: {settled_card_text}"
    );
    let car_off = skia.scroll_offset(carousel);
    let car_rect = skia
        .visual_rect_of(app.surface().store(), carousel)
        .expect("carousel rect");
    let car_mid = car_rect.x + car_rect.width * 0.5;
    let active_idx: usize = settled_card_text
        .trim_start_matches("Card ")
        .split(' ')
        .next()
        .unwrap()
        .parse::<usize>()
        .unwrap()
        - 1;
    let active_card_node = app
        .surface()
        .store()
        .get_by_test_id(&format!("ks-snap-card-{active_idx}"))
        .expect("active card node");
    let card_rect = skia
        .visual_rect_of(app.surface().store(), active_card_node)
        .expect("active card rect");
    let visual_card_mid = card_rect.x + card_rect.width * 0.5;
    assert!(
        (visual_card_mid - car_mid).abs() < 2.0,
        "snapped card {active_idx} midpoint {visual_card_mid} must align with carousel midpoint {car_mid} (off={car_off:?})"
    );

    // Fling the vertical wheel picker downward (items carry `snap-always`).
    fling_skia_container(&mut app, &mut skia, picker, (0.0, 10.0), (0.0, 1_400.0), 20_000, 4);
    let settled_pick_text = text_of(&app, "ks-snap-picker-readout");
    assert_eq!(
        settled_pick_text, "Selected: 09:00 AM (2 / 8)",
        "snap-always wheel picker must stop on the next slot (09:00 AM), got: {settled_pick_text}"
    );
    let pick_off = skia.scroll_offset(picker);
    assert!(
        (pick_off.1 - 48.0).abs() < 1.5,
        "picker slot 1 must rest at y=48.0, got y={}",
        pick_off.1
    );

    // Verify Web SSR emits horizontal overflow-x:auto + CSS scroll-snap declarations.
    let mut web = WebBackend::new();
    register_all_web_systems(&mut web);
    web.set_viewport(SurfaceId::ROOT, vp);
    let ssr = web.render_ssr(app.surface().store());
    assert!(
        ssr.style_css.contains("overflow-x:auto;overflow-y:clip;"),
        "carousel must emit horizontal overflow-x:auto CSS"
    );
    assert!(
        ssr.style_css.contains("scroll-snap-type:x mandatory"),
        "missing carousel scroll-snap-type CSS"
    );
    assert!(
        ssr.style_css.contains("scroll-snap-type:y mandatory"),
        "missing picker scroll-snap-type CSS"
    );
    assert!(
        ssr.style_css.contains("scroll-snap-align:center"),
        "missing scroll-snap-align:center CSS"
    );
    assert!(
        ssr.style_css.contains("scroll-snap-stop:always"),
        "missing scroll-snap-stop:always CSS"
    );

    // Toggle strictness & stop buttons on HeadlessBackend to verify reactive style updates.
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(SurfaceId::ROOT, vp);
    press_test_id(&mut app, &mut headless, "ks-snap-strictness-toggle", 5);
    press_test_id(&mut app, &mut headless, "ks-snap-stop-toggle", 6);
    assert_eq!(
        text_of(&app, "ks-snap-strictness-toggle"),
        "Strictness: Proximity"
    );
    assert_eq!(text_of(&app, "ks-snap-stop-toggle"), "Stop: Always");
}
