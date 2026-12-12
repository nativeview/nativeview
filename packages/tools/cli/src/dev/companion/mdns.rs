//! Zero-dependency LAN mDNS / Bonjour advertisement (`_nativeview-dev._udp.local`) for `nv dev`.
//!
//! Advertises ONLY non-secret discovery metadata (`name`, `host`, `quic`, `wss`) in TXT records —
//! NEVER the Bearer token or TLS certificate private key. Uses OS-native `dns-sd -R` on macOS and
//! `avahi-publish-service` on Linux when available, falling back cleanly to a minimal pure-Rust
//! RFC 6762/6763 UDP multicast announcer (or skipping gracefully if multicast is unavailable).

use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::process::{Child, Command, Stdio};
use std::thread::JoinHandle;
use std::time::Duration;

use crossbeam_channel::{bounded, Receiver, Sender};

use super::super::tty::DevLogSink;

/// Bonjour / DNS-SD service type advertised by `nv dev`.
pub(crate) const MDNS_SERVICE_TYPE: &str = "_nativeview-dev._udp";

/// Bonjour / DNS-SD local domain.
pub(crate) const MDNS_SERVICE_DOMAIN: &str = "local";

/// Full DNS-SD service name advertised on the local network.
pub(crate) const MDNS_SERVICE_FULL: &str = "_nativeview-dev._udp.local";

const MDNS_MULTICAST_V4: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
const MDNS_PORT: u16 = 5353;
const MDNS_DEFAULT_TTL_SECS: u32 = 120;
const MDNS_ANNOUNCE_INTERVAL: Duration = Duration::from_secs(30);
const MAX_INSTANCE_NAME_BYTES: usize = 63;
const MAX_TXT_ENTRY_BYTES: usize = 255;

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
            return Err(format!("mDNS host '{raw_host}' contains disallowed characters"));
        }
        let host = raw_host;
        if quic_port == 0 && wss_port == 0 {
            return Err("mDNS record requires at least one non-zero quic or wss port".to_owned());
        }
        let name = sanitize_instance_name(raw_name);
        let record = Self {
            name,
            host: host.to_owned(),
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

fn sanitize_instance_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|&c| !c.is_control() && c != '=')
        .collect();
    let trimmed = cleaned.trim();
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

/// Deterministic OS-native mDNS registration command specification (`dns-sd` / `avahi-publish-service`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MdnsBackendCommand {
    pub program: String,
    pub args: Vec<String>,
}

/// Selects the OS-native mDNS publisher command for `host_os` (`None` triggers pure-Rust UDP fallback).
pub(crate) fn plan_mdns_command_for_os(
    host_os: &str,
    record: &MdnsServiceRecord,
) -> Option<MdnsBackendCommand> {
    let port_str = record.service_port().to_string();
    let txt = record.txt_records();
    match host_os {
        "macos" => {
            let mut args = vec![
                "-R".to_owned(),
                record.name.clone(),
                MDNS_SERVICE_TYPE.to_owned(),
                MDNS_SERVICE_DOMAIN.to_owned(),
                port_str,
            ];
            args.extend(txt);
            Some(MdnsBackendCommand {
                program: "dns-sd".to_owned(),
                args,
            })
        }
        "linux" => {
            let mut args = vec![
                record.name.clone(),
                MDNS_SERVICE_TYPE.to_owned(),
                port_str,
            ];
            args.extend(txt);
            Some(MdnsBackendCommand {
                program: "avahi-publish-service".to_owned(),
                args,
            })
        }
        _ => None,
    }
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

fn push_rr_header(buf: &mut Vec<u8>, labels: &[&str], rr_type: u16, rr_class: u16, ttl: u32, rdata: &[u8]) {
    push_dns_name(buf, labels);
    buf.extend_from_slice(&rr_type.to_be_bytes());
    buf.extend_from_slice(&rr_class.to_be_bytes());
    buf.extend_from_slice(&ttl.to_be_bytes());
    buf.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
    buf.extend_from_slice(rdata);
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

/// Encodes a pure-Rust RFC 6762/6763 unsolicited mDNS announcement (or TTL=0 goodbye) packet
/// advertising PTR, SRV, TXT (`name`, `host`, `quic`, `wss`), and optional A records for
/// `_nativeview-dev._udp.local`.
pub(crate) fn encode_mdns_announcement_packet(record: &MdnsServiceRecord, ttl: u32) -> Vec<u8> {
    let ipv4 = record.host.parse::<Ipv4Addr>().ok();
    let ancount: u16 = if ipv4.is_some() { 4 } else { 3 };
    let host_label = sanitize_host_label(&record.name);
    let service_labels = ["_nativeview-dev", "_udp", "local"];
    let instance_labels = [record.name.as_str(), "_nativeview-dev", "_udp", "local"];
    let target_labels = [host_label.as_str(), "local"];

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
    push_rr_header(&mut pkt, &service_labels, 12, 0x0001, ttl, &ptr_rdata);

    // 2. SRV <instance>._nativeview-dev._udp.local (Type 33, IN + cache-flush 0x8001)
    let mut srv_rdata = Vec::new();
    srv_rdata.extend_from_slice(&0u16.to_be_bytes()); // priority
    srv_rdata.extend_from_slice(&0u16.to_be_bytes()); // weight
    srv_rdata.extend_from_slice(&record.service_port().to_be_bytes());
    push_dns_name(&mut srv_rdata, &target_labels);
    push_rr_header(&mut pkt, &instance_labels, 33, 0x8001, ttl, &srv_rdata);

    // 3. TXT <instance>._nativeview-dev._udp.local (Type 16, IN + cache-flush 0x8001)
    let mut txt_rdata = Vec::new();
    for entry in record.txt_records() {
        let bytes = entry.as_bytes();
        let len = bytes.len().min(MAX_TXT_ENTRY_BYTES);
        txt_rdata.push(len as u8);
        txt_rdata.extend_from_slice(&bytes[..len]);
    }
    push_rr_header(&mut pkt, &instance_labels, 16, 0x8001, ttl, &txt_rdata);

    // 4. Optional A <host_label>.local -> IPv4 (Type 1, IN + cache-flush 0x8001)
    if let Some(ip) = ipv4 {
        push_rr_header(&mut pkt, &target_labels, 1, 0x8001, ttl, &ip.octets());
    }

    pkt
}

enum MdnsGuardInner {
    Child(Child),
    UdpAnnouncer {
        stop_tx: Sender<()>,
        handle: Option<JoinHandle<()>>,
    },
}

/// RAII handle that terminates and reaps the OS mDNS publisher child (or stops the pure-Rust UDP
/// announcer and sends a TTL=0 goodbye packet) when dropped.
pub(crate) struct MdnsAdvertisementGuard {
    inner: MdnsGuardInner,
}

impl MdnsAdvertisementGuard {
    #[cfg(test)]
    pub(crate) fn from_child_for_test(child: Child) -> Self {
        Self {
            inner: MdnsGuardInner::Child(child),
        }
    }
}

impl Drop for MdnsAdvertisementGuard {
    fn drop(&mut self) {
        match &mut self.inner {
            MdnsGuardInner::Child(child) => {
                let _ = child.kill();
                let _ = child.wait();
            }
            MdnsGuardInner::UdpAnnouncer { stop_tx, handle } => {
                let _ = stop_tx.try_send(());
                if let Some(h) = handle.take() {
                    let _ = h.join();
                }
            }
        }
    }
}

fn start_udp_mdns_fallback(record: &MdnsServiceRecord) -> Option<MdnsAdvertisementGuard> {
    let sock = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    let _ = sock.set_multicast_ttl_v4(255);
    let _ = sock.set_multicast_loop_v4(true);
    let dest = SocketAddrV4::new(MDNS_MULTICAST_V4, MDNS_PORT);
    let announce_pkt = encode_mdns_announcement_packet(record, MDNS_DEFAULT_TTL_SECS);
    let goodbye_pkt = encode_mdns_announcement_packet(record, 0);
    if sock.send_to(&announce_pkt, dest).is_err() {
        return None;
    }

    let (stop_tx, stop_rx): (Sender<()>, Receiver<()>) = bounded(1);
    let handle = std::thread::Builder::new()
        .name("nv-dev-mdns-udp".to_owned())
        .spawn(move || {
            loop {
                match stop_rx.recv_timeout(MDNS_ANNOUNCE_INTERVAL) {
                    Ok(()) | Err(crossbeam_channel::RecvTimeoutError::Disconnected) => {
                        let _ = sock.send_to(&goodbye_pkt, dest);
                        break;
                    }
                    Err(crossbeam_channel::RecvTimeoutError::Timeout) => {
                        let _ = sock.send_to(&announce_pkt, dest);
                    }
                }
            }
        })
        .ok()?;

    Some(MdnsAdvertisementGuard {
        inner: MdnsGuardInner::UdpAnnouncer {
            stop_tx,
            handle: Some(handle),
        },
    })
}

/// Starts non-fatal LAN mDNS advertisement for `_nativeview-dev._udp.local`.
///
/// Prefers OS-native `dns-sd -R` (macOS) / `avahi-publish-service` (Linux), falling back to a
/// pure-Rust UDP multicast announcer on Windows or systems without Avahi. Returns `None` cleanly
/// if no mDNS mechanism is available in the current environment.
pub(crate) fn start_mdns_advertisement(
    record: &MdnsServiceRecord,
    log: &DevLogSink,
) -> Option<MdnsAdvertisementGuard> {
    if let Some(cmd_spec) = plan_mdns_command_for_os(std::env::consts::OS, record)
        && let Ok(mut child) = Command::new(&cmd_spec.program)
            .args(&cmd_spec.args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
    {
        // Confirm the publisher didn't immediately fail (e.g. daemon stopped).
        std::thread::sleep(Duration::from_millis(20));
        if let Ok(None) = child.try_wait() {
            log.info(&format!(
                "[mdns] advertising {MDNS_SERVICE_FULL} via {} (name={}, host={}, quic={}, wss={})",
                cmd_spec.program, record.name, record.host, record.quic_port, record.wss_port
            ));
            return Some(MdnsAdvertisementGuard {
                inner: MdnsGuardInner::Child(child),
            });
        }
        let _ = child.wait();
    }

    if let Some(guard) = start_udp_mdns_fallback(record) {
        log.info(&format!(
            "[mdns] advertising {MDNS_SERVICE_FULL} via UDP multicast (name={}, host={}, quic={}, wss={})",
            record.name, record.host, record.quic_port, record.wss_port
        ));
        return Some(guard);
    }

    None
}
