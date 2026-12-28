//! Parse exactly one request. Never tunnel a second plaintext request, an ambiguous
//! authority, or a request body. Peek before consuming to leave pipelined TLS intact.
use std::io::{self, Read};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use nativeview_http::{
    MAX_URL_BYTES, ParsedUrl, parse_url, validate_header_name, validate_header_value,
};

pub(super) fn read_head(mut stream: &TcpStream) -> io::Result<String> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut head = Vec::new();
    let mut buf = [0; 4096];
    while head.len() < 32768 {
        let wait = deadline
            .checked_duration_since(Instant::now())
            .ok_or(io::ErrorKind::TimedOut)?;
        stream.set_read_timeout(Some(wait))?;
        let n = match stream.peek(&mut buf) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            result => result?,
        };
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let start = head.len();
        head.extend_from_slice(&buf[..n]);
        let offset = start.saturating_sub(3);
        if let Some(end) = head[offset..].windows(4).position(|w| w == b"\r\n\r\n") {
            let end = offset + end;
            stream.read_exact(&mut buf[..end + 4 - start])?;
            head.truncate(end);
            return String::from_utf8(head).map_err(|_| io::ErrorKind::InvalidData.into());
        }
        stream.read_exact(&mut buf[..n])?;
    }
    Err(io::ErrorKind::InvalidData.into())
}

pub(super) struct Request<'a> {
    pub method: &'a str,
    pub target: &'a str,
    pub host: &'a str,
    pub auth: Option<&'a str>,
    pub range: Option<&'a str>,
}

impl<'a> Request<'a> {
    pub fn parse(head: &'a str) -> Option<Self> {
        let mut lines = head.split("\r\n");
        let mut words = lines.next()?.split(' ');
        let method = words.next()?;
        let target = words.next()?;
        if !matches!(words.next()?, "HTTP/1.1" | "HTTP/1.0") || words.next().is_some() {
            return None;
        }
        let (mut host, mut auth, mut range) = (None, None, None);
        for line in lines {
            let (name, value) = line.split_once(':')?;
            validate_header_name(name).ok()?;
            validate_header_value(value).ok()?;
            let value = value.trim_matches([' ', '\t']);
            let slot = if name.eq_ignore_ascii_case("Host") {
                &mut host
            } else if name.eq_ignore_ascii_case("Proxy-Authorization") {
                &mut auth
            } else if name.eq_ignore_ascii_case("Range") {
                &mut range
            } else if name.eq_ignore_ascii_case("Transfer-Encoding")
                || (name.eq_ignore_ascii_case("Content-Length") && value != "0")
            {
                return None;
            } else {
                continue;
            };
            if slot.replace(value).is_some() {
                return None;
            }
        }
        Some(Self {
            method,
            target,
            host: host?,
            auth,
            range,
        })
    }

    pub fn authority(&self) -> Option<ParsedUrl> {
        let (_, port) = self.target.rsplit_once(':')?;
        let port = port.parse::<u16>().ok()?;
        if self.target.contains(['/', '?', '#'])
            || !self.target.eq_ignore_ascii_case(self.host)
            || port == 0
            || bad_port(port)
        {
            return None;
        }
        parse_url(&format!("https://{}", self.target), MAX_URL_BYTES as usize).ok()
    }
}

/// Fetch's "bad port" list: a browser never connects to these, so neither does a guest.
pub(super) fn bad_port(port: u16) -> bool {
    const BAD: &[u16] = &[
        0, 1, 7, 9, 11, 13, 15, 17, 19, 20, 21, 22, 23, 25, 37, 42, 43, 53, 69, 77, 79, 87, 95,
        101, 102, 103, 104, 109, 110, 111, 113, 115, 117, 119, 123, 135, 137, 139, 143, 161, 179,
        389, 427, 465, 512, 513, 514, 515, 526, 530, 531, 532, 540, 548, 554, 556, 563, 587, 601,
        636, 989, 990, 993, 995, 1719, 1720, 1723, 2049, 3659, 4045, 4190, 5060, 5061, 6000,
        6566, 6665, 6666, 6667, 6668, 6669, 6679, 6697, 10080,
    ];
    BAD.binary_search(&port).is_ok()
}
