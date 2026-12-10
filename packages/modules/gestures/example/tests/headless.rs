//! End-to-end Gesture Lab tests on `HeadlessBackend`: raw touch and trackpad samples resolve
//! through the laid-out scene exactly as a host sends them, and every panel is checked through
//! the text it shows. The app runs as `ReactiveRuntimeApp`, the way `nv_get_interface` hosts run it
//! (the host reports the root's layout, events go through `RuntimeApp::dispatch_events`). Each
//! scenario runs twice: with the engine installed in the scene (`install_gestures`, Skia desktop
//! and Web) and without it (the surface recognizes, as on hosts whose runtime has no engine).
#![cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]

use nativeview_abi::{
    EventBatchBuf, FrameId, InteractionEvent, LayoutEventInput, NV_POINTER_TYPE_MOUSE, NodeId, NvTrackpadPhase,
    RawPointerInput, SurfaceId, TimestampUs,
};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_skia_desktop::press_test_id;
use nativeview_engine::{LayoutRect, RuntimeApp, StoreBackend, Viewport};
use nativeview_gestures_showcase::GestureShowcaseApp;
use nativeview_gestures_showcase::state::{LIFT_MS, REORDER_PITCH};
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{Interaction, TextContent, TouchAction};

use InteractionEvent::{PointerDown as Down, PointerMove as Move, PointerUp as Up};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// `install_gestures` on the scene.
    Engine,
    /// No engine in the scene: the surface recognizes.
    Surface,
}

const BOTH: [Stage; 2] = [Stage::Engine, Stage::Surface];

const SIZE: [f32; 2] = [1180.0, 900.0];

struct Lab {
    stage: Stage,
    app: ReactiveRuntimeApp,
    backend: HeadlessBackend,
    frame: u64,
}

impl Lab {
    fn new(stage: Stage) -> Self {
        let mut backend = HeadlessBackend::new();
        backend.set_viewport(SurfaceId::ROOT, Viewport { width: SIZE[0], height: SIZE[1], scale_factor: 1.0 });
        if stage == Stage::Engine {
            let _ = nativeview_gestures::install_gestures(backend.scene_mut());
        }
        let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, GestureShowcaseApp::new);
        let mut lab = Self { stage, app, backend, frame: 0 };
        lab.commit();
        // The host reports the root's size, as after every layout.
        let mut layout = EventBatchBuf::new();
        layout.push_layout(LayoutEventInput {
            surface: SurfaceId::ROOT,
            node: NodeId::ROOT,
            timestamp: TimestampUs::ZERO,
            x: 0.0,
            y: 0.0,
            width: SIZE[0],
            height: SIZE[1],
        });
        lab.deliver(&layout);
        lab
    }

    fn commit(&mut self) {
        self.frame += 1;
        self.app.surface_mut().commit_to(FrameId(self.frame), &mut self.backend).expect("commit frame");
    }

    fn deliver(&mut self, out: &EventBatchBuf) {
        let _ = RuntimeApp::dispatch_events(&mut self.app, out.as_validated());
        self.commit();
    }

    fn store(&self) -> &nativeview_store::NodeStore {
        self.app.surface().store()
    }

    fn rect(&self, test_id: &str) -> LayoutRect {
        let id = self.store().get_by_test_id(test_id).expect(test_id);
        self.backend.layout_of(id).expect("laid out")
    }

    fn center(&self, test_id: &str) -> [f32; 2] {
        let r = self.rect(test_id);
        [r.x + r.width / 2.0, r.y + r.height / 2.0]
    }

    fn text(&self, test_id: &str) -> String {
        let id = self.store().get_by_test_id(test_id).expect(test_id);
        self.store().try_row::<TextContent>(id).map(|r| r.text().to_owned()).unwrap_or_default()
    }

    fn touch_action(&self, test_id: &str) -> TouchAction {
        let id = self.store().get_by_test_id(test_id).expect(test_id);
        self.store().try_row::<Interaction>(id).map_or(TouchAction::AUTO, |r| r.touch_action())
    }

    /// One touch sample at `ms`, then a frame when the scene asks for one.
    fn touch(&mut self, kind: InteractionEvent, id: u32, ms: u64, [x, y]: [f32; 2]) {
        let (_, out) = self.backend.dispatch_touch(self.app.surface().store(), kind, id, x, y, ms * 1_000);
        self.deliver(&out);
        if !self.backend.scene().gesture_demand(ms).is_idle() {
            self.tick(ms);
        }
    }

    /// A frame at `ms` (the engine's deadlines).
    fn tick(&mut self, ms: u64) {
        let mut out = EventBatchBuf::new();
        let _ = self.backend.tick_gestures(self.app.surface().store(), ms, &mut out);
        self.deliver(&out);
    }

    /// Contact `id` rests at `at` until `ms`: a frame, or (surface recognition, which runs
    /// deadlines on the next sample) an unmoved sample.
    fn hold(&mut self, id: u32, ms: u64, at: [f32; 2]) {
        match self.stage {
            Stage::Engine => self.tick(ms),
            Stage::Surface => self.touch(Move, id, ms, at),
        }
    }

    /// Time passes until `ms` with nothing pressed: a frame, or (surface recognition) a mouse
    /// hover over `at`, which must lie on a gesture node for the surface to see it.
    fn idle(&mut self, ms: u64, [x, y]: [f32; 2]) {
        if self.stage == Stage::Engine {
            return self.tick(ms);
        }
        let mut raw = EventBatchBuf::new();
        raw.push_pointer_raw(RawPointerInput {
            buttons: 0,
            pointer_type: NV_POINTER_TYPE_MOUSE,
            ..RawPointerInput::at(SurfaceId::ROOT, TimestampUs(ms * 1_000), Move, x, y)
        });
        let mut out = EventBatchBuf::new();
        let ev = raw.as_validated().get(0).expect("one sample");
        let _ = self.backend.dispatch_pointer(self.app.surface().store(), &ev, &mut out);
        self.deliver(&out);
    }

    /// Contacts move from `from` to `to` (one point per contact) in `steps` samples 16 ms apart;
    /// returns the end time.
    fn drag(&mut self, ids: &[u32], ms: u64, from: &[[f32; 2]], to: &[[f32; 2]], steps: u32) -> u64 {
        for s in 1..=steps {
            let t = s as f32 / steps as f32;
            for (k, &id) in ids.iter().enumerate() {
                let p = [from[k][0] + (to[k][0] - from[k][0]) * t, from[k][1] + (to[k][1] - from[k][1]) * t];
                self.touch(Move, id, ms + u64::from(s) * 16, p);
            }
        }
        ms + u64::from(steps) * 16
    }

    fn trackpad(&mut self, magnify: bool, ms: u64, at: [f32; 2], delta: f32, phase: NvTrackpadPhase) {
        let store = self.app.surface().store();
        let (_, out) = if magnify {
            self.backend.dispatch_magnify(store, at[0], at[1], delta, phase, ms * 1_000)
        } else {
            self.backend.dispatch_rotate(store, at[0], at[1], delta, phase, ms * 1_000)
        };
        self.deliver(&out);
    }

    fn log(&self) -> String {
        (0..8).map(|n| self.text(&format!("lab-log-row-{n}"))).collect::<Vec<_>>().join(" | ")
    }

    fn press(&mut self, test_id: &str) {
        press_test_id(self.app.surface_mut(), test_id).expect(test_id);
        self.commit();
    }
}

/// `scale 1.50× · angle 30° · offset 20, 10` → `[1.5, 30, 20, 10]`.
fn readout_numbers(s: &str) -> [f32; 4] {
    let nums: Vec<f32> = s
        .split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
        .filter_map(|t| t.parse().ok())
        .collect();
    [nums[0], nums[1], nums[2], nums[3]]
}

fn rotate([x, y]: [f32; 2], deg: f32) -> [f32; 2] {
    let (s, c) = deg.to_radians().sin_cos();
    [x * c - y * s, x * s + y * c]
}

#[test]
fn every_panel_renders_with_its_initial_readouts_and_touch_actions() {
    for stage in BOTH {
        let lab = Lab::new(stage);
        assert_eq!(lab.text("transform-readout"), "scale 1.00× · angle 0° · offset 0, 0");
        assert_eq!(lab.text("transform-taps"), "taps 0 · double taps 0 · HUD shown");
        assert!(lab.text("swipe-status").starts_with("6 of 6 cards"));
        assert_eq!(lab.text("reorder-order"), "Inbox · Today · Upcoming · Projects · Archive");
        assert!(lab.text("lab-pad-status").starts_with("Idle · 0 contacts"));
        // Free transforms and manual / edge recognizers own every direction; the swipe cards
        // keep vertical scrolling native.
        assert_eq!(lab.touch_action("transform-stage"), TouchAction::NONE, "{stage:?}");
        assert_eq!(lab.touch_action("swipe-card-0"), TouchAction::PAN_Y, "{stage:?}");
        assert_eq!(lab.touch_action("reorder-row-0"), TouchAction::NONE, "{stage:?}");
        assert_eq!(lab.touch_action("lab-pad"), TouchAction::NONE, "{stage:?}");
        assert_eq!(lab.touch_action("lab-edge-strip"), TouchAction::NONE, "{stage:?}");
        // Two columns at 1180 dp.
        let (a, b) = (lab.rect("panel-transform"), lab.rect("panel-swipe"));
        assert!((a.y - b.y).abs() < 0.5 && b.x > a.x + a.width, "{a:?} {b:?}");
    }
}

#[test]
fn two_finger_pinch_rotate_and_pan_run_together_and_commit_on_release() {
    for stage in BOTH {
        let mut lab = Lab::new(stage);
        let c = lab.center("transform-stage");
        let from = [[c[0] - 40.0, c[1]], [c[0] + 40.0, c[1]]];
        // Spread to 1.5×, turn 30° clockwise and move the focal point by (20, 10).
        let to = [-1.0f32, 1.0].map(|s| {
            let r = rotate([s * 60.0, 0.0], 30.0);
            [c[0] + 20.0 + r[0], c[1] + 10.0 + r[1]]
        });
        lab.touch(Down, 1, 0, from[0]);
        lab.touch(Down, 2, 8, from[1]);
        let end = lab.drag(&[1, 2], 8, &from, &to, 12);
        let [scale, angle, dx, dy] = readout_numbers(&lab.text("transform-readout"));
        assert!((scale - 1.5).abs() < 0.02, "{stage:?} scale {scale}");
        assert!((angle - 30.0).abs() <= 1.0, "{stage:?} angle {angle}");
        assert!((dx - 20.0).abs() <= 1.0 && (dy - 10.0).abs() <= 1.0, "{stage:?} offset {dx}, {dy}");
        lab.touch(Up, 2, end + 16, to[1]);
        lab.touch(Up, 1, end + 24, to[0]);
        // Committed: the next gesture starts from the new transform.
        assert_eq!(readout_numbers(&lab.text("transform-readout")).map(f32::round), [2.0, 30.0, 20.0, 10.0].map(f32::round));
        let log = lab.text("lab-log-row-0");
        assert!(log.starts_with("Canvas · "), "{stage:?} {log}");
        assert_eq!(lab.text("transform-taps"), "taps 0 · double taps 0 · HUD shown", "{stage:?}: a pinch is no tap");
    }
}

#[test]
fn trackpad_magnify_and_rotate_drive_the_canvas() {
    for stage in BOTH {
        let mut lab = Lab::new(stage);
        let c = lab.center("transform-stage");
        lab.trackpad(true, 0, c, 1.0, NvTrackpadPhase::Began);
        for (i, ms) in [16u64, 32, 48].into_iter().enumerate() {
            let _ = i;
            lab.trackpad(true, ms, c, 1.1, NvTrackpadPhase::Changed);
        }
        lab.trackpad(true, 64, c, 1.0, NvTrackpadPhase::Ended);
        lab.trackpad(false, 100, c, 0.0, NvTrackpadPhase::Began);
        lab.trackpad(false, 116, c, 0.3, NvTrackpadPhase::Changed);
        lab.trackpad(false, 132, c, 0.3, NvTrackpadPhase::Changed);
        lab.trackpad(false, 148, c, 0.0, NvTrackpadPhase::Ended);
        let [scale, angle, dx, dy] = readout_numbers(&lab.text("transform-readout"));
        assert!((scale - 1.1f32.powi(3)).abs() < 0.02, "{stage:?} scale {scale}");
        assert!((angle - 0.6f32.to_degrees()).abs() <= 1.0, "{stage:?} angle {angle}");
        assert_eq!([dx, dy], [0.0, 0.0], "{stage:?}");

        // A short pinch activates on its second sample and ends without an update: the value
        // of the activating event still applies (Flutter's pan/zoom stream sends exactly this).
        lab.trackpad(true, 200, c, 1.2, NvTrackpadPhase::Began);
        lab.trackpad(true, 216, c, 1.2, NvTrackpadPhase::Changed);
        lab.trackpad(true, 232, c, 1.0, NvTrackpadPhase::Ended);
        let [after, ..] = readout_numbers(&lab.text("transform-readout"));
        assert!((after - scale * 1.44).abs() < 0.02, "{stage:?} {scale} → {after}");
    }
}

#[test]
fn single_tap_waits_for_the_double_tap_window_and_double_tap_resets() {
    for stage in BOTH {
        let mut lab = Lab::new(stage);
        let c = lab.center("transform-stage");
        // Move the art first.
        lab.touch(Down, 1, 0, c);
        let end = lab.drag(&[1], 0, &[c], &[[c[0] + 50.0, c[1] - 20.0]], 6);
        lab.touch(Up, 1, end + 16, [c[0] + 50.0, c[1] - 20.0]);
        assert_eq!(lab.text("transform-readout"), "scale 1.00× · angle 0° · offset 50, -20", "{stage:?}");

        // A single tap only counts once the double-tap window passed.
        lab.touch(Down, 1, 1_000, c);
        lab.touch(Up, 1, 1_060, c);
        assert_eq!(lab.text("transform-taps"), "taps 0 · double taps 0 · HUD shown", "{stage:?}");
        lab.idle(1_500, c);
        assert_eq!(lab.text("transform-taps"), "taps 1 · double taps 0 · HUD hidden", "{stage:?}");

        // A double tap resets the transform and never counts as a single tap.
        lab.touch(Down, 1, 3_000, c);
        lab.touch(Up, 1, 3_050, c);
        lab.touch(Down, 1, 3_150, c);
        lab.touch(Up, 1, 3_200, c);
        lab.idle(3_800, c);
        assert_eq!(lab.text("transform-taps"), "taps 1 · double taps 1 · HUD hidden", "{stage:?}");
        assert_eq!(lab.text("transform-readout"), "scale 1.00× · angle 0° · offset 0, 0", "{stage:?}");
    }
}

#[test]
fn vertical_drags_scroll_the_list_and_horizontal_drags_dismiss_cards() {
    for stage in BOTH {
        let mut lab = Lab::new(stage);
        let list = lab.store().get_by_test_id("swipe-list").expect("swipe-list");

        // Vertical drag: the pan fails after 6 dp and the list scrolls.
        let a = lab.center("swipe-card-1");
        lab.touch(Down, 1, 0, a);
        let end = lab.drag(&[1], 0, &[a], &[[a[0] + 2.0, a[1] - 90.0]], 8);
        lab.touch(Up, 1, end + 16, [a[0] + 2.0, a[1] - 90.0]);
        assert!(lab.text("swipe-status").starts_with("6 of 6 cards"), "{stage:?}");
        if stage == Stage::Engine {
            let (_, dy) = lab.backend.scroll_offset(list);
            assert!(dy > 40.0, "the list scrolled: {dy}");
        }
        // The pan fails after 6 dp vertically, or the scroll view takes the contact first and
        // cancels it; either way the card stays.
        assert!(lab.log().contains("Swipe · Pan · Failed") || lab.log().contains("Swipe · Pan · Cancelled"), "{stage:?}: {}", lab.log());

        // Horizontal drag past the threshold, released slowly: dismissed to the left.
        lab.press("swipe-reset");
        lab.backend.set_scroll_offset(list, 0.0, 0.0);
        lab.commit();
        let b = lab.center("swipe-card-1");
        lab.touch(Down, 1, 1_000, b);
        let end = lab.drag(&[1], 1_000, &[b], &[[b[0] - 150.0, b[1] + 2.0]], 30);
        lab.hold(1, end + 200, [b[0] - 150.0, b[1] + 2.0]);
        lab.touch(Up, 1, end + 216, [b[0] - 150.0, b[1] + 2.0]);
        assert_eq!(lab.text("swipe-status"), "5 of 6 cards · last dismissed: Design review ← left", "{stage:?}");

        // A short fast flick to the right: the swipe recognizer dismisses it.
        let c = lab.center("swipe-card-2");
        lab.touch(Down, 1, 3_000, c);
        let end = lab.drag(&[1], 3_000, &[c], &[[c[0] + 70.0, c[1]]], 3);
        lab.touch(Up, 1, end + 4, [c[0] + 70.0, c[1]]);
        assert_eq!(lab.text("swipe-status"), "4 of 6 cards · last dismissed: Package delivered → right", "{stage:?}");

        // A short slow drag springs back.
        let d = lab.center("swipe-card-3");
        lab.touch(Down, 1, 5_000, d);
        let end = lab.drag(&[1], 5_000, &[d], &[[d[0] + 40.0, d[1]]], 20);
        lab.hold(1, end + 200, [d[0] + 40.0, d[1]]);
        lab.touch(Up, 1, end + 216, [d[0] + 40.0, d[1]]);
        assert!(lab.text("swipe-status").starts_with("4 of 6 cards"), "{stage:?}");

        lab.press("swipe-reset");
        assert_eq!(lab.text("swipe-status"), "6 of 6 cards · last dismissed: none yet");
    }
}

#[test]
fn holding_a_row_lifts_it_and_the_same_contact_drags_it_into_place() {
    for stage in BOTH {
        let mut lab = Lab::new(stage);
        let p = lab.center("reorder-row-0");
        lab.touch(Down, 1, 0, p);
        lab.hold(1, u64::from(LIFT_MS) + 20, p);
        assert_eq!(lab.text("reorder-status"), "lifted Inbox · moves 0", "{stage:?}");
        let to = [p[0], p[1] + 2.0 * REORDER_PITCH + 6.0];
        let end = lab.drag(&[1], 400, &[p], &[to], 10);
        lab.touch(Up, 1, end + 16, to);
        assert_eq!(lab.text("reorder-order"), "Today · Upcoming · Inbox · Projects · Archive", "{stage:?}");
        assert_eq!(lab.text("reorder-status"), "idle · moves 1", "{stage:?}");

        // Moving before the hold fails the long press: nothing lifts, nothing moves.
        let q = lab.center("reorder-row-4");
        lab.touch(Down, 1, 2_000, q);
        let end = lab.drag(&[1], 2_000, &[q], &[[q[0], q[1] - 120.0]], 6);
        lab.hold(1, end + 500, [q[0], q[1] - 120.0]);
        lab.touch(Up, 1, end + 520, [q[0], q[1] - 120.0]);
        assert_eq!(lab.text("reorder-order"), "Today · Upcoming · Inbox · Projects · Archive", "{stage:?}");
        assert_eq!(lab.text("reorder-status"), "idle · moves 1", "{stage:?}");
    }
}

#[test]
fn manual_pad_activates_at_the_threshold_and_two_finger_taps_count() {
    for stage in BOTH {
        let mut lab = Lab::new(stage);
        let p = lab.center("lab-pad");
        lab.touch(Down, 1, 0, p);
        lab.drag(&[1], 0, &[p], &[[p[0] + 30.0, p[1]]], 3);
        assert!(lab.text("lab-pad-status").starts_with("Began · 1 contact · 50%"), "{stage:?}: {}", lab.text("lab-pad-status"));
        let end = lab.drag(&[1], 48, &[[p[0] + 30.0, p[1]]], &[[p[0] + 70.0, p[1]]], 3);
        assert!(lab.text("lab-pad-status").starts_with("Active · 1 contact · 100%"), "{stage:?}: {}", lab.text("lab-pad-status"));
        lab.touch(Up, 1, end + 16, [p[0] + 70.0, p[1]]);
        assert!(lab.text("lab-pad-status").starts_with("End · 0 contacts · 0%"), "{stage:?}: {}", lab.text("lab-pad-status"));
        assert!(lab.text("lab-pad-status").ends_with("activated ×1"));

        // Two fingers down and up quickly: the manual pad activates on the second contact and the
        // two-finger tap completes.
        lab.touch(Down, 1, 1_000, [p[0] - 20.0, p[1]]);
        lab.touch(Down, 2, 1_010, [p[0] + 20.0, p[1]]);
        lab.touch(Up, 1, 1_080, [p[0] - 20.0, p[1]]);
        lab.touch(Up, 2, 1_090, [p[0] + 20.0, p[1]]);
        assert_eq!(lab.text("lab-two-finger-status"), "Two-finger taps ×1", "{stage:?}");
        assert!(lab.text("lab-pad-status").ends_with("activated ×2"), "{stage:?}: {}", lab.text("lab-pad-status"));

        // A one-finger touch that never travels far enough fails.
        lab.touch(Down, 1, 2_000, p);
        lab.touch(Up, 1, 2_100, p);
        assert!(lab.text("lab-pad-status").starts_with("Failed"), "{stage:?}: {}", lab.text("lab-pad-status"));
    }
}

#[test]
fn edge_swipe_strip_recognizes_inward_drags_and_the_log_stays_bounded() {
    for stage in BOTH {
        let mut lab = Lab::new(stage);
        let strip = lab.rect("lab-edge-strip");
        let start = [strip.x + 4.0, 400.0];
        lab.touch(Down, 1, 0, start);
        let end = lab.drag(&[1], 0, &[start], &[[start[0] + 100.0, start[1] + 4.0]], 8);
        assert!(lab.text("lab-edge-status").starts_with("Left-edge swipe: tracking"), "{stage:?}: {} / {}", lab.text("lab-edge-status"), lab.log());
        lab.touch(Up, 1, end + 16, [start[0] + 100.0, start[1] + 4.0]);
        assert_eq!(lab.text("lab-edge-status"), "Left-edge swipe: recognized ×1", "{stage:?}");
        assert!(lab.text("lab-log-row-0").starts_with("Lab · EdgeSwipe · End"), "{stage:?}: {}", lab.text("lab-log-row-0"));

        // Updates collapse into one row; the log keeps 8 rows.
        assert!((0..8).any(|n| lab.text(&format!("lab-log-row-{n}")).contains("EdgeSwipe · Update ×")), "{stage:?}");
        let c = lab.center("transform-stage");
        for k in 0..12u64 {
            lab.touch(Down, 1, 1_000 + k * 400, c);
            lab.touch(Up, 1, 1_040 + k * 400, c);
        }
        lab.idle(7_000, c);
        assert!((0..8).all(|n| !lab.text(&format!("lab-log-row-{n}")).is_empty()), "{stage:?}");
        let total: u32 = lab.text("lab-log-title").split(' ').nth(3).and_then(|n| n.parse().ok()).expect("event total");
        assert!(total > 8, "{stage:?}: {total}");
    }
}
