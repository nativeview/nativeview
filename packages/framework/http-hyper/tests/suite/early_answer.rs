//! An answer given before the request has been read reaches the caller, however much it still sends.

use core::convert::Infallible;
use core::time::Duration;

use bytes::Bytes;
use http::{Request, Response, StatusCode};
use http_body_util::Full;
use hyper::body::Incoming;
use hyper::service::service_fn;
use nativeview_http_hyper::{ServeConfig, serve_service_with_config};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;

#[tokio::test]
async fn an_answer_before_the_body_is_read_reaches_the_caller() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let (stop, stopped) = oneshot::channel::<()>();
    let refuse = service_fn(|_unread: Request<Incoming>| async {
        let mut answer = Response::new(Full::new(Bytes::from_static(b"not this type")));
        *answer.status_mut() = StatusCode::UNSUPPORTED_MEDIA_TYPE;
        Ok::<_, Infallible>(answer)
    });
    let server = tokio::spawn(serve_service_with_config(
        listener,
        refuse,
        ServeConfig::default(),
        async {
            let _ = stopped.await;
        },
    ));

    const PART: usize = 16 * 1024;
    for (connection, parts) in [("close", 1), ("close", 32), ("keep-alive", 1), ("keep-alive", 32)] {
        let mut caller = TcpStream::connect(addr).await.expect("connect");
        let head = format!(
            "POST / HTTP/1.1\r\nhost: a\r\nconnection: {connection}\r\ncontent-length: {}\r\n\r\n",
            parts * PART
        );
        caller.write_all(head.as_bytes()).await.expect("head");
        // The server has answered and is done with the connection before the body sets out.
        caller.peek(&mut [0; 1]).await.expect("an answer");
        tokio::time::sleep(Duration::from_millis(20)).await;
        for part in 0..parts {
            caller
                .write_all(&[b'x'; PART])
                .await
                .unwrap_or_else(|e| panic!("{connection}, part {part} of {parts}: {e}"));
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        let mut answer = String::new();
        caller
            .read_to_string(&mut answer)
            .await
            .unwrap_or_else(|e| panic!("{connection}, {parts} parts: {e}"));
        assert!(answer.starts_with("HTTP/1.1 415 "), "{answer}");
        assert!(answer.ends_with("not this type"), "{answer}");
    }

    let _ = stop.send(());
    server.await.expect("join").expect("serve");
}
