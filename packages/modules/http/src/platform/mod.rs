//! Requests through the operating system's HTTP stack (`HttpEngine::Platform`).
//!
//! A [`Transport`] carries single requests; redirects, cookies, caching, time limits, streams, and
//! transfers are those of [`HttpClient`](crate::client::HttpClient), whatever carries them.

pub mod abi;
#[cfg(all(windows, feature = "native"))]
mod background_transfer;
pub(crate) mod challenges;
pub(crate) mod config;
mod hop;
pub(crate) mod service;
#[cfg(test)]
mod tests;
#[cfg(all(windows, feature = "native"))]
mod winhttp;

use std::io::{self, Read, Write};
use std::sync::Arc;

use nativeview_abi::NvModStatus;

use crate::error::HttpError;
use crate::framing::{IoGuard, wrap_http_io_err};
use crate::proxy::Route;
use crate::spec::{HttpAuthChallengeKind, HttpClientIdentity, HttpProtocol};

use challenges::{Challenges, Credential};
use config::{HostPins, TransportConfig};

/// Opens a [`Transport`] for a session, or says why the system cannot honour its settings.
pub(crate) type OpenTransport = fn(&TransportConfig) -> Result<Box<dyn Transport>, NvModStatus>;

/// The operating system's HTTP stack.
#[derive(Clone, Copy)]
pub(crate) struct PlatformStack {
    pub open: OpenTransport,
    pub service: service::OpenService,
    pub http2: bool,
    pub http3: bool,
}

impl PlatformStack {
    /// The stack of the running system, when this build includes one.
    pub(crate) fn detect() -> Option<Self> {
        #[cfg(all(windows, feature = "native"))]
        return Some(winhttp::stack());
        #[cfg(not(all(windows, feature = "native")))]
        None
    }
}

/// How the client of one session uses the platform's stack.
pub(crate) struct Platform {
    pub transport: Box<dyn Transport>,
    pub pins: HostPins,
    pub challenges: Arc<Challenges>,
    pub session_id: u64,
}

impl core::fmt::Debug for Platform {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Platform")
            .field("session_id", &self.session_id)
            .finish_non_exhaustive()
    }
}

/// One request to one origin.
pub(crate) struct Hop<'a> {
    pub method: &'a str,
    pub host: &'a str,
    pub port: u16,
    pub secure: bool,
    /// Path and query in ASCII.
    pub target: &'a str,
    /// Header lines, each terminated by CR LF.
    pub headers: &'a [u8],
    /// `None` for a body that arrives with chunk framing.
    pub content_length: Option<u64>,
    pub route: &'a Route,
    /// SHA-256 digests of acceptable public keys, 32 bytes each; empty when the host is not pinned.
    pub pins: &'a [u8],
    pub loopback_only: bool,
    pub keep_alive: bool,
    pub connect_timeout_ms: u32,
}

pub(crate) trait Transport: Send + Sync {
    fn open(&self, hop: &Hop<'_>) -> Result<Box<dyn Exchange>, HttpError>;
}

/// Why a step of an exchange did not succeed.
#[derive(Debug)]
pub(crate) enum Fault {
    Http(HttpError),
    /// The same request has to be sent again.
    Resend,
    /// The server wants a client certificate, and the session has none.
    CertificateNeeded,
}

impl From<HttpError> for Fault {
    fn from(err: HttpError) -> Self {
        Self::Http(err)
    }
}

impl From<Fault> for HttpError {
    fn from(fault: Fault) -> Self {
        match fault {
            Fault::Http(err) => err,
            Fault::Resend => {
                Self::Io("the connection was lost and the request cannot be repeated".into())
            }
            Fault::CertificateNeeded => Self::Io("the server requires a client certificate".into()),
        }
    }
}

/// Who asks for credentials.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Asker {
    Origin,
    Proxy,
}

/// What an exchange knows about its connection.
#[derive(Debug, Clone, Default)]
pub(crate) struct Connection {
    pub dns_ms: u32,
    pub connect_ms: u32,
    pub tls_ms: u32,
    pub reused: bool,
    pub proxied: bool,
    /// TLS with the origin is established.
    pub secured: bool,
    pub remote_ip: Option<String>,
}

/// A request in progress: `send`, then `write` the body, then `receive`, then [`Read`] the body with
/// transfer coding removed. Reads return [`io::ErrorKind::WouldBlock`] while nothing has arrived.
/// Dropping the exchange aborts it.
pub(crate) trait Exchange: Read + Send {
    /// Sends the head. May be called again, for example after a challenge.
    fn send(&mut self, guard: IoGuard<'_>) -> Result<(), Fault>;
    fn write(&mut self, data: &[u8], guard: IoGuard<'_>) -> Result<usize, Fault>;
    /// Waits for the response and returns its status line and headers.
    fn receive(&mut self, guard: IoGuard<'_>) -> Result<(Option<HttpProtocol>, Vec<u8>), Fault>;
    /// Answers `asker` in the next `send`.
    fn authenticate(
        &mut self,
        asker: Asker,
        scheme: HttpAuthChallengeKind,
        credential: &Credential,
    ) -> Result<(), HttpError>;
    /// Presents `identity`, or explicitly none.
    fn identify(&mut self, identity: Option<&HttpClientIdentity>) -> Result<(), HttpError>;
    fn connection(&self) -> Connection;
}

/// [`Write`] view of an exchange that keeps a [`Fault`] the caller has to act on.
struct Upload<'a> {
    exchange: &'a mut dyn Exchange,
    guard: IoGuard<'a>,
    fault: Option<Fault>,
}

impl Write for Upload<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.exchange
            .write(buf, self.guard)
            .map_err(|fault| match fault {
                Fault::Http(err) => wrap_http_io_err(err),
                other => {
                    self.fault = Some(other);
                    io::Error::other("request has to be repeated")
                }
            })
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
