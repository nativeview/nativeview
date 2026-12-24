//! Certificates: extra authorities, pins, client certificates, and versions.

use std::io::Write;
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use nativeview_abi::NvModStatus;
use nativeview_http::{
    AuthChallengeDecision, HttpAuthChallengeKind, HttpAuthDecisionKind, HttpClientIdentity,
    HttpHostPin, HttpHybrid, HttpRequest, HttpSessionConfig, HttpTlsVersion,
};
use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair, PublicKeyData};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::server::WebPkiClientVerifier;
use sha2::{Digest, Sha256};

use crate::support::{EventSinkGuard, read_http_req_head};
use crate::{App, DirectHttpEngine, header, platform, wine_lacks};

/// What the callback before sending relies on, in Windows as in .NET's `WinHttpHandler`.
pub(crate) const STOPS_SENDING: &str =
    "closing a request before it is sent keeps it from being sent";

/// An authority and certificates it signed for `localhost` and for a client.
pub(crate) struct Pki {
    authority: rcgen::Certificate,
    server: rcgen::Certificate,
    pub(crate) server_key: KeyPair,
    client: rcgen::Certificate,
    client_key: KeyPair,
    authority_key_digest: Vec<u8>,
}

pub(crate) fn digest(key: &KeyPair) -> Vec<u8> {
    Sha256::digest(key.subject_public_key_info()).to_vec()
}

pub(crate) fn pki() -> Pki {
    let authority_key = KeyPair::generate().unwrap();
    let mut params = CertificateParams::new(Vec::new()).unwrap();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params
        .distinguished_name
        .push(rcgen::DnType::CommonName, "nv test authority");
    let authority = params.self_signed(&authority_key).unwrap();
    let authority_key_digest = digest(&authority_key);
    let issuer = Issuer::new(params, authority_key);
    let leaf = |names: &[&str], usage| {
        let key = KeyPair::generate().unwrap();
        let mut params = CertificateParams::new(
            names
                .iter()
                .map(|name| (*name).to_owned())
                .collect::<Vec<_>>(),
        )
        .unwrap();
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, names[0]);
        params.extended_key_usages = vec![usage];
        (params.signed_by(&key, &issuer).unwrap(), key)
    };
    let (server, server_key) = leaf(
        &["localhost", "api.example.test", "sub.api.example.test"],
        rcgen::ExtendedKeyUsagePurpose::ServerAuth,
    );
    let (client, client_key) = leaf(&["client"], rcgen::ExtendedKeyUsagePurpose::ClientAuth);
    Pki {
        authority,
        server,
        server_key,
        client,
        client_key,
        authority_key_digest,
    }
}

/// Settings of a server; `client_authority` demands a client certificate signed by it.
pub(crate) fn server_config(
    pki: &Pki,
    versions: &[&'static rustls::SupportedProtocolVersion],
    client_authority: Option<CertificateDer<'static>>,
) -> Arc<rustls::ServerConfig> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let builder = rustls::ServerConfig::builder_with_provider(Arc::clone(&provider))
        .with_protocol_versions(versions)
        .unwrap();
    let builder = if let Some(authority) = client_authority {
        let mut roots = rustls::RootCertStore::empty();
        roots.add(authority).unwrap();
        let verifier = WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider);
        builder.with_client_cert_verifier(verifier.build().unwrap())
    } else {
        builder.with_no_client_auth()
    };
    let key = PrivateKeyDer::Pkcs8(pki.server_key.serialize_der().into());
    Arc::new(
        builder
            .with_single_cert(vec![pki.server.der().clone()], key)
            .unwrap(),
    )
}

/// Serves HTTPS; every request that gets through TLS is reported.
fn serve_tls(config: Arc<rustls::ServerConfig>) -> (String, Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!(
        "https://localhost:{}/",
        listener.local_addr().unwrap().port()
    );
    let (tx, seen) = channel();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let conn = rustls::ServerConnection::new(Arc::clone(&config)).unwrap();
            let mut tls = rustls::StreamOwned::new(conn, stream);
            if let Some(head) = read_http_req_head(&mut tls) {
                tx.send(head).unwrap();
                // Clients that refuse the server hang up at any point.
                let _ = tls.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\nsecure",
                );
                tls.conn.send_close_notify();
                let _ = tls.flush();
            }
        }
    });
    (base, seen)
}

pub(crate) fn trusting(pki: &Pki) -> HttpSessionConfig {
    let mut config = platform();
    config.tls.extra_ca_pem = vec![pki.authority.pem().into_bytes()];
    config
}

pub(crate) fn pinned(
    mut config: HttpSessionConfig,
    host: &str,
    digest: &[u8],
) -> HttpSessionConfig {
    config.tls.spki_sha256_pins = vec![HttpHostPin {
        host: host.into(),
        spki_sha256_pins: vec![digest.to_vec()],
        include_subdomains: false,
    }];
    config
}

pub(crate) fn secret_request(url: &str) -> HttpRequest {
    let mut req = HttpRequest::get(url);
    req.headers = vec![header("Authorization", "s3cret")];
    req
}

#[test]
fn only_known_authorities_are_trusted() {
    let pki = pki();
    let (base, seen) = serve_tls(server_config(&pki, rustls::ALL_VERSIONS, None));
    for refusing in [platform(), trusting(&self::pki())] {
        let result = App::with(refusing).send(secret_request(&base));
        assert_eq!(result, Err(NvModStatus::IoError));
    }
    if !wine_lacks(STOPS_SENDING) {
        assert!(
            seen.try_recv().is_err(),
            "no secret leaves before the server is trusted"
        );
    }
    while seen.try_recv().is_ok() {}
    let resp = App::with(trusting(&pki))
        .send(secret_request(&base))
        .unwrap();
    assert_eq!(resp.body, b"secure");
    assert!(seen.recv().unwrap().contains("s3cret"));
    // Trusted authority, but not for this name.
    let by_address = base.replace("localhost", "127.0.0.1");
    assert!(App::with(trusting(&pki)).get(by_address).is_err());
}

#[test]
fn pins_accept_any_key_on_the_verified_path_and_nothing_else() {
    let pki = pki();
    let (base, seen) = serve_tls(server_config(&pki, rustls::ALL_VERSIONS, None));
    for good in [digest(&pki.server_key), pki.authority_key_digest.clone()] {
        let resp = App::with(pinned(trusting(&pki), "localhost", &good))
            .get(&base)
            .unwrap();
        assert_eq!(resp.body, b"secure");
        seen.recv().unwrap();
    }
    let mut app = App::with(pinned(trusting(&pki), "localhost", &[9; 32]));
    assert_eq!(app.send(secret_request(&base)), Err(NvModStatus::IoError));
    if !wine_lacks(STOPS_SENDING) {
        assert!(
            seen.try_recv().is_err(),
            "no secret leaves before the pins are checked"
        );
    }
    // Pinned, but not trusted.
    let good = digest(&pki.server_key);
    assert!(
        App::with(pinned(platform(), "localhost", &good))
            .get(&base)
            .is_err()
    );
    // Pins for other hosts do not matter.
    App::with(pinned(trusting(&pki), "other.test", &[9; 32]))
        .get(&base)
        .unwrap();
}

#[test]
fn a_client_certificate_is_presented_on_request() {
    let pki = pki();
    let (base, _seen) = serve_tls(server_config(
        &pki,
        &[&rustls::version::TLS12],
        Some(pki.authority.der().clone()),
    ));
    assert!(
        App::with(trusting(&pki)).get(&base).is_err(),
        "nothing to present"
    );
    if wine_lacks(IMPORTS_KEYS) {
        return;
    }
    let mut config = trusting(&pki);
    config.tls.client_identity = Some(HttpClientIdentity::Pem {
        cert_pem: pki.client.pem().into_bytes(),
        key_pem: pki.client_key.serialize_pem().into_bytes(),
    });
    assert_eq!(App::with(config).get(&base).unwrap().body, b"secure");
}

const IMPORTS_KEYS: &str = "importing a private key";

#[test]
fn the_certificate_of_an_archive_is_presented() {
    let pki = pki();
    let authority = include_bytes!("fixtures/client_authority.pem");
    let authority = CertificateDer::from_pem_slice(authority).unwrap();
    let versions = &[&rustls::version::TLS12];
    let (base, _seen) = serve_tls(server_config(&pki, versions, Some(authority)));
    let with = |passphrase: &str| {
        let mut config = trusting(&pki);
        config.tls.client_identity = Some(HttpClientIdentity::Pkcs12 {
            data: include_bytes!("fixtures/client.p12").to_vec(),
            passphrase: passphrase.into(),
        });
        config
    };
    let mut engine = DirectHttpEngine::new();
    assert_eq!(
        engine.create_session(with("wrong")),
        Err(NvModStatus::InvalidArg)
    );
    if wine_lacks(IMPORTS_KEYS) {
        return;
    }
    // Each session has a key of its own, whatever becomes of the others.
    let (mut one, mut two) = (
        App::with(with("open sesame")),
        App::with(with("open sesame")),
    );
    assert_eq!(one.get(&base).unwrap().body, b"secure");
    drop(one);
    assert_eq!(two.get(&base).unwrap().body, b"secure");
}

#[test]
fn the_app_is_asked_for_a_client_certificate() {
    if wine_lacks("reporting that a handshake wants a client certificate") {
        return;
    }
    let sink = EventSinkGuard::install();
    let pki = pki();
    let versions = &[&rustls::version::TLS12];
    let config = server_config(&pki, versions, Some(pki.authority.der().clone()));
    let (base, _seen) = serve_tls(config);
    let answer = |kind, client_identity| AuthChallengeDecision {
        decision: kind,
        username: None,
        password: None,
        client_identity,
    };
    let mut app = App::with(trusting(&pki));
    let (result, asked) = app.answer(&sink, HttpRequest::get(&base), |_| {
        answer(HttpAuthDecisionKind::Reject, None)
    });
    assert!(result.is_err(), "the server insists");
    let kinds: Vec<_> = asked.iter().map(|c| (c.kind, c.host.as_str())).collect();
    assert_eq!(kinds, [(HttpAuthChallengeKind::ClientCert, "localhost")]);
    let identity = HttpClientIdentity::Pem {
        cert_pem: pki.client.pem().into_bytes(),
        key_pem: pki.client_key.serialize_pem().into_bytes(),
    };
    let (result, _) = app.answer(&sink, HttpRequest::get(&base), |_| {
        answer(HttpAuthDecisionKind::UseCredential, Some(identity.clone()))
    });
    assert_eq!(result.unwrap().body, b"secure");
}

#[test]
fn unusable_client_certificates_fail_the_session() {
    for identity in [
        HttpClientIdentity::OsKeystoreAlias("nobody has this certificate".into()),
        HttpClientIdentity::Pkcs12 {
            data: b"not an archive".to_vec(),
            passphrase: String::new(),
        },
    ] {
        let mut config = platform();
        config.tls.client_identity = Some(identity);
        assert_eq!(
            DirectHttpEngine::new().create_session(config),
            Err(NvModStatus::InvalidArg)
        );
    }
}

#[test]
fn versions_outside_of_the_range_are_not_negotiated() {
    if wine_lacks("a lower bound for the TLS version") {
        return;
    }
    let pki = pki();
    let range = |min, max| {
        let mut config = trusting(&pki);
        (config.tls.min_version, config.tls.max_version) = (min, max);
        config
    };
    let (old, _seen) = serve_tls(server_config(&pki, &[&rustls::version::TLS12], None));
    let (new, _seen) = serve_tls(server_config(&pki, &[&rustls::version::TLS13], None));
    use HttpTlsVersion::{Tls12, Tls13};
    assert!(App::with(range(Tls12, Tls12)).get(&old).is_ok());
    assert!(App::with(range(Tls12, Tls12)).get(&new).is_err());
    // Systems without TLS 1.3 refuse the session instead.
    if let Ok(session) = DirectHttpEngine::new().create_session(range(Tls13, Tls13)) {
        assert_ne!(session, 0);
        assert!(App::with(range(Tls13, Tls13)).get(&old).is_err());
        assert!(App::with(range(Tls13, Tls13)).get(&new).is_ok());
    }
}
