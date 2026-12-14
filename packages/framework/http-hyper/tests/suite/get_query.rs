//! Live Hyper client+server tests verifying `HyperTransport` uses `GET ?q=<base64url(cbor)>`
//! for small `Query` calls, falls back to `POST` for large `Query` (> 2048 bytes), and always
//! uses `POST` for `Action` calls.

use core::convert::Infallible;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use http::header::{ACCEPT, CONTENT_TYPE};
use http::{Method, Request, Response};
use http_body_util::Full;
use hyper::body::Incoming;
use nativeview_http_hyper::{serve_service_with_shutdown, HyperTransport, NvHyperService};
use nativeview_rpc::{call, procedures, DEFAULT_MAX_GET_QUERY_BYTES};
use nativeview_server::{AnonymousAuth, CsrfPolicy, Cx, RpcRegistry, Server, ServerConfig};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

procedures! {
    query EchoBytes = "demo.v1.GetTest/Echo" (Vec<u8>) -> usize, ();
    action MutateBytes = "demo.v1.GetTest/Mutate" (Vec<u8>) -> usize, ();
}

#[derive(Clone)]
struct RecordingService {
    inner: NvHyperService<(), (), AnonymousAuth>,
    seen: Arc<Mutex<Vec<(Method, bool, bool)>>>,
}

impl hyper::service::Service<Request<Incoming>> for RecordingService {
    type Response = Response<Full<Bytes>>;
    type Error = Infallible;
    type Future =
        std::pin::Pin<Box<dyn core::future::Future<Output = Result<Self::Response, Infallible>> + Send>>;

    fn call(&self, req: Request<Incoming>) -> Self::Future {
        let method = req.method().clone();
        let has_ct = req.headers().contains_key(CONTENT_TYPE);
        let has_accept = req.headers().contains_key(ACCEPT);
        self.seen
            .lock()
            .unwrap()
            .push((method, has_ct, has_accept));
        self.inner.call(req)
    }
}

#[tokio::test]
async fn hyper_transport_uses_get_for_small_query_and_post_for_large_query_and_action() {
    let mut reg = RpcRegistry::<(), ()>::builder();
    reg.register::<EchoBytes, _, _>(|_cx: Cx<(), ()>, data: Vec<u8>| async move { Ok(data.len()) });
    reg.register::<MutateBytes, _, _>(|_cx: Cx<(), ()>, data: Vec<u8>| async move {
        Ok(data.len())
    });
    let server = Server::new(
        (),
        reg.build(),
        AnonymousAuth,
        CsrfPolicy::bearer_only(),
        ServerConfig::default(),
    );

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let svc = RecordingService {
        inner: NvHyperService::new(server),
        seen: Arc::clone(&seen),
    };
    let (tx, rx) = oneshot::channel::<()>();
    let srv_handle = tokio::spawn(async move {
        let _ = serve_service_with_shutdown(listener, svc, async move {
            let _ = rx.await;
        })
        .await;
    });

    let transport = HyperTransport::new(format!("http://{addr}"));

    // 1. Small Query -> GET (no Content-Type, has Accept).
    let small = vec![7u8; 32];
    let r1 = call::<EchoBytes>(&transport, &small).await.unwrap();
    assert_eq!(r1.value, 32);

    // 2. Large Query (> DEFAULT_MAX_GET_QUERY_BYTES) -> automatic POST fallback.
    let large = vec![9u8; DEFAULT_MAX_GET_QUERY_BYTES + 64];
    let r2 = call::<EchoBytes>(&transport, &large).await.unwrap();
    assert_eq!(r2.value, large.len());

    // 3. Action -> always POST even when tiny.
    let r3 = call::<MutateBytes>(&transport, &vec![1u8; 4]).await.unwrap();
    assert_eq!(r3.value, 4);

    let recorded = seen.lock().unwrap().clone();
    assert_eq!(recorded.len(), 3);
    assert_eq!(recorded[0], (Method::GET, false, true));
    assert_eq!(recorded[1], (Method::POST, true, true));
    assert_eq!(recorded[2], (Method::POST, true, true));

    let _ = tx.send(());
    let _ = srv_handle.await;
}
