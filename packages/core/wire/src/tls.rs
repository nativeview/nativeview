//! 13-day ECDSA P-256 self-signed TLS dev certificates, SHA-256 DER pinning, and dual-ALPN
//! (`h3` + `nv-wire-2`) QUIC/WSS `rustls` configuration.

use std::sync::{Arc, Once};
use std::time::Duration;
#[cfg(feature = "server")]
use std::time::SystemTime;

#[cfg(feature = "server")]
use base64::Engine as _;
#[cfg(feature = "server")]
use rcgen::{CertificateParams, KeyPair, PKCS_ECDSA_P256_SHA256};
#[cfg(feature = "client")]
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
#[cfg(feature = "client")]
use rustls::crypto::{verify_tls12_signature, verify_tls13_signature};
#[cfg(any(feature = "client", feature = "server"))]
use rustls::pki_types::CertificateDer;
#[cfg(feature = "server")]
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
#[cfg(feature = "client")]
use rustls::pki_types::{ServerName, UnixTime};
#[cfg(feature = "client")]
use rustls::{DigitallySignedStruct, Error as RustlsError, SignatureScheme};
#[cfg(feature = "client")]
use subtle::ConstantTimeEq;

#[cfg(feature = "server")]
use nativeview_wire_core::format_cert_hash_hex;
use nativeview_wire_core::DEFAULT_WIRE_QUIC_ALPN;

use crate::NvWireTransportError;

/// HTTP/3 WebTransport ALPN identifier.
pub const WEBTRANSPORT_ALPN: &[u8] = b"h3";

/// Native raw QUIC ALPN identifier (`"nv-wire-2"`).
pub const NV_WIRE_QUIC_ALPN_BYTES: &[u8] = DEFAULT_WIRE_QUIC_ALPN.as_bytes();

/// Validity window for browser `WebTransport` `serverCertificateHashes` (`<= 14 days` mandated by
/// Chrome, Firefox, and Safari 26.4+; we use 13 days for safe clock-skew margin).
pub const DEV_CERT_VALIDITY_DAYS: u64 = 13;

static CRYPTO_INIT: Once = Once::new();

/// Ensures the process-wide `rustls` `aws-lc-rs` CryptoProvider (post-quantum `X25519MLKEM768`
/// hybrid key exchange preferred) is installed once.
pub fn ensure_crypto_provider() -> Arc<CryptoProvider> {
    CRYPTO_INIT.call_once(|| {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    });
    CryptoProvider::get_default()
        .cloned()
        .unwrap_or_else(|| Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
}

/// Generated 13-day ECDSA P-256 TLS certificate with precomputed SHA-256 DER fingerprint.
#[cfg(feature = "server")]
#[derive(Clone)]
pub struct NvDevCertificate {
    /// DER-encoded X.509 leaf certificate.
    pub cert_der: CertificateDer<'static>,
    /// PKCS#8 DER-encoded ECDSA P-256 private key bytes.
    pub key_der: Vec<u8>,
    /// SHA-256 digest of `cert_der` for client certificate pinning.
    pub sha256: [u8; 32],
}

#[cfg(feature = "server")]
impl NvDevCertificate {
    /// Generates a fresh 13-day ECDSA P-256 self-signed certificate covering `localhost`,
    /// `127.0.0.1`, `::1`, and any additional `extra_sans` hostnames/IPs.
    pub fn generate(extra_sans: &[String]) -> Result<Self, NvWireTransportError> {
        let provider = ensure_crypto_provider();
        let mut sans = vec![
            "localhost".to_owned(),
            "127.0.0.1".to_owned(),
            "::1".to_owned(),
        ];
        for san in extra_sans {
            let trimmed = san.trim();
            if !trimmed.is_empty()
                && trimmed != "0.0.0.0"
                && trimmed != "::"
                && !sans.iter().any(|s| s == trimmed)
            {
                sans.push(trimmed.to_owned());
            }
        }

        let mut params = CertificateParams::new(sans)
            .map_err(|e| NvWireTransportError::Tls(format!("rcgen params failed: {e}")))?;
        // Backdate slightly (-1h) for clock skew, expire strictly within 13 days (< 14-day W3C cap).
        let now = SystemTime::now();
        params.not_before = (now - Duration::from_secs(3600)).into();
        params.not_after = (now + Duration::from_secs(DEV_CERT_VALIDITY_DAYS * 86_400)).into();

        let key_pair = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256)
            .map_err(|e| NvWireTransportError::Tls(format!("ECDSA P-256 keygen failed: {e}")))?;
        let cert = params
            .self_signed(&key_pair)
            .map_err(|e| NvWireTransportError::Tls(format!("self-signed cert failed: {e}")))?;

        let cert_der = CertificateDer::from(cert.der().to_vec());
        let key_der = key_pair.serialize_der();
        let digest = web_transport_quinn::crypto::sha256(&provider, &cert_der)
            .map_err(|e| NvWireTransportError::Tls(format!("cert SHA-256 failed: {e}")))?;
        let mut sha256 = [0u8; 32];
        sha256.copy_from_slice(digest.as_ref());

        Ok(Self {
            cert_der,
            key_der,
            sha256,
        })
    }

    /// Returns a `rustls` PKCS#8 [`PrivateKeyDer`] cloned from `self.key_der`.
    pub fn private_key(&self) -> PrivateKeyDer<'static> {
        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.key_der.clone()))
    }

    /// Formats `self.sha256` as 64 lowercase hexadecimal characters.
    pub fn sha256_hex(&self) -> String {
        format_cert_hash_hex(&self.sha256)
    }

    /// Formats `self.sha256` as standard Base64 (for browser WebTransport `serverCertificateHashes`).
    pub fn sha256_base64(&self) -> String {
        base64::engine::general_purpose::STANDARD.encode(self.sha256)
    }
}

/// Default QUIC keep-alive interval (keeps NAT bindings alive without waiting for application traffic).
pub const DEFAULT_QUIC_KEEP_ALIVE: Duration = Duration::from_secs(5);

/// Default QUIC max idle timeout before declaring a silently blackholed connection dead.
pub const DEFAULT_QUIC_MAX_IDLE_TIMEOUT: Duration = Duration::from_secs(30);

/// Builds a raw QUIC `TransportConfig` with RFC 9221 unreliable datagrams enabled and validated
/// keep-alive / idle-timeout bounds (shared by raw QUIC and HTTP/3 WebTransport).
pub(crate) fn build_quic_transport_config_raw(
    keep_alive: Option<Duration>,
    max_idle: Option<Duration>,
) -> Result<quinn::TransportConfig, NvWireTransportError> {
    if keep_alive == Some(Duration::ZERO) {
        return Err(NvWireTransportError::Connect(
            "QUIC keep_alive_interval must be > 0".to_owned(),
        ));
    }
    let validated_idle = match max_idle {
        None => None,
        Some(d) if d < Duration::from_millis(1) => {
            return Err(NvWireTransportError::Connect(
                "QUIC max_idle_timeout must be >= 1ms".to_owned(),
            ));
        }
        Some(d) => Some(quinn::IdleTimeout::try_from(d).map_err(|e| {
            NvWireTransportError::Connect(format!("invalid QUIC max_idle_timeout: {e}"))
        })?),
    };
    if let (Some(ka), Some(idle)) = (keep_alive, max_idle)
        && ka >= idle
    {
        return Err(NvWireTransportError::Connect(format!(
            "QUIC keep_alive_interval ({ka:?}) must be < max_idle_timeout ({idle:?})"
        )));
    }
    let mut cfg = quinn::TransportConfig::default();
    cfg.datagram_receive_buffer_size(Some(65_536));
    cfg.datagram_send_buffer_size(65_536);
    cfg.keep_alive_interval(keep_alive);
    cfg.max_idle_timeout(validated_idle);
    Ok(cfg)
}

/// Builds a QUIC `TransportConfig` with RFC 9221 unreliable datagrams enabled.
pub fn build_quic_transport_config() -> Arc<quinn::TransportConfig> {
    let cfg = build_quic_transport_config_raw(
        Some(DEFAULT_QUIC_KEEP_ALIVE),
        Some(DEFAULT_QUIC_MAX_IDLE_TIMEOUT),
    )
    .unwrap_or_else(|_| quinn::TransportConfig::default());
    Arc::new(cfg)
}

/// Builds a dual-ALPN (`h3` WebTransport + `nv-wire-2` raw QUIC) `quinn::ServerConfig`.
#[cfg(feature = "server")]
pub fn build_dual_alpn_quic_server_config(
    cert: &NvDevCertificate,
) -> Result<quinn::ServerConfig, NvWireTransportError> {
    build_dual_alpn_quic_server_config_with_transport(
        cert,
        Some(DEFAULT_QUIC_KEEP_ALIVE),
        Some(DEFAULT_QUIC_MAX_IDLE_TIMEOUT),
    )
}

/// Builds a dual-ALPN `quinn::ServerConfig` with explicit QUIC keep-alive / idle-timeout bounds
/// and RFC 9000 client-address migration (NAT rebinding) enabled.
#[cfg(feature = "server")]
pub fn build_dual_alpn_quic_server_config_with_transport(
    cert: &NvDevCertificate,
    keep_alive: Option<Duration>,
    max_idle: Option<Duration>,
) -> Result<quinn::ServerConfig, NvWireTransportError> {
    let provider = ensure_crypto_provider();
    let mut tls = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| NvWireTransportError::Tls(e.to_string()))?
        .with_no_client_auth()
        .with_single_cert(vec![cert.cert_der.clone()], cert.private_key())
        .map_err(|e| NvWireTransportError::Tls(e.to_string()))?;
    tls.alpn_protocols = vec![
        WEBTRANSPORT_ALPN.to_vec(),
        NV_WIRE_QUIC_ALPN_BYTES.to_vec(),
    ];

    let quic_crypto = web_transport_quinn::crypto::QuicServerConfig::try_from(tls)
        .map_err(|e| NvWireTransportError::Tls(format!("QUIC server crypto failed: {e}")))?;
    let mut server_cfg = web_transport_quinn::crypto::server_config(Arc::new(quic_crypto))
        .map_err(|e| NvWireTransportError::Tls(format!("QUIC server config failed: {e}")))?;
    server_cfg.migration(true);
    server_cfg.transport_config(Arc::new(build_quic_transport_config_raw(
        keep_alive, max_idle,
    )?));
    Ok(server_cfg)
}

/// Builds a TLS 1.3 `rustls::ServerConfig` for `wss://` WebSocket fallback.
#[cfg(feature = "server")]
pub fn build_wss_server_config(
    cert: &NvDevCertificate,
) -> Result<Arc<rustls::ServerConfig>, NvWireTransportError> {
    let provider = ensure_crypto_provider();
    let mut tls = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
        .map_err(|e| NvWireTransportError::Tls(e.to_string()))?
        .with_no_client_auth()
        .with_single_cert(vec![cert.cert_der.clone()], cert.private_key())
        .map_err(|e| NvWireTransportError::Tls(e.to_string()))?;
    tls.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(tls))
}

/// Builds a `rustls::ClientConfig` pinned to a specific leaf certificate SHA-256 digest.
#[cfg(feature = "client")]
pub fn build_pinned_client_tls_config(
    expected_sha256: [u8; 32],
    alpn_protocols: Vec<Vec<u8>>,
) -> Result<rustls::ClientConfig, NvWireTransportError> {
    let provider = ensure_crypto_provider();
    let verifier = Arc::new(PinnedCertSha256Verifier {
        provider: provider.clone(),
        expected_sha256,
    });
    let mut tls = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| NvWireTransportError::Tls(e.to_string()))?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    tls.alpn_protocols = alpn_protocols;
    Ok(tls)
}

/// Builds a raw QUIC (`nv-wire-2`) `quinn::ClientConfig` pinned to `expected_sha256`.
#[cfg(feature = "client")]
pub fn build_quic_client_config(
    expected_sha256: [u8; 32],
) -> Result<quinn::ClientConfig, NvWireTransportError> {
    build_quic_client_config_with_transport(
        expected_sha256,
        Some(DEFAULT_QUIC_KEEP_ALIVE),
        Some(DEFAULT_QUIC_MAX_IDLE_TIMEOUT),
    )
}

/// Builds a raw QUIC (`nv-wire-2`) `quinn::ClientConfig` with explicit keep-alive / idle bounds.
#[cfg(feature = "client")]
pub fn build_quic_client_config_with_transport(
    expected_sha256: [u8; 32],
    keep_alive: Option<Duration>,
    max_idle: Option<Duration>,
) -> Result<quinn::ClientConfig, NvWireTransportError> {
    let tls = build_pinned_client_tls_config(
        expected_sha256,
        vec![NV_WIRE_QUIC_ALPN_BYTES.to_vec()],
    )?;
    let quic_crypto = web_transport_quinn::crypto::QuicClientConfig::try_from(tls)
        .map_err(|e| NvWireTransportError::Tls(format!("QUIC client crypto failed: {e}")))?;
    let mut cfg = quinn::ClientConfig::new(Arc::new(quic_crypto));
    cfg.transport_config(Arc::new(build_quic_transport_config_raw(
        keep_alive, max_idle,
    )?));
    Ok(cfg)
}

#[cfg(feature = "client")]
#[derive(Debug)]
struct PinnedCertSha256Verifier {
    provider: Arc<CryptoProvider>,
    expected_sha256: [u8; 32],
}

#[cfg(feature = "client")]
impl ServerCertVerifier for PinnedCertSha256Verifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, RustlsError> {
        let digest = web_transport_quinn::crypto::sha256(&self.provider, end_entity)?;
        if bool::from(digest.as_ref().ct_eq(&self.expected_sha256)) {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(RustlsError::InvalidCertificate(
                rustls::CertificateError::BadSignature,
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quic_transport_config_validates_keep_alive_and_idle_timeout() {
        // Explicit `None` disables idle timeout instead of retaining Quinn's 30s default.
        let disabled = build_quic_transport_config_raw(None, None).expect("None/None valid");
        let dbg_disabled = format!("{disabled:?}");
        assert!(
            dbg_disabled.contains("max_idle_timeout: None"),
            "None max_idle must disable Quinn's idle timeout, got: {dbg_disabled}"
        );

        let ka_only = build_quic_transport_config_raw(Some(Duration::from_millis(250)), None)
            .expect("Some keep_alive with None max_idle valid");
        assert!(format!("{ka_only:?}").contains("max_idle_timeout: None"));

        let valid = build_quic_transport_config_raw(
            Some(Duration::from_millis(100)),
            Some(Duration::from_millis(600)),
        )
        .expect("valid keep_alive < max_idle");
        assert!(format!("{valid:?}").contains("max_idle_timeout: Some("));

        // Zero keep-alive is rejected.
        assert!(build_quic_transport_config_raw(Some(Duration::ZERO), Some(Duration::from_secs(5))).is_err());
        assert!(build_quic_transport_config_raw(Some(Duration::ZERO), None).is_err());

        // Sub-millisecond or zero max_idle is rejected.
        assert!(build_quic_transport_config_raw(None, Some(Duration::ZERO)).is_err());
        assert!(build_quic_transport_config_raw(None, Some(Duration::from_micros(999))).is_err());

        // VarInt-overflowing max_idle is rejected.
        assert!(build_quic_transport_config_raw(None, Some(Duration::MAX)).is_err());

        // keep_alive >= max_idle is rejected.
        assert!(build_quic_transport_config_raw(
            Some(Duration::from_millis(500)),
            Some(Duration::from_millis(500)),
        )
        .is_err());
        assert!(build_quic_transport_config_raw(
            Some(Duration::from_millis(700)),
            Some(Duration::from_millis(500)),
        )
        .is_err());
    }
}
