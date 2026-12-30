//! A committed swipe owns one Back unless the application explicitly withdraws it.
use super::*;
use nativeview_abi::{FrameId, LayoutEventInput, PointerEventInput};
use nativeview_reactive::{ScopeActivity, ScopeId, current_scope_id, set_scope_activity};
use nativeview_tables::tables::{Display, Layout};

struct Slide {
    surface: ReactiveSurface,
    scope: ScopeId,
    gesture: BackGestureState,
    can_go_back: Signal<bool>,
    calls: Rc<Cell<usize>>,
    viewport: NodeId,
    frame: u64,
}

impl Slide {
    fn drag() -> Self {
        let handles = Rc::new(Cell::new(None));
        let out = handles.clone();
        let calls = Rc::new(Cell::new(0));
        let count = calls.clone();
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let enabled = Signal::new(true);
            EdgeSwipeBack::new(enabled, move |()| count.set(count.get() + 1))
                .previous(page("list"))
                .child(LazyChildren::new(move || {
                    out.set(Some((current_scope_id(), use_back_gesture(), enabled)));
                    page("detail")
                }))
        });
        surface.reconcile(FrameId(1));
        let (scope, gesture, can_go_back) = handles.get().expect("mounted");
        let store = surface.store();
        let wrapper = store.parent(crate::mounted_node(&surface, "detail")).expect("front");
        let viewport = store.parent(wrapper).expect("viewport");
        let mut layout = EventBatchBuf::new();
        layout.push_layout(LayoutEventInput {
            surface: SurfaceId::ROOT, node: viewport, timestamp: TimestampUs(1),
            x: 0., y: 0., width: 400., height: 640.,
        });
        surface.dispatch_events(layout.as_validated());
        let mut s = Self { surface, scope, gesture, can_go_back, calls, viewport, frame: 1 };
        s.pointer(PointerDown, 6., 1_000);
        s.pointer(PointerMove, 206., 301_000);
        assert_eq!(s.x(), 200.);
        s
    }

    fn pointer(&mut self, kind: InteractionEvent, x: f32, us: u64) {
        let mut batch = EventBatchBuf::new();
        batch.push_pointer(PointerEventInput::at(
            SurfaceId::ROOT, self.viewport, TimestampUs(us), kind, x, 200.,
        ));
        self.surface.dispatch_events(batch.as_validated());
        self.flush();
    }

    fn flush(&mut self) {
        self.frame += 1;
        self.surface.reconcile(FrameId(self.frame));
    }

    fn step(&mut self) {
        self.surface.tick(self.frame * 16);
        self.flush();
    }

    fn exiting() -> Self {
        let mut s = Self::drag();
        s.pointer(PointerUp, 206., 501_000);
        for _ in 0..5 { s.step() }
        assert!((201.0..395.0).contains(&s.x()), "exit at {}", s.x());
        assert_eq!(s.calls.get(), 0);
        s
    }

    fn x(&self) -> f32 { crate::page_translation(&self.surface, "detail") }

    fn assert_idle(mut self, count: usize) {
        self.flush();
        for _ in 0..60 {
            assert_eq!(self.calls.get(), count);
            assert_eq!(self.x(), 0., "frame {}", self.frame);
            let store = self.surface.store();
            if let Some(node) = store.find_by_test_id("list")
                && store.is_connected(node)
            {
                let previous = store.parent(node).expect("preview");
                assert_eq!(store.row::<Layout>(previous).display(), Display::None);
            }
            self.step();
        }
        assert_eq!(self.calls.get(), count);
        self.surface.run_in_runtime(|| self.can_go_back.set(true));
        self.flush();
        self.pointer(PointerDown, 6., 2_000_000);
        self.pointer(PointerMove, 206., 2_201_000);
        self.pointer(PointerUp, 206., 2_401_000);
        for _ in 0..60 { self.step() }
        assert_eq!(self.calls.get(), count + 1);
    }
}

#[test]
fn disabling_back_aborts_an_exit() {
    let s = Slide::exiting();
    s.surface.run_in_runtime(|| s.can_go_back.set(false));
    s.assert_idle(0);
}

#[test]
fn changing_config_completes_an_exit_once() {
    let s = Slide::exiting();
    s.surface.run_in_runtime(|| s.gesture.set_config(EdgeSwipeConfig::new().edge_width(40.)));
    s.assert_idle(1);
}

#[test]
fn a_new_predictive_gesture_replaces_an_exit() {
    let mut s = Slide::exiting();
    s.surface.run_in_runtime(|| s.gesture.apply_external_progress(0., true));
    s.flush();
    assert_eq!(s.x(), 0.);
    assert_eq!(s.calls.get(), 1);
    s.surface.run_in_runtime(|| s.gesture.apply_external_progress(0.25, true));
    s.flush();
    assert_eq!(s.x(), 100.);
    s.surface.run_in_runtime(|| s.gesture.cancel());
    for _ in 0..60 { s.step() }
    s.assert_idle(1);
}

#[test]
fn a_predictive_start_and_cancel_in_one_batch_cannot_drop_the_committed_back() {
    let s = Slide::exiting();
    s.surface.run_in_runtime(|| {
        s.gesture.apply_external_progress(0., true);
        s.gesture.cancel();
    });
    s.assert_idle(1);
}

#[test]
fn interrupting_a_drag_or_return_spring_never_commits() {
    for returning in [false, true] {
        let mut s = Slide::drag();
        if returning {
            s.pointer(PointerUp, 56., 501_000);
            s.step();
        }
        s.surface.run_in_runtime(|| s.gesture.set_config(EdgeSwipeConfig::new().edge_width(40.)));
        s.assert_idle(0);
    }
}

#[test]
fn a_suspended_exit_cannot_resume_on_a_different_page() {
    let mut s = Slide::exiting();
    s.surface.run_in_runtime(|| set_scope_activity(s.scope, ScopeActivity::Suspended));
    for _ in 0..10 { s.step() }
    assert_eq!(s.calls.get(), 1);
    s.surface.run_in_runtime(|| set_scope_activity(s.scope, ScopeActivity::Active));
    s.assert_idle(1);
}

#[test]
fn a_system_key_mid_drag_commits_once_without_a_return_spring() {
    let mut s = Slide::drag();
    let mut keys = EventBatchBuf::new();
    keys.push_key_down(KeyEventInput::new(
        SurfaceId::ROOT, NodeId::ROOT, TimestampUs(302_000), CLOSE_KEY_GO_BACK,
    ));
    s.surface.dispatch_events(keys.as_validated());
    s.flush();
    s.pointer(PointerUp, 300., 310_000);
    s.assert_idle(1);
}
