//! Integration tests for `NvHyperService` panic isolation (HTTP 500 JSON without dropping the
//! connection) and optional `client-tls` (`https://`) loopback RPC calls.

#![cfg(all(feature = "server", feature = "client"))]

use bytes::Bytes;
use nativeview_http_hyper::{serve_rpc_with_shutdown, HyperTransport};
use nativeview_rpc::{
    procedures, CborCodec, CodecFormat, Effect, Procedure, RawCall, ReplyKind, RpcCodec, RpcStatus,
    Transport,
};
use nativeview_server::{AnonymousAuth, CsrfPolicy, Cx, RpcRegistry, Server, ServerConfig};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

procedures! {
    query Echo = "test.v1.Health/Echo" (u64) -> u64, ();
    query Boom = "test.v1.Health/Boom" (u64) -> u64, ();
}

fn encode_u64(codec: &CborCodec, v: u64) -> Bytes {
    let mut buf = Vec::new();
    codec.encode_into(&v, &mut buf).expect("encode u64");
    Bytes::from(buf)
}

#[allow(clippy::panic)]
fn panic_intentionally() -> ! {
    panic!("sensitive internal stack detail: db-secret-xyz")
}

#[tokio::test]
async fn panicking_rpc_handler_returns_http_500_json_and_keeps_serving() {
    let mut reg = RpcRegistry::<(), ()>::builder();
    reg.register::<Echo, _, _>(|_cx: Cx<(), ()>, v: u64| async move { Ok(v * 2) });
    reg.register::<Boom, _, _>(|_cx: Cx<(), ()>, _v: u64| async move {
        panic_intentionally();
    });

    let cfg = ServerConfig::default().with_error_sanitizer(|status, msg| {
        format!("sanitized[{}]: {msg}", status.code_str())
    });
    let server = Server::new((), reg.build(), AnonymousAuth, CsrfPolicy::bearer_only(), cfg);

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local addr");
    let (tx_stop, rx_stop) = oneshot::channel::<()>();
    let srv_task = tokio::spawn(serve_rpc_with_shutdown(listener, server, async move {
        let _ = rx_stop.await;
    }));

    let transport = HyperTransport::new(format!("http://{addr}"))
        .with_bearer_token("test-token")
        .expect("bearer token");
    let codec = CborCodec::default();

    // 1. Trigger a panic inside the RPC handler; must return HTTP 500 protocol JSON cleanly.
    let panic_reply = transport
        .call_raw(RawCall {
            proc_id: Boom::ID,
            name: Boom::NAME,
            effect: Effect::Query,
            content_type: CborCodec::CONTENT_TYPE,
            body: encode_u64(&codec, 1),
        })
        .await
        .expect("server must return HTTP 500 response instead of dropping TCP connection");

    assert_eq!(panic_reply.http_status, RpcStatus::Internal.http_status());
    assert_eq!(panic_reply.kind, ReplyKind::Protocol);
    let body_text = std::str::from_utf8(&panic_reply.body).expect("utf-8 JSON");
    assert!(
        body_text.contains("sanitized[internal]: internal server error"),
        "expected sanitized 500 JSON protocol error, got: {body_text}"
    );
    assert!(
        !body_text.contains("db-secret-xyz"),
        "panic payload must not leak to clients: {body_text}"
    );

    // 2. Subsequent normal RPC call on the same server & keep-alive client succeeds cleanly.
    let ok_reply = transport
        .call_raw(RawCall {
            proc_id: Echo::ID,
            name: Echo::NAME,
            effect: Effect::Query,
            content_type: CborCodec::CONTENT_TYPE,
            body: encode_u64(&codec, 21),
        })
        .await
        .expect("subsequent request must succeed");
    assert_eq!(ok_reply.http_status, 200);
    assert_eq!(ok_reply.kind, ReplyKind::Ok);
    let out: u64 = codec.decode_bounded(&ok_reply.body).expect("decode u64");
    assert_eq!(out, 42);

    let _ = tx_stop.send(());
    let _ = srv_task.await;
}

#[cfg(feature = "client-tls")]
#[tokio::test]
async fn hyper_transport_https_loopback_with_custom_tls_config() {
    use std::sync::Arc;

    use hyper_util::rt::{TokioExecutor, TokioIo};
    use hyper_util::server::conn::auto;
    use nativeview_http_hyper::NvHyperService;
    use rustls::pki_types::CertificateDer;
    use tokio_rustls::TlsAcceptor;

    let mut reg = RpcRegistry::<(), ()>::builder();
    reg.register::<Echo, _, _>(|_cx: Cx<(), ()>, v: u64| async move { Ok(v + 100) });
    let server = Server::new(
        (),
        reg.build(),
        AnonymousAuth,
        CsrfPolicy::bearer_only(),
        ServerConfig::default(),
    );
    let svc = NvHyperService::new(server);

    // Generate an ephemeral self-signed cert for `localhost` / `127.0.0.1`.
    let cert = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()])
        .expect("generate self-signed cert");
    let cert_der = CertificateDer::from(cert.cert.der().to_vec());
    let key_der = rustls::pki_types::PrivateKeyDer::try_from(cert.signing_key.serialize_der())
        .expect("private key der");

    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut server_tls = rustls::ServerConfig::builder_with_provider(Arc::clone(&provider))
        .with_safe_default_protocol_versions()
        .expect("tls versions")
        .with_no_client_auth()
        .with_single_cert(vec![cert_der.clone()], key_der)
        .expect("server tls config");
    server_tls.alpn_protocols = vec![b"http/1.1".to_vec()];
    let acceptor = TlsAcceptor::from(Arc::new(server_tls));

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = listener.local_addr().expect("local addr").port();

    let srv_task = tokio::spawn(async move {
        if let Ok((stream, _)) = listener.accept().await
            && let Ok(tls_stream) = acceptor.accept(stream).await
        {
            let builder = auto::Builder::new(TokioExecutor::new());
            let _ = builder.serve_connection(TokioIo::new(tls_stream), svc).await;
        }
    });

    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert_der).expect("add root cert");
    let mut client_tls = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("tls versions")
        .with_root_certificates(roots)
        .with_no_client_auth();
    client_tls.alpn_protocols = vec![b"http/1.1".to_vec()];

    let transport = HyperTransport::new(format!("https://localhost:{port}"))
        .with_tls_config(Arc::new(client_tls))
        .with_bearer_token("tls-token")
        .expect("bearer token");
    let codec = CborCodec::default();
    let reply = transport
        .call_raw(RawCall {
            proc_id: Echo::ID,
            name: Echo::NAME,
            effect: Effect::Query,
            content_type: CborCodec::CONTENT_TYPE,
            body: encode_u64(&codec, 7),
        })
        .await
        .expect("https RPC round-trip");
    assert_eq!(reply.http_status, 200);
    assert_eq!(reply.kind, ReplyKind::Ok);
    let out: u64 = codec.decode_bounded(&reply.body).expect("decode u64");
    assert_eq!(out, 107);

    let _ = srv_task.await;
}
