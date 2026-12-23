//! Desktop proxy settings through `org.freedesktop.portal.ProxyResolver`, which covers GNOME, KDE,
//! and PAC scripts, inside and outside sandboxes.
//!
//! One method call needs a small part of the D-Bus protocol, spoken here directly so that the
//! module does not depend on `libdbus`.

use std::io::{self, BufRead, Read, Write};

const MAX_MESSAGE_BYTES: usize = 1024 * 1024;
const METHOD_CALL: u8 = 1;
const METHOD_RETURN: u8 = 2;
const ERROR: u8 = 3;

/// Asks the desktop which proxies to use for `url`; `None` when there is nobody to ask.
#[cfg(target_os = "linux")]
pub(super) fn lookup(url: &str) -> Option<Vec<String>> {
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    // A resolver may have to download a PAC script first.
    const TIMEOUT: Duration = Duration::from_secs(5);
    let stream = connect(&std::env::var("DBUS_SESSION_BUS_ADDRESS").ok()?)?;
    let configure = |s: &UnixStream| {
        s.set_read_timeout(Some(TIMEOUT))?;
        s.set_write_timeout(Some(TIMEOUT))
    };
    configure(&stream).ok()?;
    let mut reader = io::BufReader::new(stream.try_clone().ok()?);
    let mut writer = stream;
    // SAFETY: `getuid` has no preconditions and cannot fail.
    let uid = unsafe { libc::getuid() };
    call_lookup(&mut reader, &mut writer, uid, url).ok()
}

#[cfg(target_os = "linux")]
fn connect(addresses: &str) -> Option<std::os::unix::net::UnixStream> {
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::net::{SocketAddr, UnixStream};

    addresses.split(';').find_map(|address| {
        address
            .strip_prefix("unix:")?
            .split(',')
            .find_map(|option| {
                let (key, value) = option.split_once('=')?;
                let value = super::percent_decode(value)?;
                match key {
                    "path" => UnixStream::connect(value).ok(),
                    "abstract" => {
                        let name = SocketAddr::from_abstract_name(value).ok()?;
                        UnixStream::connect_addr(&name).ok()
                    }
                    _ => None,
                }
            })
    })
}

fn call_lookup(
    reader: &mut impl BufRead,
    writer: &mut impl Write,
    uid: u32,
    url: &str,
) -> io::Result<Vec<String>> {
    let identity: String = uid
        .to_string()
        .bytes()
        .map(|digit| format!("{digit:02x}"))
        .collect();
    write!(writer, "\0AUTH EXTERNAL {identity}\r\n")?;
    let mut line = String::new();
    reader.by_ref().take(1024).read_line(&mut line)?;
    if !line.starts_with("OK") {
        return Err(io::Error::other("session bus refused authentication"));
    }
    writer.write_all(b"BEGIN\r\n")?;

    const BUS: &str = "org.freedesktop.DBus";
    writer.write_all(&encode_call(
        1,
        BUS,
        "/org/freedesktop/DBus",
        BUS,
        "Hello",
        None,
    ))?;
    await_reply(reader, 1)?;
    writer.write_all(&encode_call(
        2,
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.ProxyResolver",
        "Lookup",
        Some(url),
    ))?;
    decode_string_array(&await_reply(reader, 2)?)
        .ok_or_else(|| io::Error::other("malformed proxy resolver reply"))
}

fn pad(out: &mut Vec<u8>, alignment: usize) {
    out.resize(out.len().next_multiple_of(alignment), 0);
}

fn put_string(out: &mut Vec<u8>, value: &str) {
    pad(out, 4);
    out.extend_from_slice(&(value.len() as u32).to_le_bytes());
    out.extend_from_slice(value.as_bytes());
    out.push(0);
}

fn encode_call(
    serial: u32,
    destination: &str,
    path: &str,
    interface: &str,
    member: &str,
    argument: Option<&str>,
) -> Vec<u8> {
    let mut body = Vec::new();
    if let Some(argument) = argument {
        put_string(&mut body, argument);
    }
    let mut out = vec![b'l', METHOD_CALL, 0, 1];
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&serial.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    let fields_start = out.len();
    for (code, signature, value) in [
        (1, b'o', path),
        (2, b's', interface),
        (3, b's', member),
        (6, b's', destination),
    ] {
        pad(&mut out, 8);
        out.extend_from_slice(&[code, 1, signature, 0]);
        put_string(&mut out, value);
    }
    if argument.is_some() {
        pad(&mut out, 8);
        out.extend_from_slice(&[8, 1, b'g', 0, 1, b's', 0]);
    }
    let fields_len = (out.len() - fields_start) as u32;
    out[fields_start - 4..fields_start].copy_from_slice(&fields_len.to_le_bytes());
    pad(&mut out, 8);
    out.extend_from_slice(&body);
    out
}

/// Skips signals and other traffic until the reply to `serial`, returning its body.
fn await_reply(reader: &mut impl Read, serial: u32) -> io::Result<Vec<u8>> {
    loop {
        let mut head = [0u8; 16];
        reader.read_exact(&mut head)?;
        if head[0] != b'l' {
            // The bus daemon answers in the byte order of the machine, little-endian on every
            // Linux target supported here.
            return Err(io::Error::other("unexpected D-Bus byte order"));
        }
        let length = |at: usize| u32_at(&head, at).unwrap_or(0) as usize;
        let (body_len, fields_len) = (length(4), length(12));
        let fields_padded = fields_len.next_multiple_of(8);
        if fields_padded.saturating_add(body_len) > MAX_MESSAGE_BYTES {
            return Err(io::Error::other("oversized D-Bus message"));
        }
        let mut fields = vec![0u8; fields_padded];
        reader.read_exact(&mut fields)?;
        let mut body = vec![0u8; body_len];
        reader.read_exact(&mut body)?;
        if reply_serial(&fields[..fields_len]) != Some(serial) {
            continue;
        }
        match head[1] {
            METHOD_RETURN => return Ok(body),
            ERROR => return Err(io::Error::other("D-Bus call failed")),
            _ => {}
        }
    }
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    let raw = bytes.get(at..at.checked_add(4)?)?;
    raw.try_into().ok().map(u32::from_le_bytes)
}

fn reply_serial(fields: &[u8]) -> Option<u32> {
    let mut at = 0usize;
    while at < fields.len() {
        at = at.next_multiple_of(8);
        let code = *fields.get(at)?;
        let signature = *fields.get(at + 2)?;
        at += 4;
        match signature {
            b'u' => {
                if code == 5 {
                    return u32_at(fields, at);
                }
                at += 4;
            }
            b's' | b'o' => {
                at = at
                    .checked_add(u32_at(fields, at)? as usize)?
                    .checked_add(5)?
            }
            b'g' => at += usize::from(*fields.get(at)?) + 2,
            _ => return None,
        }
    }
    None
}

fn decode_string_array(body: &[u8]) -> Option<Vec<String>> {
    let end = (u32_at(body, 0)? as usize).checked_add(4)?;
    let body = body.get(..end)?;
    let mut out = Vec::new();
    let mut at = 4usize;
    while at < end {
        at = at.next_multiple_of(4);
        let start = at + 4;
        let stop = start.checked_add(u32_at(body, at)? as usize)?;
        out.push(String::from_utf8(body.get(start..stop)?.to_vec()).ok()?);
        at = stop + 1;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(kind: u8, reply_to: u32, body: &[u8]) -> Vec<u8> {
        let mut out = vec![b'l', kind, 0, 1];
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&7u32.to_le_bytes());
        // Sender before the reply serial, as the bus daemon sends them.
        let mut fields = vec![7, 1, b's', 0];
        put_string(&mut fields, "org.freedesktop.DBus");
        pad(&mut fields, 8);
        fields.extend_from_slice(&[5, 1, b'u', 0]);
        fields.extend_from_slice(&reply_to.to_le_bytes());
        out.extend_from_slice(&(fields.len() as u32).to_le_bytes());
        out.extend_from_slice(&fields);
        pad(&mut out, 8);
        out.extend_from_slice(body);
        out
    }

    fn string_array(values: &[&str]) -> Vec<u8> {
        let mut items = vec![0; 4];
        for value in values {
            put_string(&mut items, value);
        }
        let len = (items.len() - 4) as u32;
        items[..4].copy_from_slice(&len.to_le_bytes());
        items
    }

    fn run(reply: &[u8]) -> (io::Result<Vec<String>>, Vec<u8>) {
        let mut bus = b"OK 1234\r\n".to_vec();
        bus.extend(message(METHOD_RETURN, 1, &[]));
        bus.extend(message(4, 0, b"unrelated signal"));
        bus.extend_from_slice(reply);
        let mut sent = Vec::new();
        let result = call_lookup(&mut bus.as_slice(), &mut sent, 1000, "https://a.test/");
        (result, sent)
    }

    #[test]
    fn lookup_returns_the_resolver_answer() {
        let answer = ["http://proxy.test:8080", "direct://"];
        let (result, sent) = run(&message(METHOD_RETURN, 2, &string_array(&answer)));
        assert_eq!(result.expect("answer"), answer);
        assert!(sent.starts_with(b"\0AUTH EXTERNAL 31303030\r\nBEGIN\r\nl"));
        assert!(sent.ends_with(b"\x0f\0\0\0https://a.test/\0"));
    }

    #[test]
    fn failures_and_malformed_replies_are_errors() {
        assert!(run(&message(ERROR, 2, &[])).0.is_err());
        assert!(run(&[]).0.is_err());
        assert!(
            run(&message(METHOD_RETURN, 2, &[255, 255, 255, 255]))
                .0
                .is_err()
        );
        let mut truncated = string_array(&["http://proxy.test"]);
        truncated[4] = 200;
        assert!(run(&message(METHOD_RETURN, 2, &truncated)).0.is_err());
    }
}
