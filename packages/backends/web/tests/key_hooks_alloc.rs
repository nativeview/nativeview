//! Zero-heap guard for the one Web key order (`WebKeyHooks::run`): the DOM listener, synthetic
//! key downs (`WebKeyDispatcher`, the app dispatch included) and `WebBackend::run_key_down` all
//! take it, so a warm key down through interceptors, the app and default actions allocates
//! nothing on any of them.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::ValidatedEvent;
use nativeview_backend_web::{WebBackend, WebKeyContext, WebKeyDown};
use nativeview_engine::ext::input::{DefaultAction, Disposition, InputInterceptor};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

struct Pass;

impl InputInterceptor<WebKeyContext> for Pass {
    fn intercept(&mut self, ev: &ValidatedEvent<'_>, cx: &mut WebKeyContext) -> Disposition {
        cx.close_request = ev.key() == "XF86Back";
        Disposition::PassThrough
    }
}

impl DefaultAction<WebKeyContext> for Pass {
    fn run(&mut self, _: &ValidatedEvent<'_>, _: &mut WebKeyContext) -> Disposition {
        Disposition::ConsumedPreventDefault
    }
}

#[test]
fn warm_key_downs_allocate_nothing_on_every_path() {
    let backend = Rc::new(std::cell::RefCell::new(WebBackend::new()));
    backend.borrow_mut().add_key_interceptor(Pass);
    backend.borrow_mut().add_key_default_action(Pass);
    // The host: drains the queued key down and reports it (un)consumed, like `WebAppSession`.
    let unconsumed = Rc::new(Cell::new(true));
    let (weak, report) = (Rc::downgrade(&backend), Rc::clone(&unconsumed));
    backend.borrow_mut().set_on_event(move || {
        let backend = weak.upgrade().expect("backend");
        backend.borrow_mut().with_pending_events(|batch| batch.clear());
        backend.borrow().report_key_unconsumed(report.get());
    });
    let dispatcher = backend.borrow().key_dispatcher();
    let keys = [WebKeyDown::new("ArrowDown", "ArrowDown", 40), WebKeyDown::new("XF86Back", "", 0)];
    let run = || {
        let mut seen = 0;
        for key in &keys {
            for consumed in [false, true] {
                unconsumed.set(!consumed);
                seen += dispatcher.key_down(key).prevents_default() as usize;
                seen += backend.borrow().run_key_down(key, || Some(!consumed)).prevents_default() as usize;
            }
        }
        seen
    };
    let warm = run();
    let (steady, allocs) = count_allocs(run);
    assert_eq!(steady, warm);
    assert_eq!(allocs, 0, "a warm key down allocated");
    // 2 keys x unconsumed (default action prevents) = 4, + consumed XF86Back (marked close key) = 2.
    assert_eq!(steady, 6);

    let (v, allocs) = count_allocs(|| vec![1u8; 64]);
    assert_eq!(v.len(), 64);
    assert!(allocs > 0, "positive control");
}
