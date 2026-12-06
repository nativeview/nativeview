//! The one async token table and completion path of every generated web host binding.

use std::cell::RefCell;

use nativeview_abi::NvModStatus;
use wasm_bindgen::prelude::*;

use crate::marshal::error;
use crate::table::{Owner, TokenTable};

#[wasm_bindgen(inline_js = "
export function nv_hybrid_web_settle(value, token, done) {
  Promise.resolve(value).then((v) => done(token, true, v), (e) => done(token, false, e));
}
")]
extern "C" {
    fn nv_hybrid_web_settle(value: &JsValue, token: f64, done: &Closure<dyn FnMut(f64, bool, JsValue)>);
}

thread_local! {
    /// Settled value or thrown / rejected JS error, mapped by the generated code.
    static PENDING: RefCell<TokenTable<JsValue, JsValue>> = RefCell::new(TokenTable::default());
    static COMPLETER: Closure<dyn FnMut(f64, bool, JsValue)> =
        Closure::new(|token: f64, ok: bool, value: JsValue| {
            let done = PENDING.with(|p| p.borrow_mut().take(token as u64));
            if let Some(done) = done {
                done(if ok { Ok(value) } else { Err(value) });
            }
        });
}

/// A fresh request id, passed to the JS method before it starts so the host can match a later
/// `cancel(requestId)`.
pub fn next_request_id() -> u64 {
    PENDING.with(|p| p.borrow_mut().next_id())
}

/// Settles the outcome of an async JS host call started with `request_id`: a thrown error
/// completes at once, a value or thenable once it resolves. Returns the request id while the
/// call is pending (for [`cancel`]), `None` when `done` already ran.
pub fn settle(
    request_id: u64,
    owner: Owner,
    started: Result<JsValue, JsValue>,
    done: impl FnOnce(Result<JsValue, JsValue>) + 'static,
) -> Option<u64> {
    match started {
        Err(err) => {
            done(Err(err));
            None
        }
        Ok(value) => {
            PENDING.with(|p| p.borrow_mut().insert(request_id, owner, Box::new(done)));
            COMPLETER.with(|c| nv_hybrid_web_settle(&value, request_id as f64, c));
            Some(request_id)
        }
    }
}

/// Completes `service`'s pending request with a `Cancelled` error (its JS promise later settles
/// into nothing). Returns whether it was pending.
pub fn cancel(service: u32, request_id: u64) -> bool {
    let done = PENDING.with(|p| p.borrow_mut().take_for(service, request_id));
    match done {
        Some(done) => {
            done(Err(error(NvModStatus::Cancelled, "cancelled")));
            true
        }
        None => false,
    }
}

/// Completes every request of `owner` (a module's surface) with `Cancelled`; returns how many.
pub fn cancel_owner(owner: Owner) -> usize {
    let done = PENDING.with(|p| p.borrow_mut().take_owner(owner));
    let n = done.len();
    for d in done {
        d(Err(error(NvModStatus::Cancelled, "surface torn down")));
    }
    n
}

/// Requests whose JS result has not settled yet.
pub fn pending_count() -> usize {
    PENDING.with(|p| p.borrow().len())
}
