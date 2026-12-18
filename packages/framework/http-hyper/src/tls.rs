//! Minimal `rustls` + `tokio-rustls` HTTPS connector for [`crate::HyperTransport`] when the
//! optional `client-tls` Cargo feature is enabled.

use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll};
use std::io;
use std::sync::Arc;

use hyper::rt::{Read, ReadBufCursor, Write};
use hyper_util::client::legacy::connect::{Connected, Connection, HttpConnector};
use hyper_util::rt::TokioIo;
use rustls::pki_types::ServerName;
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;
use tokio_rustls::TlsConnector;

use crate::client::HttpProtocol;

/// Boxed error returned by [`HttpsConnector`].
pub(crate) type HttpsConnectError = Box<dyn std::error::Error + Send + Sync>;

/// Unified TCP / TLS transport stream accepted by `hyper_util::client::legacy::Client`.
pub(crate) enum MaybeHttpsStream {
    Http(TokioIo<TcpStream>),
    Https(Box<TokioIo<TlsStream<TcpStream>>>),
}

impl Read for MaybeHttpsStream {
    #[inline]
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: ReadBufCursor<'_>,
    ) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Http(io) => Pin::new(io).poll_read(cx, buf),
            Self::Https(io) => Pin::new(&mut **io).poll_read(cx, buf),
        }
    }
}

impl Write for MaybeHttpsStream {
    #[inline]
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        match self.get_mut() {
            Self::Http(io) => Pin::new(io).poll_write(cx, buf),
            Self::Https(io) => Pin::new(&mut **io).poll_write(cx, buf),
        }
    }

    #[inline]
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Http(io) => Pin::new(io).poll_flush(cx),
            Self::Https(io) => Pin::new(&mut **io).poll_flush(cx),
        }
    }

    #[inline]
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Http(io) => Pin::new(io).poll_shutdown(cx),
            Self::Https(io) => Pin::new(&mut **io).poll_shutdown(cx),
        }
    }

    #[inline]
    fn is_write_vectored(&self) -> bool {
        match self {
            Self::Http(io) => io.is_write_vectored(),
            Self::Https(io) => io.is_write_vectored(),
        }
    }

    #[inline]
    fn poll_write_vectored(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        match self.get_mut() {
            Self::Http(io) => Pin::new(io).poll_write_vectored(cx, bufs),
            Self::Https(io) => Pin::new(&mut **io).poll_write_vectored(cx, bufs),
        }
    }
}

impl Connection for MaybeHttpsStream {
    fn connected(&self) -> Connected {
        match self {
            Self::Http(io) => io.connected(),
            Self::Https(io) => {
                let (tcp, tls) = io.inner().get_ref();
                let mut connected = Connected::new();
                if let (Ok(remote), Ok(local)) = (tcp.peer_addr(), tcp.local_addr()) {
                    let _ = (remote, local);
                }
                if tls.alpn_protocol() == Some(b"h2") {
                    connected = connected.negotiated_h2();
                }
                connected
            }
        }
    }
}

/// Connector supporting both plain `http://` and TLS `https://` URIs via `tokio-rustls`.
#[derive(Clone)]
pub(crate) struct HttpsConnector {
    http: HttpConnector,
    tls: Arc<rustls::ClientConfig>,
}

impl HttpsConnector {
    pub(crate) fn new(mut http: HttpConnector, tls: Arc<rustls::ClientConfig>) -> Self {
        http.enforce_http(false);
        Self { http, tls }
    }
}

/// Builds a default `rustls::ClientConfig` backed by `aws-lc-rs` and the OS native root certificate
/// store (`rustls-native-certs`).
pub(crate) fn default_tls_client_config(protocol: HttpProtocol) -> Arc<rustls::ClientConfig> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut roots = rustls::RootCertStore::empty();
    let native = rustls_native_certs::load_native_certs();
    for cert in native.certs {
        let _ = roots.add(cert);
    }
    let mut cfg = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("ring provider supports standard TLS versions")
        .with_root_certificates(roots)
        .with_no_client_auth();
    cfg.alpn_protocols = match protocol {
        HttpProtocol::Http1 => vec![b"http/1.1".to_vec()],
        HttpProtocol::Http2PriorKnowledge => vec![b"h2".to_vec(), b"http/1.1".to_vec()],
    };
    Arc::new(cfg)
}

impl tower_service::Service<http::Uri> for HttpsConnector {
    type Response = MaybeHttpsStream;
    type Error = HttpsConnectError;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    #[inline]
    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.http.poll_ready(cx).map_err(Into::into)
    }

    fn call(&mut self, dst: http::Uri) -> Self::Future {
        let is_https = match dst.scheme_str() {
            Some(s) if s.eq_ignore_ascii_case("http") => false,
            Some(s) if s.eq_ignore_ascii_case("https") => true,
            other => {
                let msg = format!("unsupported URI scheme: {}", other.unwrap_or("<missing>"));
                return Box::pin(async move { Err(io::Error::new(io::ErrorKind::InvalidInput, msg).into()) });
            }
        };

        if !is_https {
            let fut = self.http.call(dst);
            return Box::pin(async move {
                let io = fut.await.map_err(|e| -> HttpsConnectError { Box::new(e) })?;
                Ok(MaybeHttpsStream::Http(io))
            });
        }

        let host = dst
            .host()
            .map(|h| h.trim_start_matches('[').trim_end_matches(']').to_owned());
        let tls = Arc::clone(&self.tls);
        let fut = self.http.call(dst);
        Box::pin(async move {
            let host = host.ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "https URI is missing a host")
            })?;
            let server_name = ServerName::try_from(host).map_err(|err| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("invalid TLS server name: {err}"),
                )
            })?;
            let io = fut.await.map_err(|e| -> HttpsConnectError { Box::new(e) })?;
            let tcp = io.into_inner();
            let tls_stream = TlsConnector::from(tls)
                .connect(server_name, tcp)
                .await
                .map_err(|e| -> HttpsConnectError { Box::new(e) })?;
            Ok(MaybeHttpsStream::Https(Box::new(TokioIo::new(tls_stream))))
        })
    }
}
