//! What a DOM listener does with an event: queues it, lets the host dispatch it and reads the
//! app's answer.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, EventFlags, KeyEventInput, KeyOutcome, NodeId, SurfaceId, TimestampUs};

use super::WebEventState;
use crate::RenderCallback;

/// How the app answered one dispatched batch of events.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AppAnswer {
    /// The outcome of the batch's key down.
    pub key: KeyOutcome,
    /// Whether a listener called `EventCx::prevent_default()`.
    pub default_prevented: bool,
}

/// Shared event-queue handles a live DOM listener (or a synthetic key down) pushes into.
#[derive(Clone)]
pub(crate) struct EventSinks {
    pub(crate) surface_id: Rc<Cell<SurfaceId>>,
    pub(crate) events: Rc<RefCell<EventBatchBuf>>,
    pub(crate) state: Rc<RefCell<WebEventState>>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) interaction: Rc<RefCell<nativeview_engine::InteractionTracker>>,
    pub(crate) on_event: Rc<RefCell<Option<RenderCallback>>>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) native_sweeps: Rc<RefCell<crate::native_events::NativeEventSweeps>>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) held_scrolls: Rc<RefCell<Vec<crate::wasm::held_scroll::HeldScroll>>>,
}

impl EventSinks {
    /// Queues events through `push(queue, surface)` and notifies the host, which dispatches them
    /// synchronously and reports back ([`crate::WebBackend::report_answer`]): the app's answer to
    /// them, `None` when the host dispatched nothing.
    ///
    /// A batch has one answer, so what already waits in the queue goes first. While the host applies what the app
    /// changed, the browser can send the next event (a field that takes the focus, a menu that closes). Its listener
    /// gets an answer of its own and leaves the one of this event alone.
    pub(crate) fn ask(&self, push: impl FnOnce(&mut EventBatchBuf, SurfaceId)) -> Option<AppAnswer> {
        let is_waiting = !self.events.borrow().is_empty();
        if is_waiting {
            notify_event(&self.on_event);
        }
        let outer = self.state.borrow_mut().app_answer.replace(None);
        push(&mut self.events.borrow_mut(), self.surface_id.get());
        notify_event(&self.on_event);
        std::mem::replace(&mut self.state.borrow_mut().app_answer, outer).flatten()
    }

    /// Asks the app about one key down.
    pub(crate) fn dispatch_key_down(&self, ts: TimestampUs, target: NodeId, key: &str, code: &str, flags: EventFlags, key_code: u32) -> Option<KeyOutcome> {
        let answer = self.ask(|q, surface| {
            q.push_key_down(KeyEventInput { surface, node: target, timestamp: ts, key, code, flags, key_code });
        });
        answer.map(|a| a.key)
    }
}

#[cfg(target_arch = "wasm32")]
impl EventSinks {
    /// Pushes events through `push(queue, surface, now)`, then notifies the host. The queue
    /// borrow ends before the (possibly re-entrant, commit-pumping) host callback runs.
    pub(crate) fn emit(&self, push: impl FnOnce(&mut EventBatchBuf, SurfaceId, TimestampUs)) {
        self.queue(push);
        notify_event(&self.on_event);
    }

    /// Emits like [`Self::emit`]; `true` when the app prevented the browser's default action.
    pub(crate) fn emit_preventable(&self, push: impl FnOnce(&mut EventBatchBuf, SurfaceId, TimestampUs)) -> bool {
        self.ask(|q, surface| push(q, surface, super::now_us())).is_some_and(|a| a.default_prevented)
    }

    /// Pushes events like [`Self::emit`] for the next host dispatch to deliver.
    pub(crate) fn queue(&self, push: impl FnOnce(&mut EventBatchBuf, SurfaceId, TimestampUs)) {
        push(&mut self.events.borrow_mut(), self.surface_id.get(), super::now_us());
    }

    /// Wakes the host event pump when live DOM interaction state changed on a surface with active
    /// `LayoutEvent::Visibility` subscribers so style-driven visibility transitions re-evaluate even
    /// when no app `Interaction` event was queued.
    #[inline]
    pub(crate) fn notify_interaction_refresh(&self) {
        if self.state.borrow().want_visibility_observer() {
            notify_event(&self.on_event);
        }
    }
}

impl crate::WebBackend {
    /// Reports how the app answered the batch the host just dispatched, for the DOM listener that
    /// waits for it. A listener's own events are in the first batch after it asked. Batches after
    /// that one carry what the commit caused (a field that took the focus) and answer nothing.
    pub fn report_answer(&self, answer: AppAnswer) {
        if let Some(waiting) = &mut self.event_state.borrow_mut().app_answer {
            waiting.get_or_insert(answer);
        }
    }
}

pub(crate) fn notify_event(on_event: &Rc<RefCell<Option<RenderCallback>>>) {
    let cb = on_event.borrow().clone();
    if let Some(cb) = cb {
        cb();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WebBackend;

    /// A backend whose host answers every notification with `answers`, one per batch.
    fn host(answers: &'static [AppAnswer]) -> Rc<RefCell<WebBackend>> {
        let backend = Rc::new(RefCell::new(WebBackend::new()));
        let weak = Rc::downgrade(&backend);
        backend.borrow_mut().set_on_event(move || {
            let backend = weak.upgrade().expect("backend");
            backend.borrow_mut().with_pending_events(|batch| batch.clear());
            for &answer in answers {
                backend.borrow().report_answer(answer);
            }
        });
        backend
    }

    fn ask(backend: &Rc<RefCell<WebBackend>>) -> Option<AppAnswer> {
        let sinks = backend.borrow().event_sinks();
        sinks.ask(|q, surface| q.push_focus(surface, NodeId::ROOT, TimestampUs(1)))
    }

    const PREVENTED: AppAnswer = AppAnswer { key: KeyOutcome::DefaultPrevented, default_prevented: true };
    const UNCONSUMED: AppAnswer = AppAnswer { key: KeyOutcome::Unconsumed, default_prevented: false };
    const NOTHING: AppAnswer = AppAnswer { key: KeyOutcome::Consumed, default_prevented: false };

    #[test]
    fn the_first_batch_answers_and_later_ones_do_not() {
        assert_eq!(ask(&host(&[PREVENTED, NOTHING])), Some(PREVENTED));
        assert_eq!(ask(&host(&[UNCONSUMED, NOTHING, NOTHING])), Some(UNCONSUMED));
        assert_eq!(ask(&host(&[NOTHING, PREVENTED])), Some(NOTHING));
    }

    #[test]
    fn a_host_that_dispatched_nothing_gives_no_answer() {
        assert_eq!(ask(&host(&[])), None);
    }

    #[test]
    fn an_answer_nobody_asked_for_is_not_the_next_ones() {
        let backend = host(&[NOTHING]);
        backend.borrow().report_answer(PREVENTED);
        assert_eq!(backend.borrow().event_state.borrow().app_answer, None, "nobody waits");
        assert_eq!(ask(&backend), Some(NOTHING));
        assert_eq!(backend.borrow().event_state.borrow().app_answer, None, "reading takes it");
    }

    /// The host dispatches a batch, and what it then changes in the page sends another event at once.
    #[test]
    fn an_event_inside_another_does_not_answer_for_it() {
        let backend = Rc::new(RefCell::new(WebBackend::new()));
        let (weak, is_busy) = (Rc::downgrade(&backend), Cell::new(false));
        let inner = Rc::new(Cell::new(Some(PREVENTED)));
        let seen = Rc::clone(&inner);
        backend.borrow_mut().set_on_event(move || {
            // Like `WebAppSession`: a notification while it works only leaves the event in the queue.
            if is_busy.replace(true) {
                return;
            }
            let backend = weak.upgrade().expect("backend");
            let mut answers = [PREVENTED, NOTHING].into_iter();
            loop {
                let count = backend.borrow_mut().with_pending_events(|batch| {
                    let count = batch.len();
                    batch.clear();
                    count
                });
                if count == 0 {
                    break;
                }
                let answer = answers.next().expect("two batches");
                backend.borrow().report_answer(answer);
                if answer == PREVENTED {
                    seen.set(ask(&backend));
                }
            }
            is_busy.set(false);
        });
        assert_eq!(ask(&backend), Some(PREVENTED));
        assert_eq!(inner.get(), None, "the host could not dispatch it yet");
        assert_eq!(backend.borrow().event_state.borrow().app_answer, None);
    }

    /// What a listener of a queued event prevents is not what the asking listener's event does.
    #[test]
    fn what_waits_in_the_queue_answers_for_itself() {
        let backend = Rc::new(RefCell::new(WebBackend::new()));
        let weak = Rc::downgrade(&backend);
        backend.borrow_mut().set_on_event(move || {
            let backend = weak.upgrade().expect("backend");
            let queued = backend.borrow_mut().with_pending_events(|batch| {
                let queued = batch.events().iter().any(|event| event.timestamp == TimestampUs(7));
                batch.clear();
                queued
            });
            backend.borrow().report_answer(if queued { PREVENTED } else { NOTHING });
        });
        let sinks = backend.borrow().event_sinks();
        sinks.events.borrow_mut().push_focus(SurfaceId::ROOT, NodeId::ROOT, TimestampUs(7));
        assert_eq!(ask(&backend), Some(NOTHING));
    }
}
