use std::io::Read as _;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::mdns::{
    encode_mdns_announcement_packet, plan_mdns_command_for_os, MdnsAdvertisementGuard,
    MdnsServiceRecord, MDNS_SERVICE_DOMAIN, MDNS_SERVICE_FULL, MDNS_SERVICE_TYPE,
};
use super::{
    build_companion_launch_command, resolve_active_companion_target, validate_companion_pair_uri,
    CompanionLaunchCommand, CompanionTarget,
};

const VALID_CERT_HEX: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn sample_pair_uri() -> String {
    format!(
        "nv://pair?host=127.0.0.1&quic=8091&wss=8092&token=secret_tok-123&w=393&h=852&cert_hash={VALID_CERT_HEX}"
    )
}

#[test]
fn companion_target_parses_defaults_and_validates_host_os() {
    assert_eq!(CompanionTarget::parse("macos").unwrap(), CompanionTarget::Macos);
    assert_eq!(CompanionTarget::parse("mac").unwrap(), CompanionTarget::Macos);
    assert_eq!(CompanionTarget::parse("ios-sim").unwrap(), CompanionTarget::IosSim);
    assert_eq!(CompanionTarget::parse("simulator").unwrap(), CompanionTarget::IosSim);
    assert_eq!(CompanionTarget::parse("android").unwrap(), CompanionTarget::Android);
    assert_eq!(CompanionTarget::parse("windows").unwrap(), CompanionTarget::Windows);
    assert_eq!(CompanionTarget::parse("linux").unwrap(), CompanionTarget::Linux);
    assert!(CompanionTarget::parse("web").is_err());
    assert!(CompanionTarget::parse("bogus").is_err());

    assert_eq!(CompanionTarget::default_for_os("macos").unwrap(), CompanionTarget::Macos);
    assert_eq!(CompanionTarget::default_for_os("windows").unwrap(), CompanionTarget::Windows);
    assert_eq!(CompanionTarget::default_for_os("linux").unwrap(), CompanionTarget::Linux);
    assert!(CompanionTarget::default_for_os("freebsd").is_err());

    // Host OS compatibility checks.
    assert!(CompanionTarget::Macos.validate_for_host_os("macos").is_ok());
    assert!(CompanionTarget::IosSim.validate_for_host_os("macos").is_ok());
    assert!(CompanionTarget::Macos.validate_for_host_os("linux").is_err());
    assert!(CompanionTarget::IosSim.validate_for_host_os("windows").is_err());
    assert!(CompanionTarget::Windows.validate_for_host_os("windows").is_ok());
    assert!(CompanionTarget::Windows.validate_for_host_os("macos").is_err());
    assert!(CompanionTarget::Linux.validate_for_host_os("linux").is_ok());
    assert!(CompanionTarget::Linux.validate_for_host_os("macos").is_err());

    // Android (`adb`) works from every desktop host OS.
    for os in ["macos", "windows", "linux"] {
        assert!(CompanionTarget::Android.validate_for_host_os(os).is_ok());
        assert_eq!(
            resolve_active_companion_target(Some(CompanionTarget::Android), os).unwrap(),
            CompanionTarget::Android
        );
    }
    assert_eq!(
        resolve_active_companion_target(None, "macos").unwrap(),
        CompanionTarget::Macos
    );
}

#[test]
fn companion_pair_uri_validation_accepts_valid_and_rejects_malicious_inputs() {
    let uri = sample_pair_uri();
    let parsed = validate_companion_pair_uri(&uri).expect("canonical nv://pair URI must pass");
    assert_eq!(parsed.host, "127.0.0.1");
    assert_eq!(parsed.quic_port, Some(8091));
    assert_eq!(parsed.wss_port, Some(8092));
    assert_eq!(parsed.token, "secret_tok-123");
    assert!(parsed.cert_sha256.is_some());

    // IPv6 literal and hostname forms are accepted.
    assert!(validate_companion_pair_uri(
        "nv://pair?host=[::1]&quic=8091&wss=8092&token=tok"
    )
    .is_ok());
    assert!(validate_companion_pair_uri(
        "nv://pair?host=workstation.local&wss=8092&token=tok"
    )
    .is_ok());

    let rejected = [
        "",
        "http://127.0.0.1:8088",
        "https://nativeview.org/docs",
        "file:///etc/passwd",
        "nv://open?url=https%3A%2F%2Fnativeview.org",
        "nv://home",
        "nv://pair",
        "nv://pair?quic=8091&wss=8092",
        "nv://pair?host=127.0.0.1",
        "nv://pair?host=127.0.0.1&quic=8091&cert_hash=nothex",
        "nv://pair?host=127.0.0.1&quic=8091\nrm -rf /",
        "nv://pair?host=127.0.0.1&quic=8091\r\n",
        "nv://pair?host=127.0.0.1&quic=8091\0",
        "nv://pair?host=127.0.0.1&quic=8091\x1b[31m",
        "nv://pair?host=127.0.0.1&quic=8091;echo+pwn",
        "nv://pair?host=127.0.0.1&quic=8091|id",
        "nv://pair?host=127.0.0.1&quic=8091$(id)",
        "nv://pair?host=127.0.0.1&quic=8091`id`",
        "nv://pair?host=127.0.0.1&quic=8091'&token=a",
        "nv://pair?host=127.0.0.1&quic=8091\"&token=a",
        "nv://pair?host=127.0.0.1&quic=8091 &token=a",
        "nv://pair?host=127.0.0.1&quic=8091&token=%0a",
        "nv://pair?host=127.0.0.1&quic=8091&token=%0D",
        "nv://pair?host=127.0.0.1&quic=8091&token=%00",
        "nv://pair?host=127.0.0.1&quic=8091&token=%ZZ",
        " nv://pair?host=127.0.0.1&quic=8091",
    ];
    for bad in rejected {
        assert!(
            validate_companion_pair_uri(bad).is_err(),
            "expected URI to be rejected: {bad:?}"
        );
    }

    let too_long = format!("nv://pair?host=127.0.0.1&quic=8091&token={}", "a".repeat(2100));
    assert!(validate_companion_pair_uri(&too_long).is_err());
}

#[test]
fn companion_launch_command_specs_cover_all_five_platforms() {
    let uri = sample_pair_uri();

    // 1. macOS: `open <uri>`
    assert_eq!(
        build_companion_launch_command(CompanionTarget::Macos, &uri, None).unwrap(),
        CompanionLaunchCommand {
            program: "open".to_owned(),
            args: vec![uri.clone()],
        }
    );

    // 2. iOS Simulator: `xcrun simctl openurl booted <uri>` (or explicit UDID)
    assert_eq!(
        build_companion_launch_command(CompanionTarget::IosSim, &uri, None).unwrap(),
        CompanionLaunchCommand {
            program: "xcrun".to_owned(),
            args: vec![
                "simctl".to_owned(),
                "openurl".to_owned(),
                "booted".to_owned(),
                uri.clone(),
            ],
        }
    );
    assert_eq!(
        build_companion_launch_command(
            CompanionTarget::IosSim,
            &uri,
            Some("11111111-2222-3333-4444-555555555555"),
        )
        .unwrap(),
        CompanionLaunchCommand {
            program: "xcrun".to_owned(),
            args: vec![
                "simctl".to_owned(),
                "openurl".to_owned(),
                "11111111-2222-3333-4444-555555555555".to_owned(),
                uri.clone(),
            ],
        }
    );

    // 3. Android: `adb [-s <serial>] shell am start -a android.intent.action.VIEW -d '<uri>'`
    assert_eq!(
        build_companion_launch_command(CompanionTarget::Android, &uri, None).unwrap(),
        CompanionLaunchCommand {
            program: "adb".to_owned(),
            args: vec![
                "shell".to_owned(),
                "am".to_owned(),
                "start".to_owned(),
                "-a".to_owned(),
                "android.intent.action.VIEW".to_owned(),
                "-d".to_owned(),
                format!("'{uri}'"),
            ],
        }
    );
    assert_eq!(
        build_companion_launch_command(CompanionTarget::Android, &uri, Some("emulator-5554"))
            .unwrap(),
        CompanionLaunchCommand {
            program: "adb".to_owned(),
            args: vec![
                "-s".to_owned(),
                "emulator-5554".to_owned(),
                "shell".to_owned(),
                "am".to_owned(),
                "start".to_owned(),
                "-a".to_owned(),
                "android.intent.action.VIEW".to_owned(),
                "-d".to_owned(),
                format!("'{uri}'"),
            ],
        }
    );

    // 4. Windows: `cmd /C start "" <uri with ^&>`
    assert_eq!(
        build_companion_launch_command(CompanionTarget::Windows, &uri, None).unwrap(),
        CompanionLaunchCommand {
            program: "cmd".to_owned(),
            args: vec![
                "/C".to_owned(),
                "start".to_owned(),
                String::new(),
                uri.replace('&', "^&"),
            ],
        }
    );

    // 5. Linux: `xdg-open <uri>`
    assert_eq!(
        build_companion_launch_command(CompanionTarget::Linux, &uri, None).unwrap(),
        CompanionLaunchCommand {
            program: "xdg-open".to_owned(),
            args: vec![uri.clone()],
        }
    );

    // Invalid URI or injected device selector must be rejected before producing any command.
    assert!(build_companion_launch_command(
        CompanionTarget::Macos,
        "https://evil.example/foo",
        None
    )
    .is_err());
    assert!(build_companion_launch_command(
        CompanionTarget::Android,
        &uri,
        Some("emulator-5554;rm -rf /")
    )
    .is_err());
}

#[test]
fn mdns_txt_records_and_commands_advertise_only_public_fields_never_secrets() {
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

    // Security invariant: Bearer token and private key material must NEVER appear in TXT records.
    for entry in &txt {
        let (key, value) = entry.split_once('=').expect("TXT entry must be key=value");
        assert!(
            matches!(key, "name" | "host" | "quic" | "wss"),
            "unexpected TXT key '{key}' in '{entry}'"
        );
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

    // Linux `avahi-publish-service` command spec.
    let linux_cmd =
        plan_mdns_command_for_os("linux", &record).expect("linux uses avahi-publish-service");
    assert_eq!(linux_cmd.program, "avahi-publish-service");
    assert_eq!(
        linux_cmd.args,
        vec![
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

    // Sanitization & validation edge cases.
    let long_name = format!("app\n\r=with-control-{}", "x".repeat(80));
    let sanitized = MdnsServiceRecord::new(&long_name, "10.0.0.5", 0, 8092).unwrap();
    assert!(sanitized.name.len() <= 63);
    assert!(!sanitized.name.contains('\n'));
    assert!(!sanitized.name.contains('='));
    assert_eq!(sanitized.service_port(), 8092);

    assert!(MdnsServiceRecord::new("app", "", 8091, 8092).is_err());
    assert!(MdnsServiceRecord::new("app", "192.168.1.1\n", 8091, 8092).is_err());
    assert!(MdnsServiceRecord::new("app", "192.168.1.1=bad", 8091, 8092).is_err());
    assert!(MdnsServiceRecord::new("app", "192.168.1.1", 0, 0).is_err());
}

#[test]
fn mdns_udp_announcement_packet_encodes_ptr_srv_txt_a_and_goodbye_without_secrets() {
    let record = MdnsServiceRecord::new("studio-app", "192.168.1.55", 8091, 8092).unwrap();
    let pkt = encode_mdns_announcement_packet(&record, 120);

    // DNS Header: ID=0, Flags=0x8400 (QR=1, AA=1), QDCOUNT=0, ANCOUNT=4 (PTR+SRV+TXT+A).
    assert!(pkt.len() > 12);
    assert_eq!(&pkt[0..2], &0u16.to_be_bytes());
    assert_eq!(&pkt[2..4], &0x8400u16.to_be_bytes());
    assert_eq!(&pkt[4..6], &0u16.to_be_bytes());
    assert_eq!(&pkt[6..8], &4u16.to_be_bytes());

    let contains = |needle: &[u8]| pkt.windows(needle.len()).any(|w| w == needle);
    assert!(contains(b"_nativeview-dev"));
    assert!(contains(b"name=studio-app"));
    assert!(contains(b"host=192.168.1.55"));
    assert!(contains(b"quic=8091"));
    assert!(contains(b"wss=8092"));
    assert!(contains(&[192, 168, 1, 55]));
    assert!(!contains(b"token="));
    assert!(!contains(b"cert_hash="));

    // Hostname (non-IPv4) emits 3 answer records (PTR + SRV + TXT, no A record).
    let host_rec = MdnsServiceRecord::new("studio-app", "devbox.local", 8091, 8092).unwrap();
    let host_pkt = encode_mdns_announcement_packet(&host_rec, 120);
    assert_eq!(&host_pkt[6..8], &3u16.to_be_bytes());

    // TTL=0 goodbye packet encodes cleanly with same record count.
    let goodbye = encode_mdns_announcement_packet(&record, 0);
    assert_eq!(&goodbye[6..8], &4u16.to_be_bytes());
    assert_eq!(goodbye.len(), pkt.len());
}

#[test]
fn mdns_advertisement_guard_drop_terminates_child_promptly() {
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
    let mut stdout = child.stdout.take().expect("piped stdout");
    let guard = MdnsAdvertisementGuard::from_child_for_test(child);

    let t0 = Instant::now();
    drop(guard);

    let mut buf = Vec::new();
    stdout.read_to_end(&mut buf).expect("stdout closes on kill");
    assert!(
        t0.elapsed() < Duration::from_secs(5),
        "MdnsAdvertisementGuard drop must kill child promptly (took {:?})",
        t0.elapsed()
    );
}
