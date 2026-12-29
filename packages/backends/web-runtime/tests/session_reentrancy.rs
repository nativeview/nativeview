//! Events a commit itself causes (a field takes the focus, a list jumps): drained in the same
//! turn, and never answering for the DOM event that started the turn.

#![cfg(not(target_arch = "wasm32"))]

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::task::Waker;

use nativeview_abi::{EventBatchBuf, FrameId, InteractionEvent, ScrollEventInput, SurfaceId, TimestampUs};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web::events::AppAnswer;
use nativeview_backend_web::{WebBackend, WebKeyDown};
use nativeview_backend_web_runtime::{
    next_pump_after, PumpNext, ReactiveWebApp, ScheduleKind, WakeScheduler, WebAppSession, WebSessionApp,
};
use nativeview_engine::ext::input::Disposition;
use nativeview_engine::{BackendApplyStats, BackendError, Viewport};
use nativeview_reactive::LocalSignal;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::TestIdExt;
use nativeview_view::{Node, Text};

const VIEWPORT: Viewport = Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 };

/// Events the browser fires while a commit runs, one entry per commit.
type Followups = Rc<RefCell<VecDeque<Box<dyn FnOnce(&mut EventBatchBuf)>>>>;

struct ReentrantCommitApp {
    inner: ReactiveWebApp,
    followups: Followups,
}

impl WebSessionApp for ReentrantCommitApp {
    fn register_web_systems(&self, backend: &mut WebBackend) {
        self.inner.register_web_systems(backend);
    }
    fn apply_initial_viewport(&mut self, surface_id: SurfaceId, viewport: Viewport) {
        self.inner.apply_initial_viewport(surface_id, viewport);
    }
    fn store(&self) -> &NodeStore {
        self.inner.store()
    }
    fn store_mut(&mut self) -> Option<&mut NodeStore> {
        self.inner.store_mut()
    }
    fn dispatch_events(&mut self, events: nativeview_abi::ValidatedEvents<'_>) -> bool {
        self.inner.dispatch_events(events)
    }
    fn poll_work(&mut self, waker: &Waker) -> bool {
        self.inner.poll_work(waker)
    }
    fn take_answer(&mut self) -> AppAnswer {
        self.inner.take_answer()
    }
    fn commit_to_timed(
        &mut self,
        frame_id: FrameId,
        backend: &mut WebBackend,
    ) -> Result<(u64, BackendApplyStats), BackendError> {
        let res = self.inner.commit_to_timed(frame_id, backend)?;
        if let Some(push) = self.followups.borrow_mut().pop_front() {
            backend.with_pending_events(push);
        }
        Ok(res)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// A mounted session of `view` whose commits also cause `followups`.
fn session_of(view: impl Fn() -> Node + 'static, followups: &Followups) -> WebAppSession {
    let inner = ReactiveWebApp::new(ReactiveRuntimeApp::from_view(SurfaceId::ROOT, view), |_| {});
    let app = ReentrantCommitApp { inner, followups: Rc::clone(followups) };
    let mut session = WebAppSession::with_app(SurfaceId::ROOT, Box::new(app), WebBackend::new(), VIEWPORT);
    session.render_initial().expect("frame 0");
    session
}

/// Presses `key` the way the page does: the listener queues it, the host pumps the session
/// before the listener goes on, and the listener reads the app's answer.
fn press(session: WebAppSession, key: &WebKeyDown<'_>) -> (Disposition, Rc<RefCell<WebAppSession>>) {
    let dispatcher = session.backend().key_dispatcher();
    let session = Rc::new(RefCell::new(session));
    let host = Rc::downgrade(&session);
    session.borrow_mut().backend_mut().set_on_event(move || {
        host.upgrade().expect("session").borrow_mut().pump_events().expect("pump");
    });
    (dispatcher.key_down(key), session)
}

/// Opening an editor on a key moves the focus while the key is still being delivered. The focus
/// event is dispatched in the same turn and prevents nothing; the key's own answer has to reach
/// the browser, or it types the letter a second time into the field that just opened.
#[test]
fn a_focus_change_caused_by_a_key_does_not_answer_for_the_key() {
    #[derive(Clone, Copy, Debug)]
    enum Listener {
        Prevents,
        Consumes,
        Ignores,
    }
    for (listener, prevents, consumed) in
        [(Listener::Prevents, true, true), (Listener::Consumes, false, true), (Listener::Ignores, false, false)]
    {
        let focused = Rc::new(Cell::new(0));
        let followups = Followups::default();
        let seen = Rc::clone(&focused);
        let session = session_of(
            move || {
                let open = LocalSignal::new(false);
                let seen = Rc::clone(&seen);
                Node::new()
                    .test_id("cell")
                    .on_key(InteractionEvent::KeyDown, move |cx| {
                        open.set(true);
                        match listener {
                            Listener::Prevents => cx.prevent_default(),
                            Listener::Consumes => cx.stop_propagation(),
                            Listener::Ignores => {}
                        }
                    })
                    .on_focus(move |_| seen.set(seen.get() + 1))
                    .child(Text(move || format!("open={}", open.get())))
            },
            &followups,
        );
        let cell = session.store().get_by_test_id("cell").expect("cell");
        followups.borrow_mut().push_back(Box::new(move |q| {
            q.push_focus(SurfaceId::ROOT, cell, TimestampUs(2));
        }));
        let key = WebKeyDown { target_node: Some(cell), ..WebKeyDown::new("Q", "KeyQ", 81) };
        let (disposition, session) = press(session, &key);

        assert!(session.borrow_mut().render_html().contains("open=true"), "{listener:?}: the key was dispatched");
        assert_eq!(focused.get(), 1, "{listener:?}: the focus change was dispatched in the same turn");
        assert_eq!(disposition.prevents_default(), prevents, "{listener:?}");
        assert_eq!(disposition.is_consumed(), consumed, "{listener:?}");
    }
}

#[test]
fn reentrant_scroll_events_drain_inline_and_continue_past_drain_cap_without_stranding() {
    fn scrolled(node: NodeId, y: f32) -> ScrollEventInput {
        ScrollEventInput {
            surface: SurfaceId::ROOT,
            node,
            timestamp: TimestampUs(1),
            x: 0.0,
            y,
            content_width: 800.0,
            content_height: 4000.0,
        }
    }

    let seen_offsets = Rc::new(RefCell::new(Vec::<f32>::new()));
    let seen_cb = Rc::clone(&seen_offsets);
    let followups = Followups::default();
    let mut session = session_of(
        move || {
            let y_sig = LocalSignal::new(0.0f32);
            let seen = Rc::clone(&seen_cb);
            Node::new()
                .test_id("reentrant-scroller")
                .on_scroll(move |ev| {
                    let y = ev.event().y();
                    seen.borrow_mut().push(y);
                    y_sig.set(y);
                })
                .child(Text(move || format!("y={:.0}", y_sig.get())))
        },
        &followups,
    );
    let scroller = session.store().get_by_test_id("reentrant-scroller").expect("scroller");
    let commits_scroll_to = |offsets: &[f32]| {
        followups.borrow_mut().extend(offsets.iter().map(|&y| -> Box<dyn FnOnce(&mut EventBatchBuf)> {
            Box::new(move |q| q.push_scroll(scrolled(scroller, y)))
        }));
    };

    // 1. Within MAX_EVENT_DRAIN_PASSES (3): 1 initial + 2 re-entrant commits drain in one pump_events().
    commits_scroll_to(&[200.0, 300.0]);
    session.backend_mut().with_pending_events(|q| q.push_scroll(scrolled(scroller, 100.0)));
    assert!(session.has_pending_events());
    assert!(session.pump_events().expect("inline drain").is_some());
    assert!(!session.has_pending_events(), "3 passes must drain cleanly");
    assert_eq!(seen_offsets.borrow().as_slice(), &[100.0, 200.0, 300.0]);
    assert!(session.render_html().contains("y=300"));
    assert_eq!(next_pump_after(false, false, session.has_pending_events()), PumpNext::Done);

    // 2. Exceeding MAX_EVENT_DRAIN_PASSES (3): 1 initial + 4 re-entrant events leave pending work
    //    after pass 3; next_pump_after schedules Macrotask (never Done) and follow-up drains all.
    seen_offsets.borrow_mut().clear();
    commits_scroll_to(&[20.0, 30.0, 40.0, 50.0]);
    session.backend_mut().with_pending_events(|q| q.push_scroll(scrolled(scroller, 10.0)));
    let mut sched = WakeScheduler::new();
    sched.on_direct_pump_enter().expect("direct pump");
    assert!(session.pump_events().expect("capped drain").is_some());
    let hit_event_cap = session.has_pending_events();
    assert!(hit_event_cap, "4th re-entrant event must remain queued after MAX_EVENT_DRAIN_PASSES");
    assert_eq!(seen_offsets.borrow().as_slice(), &[10.0, 20.0, 30.0]);
    let next = next_pump_after(false, hit_event_cap, session.has_pending_events());
    assert_eq!(next, PumpNext::Macrotask);
    let (kind, token) = sched
        .on_pump_exit(next)
        .expect("pending events past cap must schedule Macrotask continuation");
    assert_eq!(kind, ScheduleKind::Macrotask);

    assert!(sched.on_scheduled_tick_enter(token));
    assert!(session.pump_events().expect("continuation drain").is_some());
    assert!(!session.has_pending_events());
    assert_eq!(seen_offsets.borrow().as_slice(), &[10.0, 20.0, 30.0, 40.0, 50.0]);
    assert!(session.render_html().contains("y=50"));
    assert_eq!(
        sched.on_pump_exit(next_pump_after(false, false, session.has_pending_events())),
        None
    );

    // 3. Re-entrant event queued after pump_events (e.g. during async poll) schedules Microtask.
    assert_eq!(next_pump_after(false, false, true), PumpNext::Microtask);
    assert_eq!(next_pump_after(true, false, true), PumpNext::Macrotask);
}
