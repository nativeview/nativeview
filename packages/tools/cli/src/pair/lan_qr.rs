//! LAN IPv4 discovery and the QR code a phone scans from the terminal to pair (an
//! `nv://pair?host=<lan>&quic=...&wss=...&token=...&w=...&h=...&cert_hash=<64hex>` URI).

use std::net::{Ipv4Addr, UdpSocket};

use nativeview_ui::{QrErrorCorrection, QrMatrix};

/// Returns `true` when `host` is a wildcard bind address (`0.0.0.0`, `::`, or `[::]`).
pub(crate) fn is_wildcard_host(host: &str) -> bool {
    matches!(host.trim(), "0.0.0.0" | "::" | "[::]")
}

/// Detects the machine's primary routable LAN IPv4 address without sending any network packets.
///
/// Uses a non-blocking UDP `connect` to a public route probe (`1.1.1.1:80`) so the OS routing table
/// selects the outbound interface, then reads `local_addr()`. Filters out loopback, unspecified,
/// and link-local (`169.254.0.0/16`) addresses.
pub(crate) fn detect_lan_ipv4() -> Option<Ipv4Addr> {
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("1.1.1.1:80").ok()?;
    match sock.local_addr().ok()? {
        std::net::SocketAddr::V4(v4) => {
            let ip = *v4.ip();
            if ip.is_loopback() || ip.is_unspecified() || ip.is_link_local() {
                None
            } else {
                Some(ip)
            }
        }
        std::net::SocketAddr::V6(_) => None,
    }
}

/// Resolves the host IP/name that a physical device on the same LAN should connect to.
///
/// - Wildcard bind (`0.0.0.0` / `::`) -> detected LAN IPv4 (when available)
/// - Explicit non-loopback host -> returned verbatim
/// - Explicit loopback (`127.0.0.1` / `localhost` / `::1`) -> `None` (unreachable from phone)
pub(crate) fn resolve_lan_host(bind_host: &str) -> Option<String> {
    let trimmed = bind_host.trim();
    if is_wildcard_host(trimmed) {
        return detect_lan_ipv4().map(|ip| ip.to_string());
    }
    if matches!(trimmed, "127.0.0.1" | "localhost" | "::1" | "[::1]") {
        return None;
    }
    Some(trimmed.to_owned())
}

/// Largest QR version a terminal shows: 65 modules and a margin fit 80 columns.
const MAX_TERMINAL_QR_VERSION: u8 = 12;

/// `text` as a QR code of Unicode half blocks with a 2-module quiet zone, or `None` if it does not
/// fit [`MAX_TERMINAL_QR_VERSION`].
///
/// Light modules are `'█'` and dark ones `' '`, so a dark terminal shows a standard black-on-white
/// code (a light terminal shows it inverted, which the iOS camera reads as well).
pub(crate) fn render_qr_terminal(text: &str, indent: &str) -> Option<String> {
    const QUIET: usize = 2;
    let qr = QrMatrix::encode_text(text, QrErrorCorrection::Low)
        .ok()
        .filter(|qr| qr.version() <= MAX_TERMINAL_QR_VERSION)?;
    let total = qr.view_size(QUIET);
    // Coordinates outside of the code, and so the quiet zone, are light.
    let is_light = |x: usize, y: usize| !qr.is_dark(x.wrapping_sub(QUIET), y.wrapping_sub(QUIET));
    let mut out = String::new();
    for y in (0..total).step_by(2) {
        out.push_str(indent);
        for x in 0..total {
            out.push(match (is_light(x, y), is_light(x, y + 1)) {
                (true, true) => '█',
                (true, false) => '▀',
                (false, true) => '▄',
                (false, false) => ' ',
            });
        }
        out.push('\n');
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pair::format::format_pair_banner_with_lan;
    use std::net::SocketAddr;
    use std::path::Path;

    /// The modules of a rendered code without its indent and quiet zone, `true` = dark.
    fn modules(rendered: &str, indent: &str) -> Vec<Vec<bool>> {
        let mut rows = Vec::new();
        for line in rendered.lines() {
            let cells: Vec<char> = line.strip_prefix(indent).expect("indent").chars().collect();
            rows.push(cells.iter().map(|c| matches!(c, ' ' | '▄')).collect::<Vec<_>>());
            rows.push(cells.iter().map(|c| matches!(c, ' ' | '▀')).collect::<Vec<_>>());
        }
        let n = rows[0].len() - 4;
        rows[2..2 + n].iter().map(|row| row[2..2 + n].to_vec()).collect()
    }

    #[test]
    fn the_terminal_shows_the_code_of_a_pair_uri_with_its_quiet_zone() {
        let uri = "nv://pair?host=192.168.1.42&quic=8091&wss=8092&token=nv_0123456789abcdef&w=393&h=852&cert_hash=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let rendered = render_qr_terminal(uri, "  ").expect("a pair URI fits");
        let qr = QrMatrix::encode_text(uri, QrErrorCorrection::Low).unwrap();
        let shown = modules(&rendered, "  ");
        assert_eq!(shown.len(), qr.size());
        for (y, row) in shown.iter().enumerate() {
            for (x, &dark) in row.iter().enumerate() {
                assert_eq!(dark, qr.is_dark(x, y), "module {x},{y}");
            }
        }
        let first = rendered.lines().next().unwrap();
        assert_eq!(first, format!("  {}", "█".repeat(qr.size() + 4)), "quiet zone");
    }

    #[test]
    fn a_text_too_long_for_a_terminal_shows_no_code() {
        // 367 bytes are what version 12 holds at level L.
        assert!(render_qr_terminal(&"a".repeat(367), "").is_some());
        assert!(render_qr_terminal(&"a".repeat(368), "").is_none());
        assert!(render_qr_terminal(&"a".repeat(4000), "").is_none());
    }

    #[test]
    fn lan_host_resolution_and_banner_include_lan_uri_and_qr() {
        assert!(is_wildcard_host("0.0.0.0"));
        assert!(is_wildcard_host("::"));
        assert_eq!(resolve_lan_host("127.0.0.1"), None);
        assert_eq!(resolve_lan_host("localhost"), None);
        assert_eq!(resolve_lan_host("192.168.1.50").as_deref(), Some("192.168.1.50"));

        let fake_hash = [0xABu8; 32];
        let fake_hex = "ab".repeat(32);
        let quic: SocketAddr = "0.0.0.0:8091".parse().unwrap();
        let wss: SocketAddr = "0.0.0.0:8092".parse().unwrap();
        let banner = format_pair_banner_with_lan(
            Path::new("target/debug/libapp.dylib"),
            "0.0.0.0",
            Some("192.168.1.42"),
            quic,
            wss,
            "tok123",
            &fake_hash,
            &fake_hex,
            393.0,
            852.0,
        );
        assert!(banner.contains("lan_uri:   nv://pair?host=192.168.1.42&quic=8091&wss=8092&token=tok123"));
        assert!(banner.contains("qr (scan on iPhone Camera"));
        assert!(banner.contains('█'));
    }
}
