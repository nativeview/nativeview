//! Integration TDD suite for the Rust HTTP engine: HTTP/2 multiplexing, trailers, cancellation,
//! GOAWAY retry, flow control, SPKI SHA-256 certificate pinning (leaf/intermediate/root/decoy),
//! mTLS client certificates (valid/expired/untrusted/malformed), TLS version bounds, and H2 401/407.
#![cfg(all(feature = "https", not(target_arch = "wasm32")))]
#![allow(clippy::unwrap_used, clippy::disallowed_methods)]

#[path = "../support/mod.rs"]
mod support;
mod edge_cases;

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use nativeview_http::{
    AuthChallengeDecision, AuthResponse, DirectHttpEngine, HttpAuthChallengeKind,
    HttpAuthDecisionKind, HttpClient, HttpClientConfig, HttpClientIdentity, HttpError, HttpHeader,
    HttpHostPin, HttpHybrid, HttpProtocol, HttpProxyConfig, HttpRequest, HttpSsrfPolicy,
    HttpTlsConfig, HttpTlsVersion, SsrfPolicy, default_session_config, rust_engine_capabilities,
    tls_config_from_spec,
};
use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair, PublicKeyData};
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::server::WebPkiClientVerifier;
use sha2::{Digest, Sha256};

use support::EventSinkGuard;

pub(crate) const H2_PREFACE: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";

pub(crate) struct TestPki {
    pub root_cert: rcgen::Certificate, pub root_pin: Vec<u8>,
    pub inter_cert: rcgen::Certificate, pub inter_pin: Vec<u8>,
    pub server_cert: rcgen::Certificate, pub server_key: KeyPair, pub server_pin: Vec<u8>,
    pub client_ca: rcgen::Certificate,
    pub client_cert: rcgen::Certificate, pub client_key: KeyPair,
    pub expired_client_cert: rcgen::Certificate, pub expired_client_key: KeyPair,
}

pub(crate) fn spki_sha256(key: &KeyPair) -> Vec<u8> {
    Sha256::digest(key.subject_public_key_info()).to_vec()
}

pub(crate) fn build_pki() -> TestPki {
    let mk_ca = |cn: &str| {
        let key = KeyPair::generate().unwrap();
        let mut p = CertificateParams::new(Vec::new()).unwrap();
        p.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        p.distinguished_name.push(rcgen::DnType::CommonName, cn);
        (p.self_signed(&key).unwrap(), spki_sha256(&key), Issuer::new(p, key))
    };
    let mk_leaf = |names: &[&str], eku, issuer: &Issuer<'_, KeyPair>, expired: bool| {
        let key = KeyPair::generate().unwrap();
        let mut p = CertificateParams::new(names.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>()).unwrap();
        p.extended_key_usages = vec![eku];
        if expired {
            p.not_before = rcgen::date_time_ymd(2020, 1, 1);
            p.not_after = rcgen::date_time_ymd(2021, 1, 1);
        }
        (p.signed_by(&key, issuer).unwrap(), key)
    };
    let (root_cert, root_pin, root_issuer) = mk_ca("NV Test Root CA");
    let inter_key = KeyPair::generate().unwrap();
    let mut inter_p = CertificateParams::new(Vec::new()).unwrap();
    inter_p.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    inter_p.distinguished_name.push(rcgen::DnType::CommonName, "NV Test Inter CA");
    let (inter_cert, inter_pin, inter_issuer) = (
        inter_p.signed_by(&inter_key, &root_issuer).unwrap(),
        spki_sha256(&inter_key),
        Issuer::new(inter_p, inter_key),
    );
    let (server_cert, server_key) = mk_leaf(&["localhost", "api.example.test"], rcgen::ExtendedKeyUsagePurpose::ServerAuth, &inter_issuer, false);
    let server_pin = spki_sha256(&server_key);
    let (client_ca, _, cca_issuer) = mk_ca("NV Test Client CA");
    let (client_cert, client_key) = mk_leaf(&["client.test"], rcgen::ExtendedKeyUsagePurpose::ClientAuth, &cca_issuer, false);
    let (expired_client_cert, expired_client_key) = mk_leaf(&["expired.test"], rcgen::ExtendedKeyUsagePurpose::ClientAuth, &cca_issuer, true);
    TestPki {
        root_cert, root_pin, inter_cert, inter_pin, server_cert, server_key, server_pin,
        client_ca, client_cert, client_key, expired_client_cert, expired_client_key,
    }
}

pub(crate) fn srv_tls(
    chain: Vec<CertificateDer<'static>>,
    key: &KeyPair,
    versions: &[&'static rustls::SupportedProtocolVersion],
    alpn: Vec<Vec<u8>>,
    client_ca: Option<CertificateDer<'static>>,
) -> Arc<rustls::ServerConfig> {
    let prov = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let b = rustls::ServerConfig::builder_with_provider(Arc::clone(&prov)).with_protocol_versions(versions).unwrap();
    let b = match client_ca {
        Some(ca) => {
            let mut roots = rustls::RootCertStore::empty();
            roots.add(ca).unwrap();
            b.with_client_cert_verifier(WebPkiClientVerifier::builder_with_provider(Arc::new(roots), prov).build().unwrap())
        }
        None => b.with_no_client_auth(),
    };
    let mut cfg = b.with_single_cert(chain, PrivateKeyDer::Pkcs8(key.serialize_der().into())).unwrap();
    cfg.alpn_protocols = alpn;
    Arc::new(cfg)
}

pub(crate) fn base_tls(pki: &TestPki) -> HttpTlsConfig {
    HttpTlsConfig {
        min_version: HttpTlsVersion::Tls12, max_version: HttpTlsVersion::Tls13,
        spki_sha256_pins: Vec::new(), extra_ca_pem: vec![pki.root_cert.pem().into_bytes()], client_identity: None,
    }
}

pub(crate) fn client_from_tls(tls: &HttpTlsConfig) -> HttpClient {
    HttpClient::with_config(HttpClientConfig {
        ssrf_policy: SsrfPolicy::AllowLoopback, tls_config: Some(tls_config_from_spec(tls).unwrap()),
        ..HttpClientConfig::default()
    })
}

pub(crate) fn h2_write(w: &mut (impl Write + ?Sized), ftype: u8, flags: u8, sid: u32, payload: &[u8]) {
    let mut hdr = [0u8; 9];
    hdr[..3].copy_from_slice(&(payload.len() as u32).to_be_bytes()[1..]);
    hdr[3] = ftype; hdr[4] = flags;
    hdr[5..9].copy_from_slice(&(sid & 0x7FFF_FFFF).to_be_bytes());
    let _ = w.write_all(&hdr);
    let _ = w.write_all(payload);
    let _ = w.flush();
}

pub(crate) fn h2_read(r: &mut impl Read) -> Option<(u8, u8, u32, Vec<u8>)> {
    let mut hdr = [0u8; 9];
    r.read_exact(&mut hdr).ok()?;
    let len = ((hdr[0] as usize) << 16) | ((hdr[1] as usize) << 8) | (hdr[2] as usize);
    let sid = u32::from_be_bytes([hdr[5], hdr[6], hdr[7], hdr[8]]) & 0x7FFF_FFFF;
    let mut payload = vec![0u8; len];
    if len > 0 { r.read_exact(&mut payload).ok()?; }
    Some((hdr[3], hdr[4], sid, payload))
}

pub(crate) fn h2_enc(headers: &[(&str, &str)]) -> Vec<u8> {
    let mut out = Vec::new();
    for &(k, v) in headers {
        out.push(0x00);
        for s in [k.as_bytes(), v.as_bytes()] {
            if s.len() < 127 { out.push(s.len() as u8); } else {
                out.push(127);
                let mut rem = s.len() - 127;
                while rem >= 128 { out.push(((rem & 0x7F) as u8) | 0x80); rem >>= 7; }
                out.push(rem as u8);
            }
            out.extend_from_slice(s);
        }
    }
    out
}

pub(crate) fn h2_dec_req(block: &[u8]) -> Vec<(String, String)> {
    const NAMES: &[(usize, &str, &str)] = &[
        (1, ":authority", ""), (2, ":method", "GET"), (3, ":method", "POST"), (4, ":path", "/"),
        (6, ":scheme", "http"), (7, ":scheme", "https"), (16, "accept-encoding", "gzip, deflate"),
        (23, "authorization", ""), (28, "content-length", ""), (31, "content-type", ""),
        (32, "cookie", ""), (46, "location", ""), (58, "user-agent", ""),
    ];
    let ri = |b: &[u8], p: &mut usize, bits: u8| -> usize {
        let m = ((1u16 << bits) - 1) as u8;
        let mut v = usize::from(b[*p] & m);
        *p += 1;
        if v < usize::from(m) { return v; }
        let mut sh = 0;
        loop {
            let x = b[*p]; *p += 1;
            v += usize::from(x & 0x7F) << sh;
            if x & 0x80 == 0 { return v; }
            sh += 7;
        }
    };
    let rs = |b: &[u8], p: &mut usize| -> String {
        let l = ri(b, p, 7);
        let s = String::from_utf8_lossy(&b[*p..*p + l]).into_owned();
        *p += l;
        s
    };
    let (mut p, mut out) = (0, Vec::new());
    while p < block.len() {
        if block[p] & 0x80 != 0 {
            let i = ri(block, &mut p, 7);
            if let Some(&(_, n, v)) = NAMES.iter().find(|&&(idx, _, _)| idx == i) { out.push((n.into(), v.into())); }
        } else {
            let i = ri(block, &mut p, 4);
            let name = if i == 0 { rs(block, &mut p) } else {
                NAMES.iter().find(|&&(idx, _, _)| idx == i).map_or_else(|| format!("idx-{i}"), |&(_, n, _)| n.into())
            };
            let val = rs(block, &mut p);
            out.push((name, val));
        }
    }
    out
}

pub(crate) fn h2_reply(w: &mut (impl Write + ?Sized), sid: u32, headers: &[(&str, &str)], body: &[u8]) {
    let flags = if body.is_empty() { 0x5 } else { 0x4 };
    h2_write(w, 0x1, flags, sid, &h2_enc(headers));
    if !body.is_empty() {
        h2_write(w, 0x0, 0x1, sid, body);
    }
}

pub(crate) fn h2_finish(tls: &mut rustls::StreamOwned<rustls::ServerConnection, std::net::TcpStream>) {
    tls.conn.send_close_notify();
    let _ = tls.flush();
    let _ = tls.sock.shutdown(std::net::Shutdown::Write);
    let _ = tls.sock.set_read_timeout(Some(Duration::from_millis(50)));
    let mut sink = [0u8; 64];
    while tls.read(&mut sink).is_ok_and(|n| n > 0) {}
}

pub(crate) fn h2_serve_conn(
    tls: &mut rustls::StreamOwned<rustls::ServerConnection, std::net::TcpStream>,
    once: bool,
    mut on_req: impl FnMut(&mut rustls::StreamOwned<rustls::ServerConnection, std::net::TcpStream>, u32, &[(String, String)]),
) {
    while let Some((ft, fl, sid, payload)) = h2_read(tls) {
        if ft == 0x4 && fl & 0x1 == 0 {
            h2_write(tls, 0x4, 0x1, 0, &[]);
        } else if ft == 0x1 {
            on_req(tls, sid, &h2_dec_req(&payload));
            if once {
                h2_finish(tls);
                break;
            }
        }
    }
}

pub(crate) fn h2_hdr<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
}

pub(crate) fn accept_h2(listener: &TcpListener, cfg: Arc<rustls::ServerConfig>) -> Option<rustls::StreamOwned<rustls::ServerConnection, std::net::TcpStream>> {
    let (tcp, _) = listener.accept().ok()?;
    let mut tls = rustls::StreamOwned::new(rustls::ServerConnection::new(cfg).unwrap(), tcp);
    let mut pre = [0u8; 24];
    tls.read_exact(&mut pre).ok()?;
    assert_eq!(&pre, H2_PREFACE);
    h2_write(&mut tls, 0x4, 0x0, 0, &[]);
    Some(tls)
}

fn serve_h1_tls(cfg: Arc<rustls::ServerConfig>, accepts: usize) -> (u16, Arc<AtomicUsize>, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let reqs = Arc::new(AtomicUsize::new(0));
    let reqs_srv = Arc::clone(&reqs);
    let h = thread::spawn(move || {
        for _ in 0..accepts {
            let Ok((tcp, _)) = listener.accept() else { break };
            let mut tls = rustls::StreamOwned::new(rustls::ServerConnection::new(Arc::clone(&cfg)).unwrap(), tcp);
            if support::read_http_req_head(&mut tls).is_some() {
                reqs_srv.fetch_add(1, Ordering::SeqCst);
                let _ = tls.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\nsecure");
                tls.conn.send_close_notify();
                let _ = tls.flush();
            }
        }
    });
    (port, reqs, h)
}

#[test]
fn h2_multiplexes_concurrent_streams_trailers_and_large_flow_controlled_bodies() {
    assert!(rust_engine_capabilities().http2 && !rust_engine_capabilities().http3);
    let pki = build_pki();
    let cfg = srv_tls(vec![pki.server_cert.der().clone(), pki.inter_cert.der().clone()], &pki.server_key, rustls::ALL_VERSIONS, vec![b"h2".to_vec()], None);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let accepts = Arc::new(AtomicUsize::new(0));
    let accepts_srv = Arc::clone(&accepts);
    let big_body: Vec<u8> = (0..1_400_000usize).map(|i| (i % 251) as u8).collect();
    let big_srv = big_body.clone();

    let server = thread::spawn(move || {
        let mut tls = accept_h2(&listener, Arc::clone(&cfg)).unwrap();
        accepts_srv.fetch_add(1, Ordering::SeqCst);
        h2_write(&mut tls, 0x8, 0x0, 0, &(2 * 1024 * 1024u32).to_be_bytes());
        let (mut reqs, mut handled) = (HashMap::<u32, (Vec<(String, String)>, Vec<u8>)>::new(), 0);
        let reply = |tls: &mut dyn Write, sid: u32, hdrs: &[(String, String)], body: &[u8]| match h2_hdr(hdrs, ":path").unwrap_or("/") {
            "/trailers" => {
                h2_write(&mut *tls, 0x1, 0x4, sid, &h2_enc(&[(":status", "100")]));
                h2_write(&mut *tls, 0x1, 0x4, sid, &h2_enc(&[(":status", "200"), ("content-type", "text/plain")]));
                h2_write(&mut *tls, 0x0, 0x0, sid, b"with-trailers");
                h2_write(&mut *tls, 0x1, 0x5, sid, &h2_enc(&[("x-digest", "sha256-ok")]));
            }
            "/echo" => {
                let ls = body.len().to_string();
                h2_write(&mut *tls, 0x1, 0x4, sid, &h2_enc(&[(":status", "200"), ("content-length", &ls)]));
                for (i, ch) in body.chunks(16_384).enumerate() {
                    h2_write(&mut *tls, 0x0, u8::from((i + 1) * 16_384 >= body.len()), sid, ch);
                }
            }
            other => h2_reply(&mut *tls, sid, &[(":status", "200")], format!("ok:{other}").as_bytes()),
        };
        while handled < 6 {
            let Some((ft, fl, sid, payload)) = h2_read(&mut tls) else { break };
            match ft {
                0x4 if fl & 0x1 == 0 => h2_write(&mut tls, 0x4, 0x1, 0, &[]),
                0x1 => {
                    reqs.insert(sid, (h2_dec_req(&payload), Vec::new()));
                    if fl & 0x1 != 0 { let (h, b) = reqs.remove(&sid).unwrap(); reply(&mut tls, sid, &h, &b); handled += 1; }
                }
                0x0 => {
                    if let Some((_, buf)) = reqs.get_mut(&sid) { buf.extend_from_slice(&payload); }
                    if !payload.is_empty() {
                        let inc = (payload.len() as u32).to_be_bytes();
                        h2_write(&mut tls, 0x8, 0x0, 0, &inc);
                        h2_write(&mut tls, 0x8, 0x0, sid, &inc);
                    }
                    if fl & 0x1 != 0 && let Some((h, b)) = reqs.remove(&sid) { reply(&mut tls, sid, &h, &b); handled += 1; }
                }
                _ => {}
            }
        }
        let mut tls2 = accept_h2(&listener, cfg).unwrap();
        let (mut win, mut req_sid) = (65_535i64, 0u32);
        while req_sid == 0 {
            let (ft, fl, sid, payload) = h2_read(&mut tls2).unwrap();
            if ft == 0x4 && fl & 0x1 == 0 {
                for ch in payload.as_chunks::<6>().0 {
                    if u16::from_be_bytes([ch[0], ch[1]]) == 4 { win = i64::from(u32::from_be_bytes([ch[2], ch[3], ch[4], ch[5]])); }
                }
                h2_write(&mut tls2, 0x4, 0x1, 0, &[]);
            } else if ft == 0x1 { req_sid = sid; }
        }
        let ls = big_srv.len().to_string();
        h2_write(&mut tls2, 0x1, 0x4, req_sid, &h2_enc(&[(":status", "200"), ("content-length", &ls)]));
        let mut off = 0;
        while off < big_srv.len() {
            while win <= 0 {
                let (ft, _, sid, payload) = h2_read(&mut tls2).unwrap();
                if ft == 0x8 && sid == req_sid { win += i64::from(u32::from_be_bytes(payload[..4].try_into().unwrap()) & 0x7FFF_FFFF); }
            }
            let take = (big_srv.len() - off).min(16_384).min(win as usize);
            h2_write(&mut tls2, 0x0, u8::from(off + take == big_srv.len()), req_sid, &big_srv[off..off + take]);
            off += take;
            win -= take as i64;
        }
        h2_finish(&mut tls2);
    });

    let client = client_from_tls(&base_tls(&pki));
    let base = format!("https://localhost:{port}");
    let first = client.send(&HttpRequest::get(format!("{base}/prime"))).unwrap();
    assert_eq!((first.protocol, first.body.as_slice()), (HttpProtocol::Http2, &b"ok:/prime"[..]));

    let handles: Vec<_> = (0..3).map(|i| {
        let (c, u) = (client.clone(), format!("{base}/mux-{i}"));
        thread::spawn(move || c.send(&HttpRequest::get(u)).unwrap())
    }).collect();
    for (i, h) in handles.into_iter().enumerate() {
        let r = h.join().unwrap();
        assert_eq!((r.protocol, r.metrics.as_ref().unwrap().reused_connection), (HttpProtocol::Http2, true));
        assert_eq!(r.body, format!("ok:/mux-{i}").as_bytes());
    }
    let tr = client.send(&HttpRequest::get(format!("{base}/trailers"))).unwrap();
    assert_eq!((tr.protocol, tr.body.as_slice()), (HttpProtocol::Http2, &b"with-trailers"[..]));
    let payload = vec![0x5Au8; 90_000];
    let echoed = client.send(&HttpRequest::post(format!("{base}/echo"), payload.clone())).unwrap();
    assert_eq!((echoed.protocol, echoed.body), (HttpProtocol::Http2, payload));
    assert_eq!(accepts.load(Ordering::SeqCst), 1);

    client.clear_pool();
    let big_resp = client.send(&HttpRequest::get(format!("{base}/big"))).unwrap();
    assert_eq!((big_resp.protocol, big_resp.body), (HttpProtocol::Http2, big_body));
    client.clear_pool();
    server.join().unwrap();
}

#[test]
fn h2_stream_cancellation_sends_rst_stream_without_killing_sibling_and_goaway_retries() {
    let pki = build_pki();
    let cfg = srv_tls(vec![pki.server_cert.der().clone(), pki.inter_cert.der().clone()], &pki.server_key, rustls::ALL_VERSIONS, vec![b"h2".to_vec()], None);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let saw_rst = Arc::new(AtomicBool::new(false));
    let saw_rst_srv = Arc::clone(&saw_rst);
    let accepts = Arc::new(AtomicUsize::new(0));
    let accepts_srv = Arc::clone(&accepts);

    let server = thread::spawn(move || {
        let mut tls1 = accept_h2(&listener, Arc::clone(&cfg)).unwrap();
        accepts_srv.fetch_add(1, Ordering::SeqCst);
        let mut slow_sid = 0u32;
        while let Some((ft, fl, sid, payload)) = h2_read(&mut tls1) {
            match ft {
                0x4 if fl & 0x1 == 0 => h2_write(&mut tls1, 0x4, 0x1, 0, &[]),
                0x1 => match h2_hdr(&h2_dec_req(&payload), ":path").unwrap_or("/") {
                    "/slow" => { slow_sid = sid; h2_write(&mut tls1, 0x1, 0x4, sid, &h2_enc(&[(":status", "200")])); }
                    "/fast" => h2_reply(&mut tls1, sid, &[(":status", "200")], b"sibling-ok"),
                    "/goaway" => {
                        let mut ga = (sid.saturating_sub(2)).to_be_bytes().to_vec();
                        ga.extend_from_slice(&0u32.to_be_bytes());
                        h2_write(&mut tls1, 0x7, 0x0, 0, &ga);
                        h2_finish(&mut tls1);
                        break;
                    }
                    _ => {}
                },
                0x3 if sid == slow_sid => saw_rst_srv.store(true, Ordering::SeqCst),
                _ => {}
            }
        }
        let mut tls2 = accept_h2(&listener, cfg).unwrap();
        accepts_srv.fetch_add(1, Ordering::SeqCst);
        h2_serve_conn(&mut tls2, true, |tls, sid, hdrs| {
            assert_eq!(h2_hdr(hdrs, ":path"), Some("/goaway"));
            h2_reply(tls, sid, &[(":status", "200")], b"retried-ok");
        });
    });

    let client = client_from_tls(&base_tls(&pki));
    let base = format!("https://localhost:{port}");
    let slow = client.open_response_stream(&HttpRequest::get(format!("{base}/slow"))).unwrap();
    assert_eq!(slow.head().protocol, HttpProtocol::Http2);
    drop(slow);

    let sibling = client.send(&HttpRequest::get(format!("{base}/fast"))).unwrap();
    assert!(sibling.metrics.as_ref().unwrap().reused_connection);
    assert_eq!((sibling.protocol, sibling.body.as_slice()), (HttpProtocol::Http2, &b"sibling-ok"[..]));
    assert!(saw_rst.load(Ordering::SeqCst));

    let retried = client.send(&HttpRequest::get(format!("{base}/goaway"))).unwrap();
    assert_eq!((retried.protocol, retried.body.as_slice()), (HttpProtocol::Http2, &b"retried-ok"[..]));
    assert_eq!(accepts.load(Ordering::SeqCst), 2);
    client.clear_pool();
    server.join().unwrap();
}

#[test]
fn spki_pinning_verifies_leaf_intermediate_and_root_and_rejects_mismatch_and_decoy() {
    let pki = build_pki();
    let decoy = rcgen::generate_simple_self_signed(vec!["decoy.test".into()]).unwrap();
    let cfg = srv_tls(
        vec![pki.server_cert.der().clone(), pki.inter_cert.der().clone(), decoy.cert.der().clone()],
        &pki.server_key,
        rustls::ALL_VERSIONS,
        vec![b"http/1.1".to_vec()],
        None,
    );
    let (port, reqs, handle) = serve_h1_tls(cfg, 6);
    let url = format!("https://localhost:{port}/secret");
    let with_pin = |mut tls: HttpTlsConfig, pin: Vec<u8>| {
        tls.spki_sha256_pins = vec![HttpHostPin { host: "localhost".into(), spki_sha256_pins: vec![pin], include_subdomains: false }];
        tls
    };
    for pin in [pki.server_pin.clone(), pki.inter_pin.clone(), pki.root_pin.clone()] {
        assert_eq!(client_from_tls(&with_pin(base_tls(&pki), pin)).send(&HttpRequest::get(&url)).unwrap().body, b"secure");
    }
    assert_eq!(reqs.load(Ordering::SeqCst), 3);

    let mut secret = HttpRequest::get(&url);
    secret.headers.push(HttpHeader { name: "Authorization".into(), value: "Bearer secret".into() });
    assert!(matches!(
        client_from_tls(&with_pin(base_tls(&pki), vec![0x99; 32])).send(&secret),
        Err(HttpError::CertificatePinMismatch { ref host }) if host == "localhost"
    ));
    assert!(matches!(
        client_from_tls(&with_pin(base_tls(&pki), spki_sha256(&decoy.signing_key))).send(&secret),
        Err(HttpError::CertificatePinMismatch { .. })
    ));
    let untrusted = with_pin(HttpTlsConfig { extra_ca_pem: Vec::new(), ..base_tls(&pki) }, pki.server_pin.clone());
    assert!(matches!(client_from_tls(&untrusted).send(&HttpRequest::get(&url)), Err(HttpError::Io(_))));
    assert_eq!(reqs.load(Ordering::SeqCst), 3);
    handle.join().unwrap();
}

#[test]
fn mtls_presents_valid_identity_over_h2_and_rejects_expired_invalid_and_untrusted() {
    let pki = build_pki();
    for bad in [
        HttpClientIdentity::Pem { cert_pem: b"bad".to_vec(), key_pem: pki.client_key.serialize_pem().into_bytes() },
        HttpClientIdentity::Pem { cert_pem: pki.client_cert.pem().into_bytes(), key_pem: b"bad".to_vec() },
        HttpClientIdentity::Pem { cert_pem: pki.client_cert.pem().into_bytes(), key_pem: b"-----BEGIN ENCRYPTED PRIVATE KEY-----\nAAAA\n-----END ENCRYPTED PRIVATE KEY-----".to_vec() },
        HttpClientIdentity::Pem { cert_pem: pki.client_cert.pem().into_bytes(), key_pem: pki.server_key.serialize_pem().into_bytes() },
    ] {
        let tls = HttpTlsConfig { client_identity: Some(bad), ..base_tls(&pki) };
        assert!(matches!(tls_config_from_spec(&tls), Err(HttpError::InvalidRequest(_))));
    }

    let cfg = srv_tls(vec![pki.server_cert.der().clone(), pki.inter_cert.der().clone()], &pki.server_key, &[&rustls::version::TLS12], vec![b"h2".to_vec(), b"http/1.1".to_vec()], Some(pki.client_ca.der().clone()));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(AtomicUsize::new(0));
    let seen_srv = Arc::clone(&seen);
    let server = thread::spawn(move || {
        for _ in 0..4 {
            let Some(mut tls) = accept_h2(&listener, Arc::clone(&cfg)) else { continue };
            if tls.conn.peer_certificates().is_some_and(|c| !c.is_empty()) { seen_srv.fetch_add(1, Ordering::SeqCst); }
            h2_serve_conn(&mut tls, true, |t, sid, _| h2_reply(t, sid, &[(":status", "200")], b"mtls-h2-ok"));
        }
    });

    let url = format!("https://localhost:{port}/mtls");
    assert!(client_from_tls(&base_tls(&pki)).send(&HttpRequest::get(&url)).is_err());

    let rogue = rcgen::generate_simple_self_signed(vec!["rogue".into()]).unwrap();
    for (cert, key) in [
        (pki.expired_client_cert.pem(), pki.expired_client_key.serialize_pem()),
        (rogue.cert.pem(), rogue.signing_key.serialize_pem()),
    ] {
        let mut t = base_tls(&pki);
        t.client_identity = Some(HttpClientIdentity::Pem { cert_pem: cert.into_bytes(), key_pem: key.into_bytes() });
        assert!(client_from_tls(&t).send(&HttpRequest::get(&url)).is_err());
    }

    let mut engine = DirectHttpEngine::new();
    let mut scfg = default_session_config();
    scfg.ssrf_policy = HttpSsrfPolicy::AllowLoopback;
    scfg.tls.extra_ca_pem = vec![pki.root_cert.pem().into_bytes()];
    scfg.tls.client_identity = Some(HttpClientIdentity::Pem {
        cert_pem: pki.client_cert.pem().into_bytes(),
        key_pem: pki.client_key.serialize_pem().into_bytes(),
    });
    let session = engine.create_session(scfg).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    engine.send_with_session(1, session, HttpRequest::get(&url), move |r| { let _ = tx.send(r); });
    let resp = rx.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
    assert_eq!((resp.protocol, resp.body.as_slice()), (HttpProtocol::Http2, &b"mtls-h2-ok"[..]));
    assert_eq!(seen.load(Ordering::SeqCst), 1);
    engine.close_session(session).unwrap();
    server.join().unwrap();
}

#[test]
fn tls_version_bounds_and_h2_auth_401_407_dispatch() {
    let pki = build_pki();
    let chain = vec![pki.server_cert.der().clone(), pki.inter_cert.der().clone()];
    let (p12, _, h12) = serve_h1_tls(srv_tls(chain.clone(), &pki.server_key, &[&rustls::version::TLS12], vec![b"http/1.1".to_vec()], None), 2);
    let (p13, _, h13) = serve_h1_tls(srv_tls(chain.clone(), &pki.server_key, &[&rustls::version::TLS13], vec![b"http/1.1".to_vec()], None), 2);
    let only12 = HttpTlsConfig { min_version: HttpTlsVersion::Tls12, max_version: HttpTlsVersion::Tls12, ..base_tls(&pki) };
    let only13 = HttpTlsConfig { min_version: HttpTlsVersion::Tls13, max_version: HttpTlsVersion::Tls13, ..base_tls(&pki) };
    assert!(client_from_tls(&only12).send(&HttpRequest::get(format!("https://localhost:{p12}/"))).is_ok());
    assert!(client_from_tls(&only13).send(&HttpRequest::get(format!("https://localhost:{p12}/"))).is_err());
    assert!(client_from_tls(&only13).send(&HttpRequest::get(format!("https://localhost:{p13}/"))).is_ok());
    assert!(client_from_tls(&only12).send(&HttpRequest::get(format!("https://localhost:{p13}/"))).is_err());
    h12.join().unwrap();
    h13.join().unwrap();

    let h2_cfg = srv_tls(chain, &pki.server_key, rustls::ALL_VERSIONS, vec![b"h2".to_vec()], None);
    let l2 = TcpListener::bind("127.0.0.1:0").unwrap();
    let p2 = l2.local_addr().unwrap().port();
    let leaked = Arc::new(AtomicBool::new(false));
    let leaked_srv = Arc::clone(&leaked);
    let cfg2 = Arc::clone(&h2_cfg);
    let s2 = thread::spawn(move || {
        let mut tls = accept_h2(&l2, cfg2).unwrap();
        h2_serve_conn(&mut tls, true, |t, sid, hdrs| {
            if h2_hdr(hdrs, "authorization").is_some() { leaked_srv.store(true, Ordering::SeqCst); }
            h2_reply(t, sid, &[(":status", "200")], b"redirected-clean");
        });
    });

    let l1 = TcpListener::bind("127.0.0.1:0").unwrap();
    let p1 = l1.local_addr().unwrap().port();
    let cfg1 = Arc::clone(&h2_cfg);
    let s1 = thread::spawn(move || {
        for _ in 0..2 {
            let Some(mut tls) = accept_h2(&l1, Arc::clone(&cfg1)) else { continue };
            h2_serve_conn(&mut tls, false, |t, sid, hdrs| {
                if h2_hdr(hdrs, "authorization") != Some("Basic dTpw") {
                    h2_reply(t, sid, &[(":status", "401"), ("www-authenticate", "Basic realm=\"h2-realm\"")], b"denied");
                } else if h2_hdr(hdrs, ":path") == Some("/redir") {
                    let loc = format!("https://localhost:{p2}/dest");
                    h2_reply(t, sid, &[(":status", "302"), ("location", &loc)], b"");
                } else {
                    h2_reply(t, sid, &[(":status", "200")], b"h2-authed");
                }
            });
        }
    });

    let base_client = client_from_tls(&base_tls(&pki));
    let url = format!("https://localhost:{p1}/api");
    let decl = base_client.clone().with_auth_handler(|c| {
        assert_eq!((c.kind, c.realm.as_deref()), (HttpAuthChallengeKind::Basic, Some("h2-realm")));
        AuthResponse::Decline
    }).send(&HttpRequest::get(&url)).unwrap();
    assert_eq!((decl.status, decl.protocol, decl.body.as_slice()), (401, HttpProtocol::Http2, &b"denied"[..]));
    assert!(matches!(base_client.clone().with_auth_handler(|_| AuthResponse::Cancel).send(&HttpRequest::get(&url)), Err(HttpError::Cancelled)));
    let authed = base_client.with_auth_handler(|_| AuthResponse::Basic { username: "u".into(), password: "p".into() });
    let redir = authed.send(&HttpRequest::get(format!("https://localhost:{p1}/redir"))).unwrap();
    assert_eq!((redir.status, redir.protocol, redir.body.as_slice()), (200, HttpProtocol::Http2, &b"redirected-clean"[..]));
    assert!(!leaked.load(Ordering::SeqCst));
    authed.clear_pool();

    let guard = EventSinkGuard::install();
    let mut engine = DirectHttpEngine::new();
    let mut scfg = default_session_config();
    scfg.ssrf_policy = HttpSsrfPolicy::AllowLoopback;
    scfg.tls.extra_ca_pem = vec![pki.root_cert.pem().into_bytes()];
    let session = engine.create_session(scfg).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    engine.send_with_session(1, session, HttpRequest::get(&url), move |r| { let _ = tx.send(r); });
    let wait = Duration::from_secs(5);
    assert!(guard.capture.wait_for(wait, |c| !c.challenges.lock().unwrap().is_empty()));
    let ch = guard.capture.challenges.lock().unwrap()[0].clone();
    engine.respond_auth_challenge(ch.challenge_id, AuthChallengeDecision {
        decision: HttpAuthDecisionKind::UseCredential, username: Some("u".into()), password: Some("p".into()), client_identity: None,
    }).unwrap();
    let sresp = rx.recv_timeout(wait).unwrap().unwrap();
    assert_eq!((sresp.status, sresp.protocol, sresp.body.as_slice()), (200, HttpProtocol::Http2, &b"h2-authed"[..]));
    engine.close_session(session).unwrap();
    s2.join().unwrap();
    s1.join().unwrap();

    // 407 proxy CONNECT challenge -> TLS ALPN h2 -> 200 OK.
    let pl = TcpListener::bind("127.0.0.1:0").unwrap();
    let paddr = pl.local_addr().unwrap();
    let proxy = thread::spawn(move || {
        let (mut c1, _) = pl.accept().unwrap();
        assert!(support::read_http_req_head(&mut c1).unwrap().starts_with("CONNECT api.example.test:443 "));
        c1.write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\nProxy-Authenticate: Basic realm=\"corp\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        drop(c1);
        let (mut c2, _) = pl.accept().unwrap();
        assert!(support::read_http_req_head(&mut c2).unwrap().contains("Proxy-Authorization: Basic cDp3"));
        c2.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n").unwrap();
        c2.flush().unwrap();
        let mut tls = rustls::StreamOwned::new(rustls::ServerConnection::new(h2_cfg).unwrap(), c2);
        let mut pre = [0u8; 24];
        tls.read_exact(&mut pre).unwrap();
        assert_eq!(&pre, H2_PREFACE);
        h2_write(&mut tls, 0x4, 0x0, 0, &[]);
        h2_serve_conn(&mut tls, true, |t, sid, _| h2_reply(t, sid, &[(":status", "200")], b"proxy-h2-ok"));
    });
    let pclient = HttpClient::with_config(HttpClientConfig {
        ssrf_policy: SsrfPolicy::AllowAll,
        proxy: HttpProxyConfig::Manual { url: format!("http://{paddr}"), username: None, password: None, bypass_hosts: Vec::new() },
        tls_config: Some(tls_config_from_spec(&base_tls(&pki)).unwrap()),
        ..HttpClientConfig::default()
    }).with_auth_handler(|c| {
        assert_eq!((c.kind, c.realm.as_deref()), (HttpAuthChallengeKind::Proxy, Some("corp")));
        AuthResponse::Basic { username: "p".into(), password: "w".into() }
    });
    let presp = pclient.send(&HttpRequest::get("https://api.example.test:443/via-proxy")).unwrap();
    assert_eq!((presp.protocol, presp.body.as_slice()), (HttpProtocol::Http2, &b"proxy-h2-ok"[..]));
    pclient.clear_pool();
    proxy.join().unwrap();
}
