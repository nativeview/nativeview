//! [`Transport`] over the C++ WinHTTP code in `windows/`.

use std::collections::HashMap;
use std::marker::PhantomData;
use std::net::{IpAddr, SocketAddr};
use std::ptr::{self, NonNull};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nativeview_abi::{NvModStatus, NvStrSlice};

use crate::error::HttpError;
use crate::framing::{IoGuard, clamp_len};
use crate::proxy::{ProxyEndpoint, Route};
use crate::spec::{HttpAuthChallengeKind, HttpClientIdentity, HttpProtocol};

use super::abi::{
    NV_HTTP_HOP_AUTHENTICATE, NV_HTTP_HOP_CHUNKED, NV_HTTP_HOP_CLOSE, NV_HTTP_HOP_LOOPBACK_ONLY,
    NV_HTTP_HOP_SECURE, NvHttpConnection, NvHttpFault, NvHttpHop, NvHttpIdentity,
    NvHttpIdentityKind, NvHttpRoute, NvHttpTransportConfig, NvHttpWait,
};
use super::challenges::Credential;
use super::config::{Identity, TransportConfig};
use super::{Asker, Connection, Exchange, Fault, Hop, PlatformStack, Transport};

/// How often a waiting operation looks at its limits.
const SLICE: Duration = Duration::from_millis(50);
/// Largest piece handed to WinHTTP at once.
const MAX_WRITE_BYTES: usize = 1024 * 1024;

#[repr(C)]
struct RawSession {
    _opaque: [u8; 0],
}

#[repr(C)]
struct RawExchange {
    _opaque: [u8; 0],
}

// Declared in `nv/http/windows/transport.h`.
unsafe extern "C" {
    fn nv_http_win_protocols() -> u8;
    fn nv_http_win_session_open(
        config: *const NvHttpTransportConfig,
        out: *mut *mut RawSession,
    ) -> i32;
    fn nv_http_win_session_close(session: *mut RawSession);
    fn nv_http_win_exchange_open(
        session: *mut RawSession,
        hop: *const NvHttpHop,
        out: *mut *mut RawExchange,
    ) -> i32;
    fn nv_http_win_exchange_close(exchange: *mut RawExchange);
    fn nv_http_win_exchange_abort(exchange: *mut RawExchange);
    fn nv_http_win_exchange_send(exchange: *mut RawExchange);
    fn nv_http_win_exchange_write(exchange: *mut RawExchange, data: *const u8, len: u32);
    fn nv_http_win_exchange_receive(exchange: *mut RawExchange);
    fn nv_http_win_exchange_query(exchange: *mut RawExchange);
    fn nv_http_win_exchange_read(exchange: *mut RawExchange, buffer: *mut u8, len: u32);
    fn nv_http_win_exchange_wait(
        exchange: *mut RawExchange,
        timeout_ms: u32,
        count: *mut u32,
    ) -> u8;
    fn nv_http_win_exchange_head(exchange: *mut RawExchange) -> NvStrSlice;
    fn nv_http_win_exchange_resolved(exchange: *mut RawExchange) -> NvStrSlice;
    fn nv_http_win_exchange_connection(exchange: *mut RawExchange, out: *mut NvHttpConnection);
    fn nv_http_win_exchange_authenticate(
        exchange: *mut RawExchange,
        proxy: bool,
        scheme: u8,
        username: NvStrSlice,
        password: NvStrSlice,
    ) -> i32;
    fn nv_http_win_exchange_identify(
        exchange: *mut RawExchange,
        identity: *const NvHttpIdentity,
    ) -> i32;
}

pub(super) fn stack() -> PlatformStack {
    // SAFETY: Has no preconditions.
    let protocols = unsafe { nv_http_win_protocols() };
    PlatformStack {
        open: |config| Ok(Box::new(WinHttp::open(config)?)),
        service: super::background_transfer::open,
        http2: protocols & 1 != 0,
        http3: protocols & 2 != 0,
    }
}

fn bytes(data: &[u8]) -> NvStrSlice {
    NvStrSlice {
        ptr: data.as_ptr(),
        len: data.len(),
    }
}

fn proxy_address(proxy: &ProxyEndpoint) -> String {
    if proxy.host.contains(':') {
        format!("[{}]:{}", proxy.host, proxy.port)
    } else {
        format!("{}:{}", proxy.host, proxy.port)
    }
}

fn check(status: i32) -> Result<(), NvModStatus> {
    match NvModStatus::from_i32(status) {
        NvModStatus::Ok => Ok(()),
        status => Err(status),
    }
}

/// An [`NvHttpIdentity`] and the certificate list it points to.
struct RawIdentity<'a> {
    chain: Vec<NvStrSlice>,
    data: &'a [u8],
    secret: &'a [u8],
    kind: NvHttpIdentityKind,
}

impl<'a> RawIdentity<'a> {
    fn new(identity: Option<&'a Identity>) -> Self {
        let raw = |kind, data, secret| Self {
            chain: Vec::new(),
            data,
            secret,
            kind,
        };
        match identity {
            None => raw(NvHttpIdentityKind::Absent, &[], &[]),
            Some(Identity::Stored(alias)) => raw(NvHttpIdentityKind::Store, alias.as_bytes(), &[]),
            Some(Identity::Archive { data, passphrase }) => {
                raw(NvHttpIdentityKind::Pkcs12, data, passphrase.as_bytes())
            }
            Some(Identity::Key { key, chain }) => Self {
                chain: chain.iter().map(|der| bytes(der)).collect(),
                ..raw(NvHttpIdentityKind::Key, key, &[])
            },
        }
    }

    /// The returned pointers are valid as long as `self`.
    fn as_abi(&self) -> NvHttpIdentity {
        NvHttpIdentity {
            data: bytes(self.data),
            secret: bytes(self.secret),
            chain: self.chain.as_ptr(),
            chain_len: self.chain.len(),
            kind: self.kind as u8,
        }
    }
}

struct Session {
    raw: NonNull<RawSession>,
    /// Names that connections were opened for, by the address they led to. A request on a connection
    /// that is already open does not resolve anything.
    names: Mutex<HashMap<SocketAddr, Vec<String>>>,
}

impl Session {
    /// Remembers that `name` led to `peer`, if one was resolved, and returns all names that did.
    fn names(&self, peer: SocketAddr, name: Option<String>) -> Vec<String> {
        const MAX_PEERS: usize = 1024;
        let mut names = self.names.lock().unwrap_or_else(|e| e.into_inner());
        if names.len() >= MAX_PEERS && !names.contains_key(&peer) {
            names.clear();
        }
        let known = names.entry(peer).or_default();
        if let Some(name) = name
            && !known.contains(&name)
        {
            known.push(name);
        }
        known.clone()
    }
}

// SAFETY: WinHTTP session handles may be used from any thread, and the C++ object is immutable.
unsafe impl Send for Session {}
// SAFETY: As above.
unsafe impl Sync for Session {}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: Owned, and exchanges keep what they need of it alive themselves.
        unsafe { nv_http_win_session_close(self.raw.as_ptr()) }
    }
}

struct WinHttp {
    session: Arc<Session>,
}

impl WinHttp {
    fn open(config: &TransportConfig) -> Result<Self, NvModStatus> {
        let identity = RawIdentity::new(config.identity.as_ref());
        let authorities: Vec<NvStrSlice> =
            config.authorities.iter().map(|der| bytes(der)).collect();
        let proxy = config.proxy.as_ref().map(proxy_address).unwrap_or_default();
        let raw = NvHttpTransportConfig {
            identity: identity.as_abi(),
            authorities: authorities.as_ptr(),
            authorities_len: authorities.len(),
            tls_min: config.tls_min as u8,
            tls_max: config.tls_max as u8,
            automatic_proxy: u8::from(config.automatic_proxy),
            proxy: NvStrSlice::from_str(&proxy),
        };
        let mut session = ptr::null_mut();
        // SAFETY: `raw` and everything it points to outlive the call, which copies them.
        check(unsafe { nv_http_win_session_open(&raw, &mut session) })?;
        let session = NonNull::new(session).ok_or(NvModStatus::InternalError)?;
        Ok(Self {
            session: Arc::new(Session {
                raw: session,
                names: Mutex::default(),
            }),
        })
    }
}

impl Transport for WinHttp {
    fn open(&self, hop: &Hop<'_>) -> Result<Box<dyn Exchange>, HttpError> {
        let (route, proxy) = match hop.route {
            Route::Direct => (NvHttpRoute::Direct, String::new()),
            Route::Automatic => (NvHttpRoute::Automatic, String::new()),
            Route::Via(proxy) => (NvHttpRoute::Proxy, proxy_address(proxy)),
        };
        let flag = |set: bool, bit: u32| if set { bit as u8 } else { 0 };
        let raw = NvHttpHop {
            method: NvStrSlice::from_str(hop.method),
            host: NvStrSlice::from_str(hop.host),
            target: NvStrSlice::from_str(hop.target),
            headers: bytes(hop.headers),
            proxy: NvStrSlice::from_str(&proxy),
            pins: bytes(hop.pins),
            content_length: hop.content_length.unwrap_or(0),
            connect_timeout_ms: hop.connect_timeout_ms,
            port: hop.port,
            flags: flag(hop.secure, NV_HTTP_HOP_SECURE)
                | flag(hop.content_length.is_none(), NV_HTTP_HOP_CHUNKED)
                | flag(hop.loopback_only, NV_HTTP_HOP_LOOPBACK_ONLY)
                | flag(!hop.keep_alive, NV_HTTP_HOP_CLOSE)
                | flag(hop.authenticates, NV_HTTP_HOP_AUTHENTICATE),
            route: route as u8,
        };
        let mut exchange = ptr::null_mut();
        // SAFETY: The session is open, and `raw` outlives the call, which copies it.
        let status =
            unsafe { nv_http_win_exchange_open(self.session.raw.as_ptr(), &raw, &mut exchange) };
        check(status).map_err(|status| match status {
            NvModStatus::InvalidArg => {
                HttpError::InvalidRequest("Windows does not accept this request".into())
            }
            NvModStatus::Unsupported => {
                HttpError::Unavailable("Windows cannot honour the session's settings".into())
            }
            _ => HttpError::Io("WinHTTP could not open the request".into()),
        })?;
        let exchange = NonNull::new(exchange)
            .ok_or_else(|| HttpError::Io("WinHTTP could not open the request".into()))?;
        Ok(Box::new(WinHttpExchange {
            raw: exchange,
            session: Arc::clone(&self.session),
            available: 0,
            _one_thread: PhantomData,
        }))
    }
}

struct WinHttpExchange {
    raw: NonNull<RawExchange>,
    session: Arc<Session>,
    /// Response bytes that can be read without asking again.
    available: u32,
    /// Not `Sync`: operations must not overlap.
    _one_thread: PhantomData<std::cell::Cell<()>>,
}

// SAFETY: The C++ object may be used by one thread after another.
unsafe impl Send for WinHttpExchange {}

impl Drop for WinHttpExchange {
    fn drop(&mut self) {
        // SAFETY: Owned; aborts what is running first.
        unsafe { nv_http_win_exchange_close(self.raw.as_ptr()) }
    }
}

impl WinHttpExchange {
    fn abort(&mut self) {
        // SAFETY: Owned.
        unsafe { nv_http_win_exchange_abort(self.raw.as_ptr()) }
    }

    /// Waits up to `timeout`; `None` while the operation is still running.
    fn poll(&mut self, timeout: Duration) -> Option<Result<u32, Fault>> {
        let mut count = 0;
        let timeout_ms = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
        // SAFETY: Owned, and `count` outlives the call.
        let wait = unsafe { nv_http_win_exchange_wait(self.raw.as_ptr(), timeout_ms, &mut count) };
        if wait == NvHttpWait::Pending as u8 {
            None
        } else if wait == NvHttpWait::Done as u8 {
            Some(Ok(count))
        } else {
            Some(Err(self.fault()))
        }
    }

    /// Waits for the running operation within the limits of `guard`. When this returns, WinHTTP no
    /// longer uses memory lent to the operation.
    fn finish(&mut self, guard: IoGuard<'_>) -> Result<u32, Fault> {
        let started = Instant::now();
        loop {
            match self.poll(SLICE) {
                // Being cancelled is the reason, whatever else ended the operation at that moment.
                Some(Err(_)) if guard.cancel.load(Ordering::Acquire) => {
                    return Err(HttpError::Cancelled.into());
                }
                Some(result) => return result,
                None => {}
            }
            let idle = guard
                .idle_timeout
                .is_some_and(|limit| started.elapsed() >= limit);
            let expired = match guard.check() {
                Ok(()) if idle => HttpError::Timeout("HTTP idle timeout exceeded".into()),
                Ok(()) => continue,
                Err(err) => err,
            };
            self.abort();
            return Err(expired.into());
        }
    }

    fn raw_connection(&self) -> NvHttpConnection {
        let mut out = NvHttpConnection::UNKNOWN;
        // SAFETY: Owned, and `out` outlives the call.
        unsafe { nv_http_win_exchange_connection(self.raw.as_ptr(), &mut out) };
        out
    }

    fn fault(&self) -> Fault {
        let connection = self.raw_connection();
        let is = |fault: NvHttpFault| connection.fault == fault as u8;
        let code = connection.error;
        if is(NvHttpFault::Resend) {
            return Fault::Resend;
        }
        if is(NvHttpFault::CertificateNeeded) {
            return Fault::CertificateNeeded;
        }
        Fault::Http(if is(NvHttpFault::Timeout) {
            HttpError::Timeout("WinHTTP gave up waiting".into())
        } else if is(NvHttpFault::Untrusted) {
            HttpError::Io(format!(
                "TLS handshake failed: untrusted server (error {code})"
            ))
        } else if is(NvHttpFault::Unpinned) {
            HttpError::Io("TLS handshake failed: no pinned key in the server's certificates".into())
        } else if is(NvHttpFault::NotLoopback) {
            HttpError::SchemeBlocked("plaintext http:// resolved to a non-loopback address".into())
        } else if is(NvHttpFault::Invalid) {
            HttpError::InvalidRequest(format!(
                "Windows does not accept this request (error {code})"
            ))
        } else {
            HttpError::Io(format!("connection failed (error {code})"))
        })
    }
}

impl Exchange for WinHttpExchange {
    fn send(&mut self, guard: IoGuard<'_>) -> Result<(), Fault> {
        self.available = 0;
        // SAFETY: Owned, and no operation is running: each one is finished or aborted.
        unsafe { nv_http_win_exchange_send(self.raw.as_ptr()) };
        self.finish(guard).map(drop)
    }

    fn write(&mut self, data: &[u8], guard: IoGuard<'_>) -> Result<usize, Fault> {
        let len = data.len().min(MAX_WRITE_BYTES);
        // SAFETY: As in `send`; `finish` returns only once `data` is no longer borrowed.
        unsafe { nv_http_win_exchange_write(self.raw.as_ptr(), data.as_ptr(), len as u32) };
        self.finish(guard).map(|written| written as usize)
    }

    fn receive(&mut self, guard: IoGuard<'_>) -> Result<(Option<HttpProtocol>, Vec<u8>), Fault> {
        // SAFETY: As in `send`.
        unsafe { nv_http_win_exchange_receive(self.raw.as_ptr()) };
        self.finish(guard)?;
        // SAFETY: Owned; the text is valid until the next operation and copied before.
        let head = unsafe { nv_http_win_exchange_head(self.raw.as_ptr()).try_as_bytes() };
        let head = head.unwrap_or_default().to_vec();
        let protocol = self.raw_connection().protocol;
        let protocol = [HttpProtocol::Http2, HttpProtocol::Http3]
            .into_iter()
            .find(|known| *known as u8 == protocol);
        Ok((protocol, head))
    }

    fn read(&mut self, buf: &mut [u8], guard: IoGuard<'_>) -> Result<usize, HttpError> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.available == 0 {
            // SAFETY: As in `send`.
            unsafe { nv_http_win_exchange_query(self.raw.as_ptr()) };
            self.available = self.finish(guard)?;
            if self.available == 0 {
                return Ok(0);
            }
        }
        let want = clamp_len(u64::from(self.available), buf.len()) as u32;
        // SAFETY: As in `write`.
        unsafe { nv_http_win_exchange_read(self.raw.as_ptr(), buf.as_mut_ptr(), want) };
        let read = self.finish(guard)?;
        // Less than asked for: what was announced is not there after all.
        self.available = if read < want {
            0
        } else {
            self.available - read
        };
        Ok(read as usize)
    }

    fn authenticate(
        &mut self,
        asker: Asker,
        scheme: HttpAuthChallengeKind,
        credential: &Credential,
    ) -> Result<(), HttpError> {
        // SAFETY: Owned; the strings outlive the call.
        check(unsafe {
            nv_http_win_exchange_authenticate(
                self.raw.as_ptr(),
                asker == Asker::Proxy,
                scheme as u8,
                NvStrSlice::from_str(&credential.username),
                NvStrSlice::from_str(&credential.password),
            )
        })
        .map_err(|_| HttpError::InvalidRequest("Windows does not accept the credentials".into()))
    }

    fn identify(&mut self, identity: Option<&HttpClientIdentity>) -> Result<(), HttpError> {
        let unusable = |_| HttpError::InvalidRequest("unusable client certificate".into());
        let identity = identity.map(Identity::new).transpose().map_err(unusable)?;
        let raw = RawIdentity::new(identity.as_ref());
        // SAFETY: Owned; `raw` outlives the call, which copies it.
        check(unsafe { nv_http_win_exchange_identify(self.raw.as_ptr(), &raw.as_abi()) })
            .map_err(unusable)
    }

    fn connection(&self) -> Connection {
        let raw = self.raw_connection();
        let ip = match raw.address_len {
            4 => raw
                .address
                .first_chunk::<4>()
                .map(|octets| IpAddr::from(*octets)),
            16 => Some(IpAddr::from(raw.address)),
            _ => None,
        };
        let peer = ip.map(|ip| SocketAddr::new(ip.to_canonical(), raw.port));
        // SAFETY: Owned; the text is valid until the next operation and copied before.
        let name = unsafe { nv_http_win_exchange_resolved(self.raw.as_ptr()).try_as_bytes() };
        let name = name
            .filter(|name| !name.is_empty())
            .map(|name| String::from_utf8_lossy(name).into_owned());
        Connection {
            dns_ms: raw.dns_ms,
            connect_ms: raw.connect_ms,
            tls_ms: raw.tls_ms,
            reused: raw.reused != 0,
            secured: raw.secured != 0,
            peer,
            peer_names: peer.map_or_else(Vec::new, |peer| self.session.names(peer, name)),
        }
    }
}
