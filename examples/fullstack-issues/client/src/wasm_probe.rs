//! E2E-only (`issues-probes`) real-Chrome `FetchTransport` & cross-origin CORS probes.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};

use bytes::Bytes;
use nativeview_example_issues_api::{
    AddComment, AddCommentInput, ApiError, GetIssue, IssueFilter, IssueId, ListIssues,
};
use nativeview_http_web::{CredentialsMode, FetchConfig, FetchTransport};
use nativeview_rpc::{
    CONTENT_TYPE_CBOR, Effect, ProcId, RawCall, RpcError, RpcStatus, Tag64, Transport,
    TransportErrorKind, call,
};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(inline_js = "export function nv_issues_deferred() {
  let resolve, reject;
  const promise = new Promise((res, rej) => { resolve = res; reject = rej; });
  return { promise, resolve, reject };
}
export function nv_issues_resolve(d, val) { d.resolve(val); }
export function nv_issues_reject(d, err) { d.reject(err); }
export function nv_issues_promise(d) { return d.promise; }
export function nv_issues_schedule_microtask(cb) { queueMicrotask(cb); }")]
extern "C" {
    fn nv_issues_deferred() -> JsValue;
    fn nv_issues_resolve(d: &JsValue, val: &str);
    fn nv_issues_reject(d: &JsValue, err: &str);
    fn nv_issues_promise(d: &JsValue) -> JsValue;
    fn nv_issues_schedule_microtask(cb: &JsValue);
}

struct PendingPromise {
    deferred: JsValue,
    fut: Pin<Box<dyn Future<Output = Result<String, String>>>>,
    scheduled: bool,
}

enum PromiseEntry {
    Idle(PendingPromise),
    Polling { woken: bool },
}

thread_local! {
    static NEXT_PROMISE_ID: Cell<u64> = const { Cell::new(1) };
    static PENDING_PROMISES: RefCell<BTreeMap<u64, PromiseEntry>> = const { RefCell::new(BTreeMap::new()) };
}

struct PromiseWaker(u64);

fn schedule_promise_poll(id: u64) {
    let cb = Closure::once_into_js(move || poll_promise_task(id));
    nv_issues_schedule_microtask(&cb);
}

fn poll_promise_task(id: u64) {
    let entry = PENDING_PROMISES.with(|map| {
        let mut guard = map.borrow_mut();
        let slot = guard.get_mut(&id)?;
        let prev = std::mem::replace(slot, PromiseEntry::Polling { woken: false });
        match prev {
            PromiseEntry::Idle(mut item) => {
                item.scheduled = false;
                Some(item)
            }
            PromiseEntry::Polling { woken } => {
                *slot = PromiseEntry::Polling { woken };
                None
            }
        }
    });
    let Some(mut item) = entry else { return };
    let waker = Waker::from(Arc::new(PromiseWaker(id)));
    let mut cx = Context::from_waker(&waker);
    match item.fut.as_mut().poll(&mut cx) {
        Poll::Ready(Ok(val)) => {
            PENDING_PROMISES.with(|map| { map.borrow_mut().remove(&id); });
            nv_issues_resolve(&item.deferred, &val);
        }
        Poll::Ready(Err(err)) => {
            PENDING_PROMISES.with(|map| { map.borrow_mut().remove(&id); });
            nv_issues_reject(&item.deferred, &err);
        }
        Poll::Pending => {
            let woken = PENDING_PROMISES.with(|map| {
                let mut guard = map.borrow_mut();
                let w = matches!(guard.get(&id), Some(PromiseEntry::Polling { woken: true }));
                item.scheduled = w;
                guard.insert(id, PromiseEntry::Idle(item));
                w
            });
            if woken { schedule_promise_poll(id); }
        }
    }
}

impl Wake for PromiseWaker {
    fn wake(self: Arc<Self>) { self.wake_by_ref(); }

    fn wake_by_ref(self: &Arc<Self>) {
        let id = self.0;
        let should_schedule = PENDING_PROMISES.with(|map| {
            let mut guard = map.borrow_mut();
            match guard.get_mut(&id) {
                Some(PromiseEntry::Polling { woken }) => { *woken = true; false }
                Some(PromiseEntry::Idle(item)) => {
                    if item.scheduled { return false; }
                    item.scheduled = true;
                    true
                }
                None => false,
            }
        });
        if should_schedule { schedule_promise_poll(id); }
    }
}

fn future_to_js_promise(fut: impl Future<Output = Result<String, String>> + 'static) -> JsValue {
    let deferred = nv_issues_deferred();
    let promise = nv_issues_promise(&deferred);
    let id = NEXT_PROMISE_ID.with(|c| {
        let next = c.get();
        c.set(next.wrapping_add(1).max(1));
        next
    });
    PENDING_PROMISES.with(|map| {
        map.borrow_mut().insert(
            id,
            PromiseEntry::Idle(PendingPromise { deferred, fut: Box::pin(fut), scheduled: false }),
        );
    });
    poll_promise_task(id);
    promise
}

/// Real-browser probe exercising `FetchTransport` happy path, streaming `ReadableStream` cap,
/// `Content-Length` cap, `redirect: "manual"` 302 rejection, timeout, and abort-on-drop.
#[wasm_bindgen]
pub fn nv_probe_fetch_transport(probe_origin: String) -> JsValue {
    future_to_js_promise(async move {
        let base_cfg = || {
            FetchConfig::with_base_url(&probe_origin)
                .with_rpc_prefix("/probe/rpc")
                .with_credentials(CredentialsMode::Omit)
        };
        let make_call = |name: &'static str, body: Bytes| RawCall {
            proc_id: ProcId::of(name),
            name,
            effect: Effect::Query,
            content_type: CONTENT_TYPE_CBOR,
            body,
        };

        let ok_t = FetchTransport::with_config(base_cfg());
        let ok_reply = ok_t
            .call_raw(make_call("probe.v1.Test/Ok", Bytes::from_static(&[0x01])))
            .await
            .map_err(|e| format!("ok failed: {e}"))?;
        if ok_reply.http_status != 200 || ok_reply.body.as_ref() != [0x18, 0x2a] {
            return Err(format!("unexpected ok reply: {ok_reply:?}"));
        }
        if ok_reply.invalidated_tags != vec![Tag64(7), Tag64(42)] {
            return Err(format!("unexpected tags: {:?}", ok_reply.invalidated_tags));
        }

        let stream_t = FetchTransport::with_config(base_cfg().with_max_response_bytes(2048));
        let stream_err = stream_t
            .call_raw(make_call("probe.v1.Test/StreamOversize", Bytes::new()))
            .await
            .err()
            .ok_or_else(|| "StreamOversize unexpectedly succeeded".to_owned())?;
        if stream_err.kind != TransportErrorKind::ResponseTooLarge {
            return Err(format!("expected ResponseTooLarge on stream cap, got {stream_err:?}"));
        }

        let cl_err = stream_t
            .call_raw(make_call("probe.v1.Test/ContentLengthOversize", Bytes::new()))
            .await
            .err()
            .ok_or_else(|| "ContentLengthOversize unexpectedly succeeded".to_owned())?;
        if cl_err.kind != TransportErrorKind::ResponseTooLarge {
            return Err(format!("expected ResponseTooLarge on Content-Length, got {cl_err:?}"));
        }

        let redir_err = ok_t
            .call_raw(make_call("probe.v1.Test/Redirect", Bytes::new()))
            .await
            .err()
            .ok_or_else(|| "Redirect unexpectedly succeeded".to_owned())?;
        if redir_err.kind != TransportErrorKind::Redirect {
            return Err(format!("expected Redirect on 302, got {redir_err:?}"));
        }

        let timeout_t = FetchTransport::with_config(base_cfg().with_timeout_ms(120));
        let timeout_err = timeout_t
            .call_raw(make_call("probe.v1.Test/SlowTimeout", Bytes::new()))
            .await
            .err()
            .ok_or_else(|| "SlowTimeout unexpectedly succeeded".to_owned())?;
        if timeout_err.kind != TransportErrorKind::Timeout {
            return Err(format!("expected Timeout, got {timeout_err:?}"));
        }

        {
            let mut slow_fut = ok_t.call_raw(make_call("probe.v1.Test/SlowDrop", Bytes::new()));
            {
                let mut cx = Context::from_waker(Waker::noop());
                if !slow_fut.as_mut().poll(&mut cx).is_pending() {
                    return Err("expected Pending on SlowDrop first poll".to_owned());
                }
            }
            nativeview_timer::sleep_ms(80).await;
            drop(slow_fut);
        }
        nativeview_timer::sleep_ms(150).await;

        Ok("OK:all-6-fetch-probes-passed".to_owned())
    })
}

/// Real-browser probe exercising cross-origin CORS preflight (`OPTIONS` + `POST /rpc/*`).
#[wasm_bindgen]
pub fn nv_probe_cross_origin_cors(issues_origin: String) -> JsValue {
    future_to_js_promise(async move {
        let cfg = FetchConfig::with_base_url(&issues_origin)
            .with_bearer_token("native-demo-bearer")
            .map_err(|e| e.to_string())?;
        let transport = FetchTransport::with_config(cfg);

        let list = call::<ListIssues>(&transport, &IssueFilter::default())
            .await
            .map_err(|e| format!("CORS ListIssues failed: {e}"))?;
        if list.value.len() < 3 {
            return Err(format!("expected >= 3 issues over CORS, got {}", list.value.len()));
        }

        let comment = call::<AddComment>(
            &transport,
            &AddCommentInput {
                issue_id: IssueId(1),
                body: "CORS preflight verified".into(),
            },
        )
        .await
        .map_err(|e| format!("CORS AddComment failed: {e}"))?;
        if comment.invalidated_tags.len() != 3 {
            return Err(format!(
                "expected 3 exposed Nv-Invalidate tags over CORS, got {:?}",
                comment.invalidated_tags
            ));
        }

        match call::<GetIssue>(&transport, &IssueId(999)).await {
            Err(RpcError::Domain {
                status: RpcStatus::NotFound,
                error: ApiError::NotFound(IssueId(999)),
            }) => {}
            other => {
                return Err(format!(
                    "expected exposed Nv-Error-Kind:domain NotFound over CORS, got {other:?}"
                ));
            }
        }

        Ok(format!(
            "OK:cors-list={}-tags={}-domain-404-ok",
            list.value.len(),
            comment.invalidated_tags.len()
        ))
    })
}
