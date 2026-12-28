//! Strictly validated `ws://` URL parser and RFC 6455 HTTP/1.1 Upgrade handshake helpers.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Ipv6Addr, TcpStream};

use super::codec::{base64_encode, compute_accept_key, fill_os_random};

pub(crate) fn contains_forbidden_http_byte(s: &str) -> bool {
    s.bytes().any(|b| b <= 0x20 || b == 0x7F)
}

fn is_valid_hostname(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 {
        return false;
    }
    if host.parse::<Ipv4Addr>().is_ok() {
        return true;
    }
    if host.starts_with('.') || host.ends_with('.') {
        return false;
    }
    host.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

/// Parsed `ws://host[:port][/path[?query]]` endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedWsUrl {
    /// Hostname or IP literal (without IPv6 brackets).
    pub host: String,
    /// TCP port (`1..=65535`, defaults to `80` when omitted).
    pub port: u16,
    /// HTTP request target path + optional query (always starts with `'/'`).
    pub path: String,
    /// Formatted `Host` header value (`host:port` or `[ipv6]:port`).
    pub host_header: String,
}

impl ParsedWsUrl {
    /// Parses and strictly validates a `ws://` WebSocket URL against HTTP header injection and
    /// request smuggling.
    pub fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if contains_forbidden_http_byte(trimmed) {
            return Err(
                "WebSocket URL contains forbidden control or whitespace characters".to_owned(),
            );
        }
        let without_fragment = trimmed.split('#').next().unwrap_or(trimmed);
        if without_fragment.starts_with("wss://") {
            return Err(
                "wss:// TLS endpoints are not supported directly; tunnel or use ws://".to_owned(),
            );
        }
        let rest = without_fragment
            .strip_prefix("ws://")
            .ok_or_else(|| format!("expected ws:// URL, got `{without_fragment}`"))?;
        if rest.is_empty() {
            return Err("WebSocket URL is missing a host".to_owned());
        }

        let (authority, path) = match rest.find(['/', '?']) {
            Some(idx) => {
                let tail = &rest[idx..];
                let p = if tail.starts_with('/') {
                    tail.to_owned()
                } else {
                    format!("/{tail}")
                };
                (&rest[..idx], p)
            }
            None => (rest, "/".to_owned()),
        };
        if authority.is_empty() {
            return Err("WebSocket URL authority is empty".to_owned());
        }
        if authority.contains('@') {
            return Err("WebSocket URL userinfo (`@`) is not supported".to_owned());
        }

        let (host, port, host_header) = if let Some(after_open) = authority.strip_prefix('[') {
            let close = after_open
                .find(']')
                .ok_or_else(|| format!("unterminated IPv6 literal in `{authority}`"))?;
            let host = &after_open[..close];
            if host.is_empty() || host.parse::<Ipv6Addr>().is_err() {
                return Err(format!("invalid IPv6 host literal `{host}`"));
            }
            let tail = &after_open[close + 1..];
            let port = if let Some(port_str) = tail.strip_prefix(':') {
                port_str
                    .parse::<u16>()
                    .map_err(|e| format!("invalid port `{port_str}`: {e}"))?
            } else if tail.is_empty() {
                80
            } else {
                return Err(format!("unexpected authority suffix `{tail}`"));
            };
            (host.to_owned(), port, format!("[{host}]:{port}"))
        } else if let Some((h, p)) = authority.rsplit_once(':') {
            if !is_valid_hostname(h) {
                return Err(format!("invalid host `{h}`"));
            }
            let port = p
                .parse::<u16>()
                .map_err(|e| format!("invalid port `{p}`: {e}"))?;
            (h.to_owned(), port, format!("{h}:{port}"))
        } else {
            if !is_valid_hostname(authority) {
                return Err(format!("invalid host `{authority}`"));
            }
            (authority.to_owned(), 80, format!("{authority}:80"))
        };

        if port == 0 {
            return Err("WebSocket URL port 0 is invalid".to_owned());
        }
        if contains_forbidden_http_byte(&host) || contains_forbidden_http_byte(&path) {
            return Err(
                "WebSocket URL contains forbidden control or whitespace characters".to_owned(),
            );
        }

        Ok(Self {
            host,
            port,
            path,
            host_header,
        })
    }

    /// Returns a `ToSocketAddrs` target string (`host:port` or `[ipv6]:port`).
    pub fn socket_addr_str(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }
}

/// Performs an RFC 6455 client HTTP/1.1 Upgrade handshake over `stream` using OS CSPRNG entropy.
pub fn client_handshake(stream: &mut TcpStream, url: &ParsedWsUrl) -> Result<(), String> {
    if contains_forbidden_http_byte(&url.host_header)
        || contains_forbidden_http_byte(&url.path)
        || !url.path.starts_with('/')
    {
        return Err("refusing WebSocket upgrade with invalid host or request target".to_owned());
    }
    let mut key_raw = [0u8; 16];
    fill_os_random(&mut key_raw)?;
    let key_b64 = base64_encode(&key_raw);
    let expected_accept = compute_accept_key(&key_b64);

    let req = format!(
        "GET {} HTTP/1.1\r\n\
         Host: {}\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Key: {}\r\n\
         Sec-WebSocket-Version: 13\r\n\r\n",
        url.path, url.host_header, key_b64
    );
    stream
        .write_all(req.as_bytes())
        .and_then(|()| stream.flush())
        .map_err(|e| format!("failed to write WebSocket upgrade request: {e}"))?;

    let header_bytes = read_http_headers(stream)
        .map_err(|e| format!("failed to read WebSocket upgrade response: {e}"))?;
    validate_upgrade_response(&header_bytes, &expected_accept)
}

/// Validates a raw HTTP/1.1 101 Switching Protocols response header block per RFC 6455 §4.1.
pub fn validate_upgrade_response(header_bytes: &[u8], expected_accept: &str) -> Result<(), String> {
    let header_text = std::str::from_utf8(header_bytes)
        .map_err(|_| "WebSocket upgrade response headers are not valid UTF-8".to_owned())?;
    let mut lines = header_text.split("\r\n");
    let status = lines
        .next()
        .ok_or_else(|| "empty WebSocket upgrade response".to_owned())?;
    let status_ok = status == "HTTP/1.1 101" || status.starts_with("HTTP/1.1 101 ");
    if !status_ok {
        return Err(format!("WebSocket server rejected upgrade: {status}"));
    }

    let mut has_upgrade_ws = false;
    let mut has_conn_upgrade = false;
    let mut accept_header: Option<&str> = None;
    for line in lines {
        if let Some((name, val)) = line.split_once(':') {
            let name = name.trim();
            let val = val.trim();
            if name.eq_ignore_ascii_case("upgrade") && val.eq_ignore_ascii_case("websocket") {
                has_upgrade_ws = true;
            } else if name.eq_ignore_ascii_case("connection")
                && val
                    .split(',')
                    .any(|tok| tok.trim().eq_ignore_ascii_case("upgrade"))
            {
                has_conn_upgrade = true;
            } else if name.eq_ignore_ascii_case("sec-websocket-accept") {
                accept_header = Some(val);
            }
        }
    }
    if !has_upgrade_ws {
        return Err("missing `Upgrade: websocket` header in 101 response".to_owned());
    }
    if !has_conn_upgrade {
        return Err("missing `Connection: Upgrade` header in 101 response".to_owned());
    }
    match accept_header {
        Some(actual) if actual == expected_accept => Ok(()),
        Some(actual) => Err(format!(
            "Sec-WebSocket-Accept mismatch: expected `{expected_accept}`, got `{actual}`"
        )),
        None => Err("missing Sec-WebSocket-Accept header in 101 response".to_owned()),
    }
}

/// Performs an RFC 6455 server HTTP/1.1 Upgrade handshake (used by mock `nv debug` servers).
pub fn server_handshake(stream: &mut TcpStream) -> Result<(), String> {
    let header_bytes = read_http_headers(stream)
        .map_err(|e| format!("failed to read client upgrade request: {e}"))?;
    let header_text = std::str::from_utf8(&header_bytes)
        .map_err(|_| "client upgrade headers are not valid UTF-8".to_owned())?;

    let mut client_key: Option<&str> = None;
    for line in header_text.split("\r\n").skip(1) {
        if let Some((name, val)) = line.split_once(':')
            && name.trim().eq_ignore_ascii_case("sec-websocket-key")
        {
            client_key = Some(val.trim());
        }
    }
    let key = client_key.ok_or_else(|| "missing Sec-WebSocket-Key header".to_owned())?;
    let accept = compute_accept_key(key);
    let resp = format!(
        "HTTP/1.1 101 Switching Protocols\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Accept: {accept}\r\n\r\n"
    );
    stream
        .write_all(resp.as_bytes())
        .and_then(|()| stream.flush())
        .map_err(|e| format!("failed to write 101 response: {e}"))
}

fn read_http_headers<R: Read>(reader: &mut R) -> io::Result<Vec<u8>> {
    const MAX_HEADER_BYTES: usize = 16 * 1024;
    let mut buf = Vec::with_capacity(256);
    let mut byte = [0u8; 1];
    while buf.len() < MAX_HEADER_BYTES {
        reader.read_exact(&mut byte)?;
        buf.push(byte[0]);
        if buf.ends_with(b"\r\n\r\n") {
            return Ok(buf);
        }
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        "HTTP upgrade headers exceeded 16 KiB",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ws_url_parser_validates_query_fragment_and_blocks_crlf_smuggling() {
        let u = ParsedWsUrl::parse("ws://127.0.0.1:4123/debug?a=1#frag").unwrap();
        assert_eq!(
            (u.host.as_str(), u.port, u.path.as_str()),
            ("127.0.0.1", 4123, "/debug?a=1")
        );

        let q = ParsedWsUrl::parse("ws://localhost:8080?token=xyz#top").unwrap();
        assert_eq!(
            (q.host.as_str(), q.port, q.path.as_str()),
            ("localhost", 8080, "/?token=xyz")
        );

        let v6 = ParsedWsUrl::parse("ws://[::1]:9000").unwrap();
        assert_eq!(
            (v6.host.as_str(), v6.port, v6.socket_addr_str().as_str()),
            ("::1", 9000, "[::1]:9000")
        );

        for bad in [
            "ws://127.0.0.1:4123/a\r\nX-Injected: 1",
            "ws://127.0.0.1:4123/a b",
            "ws://127.0.0.1:4123/\x7f",
            "ws://[]:8080",
            "ws://127.0.0.1:0/debug",
            "ws://user@127.0.0.1:4123/debug",
            "ws://bad_host:4123",
            "http://localhost:8080",
            "wss://example.com",
        ] {
            assert!(
                ParsedWsUrl::parse(bad).is_err(),
                "expected error for `{bad:?}`"
            );
        }
    }

    #[test]
    fn upgrade_response_validator_requires_exact_101_upgrade_and_connection_headers() {
        let accept = compute_accept_key("dGhlIHNhbXBsZSBub25jZQ==");
        let ok = format!(
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: keep-alive, Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
        );
        assert!(validate_upgrade_response(ok.as_bytes(), &accept).is_ok());

        let bad_ver = format!(
            "HTTP/1.0 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
        );
        assert!(validate_upgrade_response(bad_ver.as_bytes(), &accept).is_err());

        let missing_upgrade = format!(
            "HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
        );
        assert!(validate_upgrade_response(missing_upgrade.as_bytes(), &accept).is_err());
    }
}
