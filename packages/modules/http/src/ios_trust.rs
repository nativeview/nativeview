//! Security.framework trust evaluation for iOS. The HTTP client owns network access.

use core_foundation::date::{CFDate, kCFAbsoluteTimeIntervalSince1970};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{WebPkiSupportedAlgorithms, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{CertificateError, DigitallySignedStruct, Error, OtherError, SignatureScheme};
use security_framework::certificate::SecCertificate;
use security_framework::policy::SecPolicy;
use security_framework::secure_transport::SslProtocolSide;
use security_framework::trust::SecTrust;
use std::sync::Arc;

#[derive(Debug)]
pub(crate) struct IosTrust {
    pub algorithms: WebPkiSupportedAlgorithms,
    /// Authorities trusted in addition to those of the system.
    pub extra: Vec<CertificateDer<'static>>,
    /// Optional SPKI SHA-256 host pins checked against the OS-evaluated certificate chain.
    pub pins: Option<Arc<crate::platform::config::HostPins>>,
}

impl ServerCertVerifier for IosTrust {
    fn verify_server_cert(
        &self,
        leaf: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let certificates = to_sec_certificates(std::iter::once(leaf).chain(intermediates))?;
        let host = server_name.to_str();
        let policy = SecPolicy::create_ssl(
            SslProtocolSide::SERVER,
            Some(host.strip_suffix('.').unwrap_or(&host)),
        );
        let mut trust = SecTrust::create_with_certificates(&certificates, &[policy])
            .map_err(trust_setup_error)?;
        if !self.extra.is_empty() {
            let anchors = to_sec_certificates(&self.extra)?;
            trust
                .set_anchor_certificates(&anchors)
                .map_err(trust_setup_error)?;
            trust
                .set_trust_anchor_certificates_only(false)
                .map_err(trust_setup_error)?;
        }
        // SSL policy enables issuer retrieval by default. Keep certificate-supplied
        // URLs out of the network path, which requires SSRF validation before dialing.
        trust
            .set_network_fetch_allowed(false)
            .map_err(trust_setup_error)?;
        // SAFETY: Core Foundation exports this immutable epoch offset.
        let epoch = unsafe { kCFAbsoluteTimeIntervalSince1970 };
        #[allow(clippy::as_conversions, clippy::cast_precision_loss)]
        let date = CFDate::new(now.as_secs() as f64 - epoch);
        trust
            .set_trust_verify_date(&date)
            .map_err(trust_setup_error)?;
        if !ocsp_response.is_empty() {
            trust
                .set_trust_ocsp_response(std::iter::once(ocsp_response))
                .map_err(trust_setup_error)?;
        }
        trust.evaluate_with_error().map_err(|err| {
            let detail = std::io::Error::other(format!("{err} ({})", err.code()));
            Error::InvalidCertificate(CertificateError::Other(OtherError(Arc::new(detail))))
        })?;
        if let Some(ref pins) = self.pins {
            let allowed = pins.digests(&host);
            if !allowed.is_empty() {
                let matched = trust.chain().iter().any(|cert| {
                    let der = CertificateDer::from(cert.to_der());
                    crate::client::tls_pin::cert_matches_pins(&der, &allowed)
                });
                if !matched {
                    return Err(Error::Other(OtherError(Arc::new(
                        crate::client::tls_pin::PinMismatchError {
                            host: host.into_owned(),
                        },
                    ))));
                }
            }
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls12_signature(message, cert, signature, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(message, cert, signature, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

fn to_sec_certificates<'a>(
    certificates: impl IntoIterator<Item = &'a CertificateDer<'a>>,
) -> Result<Vec<SecCertificate>, Error> {
    certificates
        .into_iter()
        .map(|certificate| SecCertificate::from_der(certificate.as_ref()))
        .collect::<Result<_, _>>()
        .map_err(|_| Error::InvalidCertificate(CertificateError::BadEncoding))
}

fn trust_setup_error(err: security_framework::base::Error) -> Error {
    Error::Other(OtherError(Arc::new(err)))
}
