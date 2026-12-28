//! Platform TLS root store loading, PEM CA/key parsing, version bounds, verified-chain SPKI
//! pinning, mTLS client identities, and `rustls::ClientConfig` construction with HTTP/2 ALPN.

use std::sync::{Arc, Mutex};

use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs1KeyDer, PrivatePkcs8KeyDer, PrivateSec1KeyDer};
use rustls::sign::{CertifiedKey, SingleCertAndKey};

use crate::error::HttpError;
use crate::platform::config::HostPins;
use crate::spec::{HttpClientIdentity, HttpTlsConfig, HttpTlsVersion};

#[cfg(not(target_os = "ios"))]
pub(crate) use super::tls_pin::PinningVerifier;
pub(crate) use super::tls_pin::extract_pin_mismatch;

/// Default ALPN list advertising HTTP/2 first with automatic HTTP/1.1 fallback.
fn default_alpn() -> Vec<Vec<u8>> {
    vec![b"h2".to_vec(), b"http/1.1".to_vec()]
}

/// Builds a `rustls::ClientConfig` backed by `aws-lc-rs`, TLS 1.2 + TLS 1.3, `h2` + `http/1.1`
/// ALPN, and the supplied `roots`.
pub fn tls_config_with_roots(
    roots: rustls::RootCertStore,
) -> Result<Arc<rustls::ClientConfig>, HttpError> {
    let builder = tls_builder_versions(
        ring_provider(),
        HttpTlsVersion::Tls12,
        HttpTlsVersion::Tls13,
    )?
    .with_root_certificates(roots);
    Ok(finish_tls_config(builder))
}

/// Builds a complete `rustls::ClientConfig` from a spec [`HttpTlsConfig`]:
/// - TLS `min_version`..=`max_version` bounds,
/// - platform trust roots + `extra_ca_pem`,
/// - handshake-time verified-chain SPKI SHA-256 pinning (`spki_sha256_pins`),
/// - optional PEM mTLS `client_identity` (PKCS#8, PKCS#1, or SEC1 unencrypted private keys),
/// - `h2` + `http/1.1` ALPN negotiation.
pub fn tls_config_from_spec(
    tls: &HttpTlsConfig,
) -> Result<Arc<rustls::ClientConfig>, HttpError> {
    let pins = Arc::new(HostPins::new(&tls.spki_sha256_pins).map_err(|_| {
        HttpError::InvalidRequest("invalid TLS SPKI SHA-256 host pin configuration".into())
    })?);
    let mut extra_ders = Vec::with_capacity(tls.extra_ca_pem.len());
    let mut extra_store = rustls::RootCertStore::empty();
    for pem in &tls.extra_ca_pem {
        for certificate in parse_pem_certs(pem)? {
            extra_store
                .add(certificate.clone())
                .map_err(|e| HttpError::InvalidRequest(format!("invalid CA cert: {e}")))?;
            extra_ders.push(certificate);
        }
    }

    let provider = ring_provider();
    let builder = tls_builder_versions(Arc::clone(&provider), tls.min_version, tls.max_version)?;

    let has_pins = !tls.spki_sha256_pins.is_empty();
    let wants_client_cert = build_verifier(builder, provider, extra_store, extra_ders, pins, has_pins)?;

    let mut cfg = match &tls.client_identity {
        None => wants_client_cert.with_no_client_auth(),
        Some(identity) => {
            let key = load_client_identity(identity, wants_client_cert.crypto_provider())?;
            wants_client_cert.with_client_cert_resolver(Arc::new(SingleCertAndKey::from(key)))
        }
    };
    // Resumed TLS sessions skip ServerCertVerifier (bypassing pin checks) and must never reuse
    // another client identity.
    if has_pins || tls.client_identity.is_some() {
        cfg.resumption = rustls::client::Resumption::disabled();
    }
    cfg.alpn_protocols = default_alpn();
    Ok(Arc::new(cfg))
}

fn build_verifier(
    builder: rustls::ConfigBuilder<rustls::ClientConfig, rustls::WantsVerifier>,
    provider: Arc<rustls::crypto::CryptoProvider>,
    extra_store: rustls::RootCertStore,
    extra_ders: Vec<CertificateDer<'static>>,
    pins: Arc<HostPins>,
    has_pins: bool,
) -> Result<rustls::ConfigBuilder<rustls::ClientConfig, rustls::client::WantsClientCert>, HttpError>
{
    #[cfg(target_os = "ios")]
    {
        let _ = extra_store;
        let verifier = Arc::new(crate::ios_trust::IosTrust {
            algorithms: provider.signature_verification_algorithms,
            extra: extra_ders,
            pins: has_pins.then_some(pins),
        });
        Ok(builder.dangerous().with_custom_certificate_verifier(verifier))
    }
    #[cfg(not(target_os = "ios"))]
    {
        let (mut roots, mut root_ders) = match load_platform_roots_with_ders() {
            Ok(pair) => pair,
            Err(err) if extra_store.is_empty() => return Err(err),
            Err(_) => (rustls::RootCertStore::empty(), Vec::new()),
        };
        roots.roots.extend(extra_store.roots);
        root_ders.extend(extra_ders);
        if has_pins {
            let algs = provider.signature_verification_algorithms;
            let root_store = Arc::new(roots);
            let webpki = rustls::client::WebPkiServerVerifier::builder_with_provider(
                Arc::clone(&root_store),
                provider,
            )
            .build()
            .map_err(|e| HttpError::Io(format!("TLS verifier init failed: {e}")))?;
            let pinning = PinningVerifier::new(
                webpki,
                pins,
                root_store,
                Arc::new(root_ders),
                algs,
            );
            Ok(builder
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(pinning)))
        } else {
            Ok(builder.with_root_certificates(roots))
        }
    }
}

/// Parses an [`HttpClientIdentity`] into a verified `rustls::sign::CertifiedKey`.
fn load_client_identity(
    identity: &HttpClientIdentity,
    provider: &Arc<rustls::crypto::CryptoProvider>,
) -> Result<CertifiedKey, HttpError> {
    let HttpClientIdentity::Pem { cert_pem, key_pem } = identity else {
        return Err(HttpError::Unavailable(
            "Rust engine supports PEM client identities; OS keystore and PKCS#12 require Platform engine"
                .into(),
        ));
    };
    let chain = parse_pem_certs(cert_pem)?;
    for cert in &chain {
        rustls::server::ParsedCertificate::try_from(cert)
            .map_err(|e| HttpError::InvalidRequest(format!("invalid client certificate DER: {e}")))?;
    }
    let key_der = parse_pem_private_key(key_pem)?;
    let certified = CertifiedKey::from_der(chain, key_der, provider)
        .map_err(|e| HttpError::InvalidRequest(format!("invalid client identity key/cert: {e}")))?;
    certified
        .keys_match()
        .map_err(|e| HttpError::InvalidRequest(format!("client certificate/key mismatch: {e}")))?;
    Ok(certified)
}

/// Reads all certificates of one PEM file, which has to contain at least one.
fn parse_pem_certs(pem: &[u8]) -> Result<Vec<CertificateDer<'static>>, HttpError> {
    let blocks = parse_pem_blocks(pem, "CERTIFICATE")?;
    if blocks.is_empty() {
        return Err(HttpError::InvalidRequest(
            "no certificate in the PEM data".into(),
        ));
    }
    Ok(blocks.into_iter().map(CertificateDer::from).collect())
}

/// Parses an unencrypted PKCS#8, PKCS#1 (RSA), or SEC1 (EC) PEM private key.
fn parse_pem_private_key(pem: &[u8]) -> Result<PrivateKeyDer<'static>, HttpError> {
    let text = std::str::from_utf8(pem)
        .map_err(|e| HttpError::InvalidRequest(format!("invalid PEM UTF-8: {e}")))?;
    if text.contains("-----BEGIN ENCRYPTED PRIVATE KEY-----")
        || text.contains("Proc-Type: 4,ENCRYPTED")
        || text.contains("DEK-Info:")
    {
        return Err(HttpError::InvalidRequest(
            "encrypted PEM private keys are not supported".into(),
        ));
    }
    if let Some(der) = parse_pem_blocks(pem, "PRIVATE KEY")?.into_iter().next() {
        return Ok(PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(der)));
    }
    if let Some(der) = parse_pem_blocks(pem, "RSA PRIVATE KEY")?.into_iter().next() {
        return Ok(PrivateKeyDer::Pkcs1(PrivatePkcs1KeyDer::from(der)));
    }
    if let Some(der) = parse_pem_blocks(pem, "EC PRIVATE KEY")?.into_iter().next() {
        return Ok(PrivateKeyDer::Sec1(PrivateSec1KeyDer::from(der)));
    }
    Err(HttpError::InvalidRequest(
        "no supported private key PEM block found".into(),
    ))
}

fn parse_pem_blocks(pem: &[u8], label: &str) -> Result<Vec<Vec<u8>>, HttpError> {
    let mut rest = std::str::from_utf8(pem)
        .map_err(|e| HttpError::InvalidRequest(format!("invalid PEM UTF-8: {e}")))?;
    let begin = format!("-----BEGIN {label}-----");
    let end = format!("-----END {label}-----");
    let mut out = Vec::new();
    while let Some(start) = rest.find(&begin) {
        let after = &rest[start + begin.len()..];
        let Some(end_pos) = after.find(&end) else {
            return Err(HttpError::InvalidRequest(format!(
                "unterminated PEM {label} block"
            )));
        };
        let b64: String = after[..end_pos]
            .chars()
            .filter(|c| !c.is_ascii_whitespace())
            .collect();
        if b64.is_empty() {
            return Err(HttpError::InvalidRequest(format!(
                "empty PEM {label} block"
            )));
        }
        let der = nativeview_codec::base64::decode(&b64)
            .map_err(|_| HttpError::InvalidRequest(format!("invalid base64 in PEM {label}")))?;
        out.push(der);
        rest = &after[end_pos + end.len()..];
    }
    Ok(out)
}

fn ring_provider() -> Arc<rustls::crypto::CryptoProvider> {
    #[allow(deprecated)]
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}

fn protocol_versions(
    min: HttpTlsVersion,
    max: HttpTlsVersion,
) -> Result<&'static [&'static rustls::SupportedProtocolVersion], HttpError> {
    static TLS_12_AND_13: &[&rustls::SupportedProtocolVersion] =
        &[&rustls::version::TLS13, &rustls::version::TLS12];
    static TLS_12_ONLY: &[&rustls::SupportedProtocolVersion] = &[&rustls::version::TLS12];
    static TLS_13_ONLY: &[&rustls::SupportedProtocolVersion] = &[&rustls::version::TLS13];
    match (min, max) {
        (HttpTlsVersion::Tls12, HttpTlsVersion::Tls13) => Ok(TLS_12_AND_13),
        (HttpTlsVersion::Tls12, HttpTlsVersion::Tls12) => Ok(TLS_12_ONLY),
        (HttpTlsVersion::Tls13, HttpTlsVersion::Tls13) => Ok(TLS_13_ONLY),
        (HttpTlsVersion::Tls13, HttpTlsVersion::Tls12) => Err(HttpError::InvalidRequest(
            "TLS min_version is above max_version".into(),
        )),
    }
}

fn tls_builder_versions(
    provider: Arc<rustls::crypto::CryptoProvider>,
    min: HttpTlsVersion,
    max: HttpTlsVersion,
) -> Result<rustls::ConfigBuilder<rustls::ClientConfig, rustls::WantsVerifier>, HttpError> {
    let versions = protocol_versions(min, max)?;
    rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(versions)
        .map_err(|e| HttpError::Io(format!("TLS protocol version init failed: {e}")))
}

fn finish_tls_config(
    builder: rustls::ConfigBuilder<rustls::ClientConfig, rustls::client::WantsClientCert>,
) -> Arc<rustls::ClientConfig> {
    let mut cfg = builder.with_no_client_auth();
    cfg.alpn_protocols = default_alpn();
    Arc::new(cfg)
}

pub(super) fn default_tls_config() -> Result<Arc<rustls::ClientConfig>, HttpError> {
    static TLS_CONFIG: Mutex<Option<Arc<rustls::ClientConfig>>> = Mutex::new(None);
    {
        let guard = TLS_CONFIG.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(cfg) = guard.as_ref() {
            return Ok(Arc::clone(cfg));
        }
    }

    let cfg = platform_tls_config()?;
    let mut guard = TLS_CONFIG.lock().unwrap_or_else(|e| e.into_inner());
    let cached = guard.get_or_insert(cfg);
    Ok(Arc::clone(cached))
}

#[cfg(target_os = "ios")]
fn platform_tls_config() -> Result<Arc<rustls::ClientConfig>, HttpError> {
    let provider = ring_provider();
    let verifier = crate::ios_trust::IosTrust {
        algorithms: provider.signature_verification_algorithms,
        extra: Vec::new(),
        pins: None,
    };
    let builder = tls_builder_versions(provider, HttpTlsVersion::Tls12, HttpTlsVersion::Tls13)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier));
    Ok(finish_tls_config(builder))
}

#[cfg(not(target_os = "ios"))]
fn load_platform_roots_with_ders()
-> Result<(rustls::RootCertStore, Vec<CertificateDer<'static>>), HttpError> {
    #[cfg(target_os = "android")]
    {
        android_system_roots_with_ders(
            std::path::Path::new("/apex/com.android.conscrypt/cacerts"),
            std::path::Path::new("/system/etc/security/cacerts"),
        )
    }
    #[cfg(not(target_os = "android"))]
    {
        native_root_store_with_ders(rustls_native_certs::load_native_certs())
    }
}

#[cfg(not(target_os = "ios"))]
fn platform_tls_config() -> Result<Arc<rustls::ClientConfig>, HttpError> {
    let (roots, _) = load_platform_roots_with_ders()?;
    tls_config_with_roots(roots)
}

#[cfg(any(target_os = "android", all(test, not(target_os = "ios"))))]
fn android_system_roots_with_ders(
    conscrypt: &std::path::Path,
    system: &std::path::Path,
) -> Result<(rustls::RootCertStore, Vec<CertificateDer<'static>>), HttpError> {
    let directory = match conscrypt.try_exists() {
        Ok(true) => conscrypt,
        Ok(false) => system,
        Err(err) => {
            return Err(HttpError::Io(format!(
                "failed to locate Android TLS roots: {err}"
            )));
        }
    };
    native_root_store_with_ders(rustls_native_certs::load_certs_from_paths(
        None,
        Some(directory),
    ))
}

#[cfg(not(target_os = "ios"))]
fn native_root_store_with_ders(
    native: rustls_native_certs::CertificateResult,
) -> Result<(rustls::RootCertStore, Vec<CertificateDer<'static>>), HttpError> {
    let mut roots = rustls::RootCertStore::empty();
    let mut ders = Vec::with_capacity(native.certs.len());
    for cert in native.certs {
        if roots.add(cert.clone()).is_ok() {
            ders.push(cert);
        }
    }
    if roots.is_empty() {
        let detail = native
            .errors
            .first()
            .map(ToString::to_string)
            .unwrap_or_else(|| "no native root certificates found".to_owned());
        return Err(HttpError::Io(format!(
            "failed to load native TLS root certificates: {detail}"
        )));
    }
    Ok((roots, ders))
}

#[cfg(all(test, not(target_os = "ios")))]
#[test]
fn android_roots_prefer_conscrypt_and_fail_closed_when_it_has_no_usable_roots() {
    use nativeview_test_support::loader_common::TempDirGuard;
    use std::fs;

    let tmp = TempDirGuard::new("android-http-trust");
    let system = tmp.path().join("system");
    let conscrypt = tmp.path().join("conscrypt");
    let install_root = |directory: &std::path::Path, subject: &str| {
        let cert = rcgen::generate_simple_self_signed(vec![subject.to_owned()]).unwrap();
        fs::write(directory.join("deadbeef.0"), cert.cert.pem()).unwrap();
        let mut expected = rustls::RootCertStore::empty();
        expected.add(cert.cert.der().clone()).unwrap();
        expected.roots
    };

    assert!(android_system_roots_with_ders(&conscrypt, &system).is_err());
    fs::create_dir(&system).unwrap();
    let system_roots = install_root(&system, "system.example");
    assert_eq!(
        android_system_roots_with_ders(&conscrypt, &system)
            .unwrap()
            .0
            .roots,
        system_roots
    );

    fs::create_dir(&conscrypt).unwrap();
    assert!(android_system_roots_with_ders(&conscrypt, &system).is_err());
    fs::write(conscrypt.join("bad.0"), "not a certificate").unwrap();
    assert!(android_system_roots_with_ders(&conscrypt, &system).is_err());
    let conscrypt_roots = install_root(&conscrypt, "conscrypt.example");
    assert_eq!(
        android_system_roots_with_ders(&conscrypt, &system)
            .unwrap()
            .0
            .roots,
        conscrypt_roots
    );
}
