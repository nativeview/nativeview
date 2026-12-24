//! Proxy selection (explicit, environment, or desktop settings) and the client side of the HTTP
//! `CONNECT` and SOCKS5 handshakes.

mod handshake;
#[cfg(any(target_os = "linux", test))]
mod portal;

use std::net::IpAddr;

use crate::error::HttpError;
use crate::framing::IoGuard;
use crate::spec::HttpProxyConfig;
use crate::ssrf::is_loopback_ip;
use crate::url::{ParsedUrl, parse_url, validate_header_value};

pub(crate) use handshake::{basic_credentials, open_tunnel, refused};

const MAX_PROXY_URL_BYTES: usize = 4096;
const SOCKS_DEFAULT_PORT: u16 = 1080;

/// Protocol spoken to the proxy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum ProxyProtocol {
    Http,
    Socks5,
}

/// One proxy endpoint. Its credentials are part of its identity, so connections opened for
/// different users are never shared.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct ProxyEndpoint {
    pub protocol: ProxyProtocol,
    pub host: String,
    pub port: u16,
    pub credentials: Option<(String, String)>,
}

impl ProxyEndpoint {
    /// Parses `http://`, `socks5://`, `socks5h://`, or a bare `host:port`, with optional userinfo.
    pub(crate) fn parse(raw: &str) -> Result<Self, HttpError> {
        let invalid = |why: &str| HttpError::InvalidUrl(format!("invalid proxy URL: {why}"));
        let raw = raw.trim();
        let (scheme, rest) = raw.split_once("://").unwrap_or(("http", raw));
        let protocol = if scheme.eq_ignore_ascii_case("http") {
            ProxyProtocol::Http
        } else if ["socks5", "socks5h", "socks"]
            .iter()
            .any(|s| scheme.eq_ignore_ascii_case(s))
        {
            ProxyProtocol::Socks5
        } else {
            return Err(invalid("only http and socks5 proxies are supported"));
        };
        let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
        let (userinfo, address) = match authority.rsplit_once('@') {
            Some((userinfo, address)) => (Some(userinfo), address),
            None => (None, authority),
        };
        let credentials = userinfo
            .map(|info| {
                let (user, pass) = info.split_once(':').unwrap_or((info, ""));
                percent_decode(user).zip(percent_decode(pass))
            })
            .map(|decoded| decoded.ok_or_else(|| invalid("malformed credentials")))
            .transpose()?;
        let parsed = parse_url(&format!("http://{address}"), MAX_PROXY_URL_BYTES)?;
        let explicit_port = address
            .rsplit_once(':')
            .is_some_and(|(_, port)| !port.ends_with(']'));
        let port = if protocol == ProxyProtocol::Socks5 && !explicit_port {
            SOCKS_DEFAULT_PORT
        } else {
            parsed.port
        };
        Self {
            protocol,
            host: parsed.host,
            port,
            credentials,
        }
        .validated()
    }

    fn validated(self) -> Result<Self, HttpError> {
        if let Some((user, pass)) = &self.credentials {
            validate_header_value(user)?;
            validate_header_value(pass)?;
            if user.contains(':') && self.protocol == ProxyProtocol::Http {
                return Err(HttpError::InvalidRequest(
                    "HTTP proxy user names must not contain ':'".into(),
                ));
            }
            if self.protocol == ProxyProtocol::Socks5 && (user.len() > 255 || pass.len() > 255) {
                return Err(HttpError::InvalidRequest(
                    "SOCKS5 credentials are limited to 255 bytes".into(),
                ));
            }
        }
        Ok(self)
    }
}

/// How a client chooses its proxy.
#[derive(Debug, Clone, Default)]
pub(crate) enum ProxySelector {
    #[default]
    Direct,
    Manual {
        endpoint: ProxyEndpoint,
        bypass: BypassList,
    },
    /// Environment variables, then the desktop's proxy settings.
    System,
}

impl ProxySelector {
    pub(crate) fn from_config(config: &HttpProxyConfig) -> Result<Self, HttpError> {
        match config {
            HttpProxyConfig::Direct => Ok(Self::Direct),
            HttpProxyConfig::System => Ok(Self::System),
            HttpProxyConfig::Manual {
                url,
                username,
                password,
                bypass_hosts,
            } => {
                let mut endpoint = ProxyEndpoint::parse(url)?;
                if let Some(user) = username {
                    endpoint.credentials =
                        Some((user.clone(), password.clone().unwrap_or_default()));
                }
                Ok(Self::Manual {
                    endpoint: endpoint.validated()?,
                    bypass: BypassList::new(bypass_hosts.iter().map(String::as_str)),
                })
            }
        }
    }

    /// Returns the proxy for `target`, or `None` to connect directly.
    ///
    /// `guard` limits how long the desktop may take to answer.
    pub(crate) fn select(
        &self,
        target: &ParsedUrl,
        guard: IoGuard<'_>,
    ) -> Result<Option<ProxyEndpoint>, HttpError> {
        match self.route(target)? {
            Route::Direct => Ok(None),
            Route::Via(endpoint) => Ok(Some(endpoint)),
            Route::Automatic => from_desktop(target, guard),
        }
    }

    /// Decides as far as this crate can by itself. Loopback targets are never proxied.
    pub(crate) fn route(&self, target: &ParsedUrl) -> Result<Route, HttpError> {
        let route = |endpoint: Option<ProxyEndpoint>| endpoint.map_or(Route::Direct, Route::Via);
        if is_loopback_name(&target.host) {
            return Ok(Route::Direct);
        }
        match self {
            Self::Direct => Ok(Route::Direct),
            Self::Manual { endpoint, bypass } => {
                Ok(route((!bypass.matches(target)).then(|| endpoint.clone())))
            }
            Self::System => from_environment(target, |name| std::env::var(name).ok())
                .map_or(Ok(Route::Automatic), |choice| choice.map(route)),
        }
    }
}

/// How to reach a target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Route {
    Direct,
    Via(ProxyEndpoint),
    /// As the desktop's proxy settings say.
    Automatic,
}

#[cfg(target_os = "linux")]
fn from_desktop(
    target: &ParsedUrl,
    guard: IoGuard<'_>,
) -> Result<Option<ProxyEndpoint>, HttpError> {
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    /// Long enough to spare each request a round trip, short enough to follow a network change.
    const TTL: Duration = Duration::from_secs(10);
    const MAX_ORIGINS: usize = 256;
    type Answers = HashMap<String, (Instant, Option<Vec<String>>)>;
    static ANSWERS: Mutex<Option<Answers>> = Mutex::new(None);

    // The answer may only depend on the origin: a PAC script must not see paths or queries.
    let origin = ParsedUrl {
        path_and_query: "/".to_owned(),
        ..target.clone()
    }
    .to_url_string();
    let lock = || ANSWERS.lock().unwrap_or_else(|e| e.into_inner());
    let known = lock()
        .as_ref()
        .and_then(|answers| answers.get(&origin))
        .filter(|(at, _)| at.elapsed() < TTL)
        .map(|(_, uris)| uris.clone());
    let uris = match known {
        Some(uris) => uris,
        None => {
            // A failure is not an answer: connecting directly could bypass a mandatory proxy.
            let uris = portal::lookup(&origin, guard)?;
            let mut answers = lock();
            let answers = answers.get_or_insert_default();
            if answers.len() >= MAX_ORIGINS {
                answers.clear();
            }
            answers.insert(origin, (Instant::now(), uris.clone()));
            uris
        }
    };
    // Without a portal there are no desktop settings to follow.
    uris.map_or(Ok(None), |uris| first_supported(&uris))
}

#[cfg(not(target_os = "linux"))]
fn from_desktop(
    _target: &ParsedUrl,
    _guard: IoGuard<'_>,
) -> Result<Option<ProxyEndpoint>, HttpError> {
    Ok(None)
}

/// Takes the first usable entry of a resolver answer such as `["http://proxy:8080", "direct://"]`.
#[cfg(any(target_os = "linux", test))]
fn first_supported(uris: &[String]) -> Result<Option<ProxyEndpoint>, HttpError> {
    let mut unsupported = None;
    for uri in uris {
        if uri.starts_with("direct:") {
            return Ok(None);
        }
        match ProxyEndpoint::parse(uri) {
            Ok(endpoint) => return Ok(Some(endpoint)),
            Err(err) => unsupported = Some(err),
        }
    }
    // Connecting directly would bypass a proxy the settings demand.
    unsupported.map_or(Ok(None), Err)
}

/// Applies the `*_proxy` / `no_proxy` conventions; `None` when no variable says anything about
/// this scheme.
fn from_environment(
    target: &ParsedUrl,
    var: impl Fn(&str) -> Option<String>,
) -> Option<Result<Option<ProxyEndpoint>, HttpError>> {
    let get = |names: &[&str]| {
        names
            .iter()
            .filter_map(|name| var(name))
            .find(|value| !value.trim().is_empty())
    };
    let specific = if target.is_https {
        get(&["https_proxy", "HTTPS_PROXY"])
    } else {
        // `HTTP_PROXY` is what a CGI server sets from a request's `Proxy` header, so the upper-case
        // form is ignored there (CVE-2016-5385).
        let cgi = var("REQUEST_METHOD").is_some();
        get(&["http_proxy"]).or_else(|| (!cgi).then(|| get(&["HTTP_PROXY"])).flatten())
    };
    let url = specific.or_else(|| get(&["all_proxy", "ALL_PROXY"]))?;
    let bypass = get(&["no_proxy", "NO_PROXY"]).unwrap_or_default();
    if BypassList::new(bypass.split([',', ' '])).matches(target) {
        return Some(Ok(None));
    }
    Some(ProxyEndpoint::parse(&url).map(Some))
}

/// Hosts reached without a proxy.
#[derive(Debug, Clone, Default)]
pub(crate) struct BypassList(Vec<BypassRule>);

#[derive(Debug, Clone)]
enum BypassRule {
    All,
    Network(IpAddr, u8, Option<u16>),
    /// A domain and everything below it, optionally for one port.
    Domain(String, Option<u16>),
}

impl BypassList {
    fn new<'a>(entries: impl Iterator<Item = &'a str>) -> Self {
        Self(entries.filter_map(BypassRule::parse).collect())
    }

    fn matches(&self, target: &ParsedUrl) -> bool {
        let ip = target.host.parse::<IpAddr>().ok();
        self.0.iter().any(|rule| match rule {
            BypassRule::All => true,
            BypassRule::Network(network, prefix, port) => {
                port.is_none_or(|p| p == target.port)
                    && ip.is_some_and(|ip| in_network(ip, *network, *prefix))
            }
            BypassRule::Domain(domain, port) => {
                port.is_none_or(|p| p == target.port) && is_within(&target.host, domain)
            }
        })
    }
}

impl BypassRule {
    fn parse(raw: &str) -> Option<Self> {
        let entry = raw.trim();
        if entry == "*" {
            return Some(Self::All);
        }
        if let Some((addr, prefix)) = entry.split_once('/')
            && let (Ok(addr), Ok(prefix)) = (addr.parse::<IpAddr>(), prefix.parse::<u8>())
        {
            return Some(Self::Network(addr, prefix, None));
        }
        if let Ok(addr) = entry.trim_matches(['[', ']']).parse::<IpAddr>() {
            return Some(Self::Network(addr, u8::MAX, None));
        }
        let (name, port) = match entry.rsplit_once(':') {
            Some((name, port)) => (name, Some(port.parse::<u16>().ok()?)),
            None => (entry, None),
        };
        if let Ok(addr) = name.trim_matches(['[', ']']).parse::<IpAddr>() {
            return Some(Self::Network(addr, u8::MAX, port));
        }
        let domain = name.trim_start_matches('*').trim_matches('.');
        (!domain.is_empty()).then(|| Self::Domain(domain.to_owned(), port))
    }
}

/// Whether `host` is `domain` or below it.
pub(crate) fn is_within(host: &str, domain: &str) -> bool {
    let host = host.trim_end_matches('.').as_bytes();
    let domain = domain.as_bytes();
    let Some(split) = host.len().checked_sub(domain.len()) else {
        return false;
    };
    host[split..].eq_ignore_ascii_case(domain) && (split == 0 || host[split - 1] == b'.')
}

/// Prefixes longer than the address stand for the address itself.
fn in_network(ip: IpAddr, network: IpAddr, prefix: u8) -> bool {
    let (ip, network, width) = match (ip.to_canonical(), network.to_canonical()) {
        (IpAddr::V4(a), IpAddr::V4(b)) => (u128::from(a.to_bits()), u128::from(b.to_bits()), 32),
        (IpAddr::V6(a), IpAddr::V6(b)) => (a.to_bits(), b.to_bits(), 128),
        _ => return false,
    };
    let host_bits = width - u32::from(prefix).min(width);
    ip.checked_shr(host_bits).unwrap_or(0) == network.checked_shr(host_bits).unwrap_or(0)
}

fn is_loopback_name(host: &str) -> bool {
    host.parse::<IpAddr>()
        .map_or_else(|_| is_within(host, "localhost"), is_loopback_ip)
}

fn percent_decode(raw: &str) -> Option<String> {
    let mut out = Vec::with_capacity(raw.len());
    let mut bytes = raw.bytes();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let mut digit = || char::from(bytes.next()?).to_digit(16);
            let (high, low) = (digit()?, digit()?);
            out.push(u8::try_from(high * 16 + low).ok()?);
        } else {
            out.push(b);
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(raw: &str) -> ParsedUrl {
        parse_url(raw, 4096).expect("valid test URL")
    }

    fn env<'a>(vars: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        |name| {
            vars.iter()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| (*v).to_owned())
        }
    }

    /// `None`: no variable applies. `Some(None)`: connect directly.
    fn chosen(vars: &[(&str, &str)], target: &str) -> Option<Option<String>> {
        from_environment(&url(target), env(vars)).map(|r| {
            r.expect("valid proxy")
                .map(|p| format!("{}:{}", p.host, p.port))
        })
    }

    #[test]
    fn endpoints_parse_every_common_spelling() {
        let http = ProxyEndpoint::parse("http://us%40er:p%3Aw@proxy.test:8080/").expect("http");
        assert_eq!((http.host.as_str(), http.port), ("proxy.test", 8080));
        assert_eq!(http.credentials, Some(("us@er".into(), "p:w".into())));
        assert_eq!(
            ProxyEndpoint::parse("proxy.test:3128").expect("bare").port,
            3128
        );
        let socks = ProxyEndpoint::parse("socks5h://[::1]").expect("socks");
        assert_eq!((socks.protocol, socks.port), (ProxyProtocol::Socks5, 1080));
        assert_eq!(
            ProxyEndpoint::parse("socks5://h:80").expect("port 80").port,
            80
        );
        for bad in ["https://proxy.test", "http://", "http://u%zz@h", "ftp://h"] {
            assert!(ProxyEndpoint::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn environment_follows_the_established_conventions() {
        let https = "https://api.example.test/";
        let http = "http://api.example.test/";
        assert_eq!(chosen(&[], https), None);
        let vars = [
            ("http_proxy", "h:1"),
            ("HTTPS_PROXY", "s:2"),
            ("all_proxy", "a:3"),
        ];
        assert_eq!(chosen(&vars, http), Some(Some("h:1".into())));
        assert_eq!(chosen(&vars, https), Some(Some("s:2".into())));
        assert_eq!(chosen(&vars[2..], https), Some(Some("a:3".into())));
        assert_eq!(
            chosen(&[("HTTP_PROXY", "h:1")], http),
            Some(Some("h:1".into()))
        );
        let cgi = [("HTTP_PROXY", "evil:1"), ("REQUEST_METHOD", "GET")];
        assert_eq!(chosen(&cgi, http), None);
        let bypassed = [
            ("https_proxy", "s:2"),
            ("no_proxy", "other.test, .example.test"),
        ];
        assert_eq!(chosen(&bypassed, https), Some(None));
    }

    #[test]
    fn bypass_rules_match_domains_ports_and_networks() {
        let list = |raw: &str| BypassList::new(raw.split(','));
        for (rules, target, expected) in [
            ("example.test", "http://example.test/", true),
            ("example.test", "http://a.EXAMPLE.test/", true),
            ("example.test", "http://notexample.test/", false),
            ("*.example.test", "http://a.example.test/", true),
            ("example.test:8443", "https://example.test:8443/", true),
            ("example.test:8443", "https://example.test/", false),
            ("10.0.0.0/8", "http://10.200.3.4/", true),
            ("10.0.0.0/8", "http://11.0.0.1/", false),
            ("192.168.1.7", "http://192.168.1.7/", true),
            ("192.168.1.7", "http://192.168.1.8/", false),
            ("192.168.1.7:81", "http://192.168.1.7:81/", true),
            ("192.168.1.7:81", "http://192.168.1.7/", false),
            ("10.0.0.0/8", "http://[::ffff:10.1.1.1]/", true),
            ("[fd00::1]:8443", "https://[fd00::1]:8443/", true),
            ("[fd00::1]:8443", "https://[fd00::1]/", false),
            ("[fd00::1]", "https://[fd00::1]/", true),
            ("fd00::/8", "http://[fd12::1]/", true),
            ("0.0.0.0/0", "http://8.8.8.8/", true),
            ("0.0.0.0/0", "http://[2001:db8::1]/", false),
            ("*", "http://anything.test/", true),
            ("", "http://anything.test/", false),
        ] {
            assert_eq!(
                list(rules).matches(&url(target)),
                expected,
                "{rules} {target}"
            );
        }
    }

    #[test]
    fn loopback_is_never_proxied() {
        let selector = ProxySelector::Manual {
            endpoint: ProxyEndpoint::parse("p:1").expect("valid"),
            bypass: BypassList::default(),
        };
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let guard = IoGuard {
            cancel: &cancel,
            deadline: std::time::Instant::now(),
            idle_timeout: None,
            paused: None,
        };
        let select = |target: &str| selector.select(&url(target), guard).expect("ok");
        for target in [
            "http://localhost/",
            "http://a.localhost/",
            "http://127.9.9.9/",
            "http://[::1]/",
            "http://[::ffff:127.0.0.1]/",
        ] {
            assert_eq!(select(target), None, "{target}");
        }
        assert!(select("http://localhost.test/").is_some());
    }

    #[test]
    fn resolver_answers_never_fall_back_to_a_forbidden_direct_connection() {
        let pick = |uris: &[&str]| {
            first_supported(&uris.iter().map(|u| (*u).to_owned()).collect::<Vec<_>>())
        };
        assert_eq!(pick(&["direct://"]).expect("direct"), None);
        assert_eq!(
            pick(&["socks4://a", "http://b:2", "direct://"])
                .expect("b")
                .expect("b")
                .host,
            "b"
        );
        assert!(pick(&["socks4://a"]).is_err());
    }
}
