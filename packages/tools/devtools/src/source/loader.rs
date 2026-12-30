//! Non-blocking background worker bridging synchronous `SourceRequest` RPCs onto the reactive UI
//! executor (`ScopeId::ROOT`), keeping detached DevTools windows responsive during Tier-2 builds.

use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::{Arc, Mutex, mpsc};
use std::task::{Context, Poll, Waker};

use nativeview_engine::devtools::{DevToolsResponse, SourceRequest};
use nativeview_reactive::{ScopeId, spawn_in_scope, try_is_scope_alive};

use super::edit::{SourceFn, SourceReply};

struct ReplySlot {
    response: Option<DevToolsResponse>,
    waker: Option<Waker>,
}

struct ReplyFuture {
    slot: Arc<Mutex<ReplySlot>>,
}

impl Future for ReplyFuture {
    type Output = DevToolsResponse;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut guard = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(resp) = guard.response.take() {
            return Poll::Ready(resp);
        }
        guard.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}

/// Wraps a blocking `SourceRequest` RPC handler on a dedicated background worker thread and
/// delivers replies back onto the active reactive runtime's root scope (`ScopeId::ROOT`).
///
/// The returned [`SourceFn`] returns immediately on the UI thread so `"Building variant..."`
/// renders at once and the detached DevTools window stays interactive throughout a Tier-2 rebuild.
pub fn async_source_callback<F>(mut send: F) -> SourceFn
where
    F: FnMut(SourceRequest) -> DevToolsResponse + Send + 'static,
{
    let (tx, rx) = mpsc::channel::<Work>();
    let worker = std::thread::Builder::new()
        .name("nv-devtools-source".to_owned())
        .spawn(move || {
            while let Ok((request, slot)) = rx.recv() {
                let response = send(request);
                let waker = {
                    let mut guard = slot.lock().unwrap_or_else(|e| e.into_inner());
                    guard.response = Some(response);
                    guard.waker.take()
                };
                if let Some(w) = waker {
                    w.wake();
                }
            }
        });
    source_client(worker.map(|_| tx))
}

type Work = (SourceRequest, Arc<Mutex<ReplySlot>>);

fn source_client(worker: std::io::Result<mpsc::Sender<Work>>) -> SourceFn {
    let tx = match worker {
        Ok(tx) => tx,
        Err(error) => {
            return Rc::new(move |_, reply| {
                reply(DevToolsResponse::Error {
                    code: 503,
                    message: format!("failed to start devtools source worker: {error}"),
                });
            });
        }
    };

    Rc::new(move |request: SourceRequest, reply: SourceReply| {
        // A request may mutate source. Never dispatch it if there is no
        // live runtime to receive its result.
        if try_is_scope_alive(ScopeId::ROOT) != Some(true) {
            reply(unavailable());
            return;
        }
        let slot = Arc::new(Mutex::new(ReplySlot {
            response: None,
            waker: None,
        }));
        if tx.send((request, Arc::clone(&slot))).is_err() {
            reply(DevToolsResponse::Error {
                code: 503,
                message: "devtools source worker exited".to_owned(),
            });
            return;
        }
        let reply_cell = Rc::new(RefCell::new(Some(reply)));
        let reply_for_task = Rc::clone(&reply_cell);
        if spawn_in_scope(ScopeId::ROOT, async move {
            let response = ReplyFuture { slot }.await;
            if let Some(cb) = reply_for_task.borrow_mut().take() {
                cb(response);
            }
        })
        .is_none()
            && let Some(cb) = reply_cell.borrow_mut().take()
        {
            cb(unavailable());
        }
    })
}

fn unavailable() -> DevToolsResponse {
    DevToolsResponse::Error {
        code: 503,
        message: "no active reactive runtime for async source reply".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_worker_start_reports_503_on_every_request() {
        let ask = source_client(Err(std::io::Error::other("thread limit reached")));
        for request in [SourceRequest::Undo, SourceRequest::Read(Vec::new())] {
            let reply = Rc::new(RefCell::new(None));
            let out = Rc::clone(&reply);
            ask(
                request,
                Box::new(move |answer| *out.borrow_mut() = Some(answer)),
            );
            assert!(
                matches!(&*reply.borrow(), Some(DevToolsResponse::Error { code: 503, message })
                    if message.contains("thread limit reached"))
            );
        }
    }
}
