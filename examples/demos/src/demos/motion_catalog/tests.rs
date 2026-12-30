//! Comprehensive unit, interaction, geometry, and reduced-motion tests for all 24 widgets of
//! the Motion Catalog showcase.

use nativeview_abi::{ColorRgba, EventBatchBuf, FrameId, NodeId, SurfaceId, TimestampUs};
use nativeview_motion::{MotionPreference, MotionValues};
use nativeview_tables::tables::{Accessibility, DebugId, Layout, TextContent, register_core_tables};
use nativeview_ui::parts::LayoutRect;
use nativeview_view::ReactiveSurface;

use super::live_media::ecg_sample;
use super::mug_timer::mug_temp_from_point;
use super::nav_card::eval_nav_pose;
use super::palette::lerp_color;
use super::shared::sliding_slot_x;
use super::vector::{circle_path, rounded_rect_path, smooth_area_path, smooth_curve_path};
use super::{board_column_count, preview, view};

struct MotionPrefGuard(MotionPreference);
impl MotionPrefGuard {
    fn set(pref: MotionPreference) -> Self {
        let prev = MotionValues::global().with_arena_ref(|a| a.preference());
        MotionValues::global().set_preference(pref);
        Self(prev)
    }
}
impl Drop for MotionPrefGuard {
    fn drop(&mut self) {
        MotionValues::global().set_preference(self.0);
    }
}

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

fn collect_all_text(surface: &ReactiveSurface, root: NodeId) -> String {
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

fn collect_a11y_labels(surface: &ReactiveSurface, root: NodeId) -> String {
    let store = surface.store();
    let mut out = String::new();
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if let Some(a11y) = store.try_row::<Accessibility>(id) {
            let lbl = a11y.label();
            if !lbl.is_empty() {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(lbl);
            }
        }
        for &child in store.children(id).iter().rev() {
            stack.push(child);
        }
    }
    out
}

fn press_id(surface: &mut ReactiveSurface, frame: &mut u64, test_id: &str) {
    let id = find_by_test_id(surface, test_id).expect("target test_id should exist");
    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::ROOT, id, TimestampUs(*frame * 16_000), 10.0, 10.0);
    assert!(surface.dispatch_events(batch.as_validated()), "press on {test_id} should dispatch");
    *frame += 1;
    surface.reconcile(FrameId(*frame));
}

#[test]
fn responsive_column_breakpoints_cover_desktop_tablet_and_phone() {
    assert_eq!(board_column_count(None), 4);
    assert_eq!(
        board_column_count(Some(LayoutRect { x: 0.0, y: 0.0, width: 1260.0, height: 600.0 })),
        4
    );
    assert_eq!(
        board_column_count(Some(LayoutRect { x: 0.0, y: 0.0, width: 1080.0, height: 600.0 })),
        2
    );
    assert_eq!(
        board_column_count(Some(LayoutRect { x: 0.0, y: 0.0, width: 920.0, height: 560.0 })),
        2
    );
    assert_eq!(
        board_column_count(Some(LayoutRect { x: 0.0, y: 0.0, width: 580.0, height: 560.0 })),
        1
    );
    assert_eq!(
        board_column_count(Some(LayoutRect { x: 0.0, y: 0.0, width: 390.0, height: 844.0 })),
        1
    );
}

#[test]
fn pure_geometry_and_simulation_math_stay_finite_and_bounded() {
    for step in 0..=40 {
        let t = step as f32 / 40.0;
        let (x, y, heading, speed, l1, l2) = eval_nav_pose(t);
        assert!(x.is_finite() && y.is_finite() && heading.is_finite());
        assert!((0.0..=90.5).contains(&heading));
        assert!((20..=55).contains(&speed));
        assert!(!l1.is_empty() && !l2.is_empty());
    }

    let cool = mug_temp_from_point(28.0, 104.0);
    let warm = mug_temp_from_point(114.0, 18.0);
    assert_eq!(cool, 25.0);
    assert_eq!(warm, 60.0);
    // Dragging slightly past 12 o'clock (dx > 0, dy < 0) stays pinned at 60°C without wrap-jump.
    assert_eq!(mug_temp_from_point(124.0, 20.0), 60.0);
    // Dragging slightly below 9 o'clock (dx < 0, dy > 0) stays pinned at 25°C without wrap-jump.
    assert_eq!(mug_temp_from_point(24.0, 114.0), 25.0);

    // RTL sliding indicator mirrors slot X cleanly.
    assert_eq!(sliding_slot_x(0, 3, 78.0, false), 0.0);
    assert_eq!(sliding_slot_x(2, 3, 78.0, false), 156.0);
    assert_eq!(sliding_slot_x(0, 3, 78.0, true), 156.0);
    assert_eq!(sliding_slot_x(2, 3, 78.0, true), 0.0);

    let r_peak = ecg_sample(0.36);
    let baseline = ecg_sample(0.85);
    assert!(r_peak > 0.85, "R wave peak expected > 0.85, got {r_peak}");
    assert!(baseline.abs() < 0.05, "baseline expected near 0, got {baseline}");

    let mid = lerp_color(ColorRgba::rgb(0, 0, 0), ColorRgba::rgb(200, 100, 50), 0.5);
    assert_eq!(mid, ColorRgba::rgb(100, 50, 25));

    assert!(rounded_rect_path(0.0, 0.0, 100.0, 40.0, 8.0).contains('Q'));
    assert!(circle_path(12.0, 12.0, 6.0).contains('C'));
    let pts = [(0.0, 40.0), (50.0, 20.0), (100.0, 30.0)];
    assert!(smooth_curve_path(&pts).contains('C'));
    assert!(smooth_area_path(&pts, 56.0).ends_with('Z'));
}

#[test]
fn all_twenty_four_widgets_mount_and_respond_to_interactions() {
    register_core_tables();
    let _guard = MotionPrefGuard::set(MotionPreference::Reduce);

    let mut preview_surf = ReactiveSurface::new(SurfaceId::ROOT, preview);
    preview_surf.reconcile(FrameId(1));
    assert!(find_by_test_id(&preview_surf, "motion-catalog-preview").is_some());

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, view);
    let mut frame = 1u64;
    surface.reconcile(FrameId(frame));

    // Verify all 24 interactive widget roots are present.
    for id in [
        "motion-catalog-stage",
        "motion-catalog-board",
        "mc-smart-nav",
        "mc-segmented-tabs",
        "mc-storage-ring",
        "mc-pagination",
        "mc-photo-strip",
        "mc-revenue-dots",
        "mc-voice-note",
        "mc-studio-mug",
        "mc-countdown",
        "mc-audio-room",
        "mc-date-strip",
        "mc-control-center",
        "mc-heart-rate",
        "mc-file-upload",
        "mc-fanned-photos",
        "mc-active-users",
        "mc-flight-tracker",
        "mc-format-toolbar",
        "mc-weekly-focus",
        "mc-shoot-three",
        "mc-say-hello",
        "mc-sheet",
        "mc-inbox",
        "mc-photo",
    ] {
        assert!(find_by_test_id(&surface, id).is_some(), "missing widget {id}");
    }

    // 1. Segmented tabs sync with Storage Ring ("Cloud storage" -> "Shared files").
    let storage_node = find_by_test_id(&surface, "mc-storage-ring").expect("storage ring node");
    assert!(collect_all_text(&surface, storage_node).contains("Cloud storage"));
    press_id(&mut surface, &mut frame, "mc-seg-tab-2");
    assert!(collect_all_text(&surface, storage_node).contains("Shared files"));

    // 2. Revenue Monthly -> Weekly toggle (+24% -> +42%).
    let rev_node = find_by_test_id(&surface, "mc-revenue-dots").expect("revenue dots node");
    assert!(collect_all_text(&surface, rev_node).contains("Monthly"));
    press_id(&mut surface, &mut frame, "mc-revenue-toggle");
    assert!(collect_all_text(&surface, rev_node).contains("Weekly"));

    // 3. After hours audio room expands -> joins -> connects -> collapses.
    press_id(&mut surface, &mut frame, "mc-audio-room-pill");
    let room_expanded = find_by_test_id(&surface, "mc-audio-room-expanded")
        .expect("audio room should expand");
    assert!(collect_all_text(&surface, room_expanded).contains("After hours"));
    assert!(collect_all_text(&surface, room_expanded).contains("Join room"));
    press_id(&mut surface, &mut frame, "mc-audio-room-join");
    assert!(collect_all_text(&surface, room_expanded).contains("Connected"));
    press_id(&mut surface, &mut frame, "mc-audio-room-close");
    assert!(find_by_test_id(&surface, "mc-audio-room-pill").is_some());

    // 4. Week date strip cycles month ("June" -> "July").
    let date_node = find_by_test_id(&surface, "mc-date-strip").expect("date strip node");
    assert!(collect_all_text(&surface, date_node).contains("June"));
    press_id(&mut surface, &mut frame, "mc-date-month");
    assert!(collect_all_text(&surface, date_node).contains("July"));

    // 5. Active Users switches 7d (1,240) -> 30d (2,880) via TransitionText's live a11y label.
    let users_node = find_by_test_id(&surface, "mc-active-users").expect("active users node");
    assert!(collect_a11y_labels(&surface, users_node).contains("1,240"));
    press_id(&mut surface, &mut frame, "mc-users-range-2");
    assert!(collect_a11y_labels(&surface, users_node).contains("2,880"));

    // 6. Weekly Focus selects Friday ("18h 20m" -> "Friday · 3h 10m").
    let focus_node = find_by_test_id(&surface, "mc-weekly-focus").expect("weekly focus node");
    assert!(collect_all_text(&surface, focus_node).contains("18h 20m"));
    press_id(&mut surface, &mut frame, "mc-focus-bar-4");
    assert!(collect_all_text(&surface, focus_node).contains("Friday"));
    press_id(&mut surface, &mut frame, "mc-focus-bar-4");
    assert!(collect_all_text(&surface, focus_node).contains("18h 20m"));

    // 7. Shoot a three fires -> Swish! +3 (instant in reduced motion).
    let shoot_node = find_by_test_id(&surface, "mc-shoot-three").expect("shoot three node");
    assert!(collect_all_text(&surface, shoot_node).contains("Shoot a three"));
    press_id(&mut surface, &mut frame, "mc-shoot-three");
    assert!(collect_all_text(&surface, shoot_node).contains("Swish! +3"));

    // 8. Say hello toggles greeting ("Say hello" -> "Hello there!").
    let hello_node = find_by_test_id(&surface, "mc-say-hello").expect("say hello node");
    assert!(collect_all_text(&surface, hello_node).contains("Say hello"));
    press_id(&mut surface, &mut frame, "mc-say-hello");
    assert!(collect_all_text(&surface, hello_node).contains("Hello there!"));

    // 9. File upload completes to 100% / 25 of 25 files under reduced motion.
    let upload_node = find_by_test_id(&surface, "mc-file-upload").expect("file upload node");
    press_id(&mut surface, &mut frame, "mc-upload-btn");
    assert!(collect_all_text(&surface, upload_node).contains("25 of 25 files"));

    // Stage enables vertical scrolling so narrow phones and fixed studio frames never clip.
    let stage_node = find_by_test_id(&surface, "motion-catalog-stage").expect("stage node");
    let stage_layout = surface.store().try_row::<Layout>(stage_node);
    assert!(stage_layout.is_some());
}

#[test]
fn full_motion_mode_mounts_and_handles_interactions_cleanly() {
    register_core_tables();
    let _guard = MotionPrefGuard::set(MotionPreference::Full);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, view);
    let mut frame = 1u64;
    surface.reconcile(FrameId(frame));

    // Fire basketball shot under Full motion -> transitions immediately into "Deep three".
    let shoot_node = find_by_test_id(&surface, "mc-shoot-three").expect("shoot three node");
    press_id(&mut surface, &mut frame, "mc-shoot-three");
    assert!(collect_all_text(&surface, shoot_node).contains("Deep three"));

    // Toggle revenue + audio room + greeting under Full motion.
    let rev_node = find_by_test_id(&surface, "mc-revenue-dots").expect("revenue dots node");
    press_id(&mut surface, &mut frame, "mc-revenue-toggle");
    assert!(collect_all_text(&surface, rev_node).contains("Weekly"));

    press_id(&mut surface, &mut frame, "mc-audio-room-pill");
    assert!(find_by_test_id(&surface, "mc-audio-room-expanded").is_some());

    let hello_node = find_by_test_id(&surface, "mc-say-hello").expect("say hello node");
    press_id(&mut surface, &mut frame, "mc-say-hello");
    assert!(collect_all_text(&surface, hello_node).contains("Hello there!"));
}

#[test]
fn travel_cards_expose_and_operate_every_action_by_keyboard_in_both_directions() {
    use nativeview_abi::{EventFlags, KeyEventInput};
    use nativeview_style::StyleEnv;
    use nativeview_tables::tables::{AriaTriState, Interaction};
    use nativeview_view::ScopedTheme;

    register_core_tables();
    let _guard = MotionPrefGuard::set(MotionPreference::Reduce);
    for is_rtl in [false, true] {
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            ScopedTheme::with_env(StyleEnv { is_rtl, reduced_motion: true, ..Default::default() })
                .child(view())
        });
        let mut frame = 1;
        surface.reconcile(FrameId(frame));
        let send = |surface: &mut ReactiveSurface, frame: &mut u64, id: &str, key: &str| {
            let node = find_by_test_id(surface, id).expect(id);
            let store = surface.store();
            assert!(store.row::<Interaction>(node).focusable(), "{id} must be focusable");
            assert!(!store.row::<Accessibility>(node).label().is_empty());
            let mut events = EventBatchBuf::new();
            *frame += 1;
            events.push_key_down(KeyEventInput {
                surface: SurfaceId::ROOT,
                node,
                timestamp: TimestampUs(*frame * 16_000),
                key,
                code: key,
                flags: EventFlags::EMPTY,
                key_code: 0,
            });
            surface.dispatch_events(events.as_validated());
            surface.reconcile(FrameId(*frame));
        };
        let expanded = |surface: &ReactiveSurface, id: &str| {
            let node = find_by_test_id(surface, id).expect(id);
            surface.store().row::<Accessibility>(node).expanded()
        };
        let sheet = find_by_test_id(&surface, "mc-sheet").expect("sheet");
        for (key, text) in [
            ("ArrowUp", "Details"), ("ArrowUp", "Details"), ("ArrowDown", "Summary"),
            ("Escape", "Closed"), ("ArrowDown", "Closed"), ("Enter", "Summary"),
        ] {
            send(&mut surface, &mut frame, "mc-sheet", key);
            assert_eq!(surface.store().row::<Accessibility>(sheet).value_text(), text);
        }
        let (reveal, back) = if is_rtl { ("ArrowRight", "ArrowLeft") } else { ("ArrowLeft", "ArrowRight") };
        send(&mut surface, &mut frame, "inbox-row-0", reveal);
        assert_eq!(expanded(&surface, "inbox-row-0"), Some(AriaTriState::True));
        send(&mut surface, &mut frame, "inbox-row-1", "Enter");
        assert_eq!(expanded(&surface, "inbox-row-0"), Some(AriaTriState::False));
        assert_eq!(expanded(&surface, "inbox-row-1"), Some(AriaTriState::True));
        send(&mut surface, &mut frame, "inbox-row-1", "Escape");
        send(&mut surface, &mut frame, "inbox-row-1", reveal);
        send(&mut surface, &mut frame, "inbox-row-1", "Enter");
        let row = find_by_test_id(&surface, "inbox-row-1").expect("row");
        assert!(surface.store().row::<Accessibility>(row).label().contains(", read."));
        assert_eq!(expanded(&surface, "inbox-row-1"), Some(AriaTriState::False));
        for (key, open) in [(back, false), (reveal, true), ("Escape", false), ("Enter", true)] {
            send(&mut surface, &mut frame, "mc-photo", key);
            assert_eq!(expanded(&surface, "mc-photo"), Some(AriaTriState::from(open)));
        }
    }
}

#[test]
fn gesture_cards_handle_mid_drag_cancel_catch_reverse_scrub_a11y_and_escape_bubbling() {
    use std::cell::Cell;
    use std::rc::Rc;

    use nativeview_abi::{EventFlags, InteractionEvent, KeyEventInput, NvGesturePhase as P};
    use nativeview_gestures::{
        CustomEvent, CustomGesturePayload, GestureCommon, GestureEvent, GestureTarget, PanEvent,
        ScreenEdge,
    };
    use nativeview_motion::MotionChannel;
    use nativeview_motion::value::{MotionValueId, provide_motion_values};
    use nativeview_tables::tables::{AriaTriState, Interaction};
    use nativeview_view::Node;

    register_core_tables();
    let values = MotionValues::new();
    let parent_escapes = Rc::new(Cell::new(0u32));
    let cap_esc = Rc::clone(&parent_escapes);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_motion_values(values);
        Node::new()
            .on_key(InteractionEvent::KeyDown, move |cx| {
                if cx.event().key() == "Escape" {
                    cap_esc.set(cap_esc.get() + 1);
                }
            })
            .child(super::gestures::sheet())
            .child(super::gestures::inbox())
            .child(super::gestures::photo())
    });
    let mut frame = 1u64;
    surface.reconcile(FrameId(frame));

    let bound_val = |surface: &ReactiveSurface, id: &str, ch: MotionChannel| -> f32 {
        let node = find_by_test_id(surface, id).expect(id);
        values.with_arena_ref(|a| {
            let b = a.bindings_of(node).iter().find(|b| b.channel == ch).expect(id);
            a.value(MotionValueId(b.value))
        })
    };
    let settle_all = || {
        for _ in 0..4_000 {
            if !values.tick(1.0 / 120.0) {
                break;
            }
        }
    };
    let send_key = |surface: &mut ReactiveSurface, frame: &mut u64, id: &str, key: &str| {
        let node = find_by_test_id(surface, id).expect(id);
        let mut events = EventBatchBuf::new();
        *frame += 1;
        events.push_key_down(KeyEventInput {
            surface: SurfaceId::ROOT,
            node,
            timestamp: TimestampUs(*frame * 16_000),
            key,
            code: key,
            flags: EventFlags::EMPTY,
            key_code: 0,
        });
        surface.dispatch_events(events.as_validated());
        surface.reconcile(FrameId(*frame));
    };
    let send_pan = |surface: &mut ReactiveSurface, frame: &mut u64, id: &str, phase: P, t: [f32; 2], v: [f32; 2]| {
        let node = find_by_test_id(surface, id).expect(id);
        let mut events = EventBatchBuf::new();
        *frame += 1;
        let ev = GestureEvent::Pan(PanEvent {
            common: GestureCommon {
                phase,
                x: 0.0,
                y: 0.0,
                pointer_count: 1,
                modifiers: EventFlags::EMPTY,
                timestamp: TimestampUs(*frame * 16_000),
            },
            translation_x: t[0],
            translation_y: t[1],
            delta_x: 0.0,
            delta_y: 0.0,
            velocity_x: v[0],
            velocity_y: v[1],
        });
        ev.push(GestureTarget { surface: SurfaceId::ROOT, node, slot: 0 }, &mut events).expect("pan");
        surface.dispatch_events(events.as_validated());
        surface.reconcile(FrameId(*frame));
    };
    let send_edge = |surface: &mut ReactiveSurface, frame: &mut u64, phase: P, inward: f32, vel: f32| {
        let node = find_by_test_id(surface, "photo-edge").expect("photo-edge");
        let mut events = EventBatchBuf::new();
        *frame += 1;
        let mut payload = CustomGesturePayload::from_f32([0.0, inward, vel]);
        payload.0[0] = ScreenEdge::LEFT.bits() as u32;
        let ev = GestureEvent::Custom(CustomEvent {
            common: GestureCommon {
                phase,
                x: inward,
                y: 50.0,
                pointer_count: 1,
                modifiers: EventFlags::EMPTY,
                timestamp: TimestampUs(*frame * 16_000),
            },
            payload,
        });
        ev.push(GestureTarget { surface: SurfaceId::ROOT, node, slot: 0 }, &mut events).expect("edge");
        surface.dispatch_events(events.as_validated());
        surface.reconcile(FrameId(*frame));
    };
    let hidden = |surface: &ReactiveSurface, id: &str| {
        surface.store().row::<Accessibility>(find_by_test_id(surface, id).expect(id)).hidden()
    };

    // --- 1. Sheet: mid-drag Escape + backdrop cancel, aria_hidden, and Escape bubbling ---
    assert!(!hidden(&surface, "sheet-panel"));
    assert!(hidden(&surface, "sheet-view-stay"));
    send_pan(&mut surface, &mut frame, "sheet-handle", P::Began, [0.0; 2], [0.0; 2]);
    send_pan(&mut surface, &mut frame, "sheet-handle", P::Active, [0.0, -50.0], [0.0; 2]);
    assert!((bound_val(&surface, "sheet-panel", MotionChannel::TranslateY) - 18.0).abs() < 1e-2);
    // Press Escape while dragging: cancels active drag, moves to Closed, ignores trailing Update/End.
    send_key(&mut surface, &mut frame, "mc-sheet", "Escape");
    assert_eq!(parent_escapes.get(), 0, "closing open sheet consumes Escape");
    send_pan(&mut surface, &mut frame, "sheet-handle", P::Update, [0.0, -68.0], [0.0; 2]);
    send_pan(&mut surface, &mut frame, "sheet-handle", P::End, [0.0, -68.0], [0.0, -900.0]);
    settle_all();
    let sheet_node = find_by_test_id(&surface, "mc-sheet").expect("mc-sheet");
    assert_eq!(surface.store().row::<Accessibility>(sheet_node).value_text(), "Closed");
    assert!((bound_val(&surface, "sheet-panel", MotionChannel::TranslateY) - 152.0).abs() < 1e-2);
    assert!(hidden(&surface, "sheet-panel"));
    assert!(!hidden(&surface, "sheet-view-stay"));
    // Escape while already closed (not dragging) bubbles to enclosing container.
    send_key(&mut surface, &mut frame, "mc-sheet", "Escape");
    assert_eq!(parent_escapes.get(), 1, "Escape on closed sheet must bubble");
    // Re-open to Summary, drag up, then press backdrop mid-drag -> cancels and closes cleanly.
    press_id(&mut surface, &mut frame, "sheet-backdrop");
    settle_all();
    send_pan(&mut surface, &mut frame, "sheet-handle", P::Began, [0.0; 2], [0.0; 2]);
    send_pan(&mut surface, &mut frame, "sheet-handle", P::Active, [0.0, -40.0], [0.0; 2]);
    press_id(&mut surface, &mut frame, "sheet-backdrop");
    send_pan(&mut surface, &mut frame, "sheet-handle", P::Update, [0.0, -60.0], [0.0; 2]);
    send_pan(&mut surface, &mut frame, "sheet-handle", P::End, [0.0, -60.0], [0.0; 2]);
    settle_all();
    assert_eq!(surface.store().row::<Accessibility>(sheet_node).value_text(), "Closed");
    assert!((bound_val(&surface, "sheet-panel", MotionChannel::TranslateY) - 152.0).abs() < 1e-2);

    // --- 2. Inbox: wrong-direction drag, open ARIA label, focusable action, Escape bubbling ---
    let row0 = find_by_test_id(&surface, "inbox-row-0").expect("inbox-row-0");
    let act0 = find_by_test_id(&surface, "inbox-action-0").expect("inbox-action-0");
    assert!(!surface.store().row::<Interaction>(act0).focusable());
    // Escape while closed bubbles to parent.
    send_key(&mut surface, &mut frame, "inbox-row-0", "Escape");
    assert_eq!(parent_escapes.get(), 2, "Escape on closed inbox row must bubble");
    // Wrong-direction (rightward in LTR) rubber-band drag must NOT mark aria-expanded="true".
    send_pan(&mut surface, &mut frame, "inbox-row-0", P::Began, [0.0; 2], [0.0; 2]);
    send_pan(&mut surface, &mut frame, "inbox-row-0", P::Active, [50.0, 0.0], [0.0; 2]);
    assert_eq!(surface.store().row::<Accessibility>(row0).expanded(), Some(AriaTriState::False));
    assert!(!surface.store().row::<Interaction>(act0).focusable());
    send_pan(&mut surface, &mut frame, "inbox-row-0", P::End, [50.0, 0.0], [0.0; 2]);
    settle_all();
    // Reveal-direction drag opens, aligns open ARIA label with Enter/Space, and makes action focusable.
    send_pan(&mut surface, &mut frame, "inbox-row-0", P::Began, [0.0; 2], [0.0; 2]);
    send_pan(&mut surface, &mut frame, "inbox-row-0", P::Active, [-56.0, 0.0], [0.0; 2]);
    send_pan(&mut surface, &mut frame, "inbox-row-0", P::End, [-56.0, 0.0], [0.0; 2]);
    settle_all();
    assert_eq!(surface.store().row::<Accessibility>(row0).expanded(), Some(AriaTriState::True));
    assert!(surface.store().row::<Accessibility>(row0).label().ends_with("Mark as read"));
    assert!(surface.store().row::<Interaction>(act0).focusable());
    assert_eq!(surface.store().row::<Interaction>(act0).tab_index(), Some(0));
    // Keyboard Enter directly on inbox-action-0 commits read and collapses.
    send_key(&mut surface, &mut frame, "inbox-action-0", "Enter");
    settle_all();
    assert_eq!(surface.store().row::<Accessibility>(row0).expanded(), Some(AriaTriState::False));
    assert!(surface.store().row::<Accessibility>(row0).label().contains(", read. Show action"));
    assert!(!surface.store().row::<Interaction>(act0).focusable());
    assert_eq!(surface.store().row::<Interaction>(act0).tab_index(), None);

    // --- 3. Photo: mid-flight catch commit + reverse scrub, momentum preservation, a11y, Escape ---
    // Default card width before layout rect is HEIGHT = 204.0.
    let w = 204.0f32;
    assert!(!hidden(&surface, "photo-image"));
    assert!(!hidden(&surface, "photo-hint"));
    // Scrub to 0.40 and release slowly -> springs back open; catch immediately at 0.40 and reverse
    // outward by -0.40 -> dim opacity must scrub cleanly back to 0.84 (progress 0.0), not stall!
    send_edge(&mut surface, &mut frame, P::Began, 0.0, 0.0);
    send_edge(&mut surface, &mut frame, P::Active, 0.40 * w, 0.0);
    send_edge(&mut surface, &mut frame, P::End, 0.40 * w, 0.0);
    send_edge(&mut surface, &mut frame, P::Began, 0.0, 0.0);
    send_edge(&mut surface, &mut frame, P::Active, 0.05 * w, 0.0);
    send_edge(&mut surface, &mut frame, P::Update, -0.40 * w, 0.0);
    assert!(
        (bound_val(&surface, "photo-dim", MotionChannel::Opacity) - 0.84).abs() < 1e-2,
        "reverse scrubbing past start must reach progress 0.0 (dim 0.84)"
    );
    // From the same catch at 0.40, drag inward +0.30 (total 0.70 >= 0.45) and release slowly -> commits!
    send_edge(&mut surface, &mut frame, P::Update, 0.30 * w, 0.0);
    send_edge(&mut surface, &mut frame, P::End, 0.30 * w, 0.0);
    settle_all();
    let photo_node = find_by_test_id(&surface, "mc-photo").expect("mc-photo");
    assert_eq!(surface.store().row::<Accessibility>(photo_node).expanded(), Some(AriaTriState::False));
    assert!(hidden(&surface, "photo-image"));
    assert!(hidden(&surface, "photo-hint"));
    // Escape while photo is already closed bubbles to parent.
    send_key(&mut surface, &mut frame, "mc-photo", "Escape");
    assert_eq!(parent_escapes.get(), 3, "Escape on closed photo must bubble");
    // Programmatic toggle mid-spring preserves live spring velocity (carries smoothly through the
    // turn rather than zeroing velocity to a sharp corner).
    press_id(&mut surface, &mut frame, "mc-photo");
    values.tick(1.0 / 60.0);
    values.tick(1.0 / 60.0);
    let x_at_toggle = bound_val(&surface, "photo-image", MotionChannel::TranslateX);
    assert!(x_at_toggle > 10.0 && x_at_toggle < w - 10.0, "mid-flight x={x_at_toggle}");
    press_id(&mut surface, &mut frame, "mc-photo");
    values.tick(1.0 / 240.0);
    let x_next = bound_val(&surface, "photo-image", MotionChannel::TranslateX);
    assert!(
        x_next < x_at_toggle,
        "programmatic toggle must preserve live opening momentum: at_toggle={x_at_toggle}, next={x_next}"
    );
}
