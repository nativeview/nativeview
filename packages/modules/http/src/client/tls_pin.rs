//! Handshake-time SPKI SHA-256 certificate pinning over `rustls-webpki`-verified X.509 chains.

use std::fmt;
use std::io;
#[cfg(not(target_os = "ios"))]
use std::sync::Arc;

#[cfg(not(target_os = "ios"))]
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
#[cfg(not(target_os = "ios"))]
use rustls::client::verify_server_cert_signed_by_trust_anchor;
#[cfg(not(target_os = "ios"))]
use rustls::crypto::WebPkiSupportedAlgorithms;
use rustls::pki_types::CertificateDer;
#[cfg(not(target_os = "ios"))]
use rustls::pki_types::{ServerName, UnixTime};
#[cfg(not(target_os = "ios"))]
use rustls::{DigitallySignedStruct, Error, OtherError, RootCertStore, SignatureScheme};
use sha2::{Digest, Sha256};

#[cfg(not(target_os = "ios"))]
use crate::platform::config::HostPins;

/// Maximum peer-supplied intermediate certificates inspected during verified-chain pin matching.
#[cfg(not(target_os = "ios"))]
const MAX_INTERMEDIATES: usize = 16;

/// Sentinel error carried inside `rustls::Error::Other` when a TLS handshake fails SPKI pinning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PinMismatchError {
    pub host: String,
}

impl fmt::Display for PinMismatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TLS certificate pin mismatch for '{}'", self.host)
    }
}

impl std::error::Error for PinMismatchError {}

/// Extracts the pinned hostname when a `rustls` I/O error was caused by [`PinMismatchError`].
pub(crate) fn extract_pin_mismatch(io_err: &io::Error) -> Option<String> {
    let rustls_err = io_err.get_ref()?.downcast_ref::<rustls::Error>()?;
    if let rustls::Error::Other(other) = rustls_err
        && let Some(pin) = other.0.downcast_ref::<PinMismatchError>()
    {
        return Some(pin.host.clone());
    }
    None
}

/// Returns `true` iff `cert`'s DER-encoded `SubjectPublicKeyInfo` SHA-256 digest matches any
/// 32-byte digest in `allowed`.
pub(crate) fn cert_matches_pins(cert: &CertificateDer<'_>, allowed: &[u8]) -> bool {
    let Ok(parsed) = rustls::server::ParsedCertificate::try_from(cert) else {
        return false;
    };
    let hash = Sha256::digest(parsed.subject_public_key_info().as_ref());
    allowed.chunks_exact(hash.len()).any(|pin| pin == &hash[..])
}

/// Wraps a standard `ServerCertVerifier` to enforce SPKI SHA-256 pins during the TLS handshake.
///
/// Standard X.509 trust verification (chain, validity, BasicConstraints, KeyUsage, pathLen,
/// NameConstraints, EKU, hostname) always runs first; only certificates proven by `rustls-webpki`
/// to lie on a valid chain from the leaf to a trusted root may satisfy a pin.
#[cfg(not(target_os = "ios"))]
#[derive(Debug)]
pub(crate) struct PinningVerifier {
    inner: Arc<dyn ServerCertVerifier>,
    pins: Arc<HostPins>,
    root_store: Arc<RootCertStore>,
    root_ders: Arc<Vec<CertificateDer<'static>>>,
    algorithms: WebPkiSupportedAlgorithms,
}

#[cfg(not(target_os = "ios"))]
impl PinningVerifier {
    pub(crate) fn new(
        inner: Arc<dyn ServerCertVerifier>,
        pins: Arc<HostPins>,
        root_store: Arc<RootCertStore>,
        root_ders: Arc<Vec<CertificateDer<'static>>>,
        algorithms: WebPkiSupportedAlgorithms,
    ) -> Self {
        Self {
            inner,
            pins,
            root_store,
            root_ders,
            algorithms,
        }
    }
}

#[cfg(not(target_os = "ios"))]
impl ServerCertVerifier for PinningVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let verified = self.inner.verify_server_cert(
            end_entity,
            intermediates,
            server_name,
            ocsp_response,
            now,
        )?;
        let host = server_name.to_str();
        let allowed = self.pins.digests(&host);
        if allowed.is_empty() {
            return Ok(verified);
        }
        if matches_verified_chain(
            end_entity,
            intermediates,
            &self.root_store,
            &self.root_ders,
            &allowed,
            now,
            &self.algorithms,
        ) {
            return Ok(verified);
        }
        Err(Error::Other(OtherError(Arc::new(PinMismatchError {
            host: host.into_owned(),
        }))))
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        self.inner.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        self.inner.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.inner.supported_verify_schemes()
    }
}

/// Returns `true` iff any certificate on a `rustls-webpki`-verified X.509 chain from `end_entity`
/// through `intermediates` to `root_store` matches an allowed 32-byte SPKI SHA-256 digest.
#[cfg(not(target_os = "ios"))]
pub(crate) fn matches_verified_chain(
    end_entity: &CertificateDer<'_>,
    intermediates: &[CertificateDer<'_>],
    root_store: &RootCertStore,
    root_ders: &[CertificateDer<'static>],
    allowed: &[u8],
    now: UnixTime,
    algorithms: &WebPkiSupportedAlgorithms,
) -> bool {
    if allowed.is_empty() {
        return true;
    }
    // 1. Leaf pin match (already verified by `self.inner`).
    if cert_matches_pins(end_entity, allowed) {
        return true;
    }
    let Ok(parsed_leaf) = rustls::server::ParsedCertificate::try_from(end_entity) else {
        return false;
    };
    let bounded = &intermediates[..intermediates.len().min(MAX_INTERMEDIATES)];

    // 2. Trusted root pin match: verify the full X.509 chain against ONLY pinned trust anchors.
    let mut pinned_roots = RootCertStore::empty();
    for root in root_ders {
        if cert_matches_pins(root, allowed) {
            let _ = pinned_roots.add(root.clone());
        }
    }
    if !pinned_roots.is_empty()
        && verify_server_cert_signed_by_trust_anchor(
            &parsed_leaf,
            &pinned_roots,
            bounded,
            now,
            algorithms.all,
        )
        .is_ok()
    {
        return true;
    }

    // 3. Intermediate pin match: prove a pinned intermediate is strictly required on a valid
    //    `rustls-webpki` path (checking expiry, BasicConstraints, pathLen, NameConstraints, EKU).
    let pinned_indices: Vec<usize> = bounded
        .iter()
        .enumerate()
        .filter(|(_, cert)| cert_matches_pins(cert, allowed))
        .map(|(i, _)| i)
        .collect();
    if pinned_indices.is_empty() {
        return false;
    }

    // If a root directly signs the leaf, exclude direct-signing roots so a cross-signed
    // intermediate path is not masked by the 0-intermediate shortcut.
    let filtered_store;
    let eff_roots: &RootCertStore = if verify_server_cert_signed_by_trust_anchor(
        &parsed_leaf,
        root_store,
        &[],
        now,
        algorithms.all,
    )
    .is_ok()
    {
        let mut s = RootCertStore::empty();
        for root in root_ders {
            let mut single = RootCertStore::empty();
            if single.add(root.clone()).is_ok()
                && verify_server_cert_signed_by_trust_anchor(
                    &parsed_leaf,
                    &single,
                    &[],
                    now,
                    algorithms.all,
                )
                .is_err()
            {
                let _ = s.add(root.clone());
            }
        }
        filtered_store = s;
        &filtered_store
    } else {
        root_store
    };

    let verifies = |inters: &[CertificateDer<'_>]| {
        verify_server_cert_signed_by_trust_anchor(
            &parsed_leaf,
            eff_roots,
            inters,
            now,
            algorithms.all,
        )
        .is_ok()
    };

    for &idx in &pinned_indices {
        let cand = &bounded[idx];
        // Fast path A: removing `cand` from the full intermediate set breaks validation.
        let without_cand: Vec<CertificateDer<'_>> = bounded
            .iter()
            .enumerate()
            .filter(|&(i, _)| i != idx)
            .map(|(_, c)| c.clone())
            .collect();
        if verifies(bounded) && !verifies(&without_cand) {
            return true;
        }
        // Fast path B: `leaf -> cand -> root` validates directly (handles cross-signed dual paths).
        if verifies(std::slice::from_ref(cand)) {
            return true;
        }
        // Path C: depth-2 cross-signed chains `leaf -> cand -> other -> root` or `leaf -> other -> cand -> root`.
        for (other_idx, other) in bounded.iter().enumerate() {
            if other_idx == idx {
                continue;
            }
            if verifies(&[cand.clone(), other.clone()]) && !verifies(std::slice::from_ref(other)) {
                return true;
            }
        }
    }
    false
}

#[cfg(all(test, not(target_os = "ios")))]
mod tests {
    use super::*;
    use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair, PublicKeyData};

    fn make_store(certs: &[CertificateDer<'static>]) -> RootCertStore {
        let mut s = RootCertStore::empty();
        for c in certs {
            s.add(c.clone()).expect("valid test root certificate");
        }
        s
    }

    #[test]
    fn verified_chain_matches_leaf_intermediate_root_and_cross_signed_but_rejects_decoy_and_expired()
    {
        let algs = rustls::crypto::aws_lc_rs::default_provider().signature_verification_algorithms;
        let digest = |key: &KeyPair| Sha256::digest(key.subject_public_key_info()).to_vec();
        let now = UnixTime::now();

        let root_key = KeyPair::generate().unwrap();
        let mut root_p = CertificateParams::new(Vec::new()).unwrap();
        root_p.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        root_p
            .distinguished_name
            .push(rcgen::DnType::CommonName, "Root CA");
        let root_cert = root_p.self_signed(&root_key).unwrap();
        let root_issuer = Issuer::new(root_p, root_key);

        let inter_key = KeyPair::generate().unwrap();
        let mut inter_p = CertificateParams::new(Vec::new()).unwrap();
        inter_p.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        inter_p
            .distinguished_name
            .push(rcgen::DnType::CommonName, "Inter CA");
        let inter_cert = inter_p.signed_by(&inter_key, &root_issuer).unwrap();
        let inter_issuer = Issuer::new(inter_p, inter_key);

        // An expired cross-signed intermediate using a distinct key, plus a non-CA decoy.
        let exp_key = KeyPair::generate().unwrap();
        let mut exp_p = CertificateParams::new(Vec::new()).unwrap();
        exp_p.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        exp_p.not_before = rcgen::date_time_ymd(2020, 1, 1);
        exp_p.not_after = rcgen::date_time_ymd(2021, 1, 1);
        exp_p
            .distinguished_name
            .push(rcgen::DnType::CommonName, "Expired CA");
        let exp_cert = exp_p.signed_by(&exp_key, &root_issuer).unwrap();

        let leaf_key = KeyPair::generate().unwrap();
        let leaf_p = CertificateParams::new(vec!["example.org".into()]).unwrap();
        let leaf_cert = leaf_p.signed_by(&leaf_key, &inter_issuer).unwrap();

        let decoy = rcgen::generate_simple_self_signed(vec!["decoy.org".into()]).unwrap();

        let root_ders = vec![root_cert.der().clone()];
        let root_store = make_store(&root_ders);
        let inters = vec![
            inter_cert.der().clone(),
            decoy.cert.der().clone(),
            exp_cert.der().clone(),
        ];

        assert!(matches_verified_chain(
            leaf_cert.der(),
            &inters,
            &root_store,
            &root_ders,
            &digest(&leaf_key),
            now,
            &algs,
        ));
        assert!(matches_verified_chain(
            leaf_cert.der(),
            &inters,
            &root_store,
            &root_ders,
            &digest(inter_issuer.key()),
            now,
            &algs,
        ));
        assert!(matches_verified_chain(
            leaf_cert.der(),
            &inters,
            &root_store,
            &root_ders,
            &digest(root_issuer.key()),
            now,
            &algs,
        ));
        // Decoy and expired CAs must never satisfy a pin.
        assert!(!matches_verified_chain(
            leaf_cert.der(),
            &inters,
            &root_store,
            &root_ders,
            &digest(&decoy.signing_key),
            now,
            &algs,
        ));
        assert!(!matches_verified_chain(
            leaf_cert.der(),
            &inters,
            &root_store,
            &root_ders,
            &digest(&exp_key),
            now,
            &algs,
        ));
        assert!(!matches_verified_chain(
            leaf_cert.der(),
            &inters,
            &root_store,
            &root_ders,
            &[0x42; 32],
            now,
            &algs,
        ));
    }
}
