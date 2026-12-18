//! Live headless-Chrome `wasm-bindgen-test` DOM and solver-telemetry verification for
//! `packages/modules/scroll-physics/example`.

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use nativeview_scroll_physics::{
    DetentSnap, FixedExtentSnap, PageSnap, PlatformScrollPhysics, ScrollBehavior, SnapPhysics,
    SnapQuery, rubber_band_forward,
};
use nativeview_scroll_physics_showcase::state::{
    DETENT_STOPS, FLING_VELOCITY, MAX_OFFSET, OVERSCROLL_PULL_PT, ProfilePreset, ProfileShowcase, ROW_HEIGHT,
    SnapPreset, VIEWPORT_HEIGHT,
};
use nativeview_scroll_physics_showcase::web::start_scroll_physics_showcase;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

fn click_test_id(container: &web_sys::Element, test_id: &str) {
    let selector = format!("[data-testid='{test_id}']");
    let el: web_sys::HtmlElement = container
        .query_selector(&selector)
        .expect("querySelector")
        .expect("missing button test_id")
        .dyn_into()
        .expect("HtmlElement");
    el.click();
}

fn text_of(container: &web_sys::Element, test_id: &str) -> String {
    let selector = format!("[data-testid='{test_id}']");
    container
        .query_selector(&selector)
        .expect("querySelector")
        .expect("missing text test_id")
        .text_content()
        .unwrap_or_default()
}

#[wasm_bindgen_test]
fn web_scroll_physics_showcase_matches_live_profile_snap_and_rubber_band_outputs() {
    let window = web_sys::window().expect("browser window");
    let document = window.document().expect("browser document");
    let body = document.body().expect("document body");

    let mount_id = "nv-scroll-physics-showcase-browser-test";
    if let Some(old) = document.get_element_by_id(mount_id) {
        old.remove();
    }
    let container = document.create_element("div").expect("create div");
    container.set_id(mount_id);
    body.append_child(&container).expect("append mount div");

    let handle = start_scroll_physics_showcase(mount_id).expect("start_scroll_physics_showcase");

    // 1. Initial Apple + DetentSnap fling matches closed-form DetentSnap::snap_target.
    let apple_decay = PlatformScrollPhysics::apple().profile().decay_spec();
    let apple_proj = apple_decay.projected_distance(FLING_VELOCITY);
    let expected_apple_detent = DetentSnap::new(&DETENT_STOPS)
        .snap_target(SnapQuery {
            position: 0.0,
            velocity: FLING_VELOCITY,
            projected_position: apple_proj,
            viewport: VIEWPORT_HEIGHT,
            max_offset: MAX_OFFSET,
        })
        .expect("Apple DetentSnap target");
    assert_eq!(
        text_of(&container, "telemetry-snap"),
        format!("{expected_apple_detent:.1} pt")
    );
    assert_eq!(
        text_of(&container, "telemetry-offset"),
        format!("{expected_apple_detent:.1} pt")
    );
    assert!(
        container
            .query_selector("[data-testid='showcase-scroll']")
            .expect("query scroll card")
            .is_some(),
        "live showcase-scroll container must mount in DOM"
    );

    // 2. Switch to Windows profile: lower deceleration projects to 180.0 pt detent.
    click_test_id(&container, ProfilePreset::Windows.test_id());
    handle.flush();
    let win_decay = PlatformScrollPhysics::windows().profile().decay_spec();
    let win_proj = win_decay.projected_distance(FLING_VELOCITY);
    let expected_win_detent = DetentSnap::new(&DETENT_STOPS)
        .snap_target(SnapQuery {
            position: 0.0,
            velocity: FLING_VELOCITY,
            projected_position: win_proj,
            viewport: VIEWPORT_HEIGHT,
            max_offset: MAX_OFFSET,
        })
        .expect("Windows DetentSnap target");
    assert_eq!(
        text_of(&container, "telemetry-snap"),
        format!("{expected_win_detent:.1} pt")
    );
    assert!(text_of(&container, "telemetry-profile").contains("48 pt/line"));
    assert!(text_of(&container, "override-meta").contains("Clamp"));

    // 3. Switch back to Apple, Reset, select PageSnap, click Fling Down -> exact PageSnap target.
    click_test_id(&container, ProfilePreset::Apple.test_id());
    handle.flush();
    click_test_id(&container, "action-reset");
    handle.flush();
    assert_eq!(text_of(&container, "telemetry-offset"), "0.0 pt");

    click_test_id(&container, SnapPreset::Page.test_id());
    handle.flush();
    click_test_id(&container, "action-fling-down");
    handle.flush();
    let expected_page = PageSnap
        .snap_target(SnapQuery {
            position: 0.0,
            velocity: FLING_VELOCITY,
            projected_position: apple_proj,
            viewport: VIEWPORT_HEIGHT,
            max_offset: MAX_OFFSET,
        })
        .expect("PageSnap target");
    assert_eq!(
        text_of(&container, "telemetry-snap"),
        format!("{expected_page:.1} pt")
    );

    // 4. Switch to FixedExtentSnap -> exact 72pt multiple target.
    click_test_id(&container, SnapPreset::FixedExtent.test_id());
    handle.flush();
    let expected_fixed = FixedExtentSnap::new(ROW_HEIGHT, 0.0)
        .snap_target(SnapQuery {
            position: 0.0,
            velocity: FLING_VELOCITY,
            projected_position: apple_proj,
            viewport: VIEWPORT_HEIGHT,
            max_offset: MAX_OFFSET,
        })
        .expect("FixedExtentSnap target");
    assert_eq!(
        text_of(&container, "telemetry-snap"),
        format!("{expected_fixed:.1} pt")
    );

    // 5. Overscroll Pull +160: Apple matches rubber_band_forward(160, 200), Android clamps to 0.0.
    click_test_id(&container, "action-overscroll");
    handle.flush();
    let expected_rb = rubber_band_forward(OVERSCROLL_PULL_PT, VIEWPORT_HEIGHT);
    assert_eq!(
        text_of(&container, "telemetry-overscroll"),
        format!("{expected_rb:.1} pt")
    );

    click_test_id(&container, ProfilePreset::Android.test_id());
    handle.flush();
    assert_eq!(text_of(&container, "telemetry-overscroll"), "0.0 pt");

    // 6. Wheel +3L on Linux uses InstantWheel (0 frames, 120.0 pt) vs Windows SmoothWheel (>0 frames, 144.0 pt).
    click_test_id(&container, "action-reset");
    handle.flush();
    click_test_id(&container, ProfilePreset::Linux.test_id());
    handle.flush();
    click_test_id(&container, "action-wheel");
    handle.flush();
    assert_eq!(text_of(&container, "telemetry-offset"), "120.0 pt");
    assert_eq!(text_of(&container, "telemetry-steps"), "0 frames");

    click_test_id(&container, ProfilePreset::Windows.test_id());
    handle.flush();
    assert_eq!(text_of(&container, "telemetry-offset"), "144.0 pt");
    assert_ne!(text_of(&container, "telemetry-steps"), "0 frames");

    // Touch ScrollBehavior import check via PlatformScrollPhysics.
    let linux_engine = PlatformScrollPhysics::linux();
    assert_eq!(linux_engine.behavior().px_per_line(), 40.0);

    drop(handle);
    container.remove();
}
