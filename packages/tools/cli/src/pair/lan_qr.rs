//! Zero-dependency LAN IPv4 discovery and ISO/IEC 18004 QR code renderer for physical mobile pairing.
//!
//! Supports QR Versions 1–12 at ECC Level L (Byte mode, up to 367 UTF-8 bytes — comfortably covering
//! canonical `nv://pair?host=<lan>&quic=...&wss=...&token=...&w=...&h=...&cert_hash=<64hex>` URIs)
//! and renders compact Unicode half-block matrices scannable directly by the iPhone Camera app.

use std::net::{Ipv4Addr, UdpSocket};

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

#[derive(Clone, Copy)]
struct VersionSpec {
    version: usize,
    ec_per_block: usize,
    group1_blocks: usize,
    group1_data: usize,
    group2_blocks: usize,
    group2_data: usize,
    align: &'static [usize],
}

impl VersionSpec {
    const fn size(self) -> usize {
        17 + 4 * self.version
    }

    const fn total_data_codewords(self) -> usize {
        self.group1_blocks * self.group1_data + self.group2_blocks * self.group2_data
    }

    const fn byte_count_bits(self) -> usize {
        if self.version <= 9 { 8 } else { 16 }
    }

    const fn max_byte_payload(self) -> usize {
        (self.total_data_codewords() * 8 - 4 - self.byte_count_bits()) / 8
    }
}

// ISO/IEC 18004 Table 9 (ECC Level L) + Annex E alignment centers for Versions 1..=12.
const VERSION_SPECS: &[VersionSpec] = &[
    VersionSpec { version: 1, ec_per_block: 7, group1_blocks: 1, group1_data: 19, group2_blocks: 0, group2_data: 0, align: &[] },
    VersionSpec { version: 2, ec_per_block: 10, group1_blocks: 1, group1_data: 34, group2_blocks: 0, group2_data: 0, align: &[6, 18] },
    VersionSpec { version: 3, ec_per_block: 15, group1_blocks: 1, group1_data: 55, group2_blocks: 0, group2_data: 0, align: &[6, 22] },
    VersionSpec { version: 4, ec_per_block: 20, group1_blocks: 1, group1_data: 80, group2_blocks: 0, group2_data: 0, align: &[6, 26] },
    VersionSpec { version: 5, ec_per_block: 26, group1_blocks: 1, group1_data: 108, group2_blocks: 0, group2_data: 0, align: &[6, 30] },
    VersionSpec { version: 6, ec_per_block: 18, group1_blocks: 2, group1_data: 68, group2_blocks: 0, group2_data: 0, align: &[6, 34] },
    VersionSpec { version: 7, ec_per_block: 20, group1_blocks: 2, group1_data: 78, group2_blocks: 0, group2_data: 0, align: &[6, 22, 38] },
    VersionSpec { version: 8, ec_per_block: 24, group1_blocks: 2, group1_data: 97, group2_blocks: 0, group2_data: 0, align: &[6, 24, 42] },
    VersionSpec { version: 9, ec_per_block: 30, group1_blocks: 2, group1_data: 116, group2_blocks: 0, group2_data: 0, align: &[6, 26, 46] },
    VersionSpec { version: 10, ec_per_block: 18, group1_blocks: 2, group1_data: 68, group2_blocks: 2, group2_data: 69, align: &[6, 28, 50] },
    VersionSpec { version: 11, ec_per_block: 20, group1_blocks: 4, group1_data: 81, group2_blocks: 0, group2_data: 0, align: &[6, 30, 54] },
    VersionSpec { version: 12, ec_per_block: 24, group1_blocks: 2, group1_data: 92, group2_blocks: 2, group2_data: 93, align: &[6, 32, 58] },
];

/// Encoded QR code matrix (`true` = dark module, `false` = light module).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct QrMatrix {
    pub(crate) version: usize,
    pub(crate) size: usize,
    pub(crate) modules: Vec<bool>,
}

impl QrMatrix {
    /// Encodes `payload` bytes in QR Byte mode at ECC Level L (Versions 1–12).
    pub(crate) fn encode_bytes(payload: &[u8]) -> Option<Self> {
        let spec = VERSION_SPECS
            .iter()
            .copied()
            .find(|s| payload.len() <= s.max_byte_payload())?;
        let codewords = build_interleaved_codewords(payload, spec);

        let n = spec.size();
        let mut is_func = vec![false; n * n];
        let mut base = vec![false; n * n];
        place_function_patterns(&mut base, &mut is_func, spec);
        place_codewords(&mut base, &is_func, n, &codewords);

        let mut best_mask = 0u8;
        let mut best_score = u32::MAX;
        let mut best_modules = Vec::new();
        for mask in 0u8..8 {
            let mut cand = base.clone();
            apply_mask(&mut cand, &is_func, n, mask);
            write_format_bits(&mut cand, n, mask);
            if spec.version >= 7 {
                write_version_bits(&mut cand, n, spec.version);
            }
            let score = penalty_score(&cand, n);
            if score < best_score {
                best_score = score;
                best_mask = mask;
                best_modules = cand;
            }
        }
        let _ = best_mask;
        Some(Self { version: spec.version, size: n, modules: best_modules })
    }

    #[inline]
    pub(crate) fn get(&self, r: usize, c: usize) -> bool {
        self.modules[r * self.size + c]
    }

    /// Renders a compact Unicode half-block terminal QR code with a 2-module quiet zone.
    ///
    /// Uses `'█'` for light modules and `' '` for dark modules so dark terminals display standard
    /// black-on-white QR codes (and light terminals display inverted white-on-black, also decoded
    /// natively by iOS Camera).
    pub(crate) fn render_terminal(&self, indent: &str) -> String {
        let quiet: isize = 2;
        let total = self.size as isize + quiet * 2;
        let is_light = |r: isize, c: isize| -> bool {
            let mr = r - quiet;
            let mc = c - quiet;
            if mr < 0 || mc < 0 || mr >= self.size as isize || mc >= self.size as isize {
                true
            } else {
                !self.get(mr as usize, mc as usize)
            }
        };

        let mut out = String::new();
        let mut r = 0isize;
        while r < total {
            out.push_str(indent);
            for c in 0..total {
                let top_light = is_light(r, c);
                let bot_light = if r + 1 < total { is_light(r + 1, c) } else { true };
                let ch = match (top_light, bot_light) {
                    (true, true) => '█',
                    (true, false) => '▀',
                    (false, true) => '▄',
                    (false, false) => ' ',
                };
                out.push(ch);
            }
            out.push('\n');
            r += 2;
        }
        out
    }
}

/// Convenience helper returning a terminal-ready QR string for `text` (or `None` if > 367 bytes).
pub(crate) fn render_qr_terminal(text: &str, indent: &str) -> Option<String> {
    QrMatrix::encode_bytes(text.as_bytes()).map(|m| m.render_terminal(indent))
}

fn push_bits(buf: &mut Vec<u8>, bit_len: &mut usize, val: u32, width: usize) {
    for i in (0..width).rev() {
        let bit = ((val >> i) & 1) as u8;
        let byte_idx = *bit_len / 8;
        let bit_pos = 7 - (*bit_len % 8);
        if byte_idx == buf.len() {
            buf.push(0);
        }
        buf[byte_idx] |= bit << bit_pos;
        *bit_len += 1;
    }
}

fn gf_mul(mut a: u8, mut b: u8) -> u8 {
    let mut acc = 0u8;
    for _ in 0..8 {
        if (b & 1) != 0 {
            acc ^= a;
        }
        let hi = a & 0x80;
        a <<= 1;
        if hi != 0 {
            a ^= 0x1D;
        }
        b >>= 1;
    }
    acc
}

fn rs_generator(degree: usize) -> Vec<u8> {
    let mut poly = vec![0u8; degree];
    poly[degree - 1] = 1;
    let mut root = 1u8;
    for _ in 0..degree {
        for j in 0..degree {
            let next = if j + 1 < degree { poly[j + 1] } else { 0 };
            poly[j] = gf_mul(poly[j], root) ^ next;
        }
        root = gf_mul(root, 2);
    }
    poly
}

fn rs_remainder(data: &[u8], poly: &[u8]) -> Vec<u8> {
    let mut rem = vec![0u8; poly.len()];
    for &b in data {
        let factor = b ^ rem[0];
        rem.copy_within(1.., 0);
        *rem.last_mut().expect("non-empty RS generator") = 0;
        for (r, &g) in rem.iter_mut().zip(poly.iter()) {
            *r ^= gf_mul(g, factor);
        }
    }
    rem
}

fn build_interleaved_codewords(payload: &[u8], spec: VersionSpec) -> Vec<u8> {
    let total_data = spec.total_data_codewords();
    let mut data = Vec::with_capacity(total_data);
    let mut bit_len = 0usize;
    push_bits(&mut data, &mut bit_len, 0b0100, 4); // Byte mode
    push_bits(&mut data, &mut bit_len, payload.len() as u32, spec.byte_count_bits());
    for &b in payload {
        push_bits(&mut data, &mut bit_len, u32::from(b), 8);
    }
    let cap_bits = total_data * 8;
    let term_bits = (cap_bits - bit_len).min(4);
    push_bits(&mut data, &mut bit_len, 0, term_bits);
    let pad_zero = (8 - (bit_len % 8)) % 8;
    push_bits(&mut data, &mut bit_len, 0, pad_zero);
    let mut pad_toggle = false;
    while data.len() < total_data {
        data.push(if pad_toggle { 0x11 } else { 0xEC });
        pad_toggle = !pad_toggle;
    }

    let poly = rs_generator(spec.ec_per_block);
    let mut data_blocks: Vec<&[u8]> = Vec::with_capacity(spec.group1_blocks + spec.group2_blocks);
    let mut ec_blocks: Vec<Vec<u8>> = Vec::with_capacity(spec.group1_blocks + spec.group2_blocks);
    let mut offset = 0usize;
    for _ in 0..spec.group1_blocks {
        let blk = &data[offset..offset + spec.group1_data];
        offset += spec.group1_data;
        ec_blocks.push(rs_remainder(blk, &poly));
        data_blocks.push(blk);
    }
    for _ in 0..spec.group2_blocks {
        let blk = &data[offset..offset + spec.group2_data];
        offset += spec.group2_data;
        ec_blocks.push(rs_remainder(blk, &poly));
        data_blocks.push(blk);
    }

    let max_data_len = spec.group1_data.max(spec.group2_data);
    let mut out = Vec::with_capacity(total_data + ec_blocks.len() * spec.ec_per_block);
    for i in 0..max_data_len {
        for blk in &data_blocks {
            if i < blk.len() {
                out.push(blk[i]);
            }
        }
    }
    for i in 0..spec.ec_per_block {
        for ec in &ec_blocks {
            out.push(ec[i]);
        }
    }
    out
}

fn set_func(modules: &mut [bool], is_func: &mut [bool], n: usize, r: usize, c: usize, dark: bool) {
    let idx = r * n + c;
    modules[idx] = dark;
    is_func[idx] = true;
}

fn place_finder(modules: &mut [bool], is_func: &mut [bool], n: usize, top: usize, left: usize) {
    for dr in -1isize..=7 {
        for dc in -1isize..=7 {
            let r = top as isize + dr;
            let c = left as isize + dc;
            if r < 0 || c < 0 || r >= n as isize || c >= n as isize {
                continue;
            }
            let in_box = (0..=6).contains(&dr) && (0..=6).contains(&dc);
            let dark = in_box
                && (dr == 0
                    || dr == 6
                    || dc == 0
                    || dc == 6
                    || ((2..=4).contains(&dr) && (2..=4).contains(&dc)));
            set_func(modules, is_func, n, r as usize, c as usize, dark);
        }
    }
}

fn place_alignment(modules: &mut [bool], is_func: &mut [bool], n: usize, cr: usize, cc: usize) {
    for dr in -2isize..=2 {
        for dc in -2isize..=2 {
            let dist = dr.abs().max(dc.abs());
            let dark = dist != 1;
            set_func(modules, is_func, n, (cr as isize + dr) as usize, (cc as isize + dc) as usize, dark);
        }
    }
}

fn place_function_patterns(modules: &mut [bool], is_func: &mut [bool], spec: VersionSpec) {
    let n = spec.size();
    // Timing patterns
    for i in 0..n {
        set_func(modules, is_func, n, 6, i, i % 2 == 0);
        set_func(modules, is_func, n, i, 6, i % 2 == 0);
    }
    // Finder patterns + separators
    place_finder(modules, is_func, n, 0, 0);
    place_finder(modules, is_func, n, 0, n - 7);
    place_finder(modules, is_func, n, n - 7, 0);
    // Alignment patterns
    let last = spec.align.len().saturating_sub(1);
    for (ri, &cr) in spec.align.iter().enumerate() {
        for (ci, &cc) in spec.align.iter().enumerate() {
            if (ri == 0 && ci == 0) || (ri == 0 && ci == last) || (ri == last && ci == 0) {
                continue;
            }
            place_alignment(modules, is_func, n, cr, cc);
        }
    }
    // Reserve format areas + dark module
    for i in 0..=8 {
        if i != 6 {
            is_func[8 * n + i] = true;
            is_func[i * n + 8] = true;
        }
    }
    for i in 0..8 {
        is_func[8 * n + (n - 1 - i)] = true;
    }
    for i in 0..7 {
        is_func[(n - 1 - i) * n + 8] = true;
    }
    set_func(modules, is_func, n, n - 8, 8, true);
    // Reserve version info areas (v >= 7)
    if spec.version >= 7 {
        for i in 0..6 {
            for j in 0..3 {
                is_func[(n - 11 + j) * n + i] = true;
                is_func[i * n + (n - 11 + j)] = true;
            }
        }
    }
}

fn place_codewords(modules: &mut [bool], is_func: &[bool], n: usize, codewords: &[u8]) {
    let mut bit_idx = 0usize;
    let total_bits = codewords.len() * 8;
    let mut right = n as isize - 1;
    let mut upward = true;
    while right >= 1 {
        if right == 6 {
            right -= 1;
        }
        for step in 0..n {
            let r = if upward { n - 1 - step } else { step };
            for dx in 0..2 {
                let c = (right - dx) as usize;
                let idx = r * n + c;
                if !is_func[idx] {
                    let dark = if bit_idx < total_bits {
                        ((codewords[bit_idx / 8] >> (7 - (bit_idx % 8))) & 1) != 0
                    } else {
                        false
                    };
                    modules[idx] = dark;
                    bit_idx += 1;
                }
            }
        }
        upward = !upward;
        right -= 2;
    }
}

fn apply_mask(modules: &mut [bool], is_func: &[bool], n: usize, mask: u8) {
    for r in 0..n {
        for c in 0..n {
            let idx = r * n + c;
            if is_func[idx] {
                continue;
            }
            let invert = match mask {
                0 => (r + c) % 2 == 0,
                1 => r % 2 == 0,
                2 => c % 3 == 0,
                3 => (r + c) % 3 == 0,
                4 => (r / 2 + c / 3) % 2 == 0,
                5 => (r * c) % 2 + (r * c) % 3 == 0,
                6 => ((r * c) % 2 + (r * c) % 3) % 2 == 0,
                7 => ((r + c) % 2 + (r * c) % 3) % 2 == 0,
                _ => false,
            };
            if invert {
                modules[idx] = !modules[idx];
            }
        }
    }
}

pub(crate) fn compute_format_bits_l(mask: u8) -> u16 {
    // ECC Level L format indicator = 0b01
    let data = ((0b01u16) << 3) | u16::from(mask & 7);
    let mut rem = data << 10;
    for i in (0..5).rev() {
        if (rem & (1 << (i + 10))) != 0 {
            rem ^= 0x537 << i;
        }
    }
    ((data << 10) | rem) ^ 0x5412
}

pub(crate) fn compute_version_bits(version: usize) -> u32 {
    let data = version as u32;
    let mut rem = data << 12;
    for i in (0..6).rev() {
        if (rem & (1 << (i + 12))) != 0 {
            rem ^= 0x1F25 << i;
        }
    }
    (data << 12) | rem
}

fn write_format_bits(modules: &mut [bool], n: usize, mask: u8) {
    let bits = compute_format_bits_l(mask);
    // Top-left around finder (bits 0..14)
    for i in 0..6 {
        modules[i * n + 8] = ((bits >> i) & 1) != 0;
    }
    modules[7 * n + 8] = ((bits >> 6) & 1) != 0;
    modules[8 * n + 8] = ((bits >> 7) & 1) != 0;
    modules[8 * n + 7] = ((bits >> 8) & 1) != 0;
    for i in 9..15 {
        modules[8 * n + (14 - i)] = ((bits >> i) & 1) != 0;
    }
    // Second copy: top-right (bits 0..7) + bottom-left (bits 8..14)
    for i in 0..8 {
        modules[8 * n + (n - 1 - i)] = ((bits >> i) & 1) != 0;
    }
    for i in 8..15 {
        modules[(n - 15 + i) * n + 8] = ((bits >> i) & 1) != 0;
    }
    modules[(n - 8) * n + 8] = true;
}

fn write_version_bits(modules: &mut [bool], n: usize, version: usize) {
    let bits = compute_version_bits(version);
    for i in 0..18 {
        let dark = ((bits >> i) & 1) != 0;
        let a = n - 11 + (i % 3);
        let b = i / 3;
        modules[a * n + b] = dark;
        modules[b * n + a] = dark;
    }
}

fn penalty_score(modules: &[bool], n: usize) -> u32 {
    let mut score = 0u32;
    // Rule 1: adjacent runs >= 5
    for r in 0..n {
        let mut run_color = modules[r * n];
        let mut run_len = 1u32;
        for c in 1..n {
            if modules[r * n + c] == run_color {
                run_len += 1;
                if run_len == 5 {
                    score += 3;
                } else if run_len > 5 {
                    score += 1;
                }
            } else {
                run_color = modules[r * n + c];
                run_len = 1;
            }
        }
    }
    for c in 0..n {
        let mut run_color = modules[c];
        let mut run_len = 1u32;
        for r in 1..n {
            if modules[r * n + c] == run_color {
                run_len += 1;
                if run_len == 5 {
                    score += 3;
                } else if run_len > 5 {
                    score += 1;
                }
            } else {
                run_color = modules[r * n + c];
                run_len = 1;
            }
        }
    }
    // Rule 2: 2x2 same-color blocks
    for r in 0..n - 1 {
        for c in 0..n - 1 {
            let v = modules[r * n + c];
            if modules[r * n + c + 1] == v
                && modules[(r + 1) * n + c] == v
                && modules[(r + 1) * n + c + 1] == v
            {
                score += 3;
            }
        }
    }
    // Rule 4: dark ratio balance
    let dark = modules.iter().filter(|&&m| m).count() as i32;
    let total = (n * n) as i32;
    let k = ((dark * 20 - total * 10).abs() + total - 1) / total - 1;
    score += (k.max(0) as u32) * 10;
    score
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pair::format::format_pair_banner_with_lan;
    use std::net::SocketAddr;
    use std::path::Path;

    #[test]
    fn qr_format_and_version_bch_match_iso_18004_vectors() {
        // ISO/IEC 18004 Annex C Table C.1: Level L (01) + mask 0..=7
        assert_eq!(compute_format_bits_l(0), 0x77C4);
        assert_eq!(compute_format_bits_l(1), 0x72F3);
        assert_eq!(compute_format_bits_l(2), 0x7DAA);
        assert_eq!(compute_format_bits_l(7), 0x6976);
        // ISO/IEC 18004 Annex D Table D.1: Version 7..=10
        assert_eq!(compute_version_bits(7), 0x07C94);
        assert_eq!(compute_version_bits(8), 0x085BC);
        assert_eq!(compute_version_bits(9), 0x09A99);
        assert_eq!(compute_version_bits(10), 0x0A4D3);
    }

    #[test]
    fn qr_encodes_canonical_lan_pair_uri_with_valid_finders_and_terminal_render() {
        let uri = "nv://pair?host=192.168.1.42&quic=8091&wss=8092&token=nv_0123456789abcdef&w=393&h=852&cert_hash=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let qr = QrMatrix::encode_bytes(uri.as_bytes()).expect("encodes 163-byte pair URI");
        assert!(qr.version >= 7 && qr.version <= 10);
        let n = qr.size;
        assert_eq!(n, 17 + 4 * qr.version);
        // Top-left, top-right, bottom-left 7x7 finder outer ring + 3x3 center checks
        for (tr, tc) in [(0, 0), (0, n - 7), (n - 7, 0)] {
            assert!(qr.get(tr, tc));
            assert!(qr.get(tr + 6, tc + 6));
            assert!(!qr.get(tr + 1, tc + 1));
            assert!(qr.get(tr + 3, tc + 3));
        }
        // Dark module invariant at (4*v + 9, 8)
        assert!(qr.get(4 * qr.version + 9, 8));

        let rendered = qr.render_terminal("  ");
        assert!(rendered.lines().all(|l| l.starts_with("  ")));
        assert!(rendered.contains('█') && rendered.contains('▀') && rendered.contains('▄'));
        // Exceeding version 12 byte capacity returns None gracefully instead of panicking.
        assert!(QrMatrix::encode_bytes(&vec![b'a'; 400]).is_none());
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
