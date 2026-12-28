use nativeview_abi::{
    infer_browser_viewport_alignment, BrowserViewportAlignment, DisplayCornerRadii,
    FoldableDisplayMode, HostServiceId, NvHostEventBatchRef, NvHostEventKind, SafariToolbarMode,
    SafariViewportInput, ScreenOrientationKind, SurfaceId, NV_EVENT_WINDOW_DISPLAY_CORNERS,
    NV_EVENT_WINDOW_DISPLAY_CUTOUT, NV_EVENT_WINDOW_KEYBOARD_INSETS, NV_EVENT_WINDOW_POINTER_KIND,
    NV_EVENT_WINDOW_SAFE_AREA_INSETS, SERVICE_WINDOW,
};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web::WebBackend;
use nativeview_engine::Viewport;
use nativeview_interop::traits::{
    decode_display_corners_payload, decode_keyboard_insets_payload, decode_pointer_kind_payload,
    decode_safe_area_insets_payload, use_trait,
};
use nativeview_abi::keyboard::{effective_bottom_inset, KeyboardInsetFlags};
use nativeview_interop::Printing;
use nativeview_view::{Text, View};

use super::keyboard::{
    keyboard_insets_from_visual_viewport, BrowserKeyboardTier, KeyboardTracker, ViewportSample,
};
use super::*;
use crate::session::WebAppSession;

fn records(batch: &[u8]) -> Vec<(u32, Vec<u8>)> {
    NvHostEventBatchRef::parse(batch)
        .expect("canonical NVHB batch")
        .iter()
        .map(|r| {
            assert_eq!(r.kind, NvHostEventKind::Push);
            assert_eq!(r.service_id, HostServiceId(SERVICE_WINDOW));
            (r.method_or_event_or_channel, r.payload.to_vec())
        })
        .collect()
}

#[test]
fn a_turned_phone_has_its_cutout_where_its_top_points_to() {
    use nativeview_abi::DisplayCutoutEdge::{Left, None as Unknown, Right};
    for (angle, edge) in
        [(Some(90), Left), (Some(270), Right), (Some(0), Unknown), (Some(180), Unknown), (None, Unknown)]
    {
        assert_eq!(landscape_cutout_edge(angle), edge, "{angle:?}");
    }
}

#[test]
fn parse_css_px_handles_valid_edge_and_malformed_values() {
    assert_eq!(parse_css_px("59px"), 59.0);
    assert_eq!(parse_css_px("12.5px"), 12.5);
    assert_eq!(parse_css_px("  24.25 px "), 24.25);
    for zero in ["0", "0px", "-0px", "-4px", "NaN", "inf", "-inf", "infinity", "infpx", "", "   ", "auto", "1rem", "10%"] {
        assert_eq!(parse_css_px(zero).to_bits(), 0.0f32.to_bits(), "{zero:?}");
    }
}

#[test]
fn dark_match_maps_to_color_scheme() {
    assert_eq!(color_scheme_from_dark_match(false), ColorScheme::Light);
    assert_eq!(color_scheme_from_dark_match(true), ColorScheme::Dark);
}

#[test]
fn env_signals_set_algebra() {
    let s = EnvSignals::SAFE_AREA.union(EnvSignals::KEYBOARD);
    assert!(s.contains(EnvSignals::SAFE_AREA) && s.contains(EnvSignals::KEYBOARD));
    assert!(!s.contains(EnvSignals::COLOR_SCHEME));
    let appearance = EnvSignals::COLOR_SCHEME
        .union(EnvSignals::POINTER)
        .union(EnvSignals::PRINT_END)
        .union(EnvSignals::REDUCED_MOTION)
        .union(EnvSignals::HIGH_CONTRAST);
    assert_eq!(s.union(appearance), EnvSignals::ALL);
    assert_eq!(EnvSignals::ALL.without(s), appearance);
    assert!(EnvSignals::ALL.without(EnvSignals::ALL).is_empty());
    assert!(EnvSignals::NONE.is_empty() && !EnvSignals::KEYBOARD.is_empty());
}

#[test]
fn encode_emits_only_changed_insets_in_canonical_order() {
    let base = WindowEnv::INITIAL;
    assert_eq!(encode_env_changes(&base, &base), None);
    // A color-scheme-only change carries no inset record.
    let dark = WindowEnv { color_scheme: Some(ColorScheme::Dark), ..base };
    assert_eq!(encode_env_changes(&base, &dark), None);

    let touch = WindowEnv { pointer_kind: Some(PointerKind::Coarse), ..base };
    let recs = records(&encode_env_changes(&base, &touch).unwrap());
    assert_eq!(recs.len(), 1);
    assert_eq!(decode_pointer_kind_payload(&recs[0].1), Some(PointerKind::Coarse));
    assert_eq!(encode_env_changes(&touch, &touch), None);

    let kb = KeyboardInsets::new(336.0, 0, KeyboardInsetFlags::VISIBLE);
    let next = WindowEnv { keyboard: kb, ..base };
    let recs = records(&encode_env_changes(&base, &next).unwrap());
    assert_eq!(recs.len(), 1);
    assert_eq!(recs[0].0, NV_EVENT_WINDOW_KEYBOARD_INSETS);
    assert_eq!(decode_keyboard_insets_payload(&recs[0].1), Some(kb));

    let both = WindowEnv { safe_area: SafeAreaInsets::new(59.0, -4.0, 34.0, f32::NAN), keyboard: kb, ..base };
    let recs = records(&encode_env_changes(&base, &both).unwrap());
    assert_eq!(recs.iter().map(|r| r.0).collect::<Vec<_>>(), [NV_EVENT_WINDOW_SAFE_AREA_INSETS, NV_EVENT_WINDOW_KEYBOARD_INSETS]);
    assert_eq!(decode_safe_area_insets_payload(&recs[0].1), Some(SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0)));

    // Changes that sanitize to the same insets are no change.
    let noisy = WindowEnv { safe_area: SafeAreaInsets::new(-1.0, f32::NAN, 0.0, f32::INFINITY), ..base };
    assert_eq!(encode_env_changes(&base, &noisy), None);
    // Hiding the keyboard is a change.
    let recs = records(&encode_env_changes(&next, &base).unwrap());
    assert_eq!(decode_keyboard_insets_payload(&recs[0].1), Some(KeyboardInsets::HIDDEN));
}

#[test]
fn printing_lasts_from_its_event_to_the_other() {
    let (begin, end) = (EnvSignals::PRINT_BEGIN, EnvSignals::PRINT_END);
    assert!(begin.printing(false) && begin.printing(true));
    assert!(!end.printing(true) && !end.printing(false));
    assert!(EnvSignals::KEYBOARD.printing(true), "a keyboard sample in between ends nothing");
    assert!(!EnvSignals::KEYBOARD.printing(false));
    assert!(!begin.union(end).printing(false), "both waited: the paper is out");
    assert!(!EnvSignals::ALL.printing(true), "a surface that resumes is not being printed");
}

#[test]
fn a_view_can_differ_on_paper() {
    let view = || Text(|| if use_trait::<Printing>() { "paper" } else { "screen" });
    let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, view);
    let mut session = WebAppSession::new_reactive(SurfaceId::ROOT, app, |_| {}, WebBackend::new(), Viewport::default());
    session.render_and_submit().expect("frame 1");
    for (printing, words) in [(true, "paper"), (false, "screen")] {
        assert!(session.seed_printing(printing));
        assert!(!session.seed_printing(printing), "said once");
        session.render_and_submit().expect("a frame");
        assert!(session.render_html().contains(words), "{}", session.render_html());
    }
}

fn readout_session() -> WebAppSession {
    fn app_view() -> impl View {
        Text(move || {
            let kb = use_trait::<KeyboardInsets>();
            let sa = use_trait::<SafeAreaInsets>();
            let scheme = match use_trait::<ColorScheme>() {
                ColorScheme::Dark => "dark",
                ColorScheme::Light => "light",
            };
            format!(
                "kb={}:{}:{} sa={}:{} eff={} {scheme}",
                kb.visible(),
                kb.height,
                kb.os_adjusts_resize(),
                sa.top,
                sa.bottom,
                effective_bottom_inset(sa.bottom, kb)
            )
        })
    }
    let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, app_view);
    WebAppSession::new_reactive(SurfaceId::ROOT, app, |_| {}, WebBackend::new(), Viewport::default())
}

/// Drives a `visualViewport` tracker through a session exactly as the live source does: sample,
/// encode the change, seed before Frame 1, dispatch after it.
#[test]
fn keyboard_samples_reach_the_trait_store_through_window_host_events() {
    let mut session = readout_session();
    let mut tracker = KeyboardTracker::new(BrowserKeyboardTier::VisualViewport, true);
    let sample = |h: f32, vh: f32, focus: bool| ViewportSample {
        layout_width: 393.0,
        layout_height: h,
        visual_height: vh,
        visual_offset_top: 0.0,
        visual_scale: 1.0,
        editable_focus: focus,
        ..ViewportSample::default()
    };

    // Pre-boot seed: safe area + hidden keyboard + light scheme render in Frame 1.
    let mut last = WindowEnv::INITIAL;
    let boot = WindowEnv {
        safe_area: SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0),
        display_cutout: DisplayCutout::dynamic_island(393.0),
        display_corners: DisplayCornerRadii::ZERO,
        browser_alignment: BrowserViewportAlignment::NONE,
        keyboard: tracker.read(sample(852.0, 852.0, false)).insets,
        color_scheme: Some(ColorScheme::Light),
        pointer_kind: None,
        printing: false,
        reduced_motion: false,
        high_contrast: false,
    };
    assert!(session.seed_host_events(&encode_env_changes(&last, &boot).unwrap()));
    last = boot;
    session.render_and_submit().expect("frame 1");
    assert!(session.render_html().contains("kb=false:0:false sa=59:34 eff=34 light"), "{}", session.render_html());

    // Overlay keyboard (iOS Safari): max(safe, keyboard), never the sum.
    let open = WindowEnv { keyboard: tracker.read(sample(852.0, 516.0, true)).insets, ..last };
    assert_eq!(open.keyboard, keyboard_insets_from_visual_viewport(852.0, 516.0, 0.0, 1.0));
    assert!(session.dispatch_host_events(&encode_env_changes(&last, &open).unwrap()).unwrap().is_some());
    last = open;
    assert!(session.render_html().contains("kb=true:336:false sa=59:34 eff=336"), "{}", session.render_html());

    // Layout-resize keyboard (Chrome with `resizes-content`): the surface already shrank.
    let closed = WindowEnv { keyboard: tracker.read(sample(852.0, 852.0, false)).insets, ..last };
    assert!(session.dispatch_host_events(&encode_env_changes(&last, &closed).unwrap()).unwrap().is_some());
    last = closed;
    let resized = WindowEnv { keyboard: tracker.read(sample(516.0, 516.0, true)).insets, ..last };
    assert!(session.dispatch_host_events(&encode_env_changes(&last, &resized).unwrap()).unwrap().is_some());
    last = resized;
    assert!(session.render_html().contains("kb=true:336:true sa=59:34 eff=0"), "{}", session.render_html());

    // A repeated identical sample encodes nothing and commits no frame.
    let again = WindowEnv { keyboard: tracker.read(sample(516.0, 516.0, true)).insets, ..last };
    assert_eq!(encode_env_changes(&last, &again), None);

    // Dismissal restores the safe-area bottom.
    let dismissed = WindowEnv { keyboard: tracker.read(sample(852.0, 852.0, true)).insets, ..last };
    assert!(session.dispatch_host_events(&encode_env_changes(&last, &dismissed).unwrap()).unwrap().is_some());
    assert!(session.render_html().contains("kb=false:0:false sa=59:34 eff=34"), "{}", session.render_html());

    // Color scheme rides the session's color-scheme input.
    assert!(session.set_color_scheme(ColorScheme::Dark).unwrap().is_some());
    assert!(session.render_html().contains(" dark"), "{}", session.render_html());
    assert!(session.set_color_scheme(ColorScheme::Dark).unwrap().is_none());
}

#[test]
fn the_motion_preference_reaches_views_and_follows_changes() {
    fn app_view() -> impl View {
        Text(|| format!("reduced={}", use_trait::<nativeview_interop::traits::ReducedMotion>()))
    }
    let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, app_view);
    let mut session = WebAppSession::new_reactive(SurfaceId::ROOT, app, |_| {}, WebBackend::new(), Viewport::default());
    let full = WindowEnv::INITIAL;
    let reduced = WindowEnv { reduced_motion: true, ..full };
    // Reduced motion rides the typed session setter, not the NVHB inset batch.
    assert_eq!(encode_env_changes(&full, &reduced), None);

    assert!(session.seed_reduced_motion(true));
    assert!(!session.seed_reduced_motion(true), "idempotent");
    session.render_and_submit().expect("frame 1");
    assert!(session.render_html().contains("reduced=true"), "already in the first frame: {}", session.render_html());

    assert!(session.seed_reduced_motion(false));
    session.render_and_submit().expect("frame 2");
    assert!(session.render_html().contains("reduced=false"), "{}", session.render_html());
}

#[test]
fn the_high_contrast_preference_reaches_views_and_follows_changes() {
    fn app_view() -> impl View {
        Text(|| format!("hc={}", use_trait::<nativeview_interop::traits::HighContrast>()))
    }
    let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, app_view);
    let mut session = WebAppSession::new_reactive(SurfaceId::ROOT, app, |_| {}, WebBackend::new(), Viewport::default());
    let normal = WindowEnv::INITIAL;
    let hc = WindowEnv { high_contrast: true, ..normal };
    assert_eq!(encode_env_changes(&normal, &hc), None);

    assert!(session.seed_high_contrast(true));
    assert!(!session.seed_high_contrast(true), "idempotent");
    session.render_and_submit().expect("frame 1");
    assert!(session.render_html().contains("hc=true"), "already in frame 1: {}", session.render_html());

    assert!(session.seed_high_contrast(false));
    session.render_and_submit().expect("frame 2");
    assert!(session.render_html().contains("hc=false"), "{}", session.render_html());
}

#[test]
fn display_corners_diff_encode_sanitize_and_fit_full_batch() {
    let base = WindowEnv::INITIAL;
    let iphone = DisplayCornerRadii::uniform(55.0, true);
    let with_corners = WindowEnv { display_corners: iphone, ..base };
    let batch = encode_env_changes(&base, &with_corners).expect("corners change emits batch");
    let recs = records(&batch);
    assert_eq!(recs.len(), 1);
    assert_eq!(recs[0].0, NV_EVENT_WINDOW_DISPLAY_CORNERS);
    assert_eq!(recs[0].1.len(), 20);
    assert_eq!(decode_display_corners_payload(&recs[0].1), Some(iphone));

    // Repeated identical corners emit nothing.
    assert_eq!(encode_env_changes(&with_corners, &with_corners), None);

    // Dirty values that sanitize to ZERO are a no-op against INITIAL.
    let noisy = WindowEnv {
        display_corners: DisplayCornerRadii {
            top_left: f32::NAN,
            top_right: -10.0,
            bottom_right: f32::INFINITY,
            bottom_left: -0.0,
            continuous: 0,
        },
        ..base
    };
    assert_eq!(encode_env_changes(&base, &noisy), None);

    // All 5 window events together fit in a single NVHB batch without truncation.
    let all_changed = WindowEnv {
        safe_area: SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0),
        display_cutout: DisplayCutout::dynamic_island(393.0),
        display_corners: iphone,
        keyboard: KeyboardInsets::new(336.0, 0, KeyboardInsetFlags::VISIBLE),
        pointer_kind: Some(PointerKind::Coarse),
        ..base
    };
    let full = records(&encode_env_changes(&base, &all_changed).expect("all 5 events fit"));
    assert_eq!(
        full.iter().map(|r| r.0).collect::<Vec<_>>(),
        [
            NV_EVENT_WINDOW_SAFE_AREA_INSETS,
            NV_EVENT_WINDOW_DISPLAY_CUTOUT,
            NV_EVENT_WINDOW_DISPLAY_CORNERS,
            NV_EVENT_WINDOW_KEYBOARD_INSETS,
            NV_EVENT_WINDOW_POINTER_KIND,
        ]
    );
}

#[test]
fn standalone_fallback_delegates_to_from_iphone_screen_and_rejects_desktop_or_browser() {
    let di_portrait = SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0);
    let di_landscape = SafeAreaInsets::new(0.0, 59.0, 21.0, 59.0);
    let mini_landscape = SafeAreaInsets::new(0.0, 50.0, 21.0, 50.0);
    let notch_12 = SafeAreaInsets::new(47.0, 0.0, 34.0, 0.0);
    let notch_x = SafeAreaInsets::new(44.0, 0.0, 34.0, 0.0);

    // Desktop, iPad, and non-standalone browser tabs always report ZERO.
    assert_eq!(resolve_browser_display_corners(BrowserViewportAlignment::NONE, 1440.0, 900.0, 2.0, SafeAreaInsets::ZERO, true), DisplayCornerRadii::ZERO);
    assert_eq!(resolve_browser_display_corners(BrowserViewportAlignment::NONE, 393.0, 852.0, 3.0, di_portrait, false), DisplayCornerRadii::ZERO);
    assert_eq!(resolve_browser_display_corners(BrowserViewportAlignment::NONE, 820.0, 1180.0, 2.0, di_portrait, true), DisplayCornerRadii::ZERO);
    assert_eq!(resolve_browser_display_corners(BrowserViewportAlignment::NONE, 393.0, 852.0, 3.0, SafeAreaInsets::ZERO, true), DisplayCornerRadii::ZERO);
    // Standalone iPhones delegate to DisplayCornerRadii::from_iphone_screen (portrait & landscape).
    assert_eq!(resolve_browser_display_corners(BrowserViewportAlignment::NONE, 393.0, 852.0, 3.0, di_portrait, true), DisplayCornerRadii::iphone_15());
    assert_eq!(resolve_browser_display_corners(BrowserViewportAlignment::NONE, 852.0, 393.0, 3.0, di_landscape, true), DisplayCornerRadii::iphone_15());
    assert_eq!(resolve_browser_display_corners(BrowserViewportAlignment::NONE, 390.0, 844.0, 3.0, notch_12, true), DisplayCornerRadii::iphone_14());
    assert_eq!(resolve_browser_display_corners(BrowserViewportAlignment::NONE, 375.0, 812.0, 3.0, notch_x, true), DisplayCornerRadii::iphone_x());
    assert_eq!(resolve_browser_display_corners(BrowserViewportAlignment::NONE, 812.0, 375.0, 3.0, mini_landscape, true), DisplayCornerRadii::iphone_13_mini());
}

#[test]
fn display_corners_reach_reactive_views_via_window_host_events() {
    fn view() -> impl View {
        Text(|| {
            let c = use_trait::<DisplayCornerRadii>();
            format!("dc={}:{}:{}:{}:{}", c.top_left, c.top_right, c.bottom_right, c.bottom_left, c.is_continuous())
        })
    }
    let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, view);
    let mut session = WebAppSession::new_reactive(SurfaceId::ROOT, app, |_| {}, WebBackend::new(), Viewport::default());
    let base = WindowEnv::INITIAL;
    let next = WindowEnv { display_corners: DisplayCornerRadii::new(55.0, 55.0, 55.0, 55.0, true), ..base };
    assert!(session.seed_host_events(&encode_env_changes(&base, &next).unwrap()));
    session.render_and_submit().expect("frame 1");
    assert!(session.render_html().contains("dc=55:55:55:55:true"), "{}", session.render_html());
}

const UA_IOS26: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.5 Mobile/15E148 Safari/604.1";
const UA_IOS27: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.2 Mobile/15E148 Safari/604.1";
const UA_IOS18: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_3 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.3 Mobile/15E148 Safari/604.1";
const UA_CHROME_IOS: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) CriOS/135.0.0.0 Mobile/15E148 Safari/604.1";
const UA_FIREFOX_IOS: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) FxiOS/135.0 Mobile/15E148 Safari/605.1.15";
const UA_DESKTOP26: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.5 Safari/605.1.15";
const UA_DESKTOP_CHROME: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/135.0.0.0 Safari/537.36";

#[allow(clippy::too_many_arguments)]
fn safari_input(
    ua: &'static str,
    w: f32,
    h: f32,
    dpr: f32,
    svh: f32,
    lvh: f32,
    vw: f32,
    vh: f32,
) -> SafariViewportInput<'static> {
    SafariViewportInput {
        user_agent: ua,
        screen_width: w,
        screen_height: h,
        dpr,
        max_touch_points: 5,
        portrait: w < h,
        small_viewport_height: svh,
        large_viewport_height: lvh,
        viewport_width: vw,
        viewport_height: vh,
        visual_viewport_height: vh,
        ..Default::default()
    }
}

#[test]
fn screen_orientation_kind_parses_standard_w3c_types() {
    assert_eq!(screen_orientation_kind(Some("portrait-primary")), ScreenOrientationKind::PortraitPrimary);
    assert_eq!(screen_orientation_kind(Some("portrait-secondary")), ScreenOrientationKind::PortraitSecondary);
    assert_eq!(screen_orientation_kind(Some("landscape-primary")), ScreenOrientationKind::LandscapePrimary);
    assert_eq!(screen_orientation_kind(Some("landscape-secondary")), ScreenOrientationKind::LandscapeSecondary);
    assert_eq!(screen_orientation_kind(Some("unknown")), ScreenOrientationKind::Unknown);
    assert_eq!(screen_orientation_kind(None), ScreenOrientationKind::Unknown);
}

#[test]
fn resolve_browser_display_corners_covers_safari_pwa_duo_square_and_desktop() {
    let di_sa = SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0);

    // iPhone 17 Pro (402x874@3, origin 62, lvh = 754) across Compact, Bottom, and Top Safari modes.
    let compact = infer_browser_viewport_alignment(safari_input(UA_IOS26, 402.0, 874.0, 3.0, 714.0, 754.0, 402.0, 714.0));
    let bottom = infer_browser_viewport_alignment(safari_input(UA_IOS26, 402.0, 874.0, 3.0, 654.0, 754.0, 402.0, 654.0));
    let top = infer_browser_viewport_alignment(safari_input(UA_IOS26, 402.0, 874.0, 3.0, 660.0, 874.0, 402.0, 768.0));
    assert_eq!((compact.toolbar_mode, bottom.toolbar_mode, top.toolbar_mode), (SafariToolbarMode::Compact, SafariToolbarMode::Bottom, SafariToolbarMode::Top));
    for al in [compact, bottom, top] {
        assert!(al.can_render_under_toolbar);
        assert_eq!(resolve_browser_display_corners(al, 402.0, 874.0, 3.0, SafeAreaInsets::ZERO, false), DisplayCornerRadii::iphone_16_pro());
    }

    // Request Desktop Website mode on iPhone 17 Pro (Macintosh UA + maxTouchPoints >= 2).
    let req_desk = infer_browser_viewport_alignment(safari_input(UA_DESKTOP26, 402.0, 874.0, 3.0, 714.0, 754.0, 402.0, 714.0));
    assert!(req_desk.is_iphone && req_desk.can_render_under_toolbar);
    assert_eq!(resolve_browser_display_corners(req_desk, 402.0, 874.0, 3.0, SafeAreaInsets::ZERO, false), DisplayCornerRadii::iphone_16_pro());

    // Request Desktop Website + standalone PWA on iPhone 15.
    let mut desk_pwa_in = safari_input(UA_DESKTOP26, 393.0, 852.0, 3.0, 852.0, 852.0, 393.0, 852.0);
    desk_pwa_in.standalone = true;
    let desk_pwa = infer_browser_viewport_alignment(desk_pwa_in);
    assert!(desk_pwa.is_iphone && desk_pwa.is_pwa && desk_pwa.can_render_under_toolbar);
    assert_eq!(resolve_browser_display_corners(desk_pwa, 393.0, 852.0, 3.0, di_sa, true), DisplayCornerRadii::iphone_15());

    // iPhone 15 Home Screen PWA (393x852@3, standalone = true).
    let mut pwa_in = safari_input(UA_IOS26, 393.0, 852.0, 3.0, 852.0, 852.0, 393.0, 852.0);
    pwa_in.standalone = true;
    let pwa = infer_browser_viewport_alignment(pwa_in);
    assert!(pwa.is_pwa && pwa.can_render_under_toolbar && pwa.toolbar_mode == SafariToolbarMode::NotApplicable);
    assert_eq!(resolve_browser_display_corners(pwa, 393.0, 852.0, 3.0, di_sa, true), DisplayCornerRadii::uniform(55.0, true));

    // 375x812@3 viewport-fit=cover PWA disambiguates mini (50pt -> 44pt) vs X/11 Pro (44pt -> 39pt),
    // both portrait (safe_area.top) and landscape (max(top, left, right) -> safe_area_top).
    let mut pwa_375_mini = safari_input(UA_IOS26, 375.0, 812.0, 3.0, 812.0, 812.0, 375.0, 812.0);
    pwa_375_mini.standalone = true;
    pwa_375_mini.safe_area_top = 50.0;
    let al_mini = infer_browser_viewport_alignment(pwa_375_mini);
    assert_eq!(resolve_browser_display_corners(al_mini, 375.0, 812.0, 3.0, SafeAreaInsets::new(50.0, 0.0, 34.0, 0.0), true), DisplayCornerRadii::iphone_13_mini());
    let mut pwa_375_x = pwa_375_mini;
    pwa_375_x.safe_area_top = 44.0;
    let al_x = infer_browser_viewport_alignment(pwa_375_x);
    assert_eq!(resolve_browser_display_corners(al_x, 375.0, 812.0, 3.0, SafeAreaInsets::new(44.0, 0.0, 34.0, 0.0), true), DisplayCornerRadii::iphone_x());
    let mut land_375_x = safari_input(UA_IOS26, 812.0, 375.0, 3.0, 375.0, 375.0, 812.0, 375.0);
    land_375_x.standalone = true;
    land_375_x.orientation = ScreenOrientationKind::LandscapePrimary;
    land_375_x.safe_area_top = 44.0;
    assert_eq!(resolve_browser_display_corners(infer_browser_viewport_alignment(land_375_x), 812.0, 375.0, 3.0, SafeAreaInsets::new(0.0, 44.0, 21.0, 44.0), true), DisplayCornerRadii::iphone_x());
    let mut land_375_mini = land_375_x;
    land_375_mini.safe_area_top = 50.0;
    assert_eq!(resolve_browser_display_corners(infer_browser_viewport_alignment(land_375_mini), 812.0, 375.0, 3.0, SafeAreaInsets::new(0.0, 50.0, 21.0, 50.0), true), DisplayCornerRadii::iphone_13_mini());

    // Square iPhone SE (375x667@2) stays strictly ZERO even if safe_area were unexpectedly large.
    let se = infer_browser_viewport_alignment(safari_input(UA_IOS26, 375.0, 667.0, 2.0, 549.0, 589.0, 375.0, 549.0));
    assert!(se.is_iphone && se.toolbar_mode == SafariToolbarMode::Compact && se.display_corners.is_zero());
    assert_eq!(resolve_browser_display_corners(se, 375.0, 667.0, 2.0, di_sa, true), DisplayCornerRadii::ZERO);

    // iPhone Duo: cover portrait, cover landscape (not under toolbar -> ZERO in browser), inner landscape, split-view.
    let duo_cover_p = infer_browser_viewport_alignment(safari_input(UA_IOS27, 466.0, 678.0, 3.0, 580.0, 618.0, 382.0, 580.0));
    assert_eq!(duo_cover_p.foldable_mode, FoldableDisplayMode::CoverPortrait);
    assert_eq!(resolve_browser_display_corners(duo_cover_p, 466.0, 678.0, 3.0, SafeAreaInsets::ZERO, false), DisplayCornerRadii::iphone_duo_cover(false, false));

    let mut duo_cover_l_in = safari_input(UA_IOS27, 678.0, 466.0, 3.0, 368.0, 406.0, 594.0, 368.0);
    duo_cover_l_in.orientation = ScreenOrientationKind::LandscapePrimary;
    let duo_cover_l = infer_browser_viewport_alignment(duo_cover_l_in);
    assert_eq!(duo_cover_l.foldable_mode, FoldableDisplayMode::CoverLandscape);
    assert_eq!(duo_cover_l.display_corners, DisplayCornerRadii::iphone_duo_cover(true, true));
    assert_eq!(resolve_browser_display_corners(duo_cover_l, 678.0, 466.0, 3.0, SafeAreaInsets::ZERO, false), DisplayCornerRadii::ZERO);

    let duo_inner = infer_browser_viewport_alignment(safari_input(UA_IOS27, 669.0, 951.0, 3.0, 585.0, 620.0, 651.0, 585.0));
    assert_eq!(duo_inner.foldable_mode, FoldableDisplayMode::InnerLandscape);
    assert_eq!(resolve_browser_display_corners(duo_inner, 669.0, 951.0, 3.0, SafeAreaInsets::ZERO, false), DisplayCornerRadii::iphone_duo_inner());

    let duo_split = infer_browser_viewport_alignment(safari_input(UA_IOS27, 951.0, 669.0, 3.0, 571.0, 609.0, 385.0, 571.0));
    assert_eq!(duo_split.foldable_mode, FoldableDisplayMode::SplitView);
    assert_eq!(resolve_browser_display_corners(duo_split, 951.0, 669.0, 3.0, SafeAreaInsets::ZERO, false), DisplayCornerRadii::iphone_duo_split_view());

    // Chrome-on-iOS, Firefox-on-iOS, iOS 18 Safari, landscape Safari, and pinch-zoomed Safari never leak corners.
    for ua in [UA_CHROME_IOS, UA_FIREFOX_IOS, UA_IOS18] {
        let al = infer_browser_viewport_alignment(safari_input(ua, 393.0, 852.0, 3.0, 695.0, 735.0, 393.0, 695.0));
        assert!(!al.can_render_under_toolbar);
        assert_eq!(resolve_browser_display_corners(al, 393.0, 852.0, 3.0, di_sa, false), DisplayCornerRadii::ZERO);
    }
    let mut zoomed_in = safari_input(UA_IOS26, 393.0, 852.0, 3.0, 695.0, 735.0, 393.0, 695.0);
    zoomed_in.visual_scale = 1.5;
    let zoomed = infer_browser_viewport_alignment(zoomed_in);
    assert!(!zoomed.can_render_under_toolbar);
    assert_eq!(resolve_browser_display_corners(zoomed, 393.0, 852.0, 3.0, di_sa, false), DisplayCornerRadii::ZERO);

    let mut rot_in = safari_input(UA_IOS26, 393.0, 852.0, 3.0, 340.0, 393.0, 852.0, 340.0);
    rot_in.portrait = false;
    let rot = infer_browser_viewport_alignment(rot_in);
    assert!(rot.landscape && rot.screen_width == 852.0 && rot.screen_height == 393.0);
    assert_eq!(resolve_browser_display_corners(rot, 393.0, 852.0, 3.0, SafeAreaInsets::new(0.0, 59.0, 21.0, 59.0), false), DisplayCornerRadii::ZERO);

    // Desktop Chrome reports ZERO and stays invariant across 1px resize.
    let mut chrome_in = safari_input(UA_DESKTOP_CHROME, 1440.0, 900.0, 2.0, 820.0, 820.0, 1440.0, 820.0);
    chrome_in.max_touch_points = 0;
    let mut chrome_in_2 = safari_input(UA_DESKTOP_CHROME, 1440.0, 900.0, 2.0, 819.0, 819.0, 1439.0, 819.0);
    chrome_in_2.max_touch_points = 0;
    let chrome = infer_browser_viewport_alignment(chrome_in);
    let chrome_2 = infer_browser_viewport_alignment(chrome_in_2);
    assert_eq!(chrome, chrome_2);
    assert!(!chrome.is_iphone && !chrome.is_safari && !chrome.can_render_under_toolbar);
    assert_eq!(resolve_browser_display_corners(chrome, 1440.0, 900.0, 2.0, SafeAreaInsets::ZERO, false), DisplayCornerRadii::ZERO);

    // Uncalibrated standalone fallback delegates to DisplayCornerRadii::from_iphone_screen.
    assert_eq!(
        resolve_browser_display_corners(BrowserViewportAlignment::NONE, 393.0, 852.0, 3.0, di_sa, true),
        DisplayCornerRadii::uniform(55.0, true),
    );
}

#[test]
fn browser_alignment_diffs_cleanly_and_reaches_reactive_views() {
    fn view() -> impl View {
        Text(|| {
            let al = use_trait::<BrowserViewportAlignment>();
            let dc = use_trait::<DisplayCornerRadii>();
            format!("mode={:?}:fold={:?}:under={}:dc={}", al.toolbar_mode, al.foldable_mode, al.can_render_under_toolbar, dc.top_left)
        })
    }
    let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, view);
    let mut session = WebAppSession::new_reactive(SurfaceId::ROOT, app, |_| {}, WebBackend::new(), Viewport::default());

    let compact = infer_browser_viewport_alignment(safari_input(UA_IOS26, 402.0, 874.0, 3.0, 714.0, 754.0, 402.0, 714.0));
    let base = WindowEnv::INITIAL;

    // Alignment-only change rides seed_browser_viewport_alignment, not the NVHB inset batch.
    let align_only = WindowEnv { browser_alignment: compact, ..base };
    assert_eq!(encode_env_changes(&base, &align_only), None);

    // Pairing browser_alignment with resolved display_corners emits NV_EVENT_WINDOW_DISPLAY_CORNERS.
    let with_corners = WindowEnv {
        display_corners: resolve_browser_display_corners(compact, 402.0, 874.0, 3.0, SafeAreaInsets::ZERO, false),
        browser_alignment: compact,
        ..base
    };
    let batch = encode_env_changes(&base, &with_corners).expect("display corners emit NVHB");
    let recs = records(&batch);
    assert_eq!(recs.len(), 1);
    assert_eq!(recs[0].0, NV_EVENT_WINDOW_DISPLAY_CORNERS);

    assert!(session.seed_host_events(&batch));
    assert!(session.seed_browser_viewport_alignment(compact));
    assert!(!session.seed_browser_viewport_alignment(compact), "idempotent");
    session.render_and_submit().expect("frame 1");
    assert!(
        session.render_html().contains("mode=Compact:fold=None:under=true:dc=62"),
        "{}",
        session.render_html()
    );

    // Transitioning to iPhone Duo SplitView updates both alignment and display corners cleanly.
    let split = infer_browser_viewport_alignment(safari_input(UA_IOS27, 951.0, 669.0, 3.0, 571.0, 609.0, 385.0, 571.0));
    let next = WindowEnv {
        display_corners: resolve_browser_display_corners(split, 951.0, 669.0, 3.0, SafeAreaInsets::ZERO, false),
        browser_alignment: split,
        ..with_corners
    };
    let batch2 = encode_env_changes(&with_corners, &next).expect("split-view corners change");
    assert!(session.seed_host_events(&batch2));
    assert!(session.seed_browser_viewport_alignment(split));
    session.render_and_submit().expect("frame 2");
    assert!(
        session.render_html().contains("mode=Bottom:fold=SplitView:under=true:dc=34"),
        "{}",
        session.render_html()
    );
}
