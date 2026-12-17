//! `setTimeout` / `clearTimeout` bridge (works in windows and workers via the global scope).

use core::cell::RefCell;
use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll, Waker};
use std::rc::Rc;

use js_sys::Function;
use wasm_bindgen::prelude::*;

#[wasm_bindgen(inline_js = r#"
const MAX_TIMEOUT_MS = 2147483647;
export function nvStartTimer(ms, cb) {
  let active = true;
  let remaining = ms;
  let id = 0;
  const schedule = () => {
    const chunk = remaining > MAX_TIMEOUT_MS ? MAX_TIMEOUT_MS : remaining;
    remaining -= chunk;
    id = setTimeout(() => {
      if (!active) return;
      if (remaining > 0) {
        schedule();
        return;
      }
      active = false;
      cb(true);
    }, chunk);
  };
  schedule();
  return () => {
    if (!active) return;
    active = false;
    clearTimeout(id);
    cb(false);
  };
}
"#)]
extern "C" {
    #[wasm_bindgen(js_name = nvStartTimer)]
    fn nv_start_timer(ms: u32, cb: &JsValue) -> Function;
}

#[wasm_bindgen]
extern "C" {
    /// `performance.now()` of the global scope (window or worker).
    #[wasm_bindgen(js_namespace = performance, js_name = now)]
    pub(crate) fn performance_now() -> f64;
}

#[derive(Default)]
struct TimerState {
    done: bool,
    waker: Option<Waker>,
}

pub(crate) struct Sleep {
    ms: u32,
    state: Rc<RefCell<TimerState>>,
    cancel: Option<Function>,
}

impl Sleep {
    pub(crate) fn new(ms: u32) -> Self {
        let state = TimerState {
            done: ms == 0,
            waker: None,
        };
        Self {
            ms,
            state: Rc::new(RefCell::new(state)),
            cancel: None,
        }
    }
}

impl Drop for Sleep {
    fn drop(&mut self) {
        self.state.borrow_mut().waker = None;
        if let Some(cancel) = self.cancel.take() {
            let _ = cancel.call0(&JsValue::NULL);
        }
    }
}

impl Future for Sleep {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let mut st = self.state.borrow_mut();
        if st.done {
            drop(st);
            self.cancel = None;
            return Poll::Ready(());
        }
        st.waker = Some(cx.waker().clone());
        drop(st);
        if self.cancel.is_none() {
            let state = Rc::clone(&self.state);
            // One-shot closure invoked exactly once: `fired = true` from `setTimeout`, or
            // `fired = false` from `Drop` cancelling, so no closure slot ever leaks.
            let cb = Closure::once_into_js(move |fired: bool| {
                if !fired {
                    return;
                }
                let waker = {
                    let mut st = state.borrow_mut();
                    st.done = true;
                    st.waker.take()
                };
                if let Some(w) = waker {
                    w.wake();
                }
            });
            self.cancel = Some(nv_start_timer(self.ms, &cb));
        }
        Poll::Pending
    }
}
