//! One timer for all live `<time>` elements of the page: it sleeps until the next text changes,
//! and does not run while no text can change.

use std::cell::RefCell;

use nativeview_date_text::DateTextRef;
use nativeview_store::NodeId;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::Element;

use crate::live::LiveTimes;

struct Ticker {
    times: LiveTimes<(u64, NodeId), Element>,
    timeout: Option<i32>,
    on_timeout: Closure<dyn Fn()>,
}

thread_local! {
    static TICKER: RefCell<Ticker> = RefCell::new(Ticker {
        times: LiveTimes::new(),
        timeout: None,
        on_timeout: Closure::new(|| with(|ticker| {
            ticker.timeout = None;
            ticker.times.tick(now_ms(), |el, text| el.set_text_content(Some(text)));
        })),
    });
}

pub(crate) fn now_ms() -> i64 {
    js_sys::Date::now() as i64
}

/// Runs `change`, flushes any overdue boundary crossings (e.g. an expired countdown whose
/// pending timeout was cancelled by an unrelated follow/forget), then arms the next timer.
fn with(change: impl FnOnce(&mut Ticker)) {
    TICKER.with_borrow_mut(|ticker| {
        change(ticker);
        let Some(window) = web_sys::window() else {
            return;
        };
        if let Some(id) = ticker.timeout.take() {
            window.clear_timeout_with_handle(id);
        }
        let now = now_ms();
        if ticker.times.has_overdue(now) {
            ticker
                .times
                .tick(now, |el, text| el.set_text_content(Some(text)));
        }
        if let Some(wait) = ticker.times.wait_ms(now) {
            let callback = ticker.on_timeout.as_ref().unchecked_ref();
            ticker.timeout = window
                .set_timeout_with_callback_and_timeout_and_arguments_0(callback, wait as i32)
                .ok();
        }
    });
}

/// Keeps `element` up to date from now on (`now_ms` is the time it shows).
pub(crate) fn follow(system: u64, node: NodeId, element: &Element, row: DateTextRef<'_>, now_ms: i64) {
    with(|ticker| ticker.times.set((system, node), element.clone(), row, now_ms));
}

pub(crate) fn forget(system: u64, node: NodeId) {
    with(|ticker| ticker.times.remove((system, node)));
}

pub(crate) fn forget_all(system: u64) {
    with(|ticker| ticker.times.retain(|(other, _)| other != system));
}
