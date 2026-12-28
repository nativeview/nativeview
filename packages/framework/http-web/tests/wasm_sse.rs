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
                if let Some(w) = waker.take() {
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
    {
        let received = events.borrow();
        assert_eq!(received.len(), 2);
        assert_eq!(received[0].data, "one 🦀");
        assert_eq!(received[1].event, "tick");
        assert_eq!(received[1].data, "two");
    }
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

#[wasm_bindgen_test]
async fn web_sse_realtime_source_handles_reentrant_pause_resume_and_close_callbacks() {
    use nativeview_http_web::WebSseRealtimeSource;
    use nativeview_query::{RealtimeConnectionState, RealtimeSource};

    nv_install_mock_sse_fetch("stay_open");

    // 1. Reentrant `close()` fired synchronously inside `on_state(Connecting)` during `start()`
    //    must neither panic (`BorrowMutError`) nor leak an open SSE fetch!
    let src_close = Rc::new(WebSseRealtimeSource::new(SseConfig::new("/reentrant-close")));
    let src_close_cb = Rc::clone(&src_close);
    let states = Rc::new(RefCell::new(Vec::<RealtimeConnectionState>::new()));
    let states_cb = Rc::clone(&states);
    src_close.start(
        Rc::new(|_| {}),
        Rc::new(move |st| {
            states_cb.borrow_mut().push(st);
            if st == RealtimeConnectionState::Connecting {
                src_close_cb.close();
            }
        }),
        Rc::new(|_| {}),
    );
    Delay::ms(20).await;
    assert!(
        states.borrow().contains(&RealtimeConnectionState::Closed),
        "reentrant close during start must close handle cleanly, saw {:?}",
        *states.borrow()
    );
    assert!(nv_mock_sse_abort_count() >= 1);

    // 2. Reentrant `pause()` during `start()`, followed by reentrant `close()` during `pause()`,
    //    must never trigger `RefCell` `BorrowMutError`!
    nv_install_mock_sse_fetch("stay_open");
    let src_pause = Rc::new(WebSseRealtimeSource::new(SseConfig::new("/reentrant-pause")));
    let src_pause_cb = Rc::clone(&src_pause);
    let pause_states = Rc::new(RefCell::new(Vec::<RealtimeConnectionState>::new()));
    let pause_states_cb = Rc::clone(&pause_states);
    src_pause.start(
        Rc::new(|_| {}),
        Rc::new(move |st| {
            pause_states_cb.borrow_mut().push(st);
            if st == RealtimeConnectionState::Connecting {
                src_pause_cb.pause();
            } else if st == RealtimeConnectionState::Paused {
                src_pause_cb.close();
            }
        }),
        Rc::new(|_| {}),
    );
    Delay::ms(20).await;
    let seen = pause_states.borrow().clone();
    assert!(seen.contains(&RealtimeConnectionState::Paused), "{seen:?}");
    assert!(seen.contains(&RealtimeConnectionState::Closed), "{seen:?}");

    // 3. External `pause()` on an already-stored handle whose `on_state(Paused)` synchronously
    //    calls `resume()`, followed by a second `pause()` whose `on_state(Paused)` calls `close()`.
    nv_install_mock_sse_fetch("stay_open");
    let src_live = Rc::new(WebSseRealtimeSource::new(SseConfig::new("/reentrant-live")));
    let src_live_cb = Rc::clone(&src_live);
    let pause_hits = Rc::new(Cell::new(0u32));
    let pause_hits_cb = Rc::clone(&pause_hits);
    let live_states = Rc::new(RefCell::new(Vec::<RealtimeConnectionState>::new()));
    let live_states_cb = Rc::clone(&live_states);
    src_live.start(
        Rc::new(|_| {}),
        Rc::new(move |st| {
            live_states_cb.borrow_mut().push(st);
            if st == RealtimeConnectionState::Paused {
                let n = pause_hits_cb.get() + 1;
                pause_hits_cb.set(n);
                if n == 1 {
                    src_live_cb.resume();
                } else {
                    src_live_cb.close();
                }
            }
        }),
        Rc::new(|_| {}),
    );
    Delay::ms(20).await;
    src_live.pause(); // triggers Paused -> synchronous resume() -> Connecting
    Delay::ms(20).await;
    assert_eq!(pause_hits.get(), 1);
    src_live.pause(); // triggers Paused -> synchronous close() -> Closed
    Delay::ms(20).await;
    assert_eq!(pause_hits.get(), 2);
    assert!(live_states.borrow().contains(&RealtimeConnectionState::Closed));

    nv_restore_mock_sse_fetch();
}

#[wasm_bindgen_test]
async fn web_sse_realtime_source_plain_pause_resume_close_and_lifecycle_hidden_focus_no_borrow_panic() {
    use nativeview_http_web::{BrowserClock, BrowserDataLifecycleDriver, WebSseRealtimeSource};
    use nativeview_query::{
        Clock, QueryClient, QueryClientConfig, RealtimeBridge, RealtimeBridgeConfig,
        RealtimeConnectionState, RealtimeDirective, RealtimeSource, Shared,
    };
    use nativeview_rpc::{BoxFuture, CborCodec, RawCall, RawReply, Transport, TransportError};

    struct NoopTransport;
    impl Transport for NoopTransport {
        fn call_raw<'a>(&'a self, _req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
            Box::pin(async { Err(TransportError::network("noop")) })
        }
    }

    // 1. Plain non-reentrant pause -> resume -> pause -> close on a stored handle must never
    //    panic with RefCell BorrowMutError (`if let` temporary lifetime regression).
    nv_install_mock_sse_fetch("stay_open");
    let src = WebSseRealtimeSource::new(SseConfig::new("/plain-pause-resume"));
    let states = Rc::new(RefCell::new(Vec::<RealtimeConnectionState>::new()));
    let states_cb = Rc::clone(&states);
    src.start(
        Rc::new(|_| {}),
        Rc::new(move |st| states_cb.borrow_mut().push(st)),
        Rc::new(|_| {}),
    );
    Delay::ms(20).await;
    src.pause();
    Delay::ms(10).await;
    src.resume();
    Delay::ms(20).await;
    src.pause();
    Delay::ms(10).await;
    src.close();
    Delay::ms(10).await;
    let seen = states.borrow().clone();
    assert!(
        seen.iter().filter(|&&s| s == RealtimeConnectionState::Paused).count() >= 2,
        "expected two Paused transitions across pause/resume/pause, got {seen:?}"
    );
    assert!(
        seen.contains(&RealtimeConnectionState::Closed),
        "expected Closed after close(), got {seen:?}"
    );

    // 2. End-to-end BrowserDataLifecycleDriver on_hidden -> on_focus -> on_offline -> on_online
    //    -> on_hidden (tab hide / tab close path) wired to RealtimeBridge + WebSseRealtimeSource.
    let clock: Shared<dyn Clock> = Shared::new(BrowserClock::default());
    let client = QueryClient::with_clock(
        NoopTransport,
        CborCodec::default(),
        clock,
        QueryClientConfig::default(),
    );
    let live_src = Shared::new(WebSseRealtimeSource::new(SseConfig::new("/lifecycle-sse")));
    let rt = RealtimeBridge::attach(
        &client,
        None,
        live_src,
        Shared::new(|_| RealtimeDirective::Ignore),
        RealtimeBridgeConfig::default(),
    );
    let driver = BrowserDataLifecycleDriver::new(client, None, Some(rt.clone()), false, false);
    Delay::ms(20).await;
    driver.on_hidden();
    assert_eq!(rt.state(), RealtimeConnectionState::Paused);
    driver.on_focus();
    assert_ne!(rt.state(), RealtimeConnectionState::Paused);
    Delay::ms(10).await;
    driver.on_offline();
    assert_eq!(rt.state(), RealtimeConnectionState::Paused);
    driver.on_online();
    assert_ne!(rt.state(), RealtimeConnectionState::Paused);
    driver.on_hidden();
    assert_eq!(rt.state(), RealtimeConnectionState::Paused);
    rt.close();
    assert_eq!(rt.state(), RealtimeConnectionState::Closed);

    nv_restore_mock_sse_fetch();
}
