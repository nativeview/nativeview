//! `serve_connections_with_config`: the service of a connection knows the address of its other end,
//! keeps it for every request of that connection, and is made once per connection.

use core::convert::Infallible;
use core::sync::atomic::{AtomicUsize, Ordering};
use std::net::SocketAddr;
use std::sync::Arc;

use bytes::Bytes;
use http::{Request, Response};
use http_body_util::Full;
use hyper::body::Incoming;
use hyper::service::service_fn;
use nativeview_http_hyper::{serve_connections_with_config, ServeConfig};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;

/// One request on `stream`; the body of the answer.
async fn ask(stream: &mut TcpStream) -> String {
    stream
        .write_all(b"GET / HTTP/1.1\r\nhost: a\r\n\r\n")
        .await
        .expect("write");
    let mut got = Vec::new();
    let mut buf = [0u8; 1024];
    loop {
        let n = stream.read(&mut buf).await.expect("read");
        assert_ne!(n, 0, "closed early: {}", String::from_utf8_lossy(&got));
        got.extend_from_slice(&buf[..n]);
        let text = String::from_utf8_lossy(&got);
        let Some((head, body)) = text.split_once("\r\n\r\n") else {
            continue;
        };
        let length: usize = head
            .lines()
            .find_map(|l| {
                l.to_ascii_lowercase()
                    .strip_prefix("content-length: ")?
                    .parse()
                    .ok()
            })
            .expect("content-length");
        if body.len() == length {
            return body.to_owned();
        }
    }
}

#[tokio::test]
async fn each_connection_is_served_with_the_address_of_its_other_end() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let made = Arc::new(AtomicUsize::new(0));
    let (stop, stopped) = oneshot::channel::<()>();

    let count = Arc::clone(&made);
    let service_for = move |peer: SocketAddr| {
        count.fetch_add(1, Ordering::SeqCst);
        service_fn(move |_req: Request<Incoming>| async move {
            Ok::<_, Infallible>(Response::new(Full::new(Bytes::from(peer.to_string()))))
        })
    };
    let server = tokio::spawn(serve_connections_with_config(
        listener,
        service_for,
        ServeConfig::default(),
        async {
            let _ = stopped.await;
        },
    ));

    let mut first = TcpStream::connect(addr).await.expect("connect");
    let mut second = TcpStream::connect(addr).await.expect("connect");
    let of_first = first.local_addr().expect("addr").to_string();
    let of_second = second.local_addr().expect("addr").to_string();
    assert_ne!(of_first, of_second);
    // Interleaved, and more than once on the same connection.
    assert_eq!(ask(&mut second).await, of_second);
    assert_eq!(ask(&mut first).await, of_first);
    assert_eq!(ask(&mut second).await, of_second);
    assert_eq!(
        made.load(Ordering::SeqCst),
        2,
        "one service per connection, not per request"
    );

    drop((first, second));
    let _ = stop.send(());
    server.await.expect("join").expect("serve");
}
