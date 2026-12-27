//! Tunnels through a proxy: HTTP `CONNECT` (RFC 9110 §9.3.6) and SOCKS5 (RFC 1928, RFC 1929).

use std::io::{Read, Write};
use std::net::IpAddr;

use crate::error::HttpError;
use crate::framing::{GuardedWriter, IoGuard, into_http_err, trim_crlf};
use crate::policy::{MAX_HEADER_LINE_BYTES, MAX_RESPONSE_HEADERS};
use crate::spec::HttpHeader;
use crate::url::ParsedUrl;

use super::{ProxyEndpoint, ProxyProtocol};

/// Encodes the value of a `Basic` `Proxy-Authorization` header.
pub(crate) fn basic_credentials(user: &str, password: &str) -> String {
    let mut out = String::from("Basic ");
    nativeview_codec::base64::encode_into(format!("{user}:{password}").as_bytes(), &mut out);
    out
}

/// Asks the proxy on `stream` to connect it to `target`; afterwards `stream` speaks to `target`.
pub(crate) fn open_tunnel<S: Read + Write>(
    stream: &mut S,
    proxy: &ProxyEndpoint,
    target: &ParsedUrl,
    guard: IoGuard<'_>,
) -> Result<Option<Vec<HttpHeader>>, HttpError> {
    match proxy.protocol {
        ProxyProtocol::Http => connect_http(stream, proxy, target, guard),
        ProxyProtocol::Socks5 => connect_socks5(stream, proxy, target, guard).map(|()| None),
    }
}

/// The error for a proxy that does not connect to the target.
pub(crate) fn refused(why: impl core::fmt::Display) -> HttpError {
    HttpError::Io(format!("proxy refused the connection: {why}"))
}

fn send<S: Write>(stream: &mut S, bytes: &[u8], guard: IoGuard<'_>) -> Result<(), HttpError> {
    let mut writer = GuardedWriter {
        inner: stream,
        guard,
    };
    writer.write_all(bytes).map_err(into_http_err)?;
    writer.flush().map_err(into_http_err)
}

fn receive<const N: usize, S: Read>(
    stream: &mut S,
    guard: IoGuard<'_>,
) -> Result<[u8; N], HttpError> {
    let mut out = [0u8; N];
    let mut filled = 0;
    while filled < N {
        match guard.read(stream, &mut out[filled..])? {
            0 => return Err(refused("closed during the handshake")),
            n => filled += n,
        }
    }
    Ok(out)
}

fn connect_http<S: Read + Write>(
    stream: &mut S,
    proxy: &ProxyEndpoint,
    target: &ParsedUrl,
    guard: IoGuard<'_>,
) -> Result<Option<Vec<HttpHeader>>, HttpError> {
    let mut challenges = Vec::new();
    let host = if target.host.contains(':') {
        format!("[{}]", target.host)
    } else {
        target.host.clone()
    };
    let authority = format!("{host}:{}", target.port);
    let mut request = format!("CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\n");
    if let Some((user, pass)) = &proxy.credentials {
        request.push_str("Proxy-Authorization: ");
        request.push_str(&basic_credentials(user, pass));
        request.push_str("\r\n");
    }
    request.push_str("\r\n");
    send(stream, request.as_bytes(), guard)?;

    // Read byte by byte: whatever follows the blank line already belongs to the target.
    let mut line = Vec::with_capacity(128);
    let mut status = None;
    for _ in 0..=MAX_RESPONSE_HEADERS {
        line.clear();
        while line.last() != Some(&b'\n') {
            let [byte] = receive::<1, _>(stream, guard)?;
            line.push(byte);
            if line.len() > MAX_HEADER_LINE_BYTES {
                return Err(refused("oversized response"));
            }
        }
        // Only an entirely empty line ends the head; anything after it belongs to the target.
        let text = String::from_utf8_lossy(trim_crlf(&line));
        match status {
            None => {
                let code = text
                    .strip_prefix("HTTP/1.")
                    .and_then(|rest| rest.split_whitespace().nth(1))
                    .filter(|code| code.len() == 3)
                    .and_then(|code| code.parse::<u16>().ok())
                    .ok_or_else(|| refused("malformed response"))?;
                status = Some(code);
            }
            Some(200..=299) if text.is_empty() => return Ok(None),
            Some(407) if text.is_empty() => return Ok(Some(challenges)),
            Some(407) => {
                if let Some((name, value)) = text.split_once(':')
                    && name.eq_ignore_ascii_case("proxy-authenticate")
                {
                    challenges.push(HttpHeader {
                        name: name.into(),
                        value: value.trim().into(),
                    });
                }
            }
            Some(code) if text.is_empty() => {
                return Err(refused(format_args!("HTTP {code}")));
            }
            Some(_) => {}
        }
    }
    Err(refused("too many response headers"))
}

fn connect_socks5<S: Read + Write>(
    stream: &mut S,
    proxy: &ProxyEndpoint,
    target: &ParsedUrl,
    guard: IoGuard<'_>,
) -> Result<(), HttpError> {
    const NO_AUTH: u8 = 0;
    const PASSWORD: u8 = 2;
    let greeting: &[u8] = if proxy.credentials.is_some() {
        &[5, 2, NO_AUTH, PASSWORD]
    } else {
        &[5, 1, NO_AUTH]
    };
    send(stream, greeting, guard)?;
    match (receive::<2, _>(stream, guard)?, &proxy.credentials) {
        ([5, NO_AUTH], _) => {}
        ([5, PASSWORD], Some((user, pass))) => {
            let mut request = vec![1];
            for field in [user, pass] {
                request.push(u8::try_from(field.len()).map_err(|_| refused("credentials"))?);
                request.extend_from_slice(field.as_bytes());
            }
            send(stream, &request, guard)?;
            if receive::<2, _>(stream, guard)?[1] != 0 {
                return Err(refused("wrong user name or password"));
            }
        }
        ([5, _], _) => return Err(refused("no acceptable authentication method")),
        _ => return Err(refused("not a SOCKS5 proxy")),
    }

    let mut request = vec![5, 1, 0];
    match target.host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => {
            request.push(1);
            request.extend_from_slice(&ip.octets());
        }
        Ok(IpAddr::V6(ip)) => {
            request.push(4);
            request.extend_from_slice(&ip.octets());
        }
        // The proxy resolves names, so lookups do not leak around it.
        Err(_) => {
            request.push(3);
            request.push(u8::try_from(target.host.len()).map_err(|_| refused("host too long"))?);
            request.extend_from_slice(target.host.as_bytes());
        }
    }
    request.extend_from_slice(&target.port.to_be_bytes());
    send(stream, &request, guard)?;

    let [version, reply, _, address_type] = receive::<4, _>(stream, guard)?;
    if version != 5 {
        return Err(refused("not a SOCKS5 proxy"));
    }
    if reply != 0 {
        let why = match reply {
            2 => "not allowed by its rules",
            3 => "network unreachable",
            4 => "host unreachable",
            5 => "connection refused by the target",
            6 => "timed out",
            _ => "general failure",
        };
        return Err(refused(why));
    }
    let bound_address_len = match address_type {
        1 => 4,
        4 => 16,
        3 => usize::from(receive::<1, _>(stream, guard)?[0]),
        _ => return Err(refused("malformed response")),
    };
    for _ in 0..bound_address_len + 2 {
        receive::<1, _>(stream, guard)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::basic_credentials;

    #[test]
    fn basic_credentials_pad_like_rfc_4648() {
        assert_eq!(
            basic_credentials("Aladdin", "open sesame"),
            "Basic QWxhZGRpbjpvcGVuIHNlc2FtZQ=="
        );
        assert_eq!(basic_credentials("a", "b"), "Basic YTpi");
        assert_eq!(basic_credentials("a", "bc"), "Basic YTpiYw==");
        assert_eq!(basic_credentials("a", "bcd"), "Basic YTpiY2Q=");
    }
}
