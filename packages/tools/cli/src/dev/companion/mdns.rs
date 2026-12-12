//! LAN mDNS / Bonjour advertisement (`_nativeview-dev._udp.local`) for `nv dev`.
//!
//! Advertises ONLY non-secret discovery metadata (`name`, `host`, `quic`, `wss`) in TXT records —
//! NEVER the Bearer token or TLS certificate private key. Uses OS-native `dns-sd -R` on macOS and
//! `avahi-publish-service` on Linux when available (registered with `DevShutdownCoordinator` so
//! forced signals never orphan the child), falling back cleanly to a pure-Rust RFC 6762/6763 UDP
//! multicast responder & announcer (or skipping gracefully if multicast is unavailable).

use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use socket2::{Domain, Protocol, SockAddr, Socket, Type};

use super::super::shutdown::{BackgroundChildRegistration, DevShutdownCoordinator};
use super::super::tty::DevLogSink;
#[cfg(test)]
pub(crate) use super::mdns_wire::{
    encode_mdns_announcement_packet, match_mdns_query, resolve_srv_target_labels,
    sanitize_instance_name, MdnsQueryMatch, MDNS_SERVICE_DOMAIN,
};
pub(crate) use super::mdns_wire::{
    encode_mdns_response_for_query, MdnsServiceRecord, MDNS_SERVICE_FULL, MDNS_SERVICE_TYPE,
};

const MDNS_MULTICAST_V4: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
const MDNS_PORT: u16 = 5353;
const MDNS_DEFAULT_TTL_SECS: u32 = 120;
const MDNS_ANNOUNCE_INTERVAL: Duration = Duration::from_secs(30);
const MDNS_RECV_POLL_TIMEOUT: Duration = Duration::from_millis(100);
const MDNS_MULTICAST_REPLY_MIN_GAP: Duration = Duration::from_millis(250);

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
                super::mdns_wire::MDNS_SERVICE_DOMAIN.to_owned(),
                port_str,
            ];
            args.extend(txt);
            Some(MdnsBackendCommand {
                program: "dns-sd".to_owned(),
                args,
            })
        }
        "linux" => {
            // `--` terminates option parsing before positional `<name> <type> <port> [TXT...]`.
            let mut args = vec![
                "--".to_owned(),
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

enum MdnsGuardInner {
    Child {
        child: Child,
        _shutdown_reg: Option<BackgroundChildRegistration>,
    },
    UdpAnnouncer {
        stop: Arc<AtomicBool>,
        handle: Option<JoinHandle<()>>,
    },
}

/// RAII handle that terminates and reaps the OS mDNS publisher child (or stops the pure-Rust UDP
/// responder/announcer and sends a TTL=0 goodbye packet) when dropped.
pub(crate) struct MdnsAdvertisementGuard {
    inner: MdnsGuardInner,
}

impl MdnsAdvertisementGuard {
    #[cfg(test)]
    pub(crate) fn from_child_for_test(
        child: Child,
        shutdown_reg: Option<BackgroundChildRegistration>,
    ) -> Self {
        Self {
            inner: MdnsGuardInner::Child {
                child,
                _shutdown_reg: shutdown_reg,
            },
        }
    }
}

impl Drop for MdnsAdvertisementGuard {
    fn drop(&mut self) {
        match &mut self.inner {
            MdnsGuardInner::Child { child, .. } => {
                let _ = child.kill();
                let _ = child.wait();
                // `_shutdown_reg` drops automatically after `Drop::drop` finishes reaping the child.
            }
            MdnsGuardInner::UdpAnnouncer { stop, handle } => {
                stop.store(true, Ordering::Release);
                if let Some(h) = handle.take() {
                    let _ = h.join();
                }
            }
        }
    }
}

/// Binds an RFC 6762 IPv4 mDNS UDP socket on port `5353` with `SO_REUSEADDR` (and `SO_REUSEPORT` on
/// Unix when available), joins `224.0.0.251`, and binds outgoing multicast traffic to `lan_ipv4`.
/// Falls back gracefully to an ephemeral port if port `5353` cannot be bound in the environment.
fn bind_mdns_udp_socket(lan_ipv4: Option<Ipv4Addr>) -> Option<UdpSocket> {
    let make_socket = |port: u16| -> std::io::Result<Socket> {
        let sock = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
        let _ = sock.set_reuse_address(true);
        #[cfg(all(
            unix,
            not(any(target_os = "solaris", target_os = "illumos", target_os = "cygwin"))
        ))]
        if port == MDNS_PORT {
            let _ = sock.set_reuse_port(true);
        }
        sock.bind(&SockAddr::from(SocketAddrV4::new(
            Ipv4Addr::UNSPECIFIED,
            port,
        )))?;
        if let Some(ip) = lan_ipv4 {
            let _ = sock.set_multicast_if_v4(&ip);
        }
        Ok(sock)
    };

    let sock2 = make_socket(MDNS_PORT).or_else(|_| make_socket(0)).ok()?;
    let sock = UdpSocket::from(sock2);
    let _ = sock.set_multicast_ttl_v4(255);
    let _ = sock.set_multicast_loop_v4(true);
    let iface = lan_ipv4.unwrap_or(Ipv4Addr::UNSPECIFIED);
    if sock.join_multicast_v4(&MDNS_MULTICAST_V4, &iface).is_err()
        && iface != Ipv4Addr::UNSPECIFIED
    {
        let _ = sock.join_multicast_v4(&MDNS_MULTICAST_V4, &Ipv4Addr::UNSPECIFIED);
    }
    let _ = sock.set_read_timeout(Some(MDNS_RECV_POLL_TIMEOUT));
    Some(sock)
}

/// Spawns the pure-Rust RFC 6762 UDP responder & periodic announcer on a pre-configured socket.
pub(crate) fn start_udp_mdns_on_socket(
    sock: UdpSocket,
    dest: SocketAddrV4,
    record: MdnsServiceRecord,
    announce_interval: Duration,
) -> Option<MdnsAdvertisementGuard> {
    let _ = sock.set_read_timeout(Some(MDNS_RECV_POLL_TIMEOUT));
    let announce_pkt =
        super::mdns_wire::encode_mdns_announcement_packet(&record, MDNS_DEFAULT_TTL_SECS);
    let goodbye_pkt = super::mdns_wire::encode_mdns_announcement_packet(&record, 0);
    if sock.send_to(&announce_pkt, dest).is_err() {
        return None;
    }

    let stop = Arc::new(AtomicBool::new(false));
    let stop_ref = Arc::clone(&stop);
    let handle = std::thread::Builder::new()
        .name("nv-dev-mdns-udp".to_owned())
        .spawn(move || {
            let mut buf = [0u8; 1500];
            let mut last_announce = Instant::now();
            let mut last_multicast_reply =
                Instant::now().checked_sub(MDNS_MULTICAST_REPLY_MIN_GAP).unwrap_or_else(Instant::now);

            while !stop_ref.load(Ordering::Acquire) {
                match sock.recv_from(&mut buf) {
                    Ok((n, src)) => {
                        if let Some(matched) = super::mdns_wire::match_mdns_query(&buf[..n], &record)
                        {
                            let legacy_unicast = src.port() != MDNS_PORT;
                            if matched.unicast_response || legacy_unicast {
                                let reply = encode_mdns_response_for_query(
                                    &record,
                                    MDNS_DEFAULT_TTL_SECS,
                                    matched.query_id,
                                    legacy_unicast,
                                );
                                let _ = sock.send_to(&reply, src);
                            } else if last_multicast_reply.elapsed() >= MDNS_MULTICAST_REPLY_MIN_GAP
                            {
                                let _ = sock.send_to(&announce_pkt, dest);
                                last_multicast_reply = Instant::now();
                            }
                        }
                    }
                    Err(err)
                        if matches!(
                            err.kind(),
                            ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                        ) => {}
                    Err(_) => {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                }

                if !stop_ref.load(Ordering::Acquire) && last_announce.elapsed() >= announce_interval
                {
                    let _ = sock.send_to(&announce_pkt, dest);
                    last_announce = Instant::now();
                }
            }

            let _ = sock.send_to(&goodbye_pkt, dest);
        })
        .ok()?;

    Some(MdnsAdvertisementGuard {
        inner: MdnsGuardInner::UdpAnnouncer {
            stop,
            handle: Some(handle),
        },
    })
}

fn start_udp_mdns_fallback(record: &MdnsServiceRecord) -> Option<MdnsAdvertisementGuard> {
    let sock = bind_mdns_udp_socket(record.ipv4_addr())?;
    let dest = SocketAddrV4::new(MDNS_MULTICAST_V4, MDNS_PORT);
    start_udp_mdns_on_socket(sock, dest, record.clone(), MDNS_ANNOUNCE_INTERVAL)
}

/// Starts non-fatal LAN mDNS advertisement for `_nativeview-dev._udp.local`.
///
/// Prefers OS-native `dns-sd -R` (macOS) / `avahi-publish-service` (Linux), falling back to a
/// pure-Rust RFC 6762 UDP multicast responder & announcer on Windows or systems without Avahi.
/// Registers any OS child PID with `shutdown` so a second forced signal never orphans it.
pub(crate) fn start_mdns_advertisement(
    record: &MdnsServiceRecord,
    log: &DevLogSink,
    shutdown: Option<&Arc<DevShutdownCoordinator>>,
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
        match child.try_wait() {
            Ok(None) => {
                let shutdown_reg = shutdown.map(|s| s.register_background_child(child.id()));
                log.info(&format!(
                    "[mdns] advertising {MDNS_SERVICE_FULL} via {} (name={}, host={}, quic={}, wss={})",
                    cmd_spec.program, record.name, record.host, record.quic_port, record.wss_port
                ));
                return Some(MdnsAdvertisementGuard {
                    inner: MdnsGuardInner::Child {
                        child,
                        _shutdown_reg: shutdown_reg,
                    },
                });
            }
            Ok(Some(_)) => {}
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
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
