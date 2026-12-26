//! Headless Chrome `wasm32-unknown-unknown` integration tests for `WebSseClient`, `connect_sse`,
//! and `SseHandle` over mocked `globalThis.fetch` + `ReadableStream` (zero `web-sys`).

#![cfg(all(target_arch = "wasm32", target_os = "unknown", feature = "web-dom"))]

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use nativeview_http_web::{
    connect_sse, CredentialsMode, SseCallbacks, SseConfig, SseConnectionState, SseEvent,
    SseReconnectConfig, SseStreamError, WebSseClient,
};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen(inline_js = r#"
let origFetch = null;
export function nvInstallMockSseFetch(scenario) {
  if (!origFetch) origFetch = globalThis.fetch;
  const seen = [];
  let attempt = 0;
  globalThis.__nvSseSeen = seen;
  globalThis.__nvSseAborts = 0;
  globalThis.fetch = (url, init) => {
    const idx = attempt++;
    const hdrs = init && init.headers ? Object.assign({}, init.headers) : {};
    seen.push({ url: String(url), credentials: init && init.credentials, headers: hdrs });
    if (init && init.signal) {
      init.signal.addEventListener("abort", () => { globalThis.__nvSseAborts++; }, { once: true });
    }
    const enc = new TextEncoder();
    const makeStream = (chunks, stayOpen) => new ReadableStream({
      start(controller) {
        for (const c of chunks) controller.enqueue(enc.encode(c));
        if (!stayOpen) controller.close();
      }
    });
    if (scenario === "auth401") {
      return Promise.resolve(new Response("", { status: 401 }));
    }
    if (scenario === "auth403") {
      return Promise.resolve(new Response("", { status: 403 }));
    }
    if (scenario === "retry503_then_eof") {
      if (idx === 0) {
        return Promise.resolve(new Response("", { status: 503 }));
      }
      if (idx === 1) {
        return Promise.resolve(new Response(
          makeStream(["\uFEFFretry: 10\nid: e1\ndata: one 🦀\n\n"], false),
          { status: 200, headers: { "content-type": "text/event-stream; charset=utf-8" } }
        ));
      }
      return Promise.resolve(new Response(
        makeStream(["id: e2\nevent: tick\ndata: two\n\n"], false),
        { status: 200, headers: { "content-type": "text/event-stream" } }
      ));
    }
    if (scenario === "stay_open") {
      return Promise.resolve(new Response(
        makeStream(["id: live-1\ndata: hello\n\n"], true),
        { status: 200, headers: { "content-type": "text/event-stream" } }
      ));
    }
    return Promise.reject(new Error("unknown scenario"));
  };
}
export function nvRestoreMockSseFetch() {
  if (origFetch) globalThis.fetch = origFetch;
}
export function nvMockSseRequestCount() {
  return (globalThis.__nvSseSeen || []).length;
}
export function nvMockSseLastEventId(idx) {
  const entry = (globalThis.__nvSseSeen || [])[idx];
  return (entry && entry.headers && entry.headers["Last-Event-ID"]) || "";
}
export function nvMockSseAbortCount() {
  return globalThis.__nvSseAborts || 0;
}
export function nvSseTestWait(cb, ms) {
  return globalThis.setTimeout(cb, ms);
}
"#)]
extern "C" {
    #[wasm_bindgen(js_name = nvInstallMockSseFetch)]
    fn nv_install_mock_sse_fetch(scenario: &str);
    #[wasm_bindgen(js_name = nvRestoreMockSseFetch)]
    fn nv_restore_mock_sse_fetch();
    #[wasm_bindgen(js_name = nvMockSseRequestCount)]
    fn nv_mock_sse_request_count() -> u32;
    #[wasm_bindgen(js_name = nvMockSseLastEventId)]
    fn nv_mock_sse_last_event_id(idx: u32) -> String;
    #[wasm_bindgen(js_name = nvMockSseAbortCount)]
    fn nv_mock_sse_abort_count() -> u32;
    #[wasm_bindgen(js_name = nvSseTestWait)]
    fn nv_sse_test_wait(cb: &JsValue, ms: i32) -> i32;
}

struct Delay(i32, Rc<Cell<bool>>, Rc<RefCell<Option<Waker>>>, Option<Closure<dyn FnMut()>>);

impl Delay {
    fn ms(ms: i32) -> Self {
        Self(ms, Rc::new(Cell::new(false)), Rc::new(RefCell::new(None)), None)
    }
}

impl Future for Delay {
    type Output = ();
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.1.get() {
            return Poll::Ready(());
        }
        *self.2.borrow_mut() = Some(cx.waker().clone());
        if self.3.is_none() {
            let done = Rc::clone(&self.1);
            let waker = Rc::clone(&self.2);
            let cb = Closure::<dyn FnMut()>::new(move || {
                done.set(true);
                if let Some(w) = waker.borrow_mut().take() {
                    w.wake();
                }
            });
            nv_sse_test_wait(cb.as_ref(), self.0);
            self.3 = Some(cb);
        }
        Poll::Pending
    }
}

#[wasm_bindgen_test]
async fn web_sse_client_handles_401_403_503_reconnect_and_drop_abort() {
    // 1. 401 non-retryable auth error.
    nv_install_mock_sse_fetch("auth401");
    let errors = Rc::new(RefCell::new(Vec::<SseStreamError>::new()));
    let errs_cb = Rc::clone(&errors);
    let handle = connect_sse(
        SseConfig::new("/events").with_reconnect(SseReconnectConfig::default().with_default_retry_ms(5)),
        SseCallbacks::new(|_| {}).on_error(move |e| errs_cb.borrow_mut().push(e)),
    )
    .expect("connect 401");
    Delay::ms(40).await;
    assert_eq!(handle.state(), SseConnectionState::Closed);
    assert_eq!(nv_mock_sse_request_count(), 1);
    assert_eq!(*errors.borrow(), vec![SseStreamError::Unauthorized(401)]);
    drop(handle);

    // 2. 403 non-retryable auth error.
    nv_install_mock_sse_fetch("auth403");
    let errors = Rc::new(RefCell::new(Vec::<SseStreamError>::new()));
    let errs_cb = Rc::clone(&errors);
    let handle = WebSseClient::new(SseConfig::new("/events"))
        .connect(SseCallbacks::new(|_| {}).on_error(move |e| errs_cb.borrow_mut().push(e)))
        .expect("connect 403");
    Delay::ms(40).await;
    assert_eq!(handle.state(), SseConnectionState::Closed);
    assert_eq!(nv_mock_sse_request_count(), 1);
    assert_eq!(*errors.borrow(), vec![SseStreamError::Forbidden(403)]);
    drop(handle);

    // 3. 503 backoff -> 200 event 1 -> EOF reconnect with Last-Event-ID -> event 2 -> Closed.
    nv_install_mock_sse_fetch("retry503_then_eof");
    let events = Rc::new(RefCell::new(Vec::<SseEvent>::new()));
    let evs_cb = Rc::clone(&events);
    let cfg = SseConfig::new("/events")
        .with_credentials(CredentialsMode::Include)
        .with_reconnect(
            SseReconnectConfig::default()
                .with_max_reconnects(2)
                .with_default_retry_ms(10)
                .with_max_retry_ms(50),
        );
    let handle = connect_sse(cfg, SseCallbacks::new(move |ev| evs_cb.borrow_mut().push(ev)))
        .expect("connect 503->200");
    Delay::ms(150).await;
    assert_eq!(handle.state(), SseConnectionState::Closed);
    assert_eq!(nv_mock_sse_request_count(), 3);
    assert_eq!(nv_mock_sse_last_event_id(2), "e1");
    let received = events.borrow();
    assert_eq!(received.len(), 2);
    assert_eq!(received[0].data, "one 🦀");
    assert_eq!(received[1].event, "tick");
    assert_eq!(received[1].data, "two");
    drop(handle);

    // 4. Drop-safety: dropping SseHandle aborts active fetch cleanly.
    nv_install_mock_sse_fetch("stay_open");
    let events = Rc::new(RefCell::new(Vec::<SseEvent>::new()));
    let evs_cb = Rc::clone(&events);
    let handle = connect_sse(
        SseConfig::new("/live"),
        SseCallbacks::new(move |ev| evs_cb.borrow_mut().push(ev)),
    )
    .expect("connect live");
    Delay::ms(30).await;
    assert_eq!(handle.state(), SseConnectionState::Connected);
    assert_eq!(events.borrow().len(), 1);
    drop(handle);
    assert!(nv_mock_sse_abort_count() >= 1);

    nv_restore_mock_sse_fetch();
}
