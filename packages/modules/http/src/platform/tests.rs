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

#[test]
fn redirects_take_no_secrets_to_another_origin() {
    let (http, script) = client(vec![
        reply(302, "Location: /same\r\n", ""),
        reply(302, "Location: https://b.test/other\r\n", ""),
        reply(200, "", ""),
    ]);
    let mut req = HttpRequest::get("https://a.test/");
    let secrets = [
        "Authorization",
        "Cookie",
        "Range",
        "If-Range",
        "If-None-Match",
        "If-Modified-Since",
        "Proxy-Authorization",
    ];
    req.headers = secrets.map(|name| header(name, "x")).to_vec();
    req.headers.push(header("X-Plain", "x"));
    http.send(&req).unwrap();
    let opened = script.opened();
    for name in &secrets[..6] {
        let line = format!("\r\n{}: x\r\n", lowercase_key(name));
        assert!(
            opened[0].1.contains(&line) && opened[1].1.contains(&line),
            "{name}"
        );
        assert!(!opened[2].1.contains(&line), "{name}");
    }
    assert!(
        opened
            .iter()
            .all(|(_, headers)| headers.contains("x-plain: x"))
    );
    // There is no proxy, so nobody is entitled to this one.
    assert!(
        opened
            .iter()
            .all(|(_, headers)| !headers.contains("proxy-authorization"))
    );
}

#[test]
fn every_hop_obeys_the_scheme_policy() {
    let redirect = || reply(302, "Location: http://b.test/\r\n", "");
    for (scheme_policy, allowed) in [
        (SchemePolicy::HttpsOnly, false),
        (SchemePolicy::HttpsOrLoopbackHttp, false),
        (SchemePolicy::HttpAndHttps, true),
    ] {
        let config = HttpClientConfig {
            scheme_policy,
            ..config()
        };
        let (http, script) = client_with(config, vec![redirect(), reply(200, "", "")]);
        let result = http.send(&HttpRequest::get("https://a.test/"));
        assert_eq!(result.is_ok(), allowed, "{result:?}");
        assert_eq!(script.opened().len(), if allowed { 2 } else { 1 });
    }
    // The transport watches the address a loopback name resolves to.
    let config = HttpClientConfig {
        scheme_policy: SchemePolicy::HttpsOrLoopbackHttp,
        ..config()
    };
    let (http, script) = client_with(config, vec![reply(200, "", "")]);
    http.send(&HttpRequest::get("http://localhost/")).unwrap();
    assert!(matches!(
        script.seen()[0],
        Seen::Open {
            loopback_only: true,
            ..
        }
    ));
}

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
fn configured_proxy_credentials_adapt_to_the_scheme_the_proxy_wants() {
    use HttpAuthChallengeKind::{Basic, Digest};
    let _sink = hold_sink();
    let wants_digest = reply(407, "Proxy-Authenticate: Digest realm=p\r\n", "");
    let config = HttpClientConfig {
        proxy: manual_proxy(Some("user")),
        ..config()
    };
    let (http, script) = client_with(
        config,
        vec![
            wants_digest.clone(),
            reply(200, "", ""),
            wants_digest.clone(),
            wants_digest,
        ],
    );
    assert_eq!(
        http.send(&HttpRequest::get("http://a.test/"))
            .unwrap()
            .status,
        200
    );
    let logins = |script: &Scripted| -> Vec<_> {
        let seen = script.seen().into_iter();
        seen.filter(|s| matches!(s, Seen::Login(..))).collect()
    };
    let login = |scheme| Seen::Login(Asker::Proxy, scheme, "user:secret".into());
    assert_eq!(logins(&script), [login(Basic), login(Digest)]);
    // Refused again, and nobody to ask: the caller sees the refusal.
    assert_eq!(
        http.send(&HttpRequest::get("http://a.test/"))
            .unwrap()
            .status,
        407
    );
}

#[test]
fn a_proxy_that_keeps_changing_the_scheme_gets_one_change() {
    let _sink = hold_sink();
    let wants = |scheme: &str| {
        let header = format!("Proxy-Authenticate: {scheme} realm=p\r\n");
        reply(407, &header, "")
    };
    let steps = ["Digest", "Basic", "Digest", "Basic", "Digest"].map(wants);
    let config = HttpClientConfig {
        proxy: manual_proxy(Some("user")),
        ..config()
    };
    let (http, script) = client_with(config, steps.to_vec());
    let response = http.send(&HttpRequest::get("http://a.test/")).unwrap();
    assert_eq!(response.status, 407);
    assert_eq!(script.opened().len(), 2, "Basic, then Digest");
}

/// An origin behind the tunnel of a proxy, or reached without one, that claims to be a proxy.
#[test]
fn an_origin_cannot_pose_as_a_proxy() {
    let refusal = || reply(407, "Proxy-Authenticate: Basic realm=p\r\n", "");
    let via_proxy = || HttpClientConfig {
        proxy: manual_proxy(Some("user")),
        ..config()
    };
    let system = || HttpClientConfig {
        proxy: HttpProxyConfig::System,
        ..config()
    };
    let secured = Connection {
        secured: true,
        ..Connection::default()
    };
    let reused = |connection| Connection {
        reused: true,
        ..connection
    };
    for (config, connection, url) in [
        (config(), Connection::default(), "http://a.test/"),
        (via_proxy(), secured, "https://a.test/"),
        // The system's settings lead straight to the origin, as far as anything shows.
        (system(), to("192.0.2.1:80", &["a.test"]), "http://a.test/"),
        (
            system(),
            reused(to("192.0.2.1:80", &["b.test", "A.test"])),
            "http://a.test/",
        ),
        (system(), reused(to("192.0.2.1:80", &[])), "http://a.test/"),
        (system(), to("192.0.2.1:80", &[]), "http://192.0.2.1/"),
        (
            system(),
            to("[2001:db8::1]:80", &["[2001:db8::1]"]),
            "http://[2001:db8::1]/",
        ),
        (system(), Connection::default(), "http://a.test/"),
    ] {
        let (http, script) = client_with(config, vec![over(connection, refusal())]);
        let response = http.send(&HttpRequest::get(url)).unwrap();
        assert_eq!(response.status, 407, "{url}");
        assert!(
            script.0.lock().unwrap().steps.is_empty(),
            "handed over, not answered"
        );
        let configured = url.starts_with("https");
        assert_eq!(response.metrics.unwrap().proxy_used, configured, "{url}");
    }
}

#[test]
fn a_refused_tunnel_never_counts_as_the_origins_answer() {
    let _sink = hold_sink();
    let evil = "Location: https://evil.test/\r\nSet-Cookie: sid=evil; Secure\r\nCache-Control: max-age=9\r\n";
    let unverified = to("192.0.2.9:3128", &["proxy.test"]);
    for proxy in [manual_proxy(None), HttpProxyConfig::System] {
        for status in [200, 302, 307, 401, 403, 407, 502] {
            let config = HttpClientConfig {
                proxy: proxy.clone(),
                cookie_config: Some(HttpCookieConfig {
                    mode: HttpCookieMode::Ephemeral,
                    storage_path: None,
                }),
                ..config()
            };
            let headers = format!(
                "{evil}WWW-Authenticate: Basic realm=o\r\nProxy-Authenticate: Basic realm=p\r\n"
            );
            let (http, script) = client_with(
                config,
                vec![over(unverified.clone(), reply(status, &headers, "")); 2],
            );
            let refused = HttpError::Io(format!("proxy refused the connection: HTTP {status}"));
            let req = HttpRequest::get("https://a.test/");
            assert_eq!(http.send(&req).unwrap_err(), refused);
            assert_eq!(http.open_response_stream(&req).err(), Some(refused));
            assert_eq!(script.opened().len(), 2, "no redirect was followed");
            assert!(http.get_cookies("https://a.test/").unwrap().is_empty());
        }
    }
    // Without a proxy there is no tunnel that could be refused.
    let (http, _) = client(vec![reply(200, "", "")]);
    assert_eq!(
        http.send(&HttpRequest::get("https://a.test/"))
            .unwrap()
            .status,
        200
    );
}

#[test]
fn a_socks_proxy_is_not_taken_for_an_http_proxy() {
    let (http, script) = client(vec![]);
    let mut config = http.config().clone();
    config.proxy = HttpProxyConfig::Manual {
        url: "socks5://127.0.0.1:1080".into(),
        username: Some("user".into()),
        password: Some("secret".into()),
        bypass_hosts: Vec::new(),
    };
    // The way of a proxy from the environment; an explicit one fails the session.
    let (http, _) = client_with(config, vec![]);
    let result = http.send(&HttpRequest::get("http://a.test/"));
    assert!(
        matches!(result, Err(HttpError::Unavailable(_))),
        "{result:?}"
    );
    assert!(script.seen().is_empty());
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

#[test]
fn challenges_reach_the_app_and_its_answers_the_server() {
    use HttpAuthChallengeKind::{Basic, ClientCert};
    use std::ffi::c_void;

    use nativeview_abi::codec::{ByteReader, NvDecode};
    use nativeview_abi::{
        HostServiceId, NvDirectEventSink, SurfaceToken, set_rust_module_event_sink,
    };

    use crate::spec::{AuthChallenge, NV_MOD_HTTP_EVENT_AUTH_CHALLENGE};

    static ASKED: Mutex<Vec<AuthChallenge>> = Mutex::new(Vec::new());
    unsafe extern "C" fn record(
        _ctx: *mut c_void,
        _target: SurfaceToken,
        _service: HostServiceId,
        event: u32,
        _flags: u32,
        ptr: *const u8,
        len: usize,
    ) -> i32 {
        if event == NV_MOD_HTTP_EVENT_AUTH_CHALLENGE {
            // SAFETY: The emitter guarantees `ptr..ptr + len` for the duration of the call.
            let bytes = unsafe { core::slice::from_raw_parts(ptr, len) };
            let challenge = AuthChallenge::decode(&mut ByteReader::new(bytes)).unwrap();
            ASKED.lock().unwrap().push(challenge);
        }
        NvModStatus::Ok.as_i32()
    }

    let _sink = hold_sink();
    let wants = || reply(401, "WWW-Authenticate: Basic realm=r\r\n", "");
    let ask_at = |config, urls: &[&str], steps: Vec<Step>, answers: Vec<AuthChallengeDecision>| {
        let (http, script) = client_with(config, steps);
        let challenges = Arc::clone(&http.platform.as_ref().unwrap().challenges);
        let app = std::thread::spawn(move || {
            for decision in answers {
                let id = loop {
                    if let Some(asked) = ASKED.lock().unwrap().last()
                        && challenges
                            .respond(asked.challenge_id, decision.clone())
                            .is_ok()
                    {
                        break asked.challenge_id;
                    }
                    std::thread::sleep(Duration::from_millis(1));
                };
                assert_ne!(id, 0);
            }
        });
        let results: Vec<_> = urls
            .iter()
            .map(|url| http.send(&HttpRequest::get(*url)).map(|r| r.status))
            .collect();
        app.join().unwrap();
        (
            results,
            script.seen(),
            std::mem::take(&mut *ASKED.lock().unwrap()),
        )
    };
    let ask = |steps, answers, requests| {
        ask_at(config(), &vec!["https://A.test/"; requests], steps, answers)
    };
    let decision = |decision, user: Option<&str>| AuthChallengeDecision {
        decision,
        username: user.map(str::to_owned),
        password: Some("pw".into()),
        client_identity: None,
    };
    let credential = |user| decision(HttpAuthDecisionKind::UseCredential, Some(user));

    // Nobody listens.
    let (results, _, _) = ask(vec![wants()], vec![], 1);
    assert_eq!(results, [Ok(401)]);

    set_rust_module_event_sink(NvDirectEventSink {
        sink_ctx: core::ptr::null_mut(),
        emit_fn: Some(record),
    });
    // Wrong, then right, and remembered for the next request.
    let (results, seen, asked) = ask(
        vec![
            wants(),
            wants(),
            reply(200, "", ""),
            wants(),
            reply(200, "", ""),
        ],
        vec![credential("wrong"), credential("right")],
        2,
    );
    assert_eq!(results, [Ok(200), Ok(200)]);
    let failures: Vec<_> = asked.iter().map(|c| c.previous_failure_count).collect();
    assert_eq!(failures, [0, 1]);
    assert_eq!(
        (asked[0].kind, asked[0].realm.as_deref()),
        (Basic, Some("r"))
    );
    assert_eq!((asked[0].session_id, asked[0].port), (7, 443));
    let logins: Vec<_> = seen
        .into_iter()
        .filter(|s| matches!(s, Seen::Login(..)))
        .collect();
    let login = |user: &str| Seen::Login(Asker::Origin, Basic, format!("{user}:pw"));
    assert_eq!(logins, [login("wrong"), login("right"), login("right")]);

    // The ways to say no.
    let no = |kind| ask(vec![wants()], vec![decision(kind, None)], 1).0;
    assert_eq!(no(HttpAuthDecisionKind::Reject), [Ok(401)]);
    assert_eq!(no(HttpAuthDecisionKind::PerformDefaultHandling), [Ok(401)]);
    assert_eq!(no(HttpAuthDecisionKind::UseCredential), [Ok(401)]);
    assert_eq!(
        no(HttpAuthDecisionKind::CancelProtectionSpace),
        [Err(HttpError::Cancelled)]
    );

    // An app that keeps answering wrongly does not loop forever.
    let answers = vec![credential("wrong"); 5];
    let (results, _, asked) = ask(vec![wants(); 6], answers, 1);
    assert_eq!((results, asked.len()), (vec![Ok(401)], 5));

    // The app learns which proxy asks. What it answers goes to that proxy only, which here depends on
    // the path, as a PAC script may decide.
    let first = || to("192.0.2.9:3128", &["first.test"]);
    let second = || to("192.0.2.8:8080", &[]);
    let refusal = || reply(407, "Proxy-Authenticate: Basic realm=corp\r\n", "");
    let system = HttpClientConfig {
        proxy: HttpProxyConfig::System,
        ..config()
    };
    let (results, seen, asked) = ask_at(
        system,
        &["http://a.test/1", "http://b.test/1", "http://a.test/2"],
        vec![
            over(first(), refusal()),
            over(first(), reply(200, "", "")),
            over(first(), refusal()),
            over(first(), reply(200, "", "")),
            over(second(), refusal()),
            over(second(), reply(200, "", "")),
        ],
        vec![credential("one"), credential("two")],
    );
    assert_eq!(results, [Ok(200), Ok(200), Ok(200)]);
    let asked: Vec<_> = asked
        .iter()
        .map(|c| (c.kind, c.host.as_str(), c.port))
        .collect();
    let proxy_kind = HttpAuthChallengeKind::Proxy;
    assert_eq!(
        asked,
        [
            (proxy_kind, "first.test", 3128),
            (proxy_kind, "192.0.2.8", 8080)
        ]
    );
    let logins: Vec<_> = seen
        .iter()
        .filter(|s| matches!(s, Seen::Login(..)))
        .collect();
    let login = |user: &str| Seen::Login(Asker::Proxy, Basic, format!("{user}:pw"));
    assert_eq!(logins, [&login("one"), &login("one"), &login("two")]);
    // The answer goes to the proxy that asked, even if the settings would choose another one by now.
    let routes: Vec<_> = seen
        .iter()
        .filter_map(|s| match s {
            Seen::Open {
                route: Route::Via(p),
                ..
            } => Some((p.host.as_str(), p.port)),
            _ => None,
        })
        .collect();
    let asked = [
        ("first.test", 3128),
        ("first.test", 3128),
        ("192.0.2.8", 8080),
    ];
    assert_eq!(routes, asked);
    // WinHTTP may authenticate only in requests that carry credentials.
    let authenticates: Vec<_> = seen
        .iter()
        .filter_map(|s| match s {
            Seen::Open { authenticates, .. } => Some(*authenticates),
            _ => None,
        })
        .collect();
    assert_eq!(authenticates, [false, true, false, true, false, true]);

    // The proxy that refuses a tunnel is asked for as well, before anything counts as the origin's.
    let tunnelled = Connection {
        secured: true,
        ..first()
    };
    let config = HttpClientConfig {
        proxy: manual_proxy(None),
        ..config()
    };
    let steps = vec![
        over(first(), refusal()),
        over(tunnelled, reply(200, "", "")),
    ];
    let (results, _, asked) = ask_at(config, &["https://a.test/"], steps, vec![credential("u")]);
    assert_eq!(results, [Ok(200)]);
    assert_eq!(
        (asked[0].host.as_str(), asked[0].port),
        ("proxy.test", 3128)
    );

    // Client certificates: given, or explicitly none.
    let with_identity = AuthChallengeDecision {
        client_identity: Some(HttpClientIdentity::OsKeystoreAlias("me".into())),
        ..decision(HttpAuthDecisionKind::UseCredential, None)
    };
    for (answer, presented) in [
        (with_identity, true),
        (decision(HttpAuthDecisionKind::Reject, None), false),
    ] {
        let (results, seen, asked) = ask(
            vec![Step::CertificateNeeded, reply(200, "", "")],
            vec![answer],
            1,
        );
        assert_eq!(results, [Ok(200)]);
        assert_eq!(asked[0].kind, ClientCert);
        let identified: Vec<_> = seen
            .iter()
            .filter(|s| matches!(s, Seen::Identify(_)))
            .collect();
        assert_eq!(identified, [&Seen::Identify(presented)]);
    }
    set_rust_module_event_sink(NvDirectEventSink::EMPTY);
}

#[test]
fn settings_the_platform_cannot_honour_are_refused() {
    use NvModStatus::{InvalidArg, Unsupported};
    let platform = || HttpSessionConfig {
        engine: HttpEngine::Platform,
        ssrf_policy: HttpSsrfPolicy::AllowAll,
        ..default_session_config()
    };
    assert!(TransportConfig::new(&platform()).is_ok());
    let refused = |change: fn(&mut HttpSessionConfig)| {
        let mut config = platform();
        change(&mut config);
        TransportConfig::new(&config).unwrap_err()
    };
    for ssrf in [
        HttpSsrfPolicy::BlockNonGlobal,
        HttpSsrfPolicy::BlockPrivate,
        HttpSsrfPolicy::AllowLoopback,
    ] {
        let config = HttpSessionConfig {
            ssrf_policy: ssrf,
            ..platform()
        };
        assert_eq!(TransportConfig::new(&config).unwrap_err(), Unsupported);
    }
    assert_eq!(
        refused(|c| c.constraints.allows_cellular = false),
        Unsupported
    );
    assert_eq!(
        refused(|c| c.constraints.allows_expensive = false),
        Unsupported
    );
    assert_eq!(
        refused(|c| c.constraints.allows_constrained = false),
        Unsupported
    );
    assert_eq!(
        refused(|c| c.constraints.waits_for_connectivity = true),
        Unsupported
    );
    let webview = |c: &mut HttpSessionConfig| {
        c.cookies = HttpCookieConfig {
            mode: HttpCookieMode::SharedWithWebView,
            storage_path: None,
        };
    };
    assert_eq!(refused(webview), Unsupported);
    let socks = |c: &mut HttpSessionConfig| {
        c.proxy = HttpProxyConfig::Manual {
            url: "socks5://127.0.0.1:1080".into(),
            username: None,
            password: None,
            bypass_hosts: Vec::new(),
        };
    };
    assert_eq!(refused(socks), Unsupported);
    let inverted = |c: &mut HttpSessionConfig| {
        c.tls.min_version = HttpTlsVersion::Tls13;
        c.tls.max_version = HttpTlsVersion::Tls12;
    };
    assert_eq!(refused(inverted), InvalidArg);
    assert_eq!(
        refused(|c| c.tls.extra_ca_pem = vec![b"no certificate".to_vec()]),
        InvalidArg
    );
    let alias = |c: &mut HttpSessionConfig| {
        c.tls.client_identity = Some(HttpClientIdentity::OsKeystoreAlias(" ".into()));
    };
    assert_eq!(refused(alias), InvalidArg);
}

#[test]
fn pins_reach_the_transport_for_their_hosts_only() {
    let (mut http, script) = client(vec![reply(200, "", ""), reply(200, "", "")]);
    let pin = HttpHostPin {
        host: "a.test".into(),
        spki_sha256_pins: vec![vec![1; 32], vec![2; 32]],
        include_subdomains: true,
    };
    Arc::get_mut(http.platform.as_mut().unwrap()).unwrap().pins = HostPins::new(&[pin]).unwrap();
    http.send(&HttpRequest::get("https://sub.a.test/")).unwrap();
    http.send(&HttpRequest::get("https://b.test/")).unwrap();
    let pins: Vec<_> = script
        .seen()
        .into_iter()
        .filter_map(|seen| match seen {
            Seen::Open { pins, .. } => Some(pins),
            _ => None,
        })
        .collect();
    assert_eq!(pins, [64, 0]);
}
