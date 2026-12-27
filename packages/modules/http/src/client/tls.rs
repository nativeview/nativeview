//! Platform TLS root store loading, PEM CA parsing, and `rustls::ClientConfig` construction.

use std::sync::{Arc, Mutex};

use crate::error::HttpError;

/// Builds a `rustls::ClientConfig` backed by `aws-lc-rs`, TLS 1.2 + TLS 1.3, `http/1.1` ALPN,
/// and the supplied `roots`.
pub fn tls_config_with_roots(
    roots: rustls::RootCertStore,
) -> Result<Arc<rustls::ClientConfig>, HttpError> {
    let builder = tls_builder(ring_provider())?.with_root_certificates(roots);
    Ok(finish_tls_config(builder))
}

/// Builds a `rustls::ClientConfig` combining system roots with extra PEM-encoded CA certificates.
pub(crate) fn tls_config_with_extra_pem(
    extra_ca_pem: &[Vec<u8>],
) -> Result<Arc<rustls::ClientConfig>, HttpError> {
    let mut extra = Vec::with_capacity(extra_ca_pem.len());
    let mut checked = rustls::RootCertStore::empty();
    for pem in extra_ca_pem {
        for certificate in parse_pem_certs(pem)? {
            checked
                .add(certificate.clone())
                .map_err(|e| HttpError::InvalidRequest(format!("invalid CA cert: {e}")))?;
            extra.push(certificate);
        }
    }
    #[cfg(target_os = "ios")]
    return ios_tls_config(extra);
    #[cfg(not(target_os = "ios"))]
    {
        let mut roots = load_platform_roots().unwrap_or_else(|_| rustls::RootCertStore::empty());
        roots.roots.extend(checked.roots);
        tls_config_with_roots(roots)
    }
}

/// Reads all certificates of one PEM file, which has to contain at least one.
fn parse_pem_certs(
    pem: &[u8],
) -> Result<Vec<rustls::pki_types::CertificateDer<'static>>, HttpError> {
    use rustls::pki_types::CertificateDer;
    let mut rest = std::str::from_utf8(pem)
        .map_err(|e| HttpError::InvalidRequest(format!("invalid PEM UTF-8: {e}")))?;
    let mut out = Vec::new();
    const BEGIN: &str = "-----BEGIN CERTIFICATE-----";
    const END: &str = "-----END CERTIFICATE-----";
    while let Some(start) = rest.find(BEGIN) {
        let after = &rest[start + BEGIN.len()..];
        let Some(end) = after.find(END) else {
            return Err(HttpError::InvalidRequest(
                "unterminated PEM certificate block".into(),
            ));
        };
        let b64: String = after[..end]
            .chars()
            .filter(|c| !c.is_ascii_whitespace())
            .collect();
        let der = nativeview_codec::base64::decode(&b64)
            .map_err(|_| HttpError::InvalidRequest("invalid base64 in PEM certificate".into()))?;
        out.push(CertificateDer::from(der));
        rest = &after[end + END.len()..];
    }
    if out.is_empty() {
        return Err(HttpError::InvalidRequest(
            "no certificate in the PEM data".into(),
        ));
    }
    Ok(out)
}

fn ring_provider() -> Arc<rustls::crypto::CryptoProvider> {
    #[allow(deprecated)]
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}

fn tls_builder(
    provider: Arc<rustls::crypto::CryptoProvider>,
) -> Result<rustls::ConfigBuilder<rustls::ClientConfig, rustls::WantsVerifier>, HttpError> {
    rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| HttpError::Io(format!("TLS protocol version init failed: {e}")))
}

fn finish_tls_config(
    builder: rustls::ConfigBuilder<rustls::ClientConfig, rustls::client::WantsClientCert>,
) -> Arc<rustls::ClientConfig> {
    let mut cfg = builder.with_no_client_auth();
    cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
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
    ios_tls_config(Vec::new())
}

/// Trusts what iOS trusts, and `extra` authorities.
#[cfg(target_os = "ios")]
fn ios_tls_config(
    extra: Vec<rustls::pki_types::CertificateDer<'static>>,
) -> Result<Arc<rustls::ClientConfig>, HttpError> {
    let provider = ring_provider();
    let verifier = crate::ios_trust::IosTrust {
        algorithms: provider.signature_verification_algorithms,
        extra,
    };
    let builder = tls_builder(provider)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier));
    Ok(finish_tls_config(builder))
}

#[cfg(not(target_os = "ios"))]
fn load_platform_roots() -> Result<rustls::RootCertStore, HttpError> {
    #[cfg(target_os = "android")]
    {
        android_system_roots(
            std::path::Path::new("/apex/com.android.conscrypt/cacerts"),
            std::path::Path::new("/system/etc/security/cacerts"),
        )
    }
    #[cfg(not(target_os = "android"))]
    {
        native_root_store(rustls_native_certs::load_native_certs())
    }
}

#[cfg(not(target_os = "ios"))]
fn platform_tls_config() -> Result<Arc<rustls::ClientConfig>, HttpError> {
    tls_config_with_roots(load_platform_roots()?)
}

#[cfg(any(target_os = "android", all(test, not(target_os = "ios"))))]
fn android_system_roots(
    conscrypt: &std::path::Path,
    system: &std::path::Path,
) -> Result<rustls::RootCertStore, HttpError> {
    let directory = match conscrypt.try_exists() {
        Ok(true) => conscrypt,
        Ok(false) => system,
        Err(err) => {
            return Err(HttpError::Io(format!(
                "failed to locate Android TLS roots: {err}"
            )));
        }
    };
    native_root_store(rustls_native_certs::load_certs_from_paths(
        None,
        Some(directory),
    ))
}

#[cfg(not(target_os = "ios"))]
fn native_root_store(
    native: rustls_native_certs::CertificateResult,
) -> Result<rustls::RootCertStore, HttpError> {
    let mut roots = rustls::RootCertStore::empty();
    roots.add_parsable_certificates(native.certs);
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
    Ok(roots)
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

    assert!(android_system_roots(&conscrypt, &system).is_err());
    fs::create_dir(&system).unwrap();
    let system_roots = install_root(&system, "system.example");
    assert_eq!(
        android_system_roots(&conscrypt, &system).unwrap().roots,
        system_roots
    );

    fs::create_dir(&conscrypt).unwrap();
    assert!(android_system_roots(&conscrypt, &system).is_err());
    fs::write(conscrypt.join("bad.0"), "not a certificate").unwrap();
    assert!(android_system_roots(&conscrypt, &system).is_err());
    let conscrypt_roots = install_root(&conscrypt, "conscrypt.example");
    assert_eq!(
        android_system_roots(&conscrypt, &system).unwrap().roots,
        conscrypt_roots
    );
}

pub(super) fn check_pins(
    pins: &crate::platform::config::HostPins,
    host: &str,
    chain: &[rustls::pki_types::CertificateDer<'_>],
) -> Result<(), HttpError> {
    use sha2::{Digest, Sha256};
    let allowed = pins.digests(host);
    if allowed.is_empty() {
        return Ok(());
    }
    // Only the verified end entity is guaranteed to belong to the validated
    // path. Additional peer-supplied certificates are not evidence of trust.
    if let Some(leaf) = chain.first()
        && let Ok(cert) = rustls::server::ParsedCertificate::try_from(leaf)
    {
        let hash = Sha256::digest(cert.subject_public_key_info().as_ref());
        if allowed.chunks_exact(hash.len()).any(|pin| pin == &hash[..]) {
            return Ok(());
        }
    }
    Err(HttpError::Io("TLS certificate pin mismatch".into()))
}

pub(crate) fn with_identity(
    config: &mut super::HttpClientConfig,
    identity: &crate::spec::HttpClientIdentity,
) -> Result<(), nativeview_abi::NvModStatus> {
    use crate::platform::config::Identity;
    use nativeview_abi::NvModStatus;
    use rustls::sign::{CertifiedKey, SingleCertAndKey};
    let Identity::Key { key, chain } = Identity::new(identity)? else {
        return Err(NvModStatus::Unsupported);
    };
    let base = match &config.tls_config {
        Some(custom) => custom.clone(),
        None => default_tls_config().map_err(|_| NvModStatus::IoError)?,
    };
    let mut tls = (*base).clone();
    let key = CertifiedKey::from_der(
        chain.into_iter().map(Into::into).collect(),
        rustls::pki_types::PrivatePkcs8KeyDer::from(key).into(),
        tls.crypto_provider(),
    )
    .map_err(|_| NvModStatus::InvalidArg)?;
    key.keys_match().map_err(|_| NvModStatus::InvalidArg)?;
    tls.client_auth_cert_resolver = Arc::new(SingleCertAndKey::from(key));
    // A resumed session must never reuse another client's identity.
    tls.resumption = rustls::client::Resumption::disabled();
    config.tls_config = Some(Arc::new(tls));
    Ok(())
}

#[cfg(test)]
#[test]
fn pins_only_match_the_verified_leaf() {
    use crate::platform::config::HostPins;
    use crate::spec::HttpHostPin;
    use rcgen::PublicKeyData;
    use sha2::{Digest, Sha256};
    let leaf = rcgen::generate_simple_self_signed(vec!["example.org".into()]).unwrap();
    let other = rcgen::generate_simple_self_signed(vec!["example.org".into()]).unwrap();
    let pins = HostPins::new(&[HttpHostPin {
        host: "example.org".into(),
        include_subdomains: true,
        spki_sha256_pins: vec![Sha256::digest(leaf.signing_key.subject_public_key_info()).to_vec()],
    }])
    .unwrap();
    let good = leaf.cert.der().clone();
    assert!(check_pins(&pins, "a.example.org", std::slice::from_ref(&good)).is_ok());
    assert!(check_pins(&pins, "example.org", &[other.cert.der().clone(), good]).is_err());
    assert!(check_pins(&pins, "example.org", &[]).is_err());
    assert!(check_pins(&pins, "other.org", &[]).is_ok());
}
