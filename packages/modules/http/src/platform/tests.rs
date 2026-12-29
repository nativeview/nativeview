//! The client on top of a scripted transport: what it repeats, whom it tells what, and what it
//! refuses. The transport itself is tested in `tests/winhttp`.

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nativeview_abi::NvModStatus;

use super::challenges::Credential;
use super::config::{HostPins, TransportConfig};
use super::{Asker, Connection, Exchange, Fault, Hop, Platform, Transport};
use crate::client::{HttpClient, HttpClientConfig};
use crate::error::HttpError;
use crate::framing::IoGuard;
use crate::proxy::Route;
use crate::session::default_session_config;
use crate::spec::{
    AuthChallengeDecision, HttpAuthChallengeKind, HttpAuthDecisionKind, HttpBodySource,
    HttpClientIdentity, HttpCookieConfig, HttpCookieMode, HttpEngine, HttpHeader, HttpHostPin,
    HttpMethod, HttpProtocol, HttpProxyConfig, HttpRequest, HttpSessionConfig, HttpSsrfPolicy,
    HttpTlsVersion,
};
use crate::ssrf::{SchemePolicy, SsrfPolicy};
use crate::url::lowercase_key;

/// The event sink is global to the process; tests that install it or count on its absence take turns.
static SINK: Mutex<()> = Mutex::new(());

fn hold_sink() -> std::sync::MutexGuard<'static, ()> {
    SINK.lock().unwrap_or_else(|e| e.into_inner())
}

/// One answer of the scripted server.
#[derive(Clone)]
struct Reply {
    head: String,
    body: Vec<u8>,
    connection: Connection,
    protocol: Option<HttpProtocol>,
}

fn reply(status: u16, headers: &str, body: &str) -> Step {
    Step::Reply(Reply {
        head: format!("HTTP/1.1 {status} X\r\n{headers}\r\n"),
        body: body.as_bytes().to_vec(),
        connection: Connection::default(),
        protocol: None,
    })
}

/// A connection to `address`, opened for `names`.
fn to(address: &str, names: &[&str]) -> Connection {
    Connection {
        peer: Some(address.parse::<SocketAddr>().unwrap()),
        peer_names: names.iter().map(|name| (*name).to_owned()).collect(),
        ..Connection::default()
    }
}

fn over(connection: Connection, step: Step) -> Step {
    match step {
        Step::Reply(reply) => Step::Reply(Reply {
            connection,
            ..reply
        }),
        other => other,
    }
}

#[derive(Clone)]
enum Step {
    Reply(Reply),
    Resend,
    CertificateNeeded,
    /// The connection breaks; `true` when it had been used before.
    Lost(bool),
}

/// What the transport was asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Seen {
    Open {
        method: String,
        url: String,
        headers: String,
        route: Route,
        chunked: bool,
        loopback_only: bool,
        pins: usize,
        authenticates: bool,
    },
    Login(Asker, HttpAuthChallengeKind, String),
    Identify(bool),
    Sent(String),
}

#[derive(Default)]
struct Script {
    steps: VecDeque<Step>,
    seen: Vec<Seen>,
}

#[derive(Clone, Default)]
struct Scripted(Arc<Mutex<Script>>);

impl Scripted {
    fn log(&self, seen: Seen) {
        self.0.lock().unwrap().seen.push(seen);
    }

    fn seen(&self) -> Vec<Seen> {
        std::mem::take(&mut self.0.lock().unwrap().seen)
    }

    /// Headers of every request opened, in order.
    fn opened(&self) -> Vec<(String, String)> {
        self.seen()
            .into_iter()
            .filter_map(|seen| match seen {
                Seen::Open { url, headers, .. } => Some((url, lowercase_key(&headers))),
                _ => None,
            })
            .collect()
    }
}

impl Transport for Scripted {
    fn open(&self, hop: &Hop<'_>) -> Result<Box<dyn Exchange>, HttpError> {
        let scheme = if hop.secure { "https" } else { "http" };
        self.log(Seen::Open {
            method: hop.method.into(),
            url: format!("{scheme}://{}:{}{}", hop.host, hop.port, hop.target),
            headers: String::from_utf8(hop.headers.to_vec()).unwrap(),
            route: hop.route.clone(),
            chunked: hop.content_length.is_none(),
            loopback_only: hop.loopback_only,
            pins: hop.pins.len(),
            authenticates: hop.authenticates,
        });
        Ok(Box::new(ScriptedExchange {
            script: self.clone(),
            sent: Vec::new(),
            body: VecDeque::new(),
            connection: Connection::default(),
        }))
    }
}

struct ScriptedExchange {
    script: Scripted,
    sent: Vec<u8>,
    body: VecDeque<u8>,
    connection: Connection,
}

impl Exchange for ScriptedExchange {
    fn send(&mut self, _guard: IoGuard<'_>) -> Result<(), Fault> {
        self.sent.clear();
        Ok(())
    }

    fn write(&mut self, data: &[u8], _guard: IoGuard<'_>) -> Result<usize, Fault> {
        // Transports may take less than they were given.
        let len = data.len().min(3);
        self.sent.extend_from_slice(&data[..len]);
        Ok(len)
    }

    fn receive(&mut self, _guard: IoGuard<'_>) -> Result<(Option<HttpProtocol>, Vec<u8>), Fault> {
        let sent = String::from_utf8(std::mem::take(&mut self.sent)).unwrap();
        self.script.log(Seen::Sent(sent));
        let step = self.script.0.lock().unwrap().steps.pop_front();
        match step.expect("the script has no further step") {
            Step::Reply(reply) => {
                self.body = reply.body.into();
                self.connection = reply.connection;
                Ok((reply.protocol, reply.head.into_bytes()))
            }
            Step::Resend => Err(Fault::Resend),
            Step::CertificateNeeded => Err(Fault::CertificateNeeded),
            Step::Lost(reused) => {
                self.connection.reused = reused;
                Err(HttpError::Io("reset".into()).into())
            }
        }
    }

    fn read(&mut self, buf: &mut [u8], guard: IoGuard<'_>) -> Result<usize, HttpError> {
        guard.check()?;
        let len = buf.len().min(self.body.len());
        for (to, from) in buf.iter_mut().zip(self.body.drain(..len)) {
            *to = from;
        }
        Ok(len)
    }

    fn authenticate(
        &mut self,
        asker: Asker,
        scheme: HttpAuthChallengeKind,
        credential: &Credential,
    ) -> Result<(), HttpError> {
        let login = format!("{}:{}", credential.username, credential.password);
        self.script.log(Seen::Login(asker, scheme, login));
        Ok(())
    }

    fn identify(&mut self, identity: Option<&HttpClientIdentity>) -> Result<(), HttpError> {
        self.script.log(Seen::Identify(identity.is_some()));
        Ok(())
    }

    fn connection(&self) -> Connection {
        self.connection.clone()
    }
}

fn config() -> HttpClientConfig {
    HttpClientConfig {
        ssrf_policy: SsrfPolicy::AllowAll,
        ..HttpClientConfig::default()
    }
}

fn client_with(config: HttpClientConfig, steps: Vec<Step>) -> (HttpClient, Scripted) {
    let script = Scripted::default();
    script.0.lock().unwrap().steps = steps.into();
    let platform = Platform {
        transport: Box::new(script.clone()),
        pins: HostPins::default(),
        challenges: Arc::default(),
        session_id: 7,
    };
    (HttpClient::on_platform(config, platform), script)
}

fn client(steps: Vec<Step>) -> (HttpClient, Scripted) {
    client_with(config(), steps)
}

fn header(name: &str, value: &str) -> HttpHeader {
    HttpHeader {
        name: name.into(),
        value: value.into(),
    }
}

fn manual_proxy(user: Option<&str>) -> HttpProxyConfig {
    HttpProxyConfig::Manual {
        url: "http://proxy.test:3128".into(),
        username: user.map(str::to_owned),
        password: user.map(|_| "secret".into()),
        bypass_hosts: vec![".internal".into()],
    }
}

#[test]
fn bodies_are_unframed_whatever_the_wire_used() {
    let chunked = reply(
        200,
        "Transfer-Encoding: chunked\r\nContent-Length: 1\r\n",
        "decoded",
    );
    let (http, _) = client(vec![
        chunked.clone(),
        chunked,
        reply(200, "Content-Length: 5\r\n", "cut"),
    ]);
    let resp = http.send(&HttpRequest::get("https://a.test/")).unwrap();
    assert_eq!(resp.body, b"decoded");

    let mut stream = http
        .open_response_stream(&HttpRequest::get("https://a.test/"))
        .unwrap();
    let mut buf = [0u8; 4];
    assert_eq!(
        stream.read_chunk(&mut buf).unwrap(),
        4,
        "never more than asked for"
    );
    assert_eq!(&buf, b"deco");

    // A body shorter than announced is an error, not an end.
    assert!(matches!(
        http.send(&HttpRequest::get("https://a.test/")),
        Err(HttpError::Io(_))
    ));
}

#[test]
fn the_negotiated_protocol_is_reported() {
    let Step::Reply(mut h2) = reply(204, "", "") else {
        unreachable!()
    };
    h2.protocol = Some(HttpProtocol::Http2);
    h2.connection = to("192.0.2.1:443", &["a.test"]);
    let (http, _) = client(vec![Step::Reply(h2)]);
    let resp = http.send(&HttpRequest::get("https://a.test/")).unwrap();
    let metrics = resp.metrics.unwrap();
    assert_eq!(
        (resp.protocol, metrics.protocol),
        (HttpProtocol::Http2, HttpProtocol::Http2)
    );
    assert_eq!(metrics.remote_ip.as_deref(), Some("192.0.2.1"));
}

mod challenges;
mod proxy;
mod redirects;

#[test]
fn lost_requests_are_repeated_only_when_that_is_safe() {
    let ok = || reply(200, "", "");
    let get = HttpRequest::get("https://a.test/");
    let post = HttpRequest::post("https://a.test/", b"data".to_vec());

    // The platform knows that nothing was processed.
    let (http, script) = client(vec![Step::Resend, ok()]);
    http.send(&post).unwrap();
    let sent = script
        .seen()
        .into_iter()
        .filter(|s| *s == Seen::Sent("data".into()));
    assert_eq!(sent.count(), 2, "the whole body goes out again");
    let (http, _) = client(vec![Step::Resend; 4]);
    assert!(
        matches!(http.send(&get), Err(HttpError::Io(_))),
        "not forever"
    );

    // Resending goes on with a handshake, for which only the proxy's credentials are given again.
    let config = HttpClientConfig {
        proxy: manual_proxy(Some("user")),
        ..config()
    };
    let (http, script) = client_with(config, vec![Step::Resend, ok()]);
    http.send(&HttpRequest::get("http://a.test/")).unwrap();
    let seen = script.seen();
    let count = |wanted: fn(&Seen) -> bool| seen.iter().filter(|s| wanted(s)).count();
    assert_eq!(
        count(|s| matches!(
            s,
            Seen::Open {
                authenticates: true,
                ..
            }
        )),
        1
    );
    assert_eq!(count(|s| matches!(s, Seen::Login(Asker::Proxy, ..))), 2);

    // A connection that had been idle: once, and only what may be applied twice.
    let (http, _) = client(vec![Step::Lost(true), ok()]);
    http.send(&get).unwrap();
    for (steps, req) in [
        (vec![Step::Lost(true), Step::Lost(true)], &get),
        (vec![Step::Lost(false)], &get),
        (vec![Step::Lost(true)], &post),
    ] {
        let (http, script) = client(steps);
        assert!(matches!(http.send(req), Err(HttpError::Io(_))));
        assert!(script.0.lock().unwrap().steps.is_empty());
    }
}

#[test]
fn routes_follow_the_proxy_settings_and_never_leave_the_machine_for_loopback() {
    let with = |proxy: HttpProxyConfig, url: &str| {
        let (http, script) = client_with(
            HttpClientConfig { proxy, ..config() },
            vec![reply(200, "", "")],
        );
        http.send(&HttpRequest::get(url)).unwrap();
        script.seen().into_iter().find_map(|seen| match seen {
            Seen::Open { route, .. } => Some(route),
            _ => None,
        })
    };
    let is_via = |route: Option<Route>| matches!(route, Some(Route::Via(p)) if p.host == "proxy.test" && p.port == 3128);
    assert!(is_via(with(manual_proxy(None), "http://a.test/")));
    assert_eq!(
        with(manual_proxy(None), "http://db.internal/"),
        Some(Route::Direct)
    );
    assert_eq!(
        with(HttpProxyConfig::Direct, "http://a.test/"),
        Some(Route::Direct)
    );
    for url in ["http://localhost/", "http://127.0.0.1/", "http://[::1]/"] {
        assert_eq!(with(manual_proxy(None), url), Some(Route::Direct), "{url}");
        assert_eq!(
            with(HttpProxyConfig::System, url),
            Some(Route::Direct),
            "{url}"
        );
    }
}

#[test]
fn reads_end_when_the_request_is_cancelled() {
    let (http, _) = client(vec![reply(200, "Content-Length: 9\r\n", "body")]);
    let cancel = Arc::new(AtomicBool::new(false));
    let req = HttpRequest::get("https://a.test/");
    let mut stream = http
        .open_response_stream_cancellable(&req, Arc::clone(&cancel))
        .unwrap();
    let mut buf = [0u8; 2];
    assert_eq!(stream.read_chunk(&mut buf), Ok(2));
    cancel.store(true, Ordering::Release);
    assert_eq!(stream.read_chunk(&mut buf), Err(HttpError::Cancelled));
}

#[test]
fn a_pushed_body_is_neither_repeated_nor_replayed() {
    use crate::client::ExchangeKind;
    use crate::streaming::body::UploadChunkChannel;
    for (step, status) in [
        (Step::Resend, None),
        (
            reply(401, "WWW-Authenticate: Basic realm=r\r\n", ""),
            Some(401),
        ),
        (reply(307, "Location: /again\r\n", ""), None),
    ] {
        let (http, script) = client(vec![step]);
        let channel = Arc::new(UploadChunkChannel::new(0));
        channel.write_async(b"data".to_vec(), true, Box::new(|_| {}));
        let req = HttpRequest {
            method: HttpMethod::Post,
            ..HttpRequest::get("https://a.test/")
        }
        .with_body_source(HttpBodySource::Stream);
        let stream = http.open_exchange(
            &req,
            Arc::new(AtomicBool::new(false)),
            ExchangeKind::Stream,
            Some(channel),
        );
        assert_eq!(stream.ok().map(|s| s.head().status), status);
        let seen = script.seen();
        assert!(matches!(seen[0], Seen::Open { chunked: true, .. }));
        assert_eq!(seen[1..], [Seen::Sent("4\r\ndata\r\n0\r\n\r\n".into())]);
    }
}

#[test]
fn targets_reach_the_platform_in_ascii() {
    let (http, script) = client(vec![reply(200, "", "")]);
    http.send(&HttpRequest::get("https://a.test/ü%20?q=ß#top"))
        .unwrap();
    assert_eq!(
        script.opened()[0].0,
        "https://a.test:443/%C3%BC%20?q=%C3%9F"
    );
}

#[test]
fn a_cancelled_request_opens_nothing() {
    let (http, script) = client(vec![]);
    let cancel = AtomicBool::new(true);
    let result = http.send_cancellable(&HttpRequest::get("https://a.test/"), &cancel);
    assert_eq!(result.unwrap_err(), HttpError::Cancelled);
    assert!(script.seen().is_empty());
    assert!(cancel.load(Ordering::Relaxed));
}
