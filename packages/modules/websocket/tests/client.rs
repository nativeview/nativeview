//! Loopback interoperability, fragmentation, and reconnect cancellation.
#![cfg(all(feature = "transport", not(target_arch = "wasm32")))]

use futures_util::{SinkExt, StreamExt};
use nativeview_websocket::{Client, Event, Options, Retry, valid_close};
use tokio::{
    net::TcpListener,
    time::{Duration, timeout},
};
use tokio_tungstenite::{
    accept_hdr_async,
    tungstenite::{
        Message,
        handshake::server::{Request, Response},
        protocol::frame::{
            Frame,
            coding::{Data, OpCode},
        },
    },
};

#[test]
fn close_and_retry_bounds() {
    for code in [0, 999, 1001, 1005, 1006, 1015, 2999, 5000, u16::MAX] {
        assert!(!valid_close(code, ""));
    }
    for code in [1000, 3000, 4999] {
        assert!(valid_close(code, &"€".repeat(41)));
        assert!(!valid_close(code, &"€".repeat(42)));
    }
    let retry = Retry {
        initial_ms: 20,
        limit_ms: 70,
        attempts: 4,
    };
    assert_eq!(retry.delay(0, 0), Some(10));
    assert_eq!(retry.delay(1, u32::MAX), Some(40));
    assert_eq!(retry.delay(3, u32::MAX), Some(70));
    assert_eq!(retry.delay(4, 0), None);
    assert_eq!(retry.delay(u32::MAX, 0), None);
}

#[tokio::test]
async fn fragmented_binary_text_headers_and_close() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut options = Options::new(format!("ws://{}/chat", listener.local_addr().unwrap()));
    options.allow_loopback = true;
    options.authorization = Some("Bearer sample".into());
    options.origin = Some("https://example.test".into());
    let server = tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let mut ws = accept_hdr_async(tcp, |req: &Request, res: Response| {
            assert_eq!(req.headers()["authorization"], "Bearer sample");
            assert_eq!(req.headers()["origin"], "https://example.test");
            Ok(res)
        })
        .await
        .unwrap();
        for (opcode, data, end) in [
            (Data::Binary, &[0, 255][..], false),
            (Data::Continue, &[1, 2][..], true),
        ] {
            ws.send(Message::Frame(Frame::message(
                data,
                OpCode::Data(opcode),
                end,
            )))
            .await
            .unwrap();
        }
        assert_eq!(ws.next().await.unwrap().unwrap(), Message::text("hello"));
        assert_eq!(
            ws.next().await.unwrap().unwrap(),
            Message::binary(vec![0, 255, 1, 2])
        );
        let Some(Ok(Message::Close(Some(frame)))) = ws.next().await else {
            panic!("missing close")
        };
        assert_eq!(u16::from(frame.code), 4001);
        assert_eq!(frame.reason.as_str(), "done");
        ws.flush().await.unwrap();
    });
    let mut socket = Client::connect(options).unwrap();
    timeout(Duration::from_secs(5), async {
        assert!(matches!(socket.next().await, Some(Event::Opened)));
        let Some(Event::Binary(bytes)) = socket.next().await else {
            panic!("missing data")
        };
        assert_eq!(&bytes[..], &[0, 255, 1, 2]);
        socket.text("hello".into()).unwrap();
        socket.binary(bytes).unwrap();
        socket.close(4001, "done".into()).unwrap();
        server.await.unwrap();
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn close_interrupts_backoff_and_does_not_reopen() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut options = Options::new(format!("ws://{}/", listener.local_addr().unwrap()));
    options.allow_loopback = true;
    options.retry = Some(Retry {
        initial_ms: 60000,
        limit_ms: 60000,
        attempts: 2,
    });
    let mut socket = Client::connect(options).unwrap();
    let (tcp, _) = listener.accept().await.unwrap();
    drop(tcp);
    assert!(matches!(
        socket.next().await,
        Some(Event::Reconnecting { attempt: 1, .. })
    ));
    socket.close(1000, String::new()).unwrap();
    assert!(matches!(
        timeout(Duration::from_secs(1), socket.next()).await,
        Ok(Some(Event::Closed { code: 1000, .. }))
    ));
    assert!(socket.next().await.is_none());
}

#[test]
fn invalid_options_rejected_before_network_activity() {
    for url in [
        "https://example.test/",
        "ws://foo@bar/",
        "ws://example.test/#x",
        "ws://host/ bad",
    ] {
        assert!(Options::new(url).validate().is_err());
    }
}

#[tokio::test]
async fn successful_reconnect_after_abrupt_peer_loss() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut options = Options::new(format!("ws://{}/", listener.local_addr().unwrap()));
    options.allow_loopback = true;
    options.retry = Some(Retry {
        initial_ms: 2,
        limit_ms: 2,
        attempts: 1,
    });
    let mut client = Client::connect(options).unwrap();
    timeout(Duration::from_secs(5), async {
        let (tcp, _) = listener.accept().await.unwrap();
        drop(tcp);
        assert!(matches!(
            client.next().await,
            Some(Event::Reconnecting { attempt: 1, .. })
        ));
        let (tcp, _) = listener.accept().await.unwrap();
        let mut peer = tokio_tungstenite::accept_async(tcp).await.unwrap();
        assert!(matches!(client.next().await, Some(Event::Opened)));
        peer.send(Message::Text("ready".into())).await.unwrap();
        let Some(Event::Text(text)) = client.next().await else {
            panic!("missing text")
        };
        assert_eq!(text.as_str(), "ready");
        peer.close(None).await.unwrap();
        assert!(matches!(
            client.next().await,
            Some(Event::Closed { code: 1005, .. })
        ));
        assert!(client.next().await.is_none());
    })
    .await
    .unwrap();
}

#[test]
fn guest_and_cleartext_address_policy() {
    for host in [
        "127.0.0.1",
        "localhost",
        "[::1]",
        "[::ffff:127.0.0.1]",
        "169.254.169.254",
        "10.0.0.1",
        "192.168.1.1",
        "[fc00::1]",
    ] {
        let options = Options::new(format!("ws://{host}/"));
        assert_eq!(
            options.validate(),
            Err(nativeview_abi::NvModStatus::PermissionDenied)
        );
    }
    let mut options = Options::new("ws://example.test/");
    options.authorization = Some("Bearer test".into());
    options.allow_loopback = true;
    assert_eq!(
        options.validate(),
        Err(nativeview_abi::NvModStatus::PermissionDenied)
    );
    options.url = "wss://example.test/".into();
    assert!(options.validate().is_ok());
}

#[tokio::test]
async fn trusted_local_wss_round_trip() {
    use std::sync::Arc;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut options = Options::new(format!("WSS://{}/", listener.local_addr().unwrap()));
    options.allow_loopback = true;
    let cert = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert.cert.der().clone()).unwrap();
    let tls = rustls::ServerConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![cert.cert.der().clone()],
            rustls::pki_types::PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der()).into(),
        )
        .unwrap();
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(tls));
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let mut client = Client::connect_with_tls(options, Arc::new(config)).unwrap();
    timeout(Duration::from_secs(5), async {
        let (tcp, _) = listener.accept().await.unwrap();
        let tls = acceptor.accept(tcp).await.unwrap();
        let mut peer = tokio_tungstenite::accept_async(tls).await.unwrap();
        assert!(matches!(client.next().await, Some(Event::Opened)));
        peer.send(Message::Text("secure".into())).await.unwrap();
        let Some(Event::Text(text)) = client.next().await else {
            panic!("missing TLS payload")
        };
        assert_eq!(text.as_str(), "secure");
        client.close(1000, String::new()).unwrap();
        assert!(matches!(peer.next().await, Some(Ok(Message::Close(_)))));
    })
    .await
    .unwrap();
}

#[test]
fn guide_options() {
    // #region connect
    let mut options = Options::new("wss://chat.example.test/room");
    // #endregion connect
    // #region retry
    options.retry = Some(Retry {
        initial_ms: 250,
        limit_ms: 4000,
        attempts: 5,
    });
    // #endregion retry
    assert!(options.validate().is_ok());
}
