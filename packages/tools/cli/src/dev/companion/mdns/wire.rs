//! Pure-Rust RFC 6762 / RFC 6763 DNS-SD wire encoding and query matching for
//! `_nativeview-dev._udp.local`.
//!
//! Advertises ONLY non-secret discovery metadata (`name`, `host`, `quic`, `wss`) in TXT records —
//! NEVER the Bearer token or TLS certificate private key.

use std::net::{Ipv4Addr, Ipv6Addr};

/// Bonjour / DNS-SD service type advertised by `nv dev`.
pub(crate) const MDNS_SERVICE_TYPE: &str = "_nativeview-dev._udp";

/// Bonjour / DNS-SD local domain.
pub(crate) const MDNS_SERVICE_DOMAIN: &str = "local";

/// Full DNS-SD service name advertised on the local network.
pub(crate) const MDNS_SERVICE_FULL: &str = "_nativeview-dev._udp.local";

const MAX_INSTANCE_NAME_BYTES: usize = 63;
const MAX_TXT_ENTRY_BYTES: usize = 255;

const DNS_TYPE_A: u16 = 1;
const DNS_TYPE_PTR: u16 = 12;
const DNS_TYPE_TXT: u16 = 16;
const DNS_TYPE_SRV: u16 = 33;
const DNS_TYPE_ANY: u16 = 255;

const DNS_CLASS_IN: u16 = 1;
const DNS_CLASS_ANY: u16 = 255;
const DNS_CACHE_FLUSH: u16 = 0x8000;
const DNS_QU_BIT: u16 = 0x8000;

/// Public LAN discovery metadata advertised over `_nativeview-dev._udp.local`.
///
/// Intentionally omits any Bearer token or certificate private key so secrets can never be
/// broadcast over multicast DNS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MdnsServiceRecord {
    pub name: String,
    pub host: String,
    pub quic_port: u16,
    pub wss_port: u16,
}

impl MdnsServiceRecord {
    /// Builds a validated, RFC 6763-compliant mDNS service record.
    pub(crate) fn new(
        raw_name: &str,
        raw_host: &str,
        quic_port: u16,
        wss_port: u16,
    ) -> Result<Self, String> {
        if raw_host.is_empty() {
            return Err("mDNS host must not be empty".to_owned());
        }
        if raw_host.len() > 240 {
            return Err("mDNS host exceeds maximum TXT length".to_owned());
        }
        if raw_host
            .bytes()
            .any(|b| b < 0x20 || b == 0x7F || b.is_ascii_whitespace() || b == b'=')
        {
            return Err(format!(
                "mDNS host '{raw_host}' contains disallowed characters"
            ));
        }
        if quic_port == 0 && wss_port == 0 {
            return Err("mDNS record requires at least one non-zero quic or wss port".to_owned());
        }
        let name = sanitize_instance_name(raw_name);
        let record = Self {
            name,
            host: raw_host.to_owned(),
            quic_port,
            wss_port,
        };
        for entry in record.txt_records() {
            if entry.len() > MAX_TXT_ENTRY_BYTES {
                return Err(format!(
                    "mDNS TXT entry exceeds RFC 6763 limit of {MAX_TXT_ENTRY_BYTES} bytes"
                ));
            }
        }
        Ok(record)
    }

    /// Primary advertised SRV port (QUIC UDP port when bound, else WSS port).
    pub(crate) const fn service_port(&self) -> u16 {
        if self.quic_port > 0 {
            self.quic_port
        } else {
            self.wss_port
        }
    }

    /// Returns the parsed LAN IPv4 address when `self.host` is an IPv4 literal.
    pub(crate) fn ipv4_addr(&self) -> Option<Ipv4Addr> {
        self.host.parse::<Ipv4Addr>().ok()
    }

    /// Returns the exact 4 RFC 6763 `key=value` TXT records (`name`, `host`, `quic`, `wss`).
    pub(crate) fn txt_records(&self) -> [String; 4] {
        [
            format!("name={}", self.name),
            format!("host={}", self.host),
            format!("quic={}", self.quic_port),
            format!("wss={}", self.wss_port),
        ]
    }
}

/// Sanitizes a DNS-SD instance name: strips control characters, `=`, and leading `-` (preventing
/// CLI option injection in `dns-sd` / `avahi-publish-service`), and enforces the 63-byte label cap.
pub(crate) fn sanitize_instance_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|&c| !c.is_control() && c != '=')
        .collect();
    let trimmed = cleaned
        .trim()
        .trim_start_matches(|c: char| c == '-' || c.is_whitespace());
    if trimmed.is_empty() {
        return "nativeview-dev".to_owned();
    }
    let mut out = String::with_capacity(trimmed.len().min(MAX_INSTANCE_NAME_BYTES));
    for ch in trimmed.chars() {
        if out.len() + ch.len_utf8() > MAX_INSTANCE_NAME_BYTES {
            break;
        }
        out.push(ch);
    }
    if out.is_empty() {
        "nativeview-dev".to_owned()
    } else {
        out
    }
}

fn sanitize_host_label(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
        if out.len() >= 48 {
            break;
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "nativeview-dev".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Resolves the SRV target DNS labels for `record`.
///
/// - When `record.host` is an IPv4 literal (an `A` record is emitted), points at
///   `<sanitize_host_label(record.name)>.local`.
/// - When `record.host` is a hostname (no `A` record emitted), points at `record.host` normalized
///   with `.local` when single-label (e.g. `devbox` -> `devbox.local`, `devbox.local.` -> `devbox.local`).
pub(crate) fn resolve_srv_target_labels(record: &MdnsServiceRecord) -> Vec<String> {
    if record.ipv4_addr().is_some()
        || record
            .host
            .trim_matches(['[', ']'])
            .parse::<Ipv6Addr>()
            .is_ok()
    {
        return vec![
            sanitize_host_label(&record.name),
            MDNS_SERVICE_DOMAIN.to_owned(),
        ];
    }
    let trimmed = record.host.trim_end_matches('.');
    #[expect(clippy::disallowed_methods, reason = "mDNS answers carry the labels in lower case")]
    let mut labels: Vec<String> = trimmed
        .split('.')
        .filter(|seg| !seg.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    if labels.is_empty() {
        return vec![
            sanitize_host_label(&record.name),
            MDNS_SERVICE_DOMAIN.to_owned(),
        ];
    }
    if labels.len() == 1 {
        labels.push(MDNS_SERVICE_DOMAIN.to_owned());
    }
    labels
}

fn push_dns_label(buf: &mut Vec<u8>, label: &str) {
    let bytes = label.as_bytes();
    let len = bytes.len().min(63);
    buf.push(len as u8);
    buf.extend_from_slice(&bytes[..len]);
}

fn push_dns_name(buf: &mut Vec<u8>, labels: &[&str]) {
    for &label in labels {
        if !label.is_empty() {
            push_dns_label(buf, label);
        }
    }
    buf.push(0);
}

fn push_rr_header(
    buf: &mut Vec<u8>,
    labels: &[&str],
    rr_type: u16,
    rr_class: u16,
    ttl: u32,
    rdata: &[u8],
) {
    push_dns_name(buf, labels);
    buf.extend_from_slice(&rr_type.to_be_bytes());
    buf.extend_from_slice(&rr_class.to_be_bytes());
    buf.extend_from_slice(&ttl.to_be_bytes());
    buf.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
    buf.extend_from_slice(rdata);
}

/// Encodes a pure-Rust RFC 6762/6763 unsolicited mDNS announcement (or TTL=0 goodbye) packet
/// advertising PTR, SRV, TXT (`name`, `host`, `quic`, `wss`), and optional A records for
/// `_nativeview-dev._udp.local`.
pub(crate) fn encode_mdns_announcement_packet(record: &MdnsServiceRecord, ttl: u32) -> Vec<u8> {
    let ipv4 = record.ipv4_addr();
    let ancount: u16 = if ipv4.is_some() { 4 } else { 3 };
    let target_owned = resolve_srv_target_labels(record);
    let target_labels: Vec<&str> = target_owned.iter().map(String::as_str).collect();
    let service_labels = ["_nativeview-dev", "_udp", MDNS_SERVICE_DOMAIN];
    let instance_labels = [
        record.name.as_str(),
        "_nativeview-dev",
        "_udp",
        MDNS_SERVICE_DOMAIN,
    ];

    let mut pkt = Vec::with_capacity(256);
    // DNS Header: ID=0, Flags=0x8400 (QR=1, AA=1), QDCOUNT=0, ANCOUNT=3|4, NSCOUNT=0, ARCOUNT=0
    pkt.extend_from_slice(&0u16.to_be_bytes());
    pkt.extend_from_slice(&0x8400u16.to_be_bytes());
    pkt.extend_from_slice(&0u16.to_be_bytes());
    pkt.extend_from_slice(&ancount.to_be_bytes());
    pkt.extend_from_slice(&0u16.to_be_bytes());
    pkt.extend_from_slice(&0u16.to_be_bytes());

    // 1. PTR _nativeview-dev._udp.local -> <instance>._nativeview-dev._udp.local (Type 12, IN)
    let mut ptr_rdata = Vec::new();
    push_dns_name(&mut ptr_rdata, &instance_labels);
    push_rr_header(
        &mut pkt,
        &service_labels,
        DNS_TYPE_PTR,
        DNS_CLASS_IN,
        ttl,
        &ptr_rdata,
    );

    // 2. SRV <instance>._nativeview-dev._udp.local (Type 33, IN + cache-flush 0x8001)
    let mut srv_rdata = Vec::new();
    srv_rdata.extend_from_slice(&0u16.to_be_bytes()); // priority
    srv_rdata.extend_from_slice(&0u16.to_be_bytes()); // weight
    srv_rdata.extend_from_slice(&record.service_port().to_be_bytes());
    push_dns_name(&mut srv_rdata, &target_labels);
    push_rr_header(
        &mut pkt,
        &instance_labels,
        DNS_TYPE_SRV,
        DNS_CLASS_IN | DNS_CACHE_FLUSH,
        ttl,
        &srv_rdata,
    );

    // 3. TXT <instance>._nativeview-dev._udp.local (Type 16, IN + cache-flush 0x8001)
    let mut txt_rdata = Vec::new();
    for entry in record.txt_records() {
        let bytes = entry.as_bytes();
        let len = bytes.len().min(MAX_TXT_ENTRY_BYTES);
        txt_rdata.push(len as u8);
        txt_rdata.extend_from_slice(&bytes[..len]);
    }
    push_rr_header(
        &mut pkt,
        &instance_labels,
        DNS_TYPE_TXT,
        DNS_CLASS_IN | DNS_CACHE_FLUSH,
        ttl,
        &txt_rdata,
    );

    // 4. Optional A <target> -> IPv4 (Type 1, IN + cache-flush 0x8001)
    if let Some(ip) = ipv4 {
        push_rr_header(
            &mut pkt,
            &target_labels,
            DNS_TYPE_A,
            DNS_CLASS_IN | DNS_CACHE_FLUSH,
            ttl,
            &ip.octets(),
        );
    }

    pkt
}

/// Encodes an mDNS response packet for an incoming query (copying `query_id` only for legacy
/// unicast queries per RFC 6762 §6.7).
pub(crate) fn encode_mdns_response_for_query(
    record: &MdnsServiceRecord,
    ttl: u32,
    query_id: u16,
    legacy_unicast: bool,
) -> Vec<u8> {
    let mut pkt = encode_mdns_announcement_packet(record, ttl);
    if legacy_unicast && pkt.len() >= 2 {
        pkt[0..2].copy_from_slice(&query_id.to_be_bytes());
    }
    pkt
}

/// Match result for an incoming RFC 6762 mDNS query targeting `record`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MdnsQueryMatch {
    pub query_id: u16,
    /// True when every matching question in the query set the RFC 6762 §5.4 QU bit.
    pub unicast_response: bool,
}

fn read_dns_name(packet: &[u8], start: usize) -> Option<(Vec<String>, usize)> {
    let mut labels = Vec::new();
    let mut offset = start;
    let mut next_after_name = None;
    let mut jumps = 0u8;

    loop {
        if offset >= packet.len() || labels.len() >= 128 {
            return None;
        }
        let len = packet[offset];
        if len == 0 {
            let end = next_after_name.unwrap_or(offset + 1);
            return Some((labels, end));
        }
        if (len & 0xC0) == 0xC0 {
            if offset + 1 >= packet.len() || jumps >= 16 {
                return None;
            }
            let ptr = (((len & 0x3F) as usize) << 8) | (packet[offset + 1] as usize);
            if ptr >= packet.len() {
                return None;
            }
            if next_after_name.is_none() {
                next_after_name = Some(offset + 2);
            }
            offset = ptr;
            jumps += 1;
            continue;
        }
        if (len & 0xC0) != 0 {
            return None;
        }
        let label_len = len as usize;
        let label_start = offset + 1;
        let label_end = label_start.checked_add(label_len)?;
        if label_end > packet.len() {
            return None;
        }
        let label = std::str::from_utf8(&packet[label_start..label_end]).ok()?;
        labels.push(label.to_owned());
        offset = label_end;
    }
}

fn labels_eq_ignore_ascii_case(got: &[String], expected: &[&str]) -> bool {
    got.len() == expected.len()
        && got
            .iter()
            .zip(expected.iter())
            .all(|(a, b)| a.eq_ignore_ascii_case(b))
}

/// Inspects an incoming UDP DNS packet and returns `Some(MdnsQueryMatch)` if it contains a valid
/// RFC 6762 PTR, SRV, TXT, A, or ANY query matching `record` under `_nativeview-dev._udp.local`.
pub(crate) fn match_mdns_query(
    packet: &[u8],
    record: &MdnsServiceRecord,
) -> Option<MdnsQueryMatch> {
    if packet.len() < 12 {
        return None;
    }
    let query_id = u16::from_be_bytes([packet[0], packet[1]]);
    let flags = u16::from_be_bytes([packet[2], packet[3]]);
    // Ignore responses (QR=1) and non-standard opcodes.
    if (flags & 0x8000) != 0 || (flags & 0x7800) != 0 {
        return None;
    }
    let qdcount = u16::from_be_bytes([packet[4], packet[5]]);
    if qdcount == 0 {
        return None;
    }

    let service_labels = ["_nativeview-dev", "_udp", MDNS_SERVICE_DOMAIN];
    let instance_labels = [
        record.name.as_str(),
        "_nativeview-dev",
        "_udp",
        MDNS_SERVICE_DOMAIN,
    ];
    let target_owned = resolve_srv_target_labels(record);
    let target_labels: Vec<&str> = target_owned.iter().map(String::as_str).collect();
    let has_ipv4 = record.ipv4_addr().is_some();

    let mut offset = 12usize;
    let mut matched = false;
    let mut all_qu = true;

    for _ in 0..qdcount.min(64) {
        let (qname, next_offset) = read_dns_name(packet, offset)?;
        if next_offset + 4 > packet.len() {
            return None;
        }
        let qtype = u16::from_be_bytes([packet[next_offset], packet[next_offset + 1]]);
        let qclass_raw = u16::from_be_bytes([packet[next_offset + 2], packet[next_offset + 3]]);
        offset = next_offset + 4;

        let qclass = qclass_raw & !DNS_QU_BIT;
        if qclass != DNS_CLASS_IN && qclass != DNS_CLASS_ANY {
            continue;
        }

        let ptr_match = labels_eq_ignore_ascii_case(&qname, &service_labels)
            && matches!(qtype, DNS_TYPE_PTR | DNS_TYPE_ANY);
        let inst_match = labels_eq_ignore_ascii_case(&qname, &instance_labels)
            && matches!(qtype, DNS_TYPE_SRV | DNS_TYPE_TXT | DNS_TYPE_ANY);
        let a_match = has_ipv4
            && labels_eq_ignore_ascii_case(&qname, &target_labels)
            && matches!(qtype, DNS_TYPE_A | DNS_TYPE_ANY);

        if ptr_match || inst_match || a_match {
            matched = true;
            all_qu &= (qclass_raw & DNS_QU_BIT) != 0;
        }
    }

    matched.then_some(MdnsQueryMatch {
        query_id,
        unicast_response: all_qu,
    })
}
