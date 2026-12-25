use nativeview_abi::{
    HostServiceId, NvHostEventBatchRef, NvHostEventKind, SurfaceId, NV_EVENT_WINDOW_KEYBOARD_INSETS,
    NV_EVENT_WINDOW_SAFE_AREA_INSETS, SERVICE_WINDOW,
};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web::WebBackend;
use nativeview_engine::Viewport;
use nativeview_interop::traits::{decode_keyboard_insets_payload, decode_pointer_kind_payload, decode_safe_area_insets_payload, use_trait};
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
