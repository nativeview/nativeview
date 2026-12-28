use std::io::Read as _;
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::dev::control::WatchTrigger;
use crate::dev::session::{DevSessionFiles, now_unix_ms};
use crate::dev::shutdown::DevShutdownCoordinator;

use super::{
    MDNS_SERVICE_DOMAIN, MDNS_SERVICE_FULL, MDNS_SERVICE_TYPE, MdnsAdvertisementGuard,
    MdnsQueryMatch, MdnsServiceRecord, encode_mdns_announcement_packet, match_mdns_query,
    plan_mdns_command_for_os, resolve_srv_target_labels, sanitize_instance_name,
    start_udp_mdns_on_socket,
};

fn build_dns_query(id: u16, labels: &[&str], qtype: u16, qclass: u16) -> Vec<u8> {
    let mut pkt = Vec::new();
    pkt.extend_from_slice(&id.to_be_bytes());
    pkt.extend_from_slice(&0x0000u16.to_be_bytes()); // standard query (QR=0)
    pkt.extend_from_slice(&1u16.to_be_bytes()); // QDCOUNT=1
    pkt.extend_from_slice(&0u16.to_be_bytes());
    pkt.extend_from_slice(&0u16.to_be_bytes());
    pkt.extend_from_slice(&0u16.to_be_bytes());
    for &label in labels {
        pkt.push(label.len() as u8);
        pkt.extend_from_slice(label.as_bytes());
    }
    pkt.push(0);
    pkt.extend_from_slice(&qtype.to_be_bytes());
    pkt.extend_from_slice(&qclass.to_be_bytes());
    pkt
}

#[test]
fn mdns_txt_records_and_commands_advertise_only_public_fields_and_guard_leading_dash() {
    let record = MdnsServiceRecord::new("nativeview-docs-site", "192.168.1.42", 8091, 8092)
        .expect("valid mDNS record");
    assert_eq!(MDNS_SERVICE_TYPE, "_nativeview-dev._udp");
    assert_eq!(MDNS_SERVICE_DOMAIN, "local");
    assert_eq!(MDNS_SERVICE_FULL, "_nativeview-dev._udp.local");
    assert_eq!(record.service_port(), 8091);

    let txt = record.txt_records();
    assert_eq!(
        txt,
        [
            "name=nativeview-docs-site".to_owned(),
            "host=192.168.1.42".to_owned(),
            "quic=8091".to_owned(),
            "wss=8092".to_owned(),
        ]
    );

    for entry in &txt {
        let (key, value) = entry.split_once('=').expect("TXT entry must be key=value");
        assert!(matches!(key, "name" | "host" | "quic" | "wss"));
        for forbidden in ["token", "secret", "private", "key", "bearer", "cert_hash"] {
            assert!(
                !key.eq_ignore_ascii_case(forbidden)
                    && !value
                        .as_bytes()
                        .windows(forbidden.len())
                        .any(|w| w.eq_ignore_ascii_case(forbidden.as_bytes())),
                "mDNS TXT record must never advertise '{forbidden}': {entry}"
            );
        }
    }

    // macOS `dns-sd -R` command spec.
    let mac_cmd = plan_mdns_command_for_os("macos", &record).expect("macos uses dns-sd");
    assert_eq!(mac_cmd.program, "dns-sd");
    assert_eq!(
        mac_cmd.args,
        vec![
            "-R",
            "nativeview-docs-site",
            "_nativeview-dev._udp",
            "local",
            "8091",
            "name=nativeview-docs-site",
            "host=192.168.1.42",
            "quic=8091",
            "wss=8092",
        ]
    );

    // Linux `avahi-publish-service` passes `--` before positional args.
    let linux_cmd =
        plan_mdns_command_for_os("linux", &record).expect("linux uses avahi-publish-service");
    assert_eq!(linux_cmd.program, "avahi-publish-service");
    assert_eq!(
        linux_cmd.args,
        vec![
            "--",
            "nativeview-docs-site",
            "_nativeview-dev._udp",
            "8091",
            "name=nativeview-docs-site",
            "host=192.168.1.42",
            "quic=8091",
            "wss=8092",
        ]
    );

    // Windows uses the pure-Rust UDP multicast fallback (`None`).
    assert!(plan_mdns_command_for_os("windows", &record).is_none());

    // Leading `-` sanitization prevents option injection.
    assert_eq!(sanitize_instance_name("-evil"), "evil");
    assert_eq!(sanitize_instance_name("---"), "nativeview-dev");
    assert_eq!(sanitize_instance_name("  --my-app"), "my-app");
    let dash_rec = MdnsServiceRecord::new("-injected-name", "10.0.0.5", 0, 8092).unwrap();
    assert!(!dash_rec.name.starts_with('-'));
    assert_eq!(dash_rec.name, "injected-name");
    assert_eq!(dash_rec.service_port(), 8092);

    let long_name = format!("app\n\r=with-control-{}", "x".repeat(80));
    let sanitized = MdnsServiceRecord::new(&long_name, "10.0.0.5", 0, 8092).unwrap();
    assert!(sanitized.name.len() <= 63);
    assert!(!sanitized.name.contains('\n'));
    assert!(!sanitized.name.contains('='));

    assert!(MdnsServiceRecord::new("app", "", 8091, 8092).is_err());
    assert!(MdnsServiceRecord::new("app", "192.168.1.1\n", 8091, 8092).is_err());
    assert!(MdnsServiceRecord::new("app", "192.168.1.1=bad", 8091, 8092).is_err());
    assert!(MdnsServiceRecord::new("app", "192.168.1.1", 0, 0).is_err());
}

#[test]
fn mdns_srv_target_uses_hostname_when_non_ipv4_and_sanitized_label_when_ipv4() {
    let ipv4_rec = MdnsServiceRecord::new("studio-app", "192.168.1.55", 8091, 8092).unwrap();
    assert_eq!(
        resolve_srv_target_labels(&ipv4_rec),
        vec!["studio-app", "local"]
    );

    let fqdn_rec = MdnsServiceRecord::new("studio-app", "devbox.local", 8091, 8092).unwrap();
    assert_eq!(
        resolve_srv_target_labels(&fqdn_rec),
        vec!["devbox", "local"]
    );

    let trailing_dot_rec =
        MdnsServiceRecord::new("studio-app", "DevBox.local.", 8091, 8092).unwrap();
    assert_eq!(
        resolve_srv_target_labels(&trailing_dot_rec),
        vec!["devbox", "local"]
    );

    let bare_host_rec = MdnsServiceRecord::new("studio-app", "devbox", 8091, 8092).unwrap();
    assert_eq!(
        resolve_srv_target_labels(&bare_host_rec),
        vec!["devbox", "local"]
    );

    let domain_host_rec =
        MdnsServiceRecord::new("studio-app", "workstation.lan", 8091, 8092).unwrap();
    assert_eq!(
        resolve_srv_target_labels(&domain_host_rec),
        vec!["workstation", "lan"]
    );

    // Encoded packet for hostname must contain SRV target `\x06devbox\x05local\0`, NOT `\x0astudio-app\x05local\0`.
    let host_pkt = encode_mdns_announcement_packet(&fqdn_rec, 120);
    assert_eq!(&host_pkt[6..8], &3u16.to_be_bytes());
    let has_bytes = |needle: &[u8]| host_pkt.windows(needle.len()).any(|w| w == needle);
    assert!(
        has_bytes(b"\x06devbox\x05local\0"),
        "SRV target must encode devbox.local"
    );
    assert!(
        !has_bytes(b"\x0astudio-app\x05local\0"),
        "SRV target must not fall back to <instance>.local when host is a hostname"
    );
}

#[test]
fn mdns_query_matcher_handles_ptr_srv_txt_a_qu_compression_and_malformed_packets() {
    let record = MdnsServiceRecord::new("studio-app", "192.168.1.55", 8091, 8092).unwrap();

    // PTR query for `_nativeview-dev._udp.local` (multicast QM).
    let ptr_qm = build_dns_query(0, &["_nativeview-dev", "_udp", "local"], 12, 0x0001);
    assert_eq!(
        match_mdns_query(&ptr_qm, &record),
        Some(MdnsQueryMatch {
            query_id: 0,
            unicast_response: false
        })
    );

    // PTR query with QU bit set + case-insensitive labels.
    let ptr_qu = build_dns_query(0x1234, &["_NativeView-Dev", "_UDP", "LOCAL"], 12, 0x8001);
    assert_eq!(
        match_mdns_query(&ptr_qu, &record),
        Some(MdnsQueryMatch {
            query_id: 0x1234,
            unicast_response: true
        })
    );

    // SRV and TXT queries for instance name.
    let srv_q = build_dns_query(
        0,
        &["studio-app", "_nativeview-dev", "_udp", "local"],
        33,
        0x0001,
    );
    assert!(match_mdns_query(&srv_q, &record).is_some());
    let txt_q = build_dns_query(
        0,
        &["studio-app", "_nativeview-dev", "_udp", "local"],
        16,
        0x0001,
    );
    assert!(match_mdns_query(&txt_q, &record).is_some());

    // A query for `<target>.local` when IPv4 record exists; rejected when host is a hostname.
    let a_q = build_dns_query(0, &["studio-app", "local"], 1, 0x0001);
    assert!(match_mdns_query(&a_q, &record).is_some());
    let host_rec = MdnsServiceRecord::new("studio-app", "devbox.local", 8091, 8092).unwrap();
    let host_a_q = build_dns_query(0, &["devbox", "local"], 1, 0x0001);
    assert!(match_mdns_query(&host_a_q, &host_rec).is_none());

    // Unrelated service name or QR=1 response packet must NOT match.
    let other_q = build_dns_query(0, &["_http", "_tcp", "local"], 12, 0x0001);
    assert!(match_mdns_query(&other_q, &record).is_none());
    let announce = encode_mdns_announcement_packet(&record, 120);
    assert!(match_mdns_query(&announce, &record).is_none());

    // Compression pointer loop & truncated packets must fail safely without panic.
    let mut loop_pkt = vec![0u8; 16];
    loop_pkt[5] = 1; // QDCOUNT=1
    loop_pkt[12] = 0xC0;
    loop_pkt[13] = 12; // points to itself!
    assert!(match_mdns_query(&loop_pkt, &record).is_none());
    assert!(match_mdns_query(&[0u8; 4], &record).is_none());
}

#[test]
fn mdns_udp_announcer_responds_to_queries_and_sends_goodbye_on_drop() {
    let record = MdnsServiceRecord::new("studio-app", "192.168.1.55", 8091, 8092).unwrap();
    let peer = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)).unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let peer_addr = match peer.local_addr().unwrap() {
        std::net::SocketAddr::V4(v4) => v4,
        _ => unreachable!(),
    };

    let responder_sock = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)).unwrap();
    let responder_addr = responder_sock.local_addr().unwrap();

    let guard = start_udp_mdns_on_socket(
        responder_sock,
        peer_addr,
        record.clone(),
        Duration::from_secs(60),
    )
    .expect("start UDP mDNS announcer");

    // 1. Initial announcement packet received immediately.
    let mut buf = [0u8; 1500];
    let (n, _) = peer
        .recv_from(&mut buf)
        .expect("receive initial announcement");
    assert_eq!(
        &buf[..n],
        encode_mdns_announcement_packet(&record, 120).as_slice()
    );

    // 2. Incoming PTR query receives an immediate unicast response preserving query ID.
    let query = build_dns_query(0x4242, &["_nativeview-dev", "_udp", "local"], 12, 0x0001);
    peer.send_to(&query, responder_addr).unwrap();
    let (n2, _) = peer
        .recv_from(&mut buf)
        .expect("receive PTR query response");
    assert_eq!(&buf[0..2], &0x4242u16.to_be_bytes());
    assert_eq!(&buf[2..4], &0x8400u16.to_be_bytes());
    assert_eq!(&buf[6..8], &4u16.to_be_bytes());
    assert!(n2 > 12);

    // 3. Dropping the guard terminates the responder thread promptly and emits TTL=0 goodbye.
    let t0 = Instant::now();
    drop(guard);
    assert!(
        t0.elapsed() < Duration::from_secs(2),
        "UdpAnnouncer drop must stop promptly (took {:?})",
        t0.elapsed()
    );
    let (n3, _) = peer
        .recv_from(&mut buf)
        .expect("receive TTL=0 goodbye on drop");
    assert_eq!(
        &buf[..n3],
        encode_mdns_announcement_packet(&record, 0).as_slice()
    );
}

#[test]
fn mdns_advertisement_guard_drop_terminates_child_and_unregisters_from_shutdown() {
    let dir = std::env::temp_dir().join(format!(
        "nv-mdns-shutdown-{}-{}",
        std::process::id(),
        now_unix_ms()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let files = Arc::new(
        DevSessionFiles::create(&dir.join("target"), &dir, "mdns-pkg").expect("session files"),
    );
    let (tx, _rx) = crossbeam_channel::unbounded::<WatchTrigger>();
    let shutdown = DevShutdownCoordinator::new(files, tx);

    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("ping");
        c.args(["-n", "30", "127.0.0.1"]);
        c
    } else {
        let mut c = Command::new("sleep");
        c.arg("30");
        c
    };
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn child for mdns guard test");
    let pid = child.id();
    let mut stdout = child.stdout.take().expect("piped stdout");
    let reg = shutdown.register_background_child(pid);
    assert_eq!(shutdown.registered_background_pids_for_test(), vec![pid]);

    let guard = MdnsAdvertisementGuard::from_child_for_test(child, Some(reg));
    let t0 = Instant::now();
    drop(guard);

    assert!(
        shutdown.registered_background_pids_for_test().is_empty(),
        "MdnsAdvertisementGuard drop must unregister child PID from DevShutdownCoordinator"
    );
    let mut buf = Vec::new();
    stdout.read_to_end(&mut buf).expect("stdout closes on kill");
    assert!(
        t0.elapsed() < Duration::from_secs(5),
        "MdnsAdvertisementGuard drop must kill child promptly (took {:?})",
        t0.elapsed()
    );
    let _ = std::fs::remove_dir_all(&dir);
}
