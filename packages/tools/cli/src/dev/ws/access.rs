//! Who may connect to `nv dev`, and who may change the source.
//!
//! `nv dev` writes source files and starts compilers, and every page that is open in a browser can
//! open a WebSocket to this computer. A browser says which page it is, and nobody else can claim to be
//! one of ours: only pages from this computer, and pages from the address they connect to, are let in.
//! The phone next to it may show the app. It may not change the source.

use std::net::{IpAddr, TcpStream};

use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::http::uri::{Authority, Uri};
use tungstenite::http::{HeaderMap, StatusCode, header};

/// The names that lead to this computer and to no other.
#[derive(Debug, Clone, Default)]
pub(super) struct Access {
    names: Vec<String>,
}

impl Access {
    /// The hub is bound to `bind_addr`, a host and a port.
    pub(super) fn of(bind_addr: &str) -> Self {
        Self::named(bind_addr, &gethostname::gethostname().to_string_lossy())
    }

    /// The computer is called `own`. In its network it is `own.local`, whatever its domain is.
    fn named(bind_addr: &str, own: &str) -> Self {
        let host = bind_addr
            .rsplit_once(':')
            .map_or(bind_addr, |(host, _)| host);
        let short = own.split('.').next().unwrap_or(own);
        let names = [
            host.to_owned(),
            own.to_owned(),
            short.to_owned(),
            format!("{short}.local"),
        ];
        Self {
            names: names
                .into_iter()
                .filter(|name| !name.starts_with('.') && !name.is_empty())
                .collect(),
        }
    }

    /// Answers the request for a connection.
    pub(super) fn answer(
        &self,
        request: &Request,
        response: Response,
    ) -> Result<Response, ErrorResponse> {
        if self.allows(request.headers()) {
            return Ok(response);
        }
        let why = "nv dev only accepts pages from this computer. Start it with `--host <name>` to use another name.";
        let mut refused = ErrorResponse::new(Some(why.to_owned()));
        *refused.status_mut() = StatusCode::FORBIDDEN;
        Err(refused)
    }

    fn allows(&self, headers: &HeaderMap) -> bool {
        let mut origins = headers.get_all(header::ORIGIN).iter();
        // Hosts that are no browser have no page.
        let Some(origin) = origins.next() else {
            return true;
        };
        let page = origin.to_str().ok().and_then(|o| o.parse::<Uri>().ok());
        let Some(page) = page
            .as_ref()
            .and_then(Uri::host)
            .filter(|_| origins.next().is_none())
        else {
            return false;
        };
        let here = headers
            .get(header::HOST)
            .and_then(|h| h.to_str().ok()?.parse::<Authority>().ok());
        is_this_computer(page)
            || here
                .is_some_and(|here| here.host().eq_ignore_ascii_case(page) && self.leads_here(page))
    }

    /// Whether `host` can only be this computer. The owner of another name can let it lead anywhere,
    /// also here ("DNS rebinding"), and then the page is theirs. In a network anybody can take a free
    /// name such as `printer.local`.
    fn leads_here(&self, host: &str) -> bool {
        address(host).is_some()
            || self
                .names
                .iter()
                .any(|name| name.eq_ignore_ascii_case(host))
    }
}

fn address(host: &str) -> Option<IpAddr> {
    host.trim_start_matches('[')
        .trim_end_matches(']')
        .parse()
        .ok()
}

fn is_this_computer(host: &str) -> bool {
    let ends_with_localhost = host.len() > ".localhost".len()
        && host
            .get(host.len() - ".localhost".len()..)
            .is_some_and(|tail| tail.eq_ignore_ascii_case(".localhost"));
    host.eq_ignore_ascii_case("localhost")
        || ends_with_localhost
        || address(host).is_some_and(|a| a.to_canonical().is_loopback())
}

/// Whether the other end of `stream` is a program on this computer.
pub(super) fn is_local(stream: &TcpStream) -> bool {
    let Ok(peer) = stream.peer_addr() else {
        return false;
    };
    let peer = peer.ip().to_canonical();
    peer.is_loopback()
        || stream
            .local_addr()
            .is_ok_and(|here| here.ip().to_canonical() == peer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allows(bound: &str, origin: Option<&str>, host: &str) -> bool {
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, host.parse().unwrap());
        if let Some(origin) = origin {
            headers.insert(header::ORIGIN, origin.parse().unwrap());
        }
        Access::named(bound, "Studio-Mac.fritz.box").allows(&headers)
    }

    #[test]
    fn a_host_without_a_page_may_connect() {
        assert!(allows("0.0.0.0:8089", None, "192.168.1.5:8089"));
    }

    #[test]
    fn pages_from_this_computer_may_connect() {
        for origin in [
            "http://localhost:3000",
            "https://app.localhost",
            "http://127.0.0.1:8080",
            "http://[::1]:8080",
        ] {
            assert!(
                allows("0.0.0.0:8089", Some(origin), "localhost:8089"),
                "{origin}"
            );
        }
        // A phone that opened the page of `nv dev`.
        for host in [
            "192.168.1.5",
            "[fe80::1]",
            "studio-mac.local",
            "studio-mac",
            "studio-mac.fritz.box",
        ] {
            let origin = format!("http://{host}:8080");
            assert!(
                allows("0.0.0.0:8089", Some(&origin), &format!("{host}:8089")),
                "{host}"
            );
        }
        assert!(allows(
            "dev.example.com:8089",
            Some("https://dev.example.com"),
            "dev.example.com:8089"
        ));
    }

    #[test]
    fn a_page_of_somebody_else_may_not() {
        for (origin, host) in [
            ("https://evil.example", "localhost:8089"),
            ("https://evil.example", "127.0.0.1:8089"),
            // Another computer in the same network.
            ("http://192.168.1.66", "192.168.1.5:8089"),
            // Their name leads here now.
            ("http://evil.example:8080", "evil.example:8089"),
            (
                "http://localhost.evil.example",
                "localhost.evil.example:8089",
            ),
            (
                "http://127.0.0.1.evil.example",
                "127.0.0.1.evil.example:8089",
            ),
            ("http://evil.local:8089", "evil.local:8089"),
            ("http://evil:8089", "evil:8089"),
            ("http://studio-mac.evil.local", "studio-mac.evil.local:8089"),
            // A file, a page in a sandbox.
            ("null", "localhost:8089"),
            ("", "localhost:8089"),
        ] {
            assert!(
                !allows("0.0.0.0:8089", Some(origin), host),
                "{origin} to {host}"
            );
        }
        let mut two = HeaderMap::new();
        two.append(header::ORIGIN, "http://localhost".parse().unwrap());
        two.append(header::ORIGIN, "https://evil.example".parse().unwrap());
        assert!(!Access::default().allows(&two));
    }

    /// Nobody gets in because a name is missing.
    #[test]
    fn a_computer_without_a_name_has_none() {
        for own in ["", ".local"] {
            let access = Access::named("0.0.0.0:8089", own);
            assert_eq!(access.names, ["0.0.0.0"], "{own:?}");
        }
    }
}
