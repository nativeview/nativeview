//! Exhaustive unit and `ReactiveSurface` interaction tests for the Double-Tap Like Burst demo.

use std::sync::Arc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput, NV_POINTER_TYPE_TOUCH,
    NodeId, PointerEventInput, SurfaceId, TimestampUs,
};
use nativeview_haptics::{HapticsService, ImpactStyle, MemoryHaptics, RecordedHaptic};
use nativeview_motion::value::{MotionValueId, provide_motion_values};
use nativeview_motion::{MotionPreference, MotionValues, TargetFlightSpec};
use nativeview_reactive::provide_context;
use nativeview_tables::tables::{
    Accessibility, AriaTriState, DebugId, Direction, Layout, TextContent, register_core_tables,
};
use nativeview_ui::IconSource;
use nativeview_view::ReactiveSurface;

use super::artwork::{REELS, chevron_left_icon, gradient_heart_icon, plus_icon};
use super::{build_flight_launch, is_compact_stage, is_phone_fill, preview, view};
use nativeview_motion::FlightPoint;
use nativeview_ui::parts::LayoutRect;

const MS: f32 = 0.001;

fn find_by_test_id(surface: &ReactiveSurface, target: &str) -> Option<NodeId> {
    let store = surface.store();
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        if let Some(dbg) = store.try_row::<DebugId>(id)
            && dbg.test_id() == target
        {
            return Some(id);
        }
        for &child in store.children(id).iter().rev() {
            stack.push(child);
        }
    }
    None
}

fn collect_text(surface: &ReactiveSurface, root: NodeId) -> String {
    let store = surface.store();
    let mut out = String::new();
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if let Some(tc) = store.try_row::<TextContent>(id) {
            let txt = tc.text();
            if !txt.is_empty() && txt != "\u{200B}" {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(txt);
            }
        }
        for &child in store.children(id).iter().rev() {
            stack.push(child);
        }
    }
    out
}

fn is_pressed(surface: &ReactiveSurface, test_id: &str) -> bool {
    let id = find_by_test_id(surface, test_id).unwrap_or_else(|| panic!("missing {test_id}"));
    let a11y = surface
        .store()
        .try_row::<Accessibility>(id)
        .unwrap_or_else(|| panic!("missing Accessibility row on {test_id}"));
    a11y.pressed() == Some(AriaTriState::True)
}

struct TestHarness {
    surface: ReactiveSurface,
    values: MotionValues,
    haptics: Arc<MemoryHaptics>,
    frame: u64,
    time_ms: u64,
}

impl TestHarness {
    fn mount() -> Self {
        register_core_tables();
        let values = MotionValues::new();
        let haptics = Arc::new(MemoryHaptics::new());
        let h_for_mount = Arc::clone(&haptics);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            provide_motion_values(values);
            provide_context(Arc::new(HapticsService::new(Arc::clone(&h_for_mount))));
            view()
        });
        surface.reconcile(FrameId(1));
        Self {
            surface,
            values,
            haptics,
            frame: 1,
            time_ms: 0,
        }
    }

    fn reconcile(&mut self) {
        self.frame += 1;
        self.surface.reconcile(FrameId(self.frame));
    }

    fn advance_ms(&mut self, delta_ms: u32) {
        for _ in 0..delta_ms {
            self.values.tick(MS);
        }
        self.reconcile();
    }

    fn press(&mut self, test_id: &str) {
        let id = find_by_test_id(&self.surface, test_id)
            .unwrap_or_else(|| panic!("missing test_id={test_id}"));
        self.time_ms += 50;
        let mut batch = EventBatchBuf::new();
        batch.push_press(SurfaceId::ROOT, id, TimestampUs(self.time_ms * 1000), 10.0, 10.0);
        assert!(self.surface.dispatch_events(batch.as_validated()));
        self.reconcile();
    }

    fn key_down(&mut self, test_id: &str, key: &str) {
        let id = find_by_test_id(&self.surface, test_id)
            .unwrap_or_else(|| panic!("missing test_id={test_id}"));
        self.time_ms += 50;
        let mut batch = EventBatchBuf::new();
        batch.push_key(
            InteractionEvent::KeyDown,
            KeyEventInput {
                surface: SurfaceId::ROOT,
                node: id,
                timestamp: TimestampUs(self.time_ms * 1000),
                key,
                code: key,
                flags: EventFlags::EMPTY,
                key_code: 0,
            },
        );
        assert!(self.surface.dispatch_events(batch.as_validated()));
        self.reconcile();
    }

    /// Synthesizes two quick primary pointer taps on `like-burst-media` recognized by
    /// `nativeview_gestures`'s Stage 3 double-tap recognizer.
    fn double_tap_media(&mut self, x: f32, y: f32) {
        let id = find_by_test_id(&self.surface, "like-burst-media")
            .expect("missing like-burst-media");
        self.time_ms += 400;
        let t0 = self.time_ms;
        let steps = [
            (InteractionEvent::PointerDown, t0),
            (InteractionEvent::PointerUp, t0 + 30),
            (InteractionEvent::PointerDown, t0 + 110),
            (InteractionEvent::PointerUp, t0 + 140),
        ];
        for (kind, ms) in steps {
            let mut batch = EventBatchBuf::new();
            batch.push_pointer(PointerEventInput {
                pointer_id: 1,
                buttons: u16::from(kind == InteractionEvent::PointerDown),
                pointer_type: NV_POINTER_TYPE_TOUCH,
                flags: EventFlags::EMPTY,
                ..PointerEventInput::at(SurfaceId::ROOT, id, TimestampUs(ms * 1000), kind, x, y)
            });
            let _ = self.surface.dispatch_events(batch.as_validated());
        }
        self.time_ms = t0 + 140;
        self.reconcile();
    }

    fn active_flight_slot_count(&self) -> usize {
        let overlay = find_by_test_id(&self.surface, "like-burst-flight-overlay")
            .expect("missing flight overlay");
        let slots = self.surface.store().children(overlay);
        slots
            .iter()
            .filter(|&&node| {
                self.values.with_arena_ref(|arena| {
                    arena
                        .bindings_of(node)
                        .iter()
                        .any(|b| arena.animation(MotionValueId(b.value)).is_some())
                })
            })
            .count()
    }
}

#[test]
fn gradient_heart_icon_builds_valid_picture_with_linear_gradient() {
    let icon = gradient_heart_icon();
    match icon {
        IconSource::Picture { picture, mirror_rtl } => {
            assert!(!mirror_rtl);
            let html = picture.to_inline_svg_html(24.0, 24.0, None);
            assert!(
                html.contains("<linearGradient"),
                "expected <linearGradient in SVG output, got: {html}"
            );
            assert!(
                html.contains("#9b2fff") || html.contains("#9B2FFF"),
                "expected top-right purple stop in SVG output, got: {html}"
            );
        }
        other => panic!("expected IconSource::Picture, got {other:?}"),
    }
}

#[test]
fn preview_and_view_mount_cleanly() {
    register_core_tables();
    let mut prev = ReactiveSurface::new(SurfaceId::ROOT, preview);
    prev.reconcile(FrameId(1));
    assert!(find_by_test_id(&prev, "like-burst-preview").is_some());

    let h = TestHarness::mount();
    for id in [
        "like-burst-stage",
        "like-burst-reel",
        "like-burst-media",
        "like-burst-poster",
        "like-burst-prev-reel",
        "like-burst-next-reel",
        "like-burst-like-btn",
        "like-burst-comment-btn",
        "like-burst-repost-btn",
        "like-burst-share-btn",
        "like-burst-bookmark-btn",
        "like-burst-more-btn",
        "like-burst-flight-overlay",
        "like-burst-live-region",
    ] {
        assert!(find_by_test_id(&h.surface, id).is_some(), "missing node {id}");
    }
    assert!(!is_pressed(&h.surface, "like-burst-like-btn"));
}

#[test]
fn double_tap_flies_heart_and_commits_like_at_exact_landing_ms() {
    let mut h = TestHarness::mount();
    let spec = TargetFlightSpec::pop_and_fly();

    h.double_tap_media(160.0, 260.0);
    assert_eq!(h.active_flight_slot_count(), 1, "one flight slot should be active");
    assert!(
        h.haptics
            .log()
            .contains(&RecordedHaptic::Impact(ImpactStyle::Light)),
        "double-tap must fire light haptic on launch"
    );

    // Before landing_ms: Like button remains unliked while heart is mid-flight.
    h.advance_ms(spec.landing_ms() - 5);
    assert!(
        !is_pressed(&h.surface, "like-burst-like-btn"),
        "Like button must remain unliked before landing_ms"
    );

    // At landing_ms (+1ms f32 tick slack): Like flips to liked (`aria-pressed="true"`), live
    // region announces "Liked", medium arrival haptic fires, and Like button triggers landing pulse!
    h.advance_ms(6);
    assert!(
        is_pressed(&h.surface, "like-burst-like-btn"),
        "Like button must flip to liked at landing_ms"
    );
    let live = find_by_test_id(&h.surface, "like-burst-live-region").unwrap();
    assert!(collect_text(&h.surface, live).contains("Liked"));
    assert!(
        h.haptics
            .log()
            .contains(&RecordedHaptic::Impact(ImpactStyle::Medium)),
        "arrival must fire medium impact haptic"
    );
}

#[test]
fn rapid_multi_taps_keep_multiple_concurrent_slots_active() {
    let mut h = TestHarness::mount();

    for i in 0..5 {
        h.double_tap_media(120.0 + (i as f32) * 18.0, 240.0 + (i as f32) * 12.0);
        h.advance_ms(40);
    }

    assert!(
        h.active_flight_slot_count() >= 4,
        "expected >= 4 concurrent active slots after rapid multi-taps, got {}",
        h.active_flight_slot_count()
    );
}

#[test]
fn manual_unlike_race_guard_prevents_inflight_heart_from_reliking() {
    let mut h = TestHarness::mount();
    let spec = TargetFlightSpec::pop_and_fly();

    h.double_tap_media(180.0, 280.0);
    h.advance_ms(120);
    assert!(!is_pressed(&h.surface, "like-burst-like-btn"));

    // User manually toggles Like on then off while flight #1 is still in flight.
    h.press("like-burst-like-btn");
    assert!(is_pressed(&h.surface, "like-burst-like-btn"));
    h.press("like-burst-like-btn");
    assert!(!is_pressed(&h.surface, "like-burst-like-btn"));

    // Flight #1 lands after the manual unlike -> must NOT re-like behind the user's back!
    h.advance_ms(spec.total_ms() + 2);
    assert!(
        !is_pressed(&h.surface, "like-burst-like-btn"),
        "earlier in-flight heart must not override a later manual unlike"
    );

    // Next double-tap likes again normally.
    h.double_tap_media(200.0, 260.0);
    h.advance_ms(spec.landing_ms() + 1);
    assert!(
        is_pressed(&h.surface, "like-burst-like-btn"),
        "subsequent double-tap must like normally"
    );
}

#[test]
fn direct_like_repost_and_bookmark_buttons_toggle_cleanly() {
    let mut h = TestHarness::mount();

    assert!(!is_pressed(&h.surface, "like-burst-like-btn"));
    h.press("like-burst-like-btn");
    assert!(is_pressed(&h.surface, "like-burst-like-btn"));
    h.press("like-burst-like-btn");
    assert!(!is_pressed(&h.surface, "like-burst-like-btn"));

    assert!(!is_pressed(&h.surface, "like-burst-repost-btn"));
    h.press("like-burst-repost-btn");
    assert!(is_pressed(&h.surface, "like-burst-repost-btn"));

    assert!(!is_pressed(&h.surface, "like-burst-bookmark-btn"));
    h.press("like-burst-bookmark-btn");
    assert!(is_pressed(&h.surface, "like-burst-bookmark-btn"));
    let live = find_by_test_id(&h.surface, "like-burst-live-region").unwrap();
    assert!(collect_text(&h.surface, live).contains("Saved"));
    h.press("like-burst-bookmark-btn");
    assert!(!is_pressed(&h.surface, "like-burst-bookmark-btn"));
    assert!(collect_text(&h.surface, live).contains("Removed bookmark"));
}

#[test]
fn keyboard_l_launches_flight_and_reel_switching_resets_inflight_hearts() {
    let mut h = TestHarness::mount();
    let spec = TargetFlightSpec::pop_and_fly();

    // Press `L` on media canvas -> launches heart flight into Like button.
    h.key_down("like-burst-media", "l");
    assert_eq!(h.active_flight_slot_count(), 1);
    h.advance_ms(spec.landing_ms() + 1);
    assert!(is_pressed(&h.surface, "like-burst-like-btn"));
    h.advance_ms(spec.arrival_fade_ms.raw() + 2);
    assert_eq!(h.active_flight_slot_count(), 0, "first flight returns to 0 Hz idle after dissolve");

    // Launch another flight and switch to next reel mid-flight -> resets in-flight hearts cleanly!
    h.key_down("like-burst-media", "L");
    assert_eq!(h.active_flight_slot_count(), 1);
    h.press("like-burst-next-reel");
    assert_eq!(
        h.active_flight_slot_count(),
        0,
        "switching reels must reset in-flight hearts immediately"
    );

    let creator = find_by_test_id(&h.surface, "like-burst-creator").unwrap();
    assert!(collect_text(&h.surface, creator).contains(REELS[1].handle));
    assert!(
        !is_pressed(&h.surface, "like-burst-like-btn"),
        "reel 1 starts unliked even when reel 0 is liked"
    );

    // Switch back to reel 0 -> preserves reel 0's liked state.
    h.press("like-burst-prev-reel");
    assert!(collect_text(&h.surface, creator).contains(REELS[0].handle));
    assert!(is_pressed(&h.surface, "like-burst-like-btn"));
}

#[test]
fn reduced_motion_commits_calmly_without_flying_translation() {
    let mut h = TestHarness::mount();
    h.values.set_preference(MotionPreference::Reduce);

    h.double_tap_media(170.0, 250.0);
    let spec = TargetFlightSpec::pop_and_fly();
    let fade_in =
        (spec.reduced_motion_ms.raw() / 4).max(40).min(spec.reduced_motion_ms.raw());

    // Commits promptly at fade_in without waiting for full spatial flight (`landing_ms`).
    h.advance_ms(fade_in + 2);
    assert!(
        is_pressed(&h.surface, "like-burst-like-btn"),
        "reduced-motion double-tap must commit Like promptly"
    );

    // Settles cleanly back to 0 Hz idle after `reduced_motion_ms`.
    h.advance_ms(spec.reduced_motion_ms.raw());
    assert_eq!(h.active_flight_slot_count(), 0);
}

#[test]
fn edge_double_tap_clamps_origin_inside_safe_overlay_margins() {
    let spec = TargetFlightSpec::pop_and_fly();
    let overlay = LayoutRect { x: 10.0, y: 20.0, width: 390.0, height: 844.0 };
    let target = LayoutRect { x: 340.0, y: 500.0, width: 44.0, height: 44.0 };

    // Top-left corner tap at (12, 22) -> local (2, 2) must clamp safely inside margin.
    let corner = build_flight_launch(
        Some(FlightPoint::new(12.0, 22.0)),
        Some(overlay),
        Some(target),
        spec,
        false,
        false,
    );
    assert!(corner.origin.x >= 45.0, "left edge clamped: {}", corner.origin.x);
    assert!(corner.origin.y >= spec.lift_px + 45.0, "top edge clamped: {}", corner.origin.y);
    assert!(corner.reduced_motion.is_none(), "normal launch leaves reduced_motion None for live flips");

    // Bottom-right corner tap -> stays inside bottom/right margins.
    let br = build_flight_launch(
        Some(FlightPoint::new(398.0, 860.0)),
        Some(overlay),
        Some(target),
        spec,
        false,
        true,
    );
    assert!(br.origin.x <= overlay.width - 45.0, "right edge clamped: {}", br.origin.x);
    assert!(br.origin.y <= overlay.height - 45.0, "bottom edge clamped: {}", br.origin.y);
    assert_eq!(br.reduced_motion, Some(true));
}

#[test]
fn live_reduced_motion_flip_settles_inflight_heart_immediately() {
    let mut h = TestHarness::mount();
    h.double_tap_media(160.0, 260.0);
    h.advance_ms(100);
    assert_eq!(h.active_flight_slot_count(), 1);

    // Toggling Reduced Motion mid-flight must settle running hearts instead of ignoring preference.
    h.values.set_preference(MotionPreference::Reduce);
    h.advance_ms(2);
    assert_eq!(h.active_flight_slot_count(), 0, "live Reduce Motion settles in-flight hearts");
    assert!(is_pressed(&h.surface, "like-burst-like-btn"), "settled flight commits Like");
}

#[test]
fn rtl_chevron_mirrors_while_plus_stays_unmirrored() {
    match chevron_left_icon() {
        IconSource::Picture { mirror_rtl, .. } => assert!(mirror_rtl, "chevron must mirror in RTL"),
        other => panic!("expected Picture, got {other:?}"),
    }
    match plus_icon() {
        IconSource::Picture { mirror_rtl, .. } => assert!(!mirror_rtl, "plus must not mirror"),
        other => panic!("expected Picture, got {other:?}"),
    }
}

#[test]
fn stale_arrival_across_reel_switch_does_not_clobber_active_reel_announcement() {
    let mut h = TestHarness::mount();
    let spec = TargetFlightSpec::pop_and_fly();

    // Launch on Reel 0 and advance to landing_ms WITHOUT reconciling the arrival effect yet,
    // then immediately switch to Reel 1 so the arrival drains after active_reel == 1.
    h.double_tap_media(160.0, 260.0);
    for _ in 0..=spec.landing_ms() {
        h.values.tick(MS);
    }
    let haptics_before_switch = h.haptics.log().len();
    h.press("like-burst-next-reel");

    let live = find_by_test_id(&h.surface, "like-burst-live-region").unwrap();
    let text = collect_text(&h.surface, live);
    assert!(
        text.contains(REELS[1].title),
        "stale Reel 0 arrival must not overwrite Reel 1 title announcement; got: {text}"
    );
    // Medium arrival haptic for inactive Reel 0 must NOT fire after switching to Reel 1.
    let new_haptics = &h.haptics.log()[haptics_before_switch..];
    assert!(
        !new_haptics.contains(&RecordedHaptic::Impact(ImpactStyle::Medium)),
        "inactive Reel 0 arrival must not fire phantom Medium haptic on Reel 1: {new_haptics:?}"
    );
}

#[test]
fn compact_stage_and_phone_fill_breakpoints_prevent_landscape_collision() {
    let r = |width, height| Some(LayoutRect { x: 0.0, y: 0.0, width, height });

    // Catalog hover card (304px) and landscape iPhone Pro Max (932x430) must enter compact mode.
    assert!(is_compact_stage(r(340.0, 304.0)));
    assert!(!is_phone_fill(r(340.0, 304.0)));
    assert!(is_compact_stage(r(932.0, 430.0)));
    assert!(!is_phone_fill(r(932.0, 430.0)));

    // Square (520x520) and Auto/Wide (720x560) stay full mode as floating cards.
    assert!(!is_compact_stage(r(520.0, 520.0)));
    assert!(!is_phone_fill(r(520.0, 520.0)));
    assert!(!is_compact_stage(r(720.0, 560.0)));
    assert!(!is_phone_fill(r(720.0, 560.0)));

    // Portrait Phone (390x844) stays full mode and fills edge-to-edge.
    assert!(!is_compact_stage(r(390.0, 844.0)));
    assert!(is_phone_fill(r(390.0, 844.0)));
}

#[test]
fn dark_matter_poster_locks_ltr_direction_under_rtl() {
    let h = TestHarness::mount();
    let poster = find_by_test_id(&h.surface, "like-burst-dark-matter-poster")
        .expect("dark matter poster mounted on initial reel");
    let layout = h.surface.store().try_row::<Layout>(poster).expect("poster layout row");
    assert_eq!(
        layout.direction(),
        Direction::Ltr,
        "split-world poster artwork must lock Direction::Ltr so RTL does not invert its halves"
    );
}
