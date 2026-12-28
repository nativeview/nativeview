//! Validates a session's settings for the platform's stack. What the stack cannot enforce is
//! refused, never ignored.

use nativeview_abi::NvModStatus;

use crate::proxy::{ProxyEndpoint, ProxyProtocol, ProxySelector};
use crate::spec::{
    HttpClientIdentity, HttpCookieMode, HttpHostPin, HttpProxyConfig, HttpSessionConfig,
    HttpSsrfPolicy, HttpTlsVersion,
};

const PIN_BYTES: usize = 32;

/// Settings a transport applies to all exchanges of a session.
#[derive(Debug)]
pub(crate) struct TransportConfig {
    pub tls_min: HttpTlsVersion,
    pub tls_max: HttpTlsVersion,
    /// DER certificates trusted in addition to the system's.
    pub authorities: Vec<Vec<u8>>,
    pub identity: Option<Identity>,
    pub automatic_proxy: bool,
    /// The proxy of a session that names one.
    pub proxy: Option<ProxyEndpoint>,
}

/// A client certificate in the form the system imports.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Identity {
    Stored(String),
    Archive {
        data: Vec<u8>,
        passphrase: String,
    },
    /// PKCS#8 key with its DER certificates, its own first.
    Key {
        key: Vec<u8>,
        chain: Vec<Vec<u8>>,
    },
}

impl TransportConfig {
    pub(crate) fn new(config: &HttpSessionConfig) -> Result<Self, NvModStatus> {
        if config.ssrf_policy != HttpSsrfPolicy::AllowAll
            || config.constraints.restricts()
            || config.cookies.mode == HttpCookieMode::SharedWithWebView
        {
            return Err(NvModStatus::Unsupported);
        }
        let tls = &config.tls;
        if tls.min_version as u8 > tls.max_version as u8 {
            return Err(NvModStatus::InvalidArg);
        }
        let proxy =
            ProxySelector::from_config(&config.proxy).map_err(|_| NvModStatus::InvalidArg)?;
        let proxy = match proxy {
            ProxySelector::Manual { endpoint, .. } if endpoint.protocol != ProxyProtocol::Http => {
                return Err(NvModStatus::Unsupported);
            }
            ProxySelector::Manual { endpoint, .. } => Some(endpoint),
            ProxySelector::Direct | ProxySelector::System => None,
        };
        let mut authorities = Vec::new();
        for pem in &tls.extra_ca_pem {
            authorities.extend(certificates(pem)?);
        }
        Ok(Self {
            tls_min: tls.min_version,
            tls_max: tls.max_version,
            authorities,
            identity: tls
                .client_identity
                .as_ref()
                .map(Identity::new)
                .transpose()?,
            automatic_proxy: config.proxy == HttpProxyConfig::System,
            proxy,
        })
    }
}

impl Identity {
    pub(crate) fn new(identity: &HttpClientIdentity) -> Result<Self, NvModStatus> {
        Ok(match identity {
            HttpClientIdentity::OsKeystoreAlias(alias) if alias.trim().is_empty() => {
                return Err(NvModStatus::InvalidArg);
            }
            HttpClientIdentity::OsKeystoreAlias(alias) => Self::Stored(alias.clone()),
            HttpClientIdentity::Pkcs12 { data, passphrase } => Self::Archive {
                data: data.clone(),
                passphrase: passphrase.clone(),
            },
            HttpClientIdentity::Pem { cert_pem, key_pem } => {
                // Unencrypted PKCS#8, as on Android.
                let key = pem_blocks(key_pem, "PRIVATE KEY")?
                    .into_iter()
                    .next()
                    .ok_or(NvModStatus::Unsupported)?;
                Self::Key {
                    key,
                    chain: certificates(cert_pem)?,
                }
            }
        })
    }
}

fn certificates(pem: &[u8]) -> Result<Vec<Vec<u8>>, NvModStatus> {
    let found = pem_blocks(pem, "CERTIFICATE")?;
    if found.is_empty() {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(found)
}

/// Decodes the PEM blocks labelled `label`, ignoring all others.
fn pem_blocks(pem: &[u8], label: &str) -> Result<Vec<Vec<u8>>, NvModStatus> {
    let text = core::str::from_utf8(pem).map_err(|_| NvModStatus::InvalidArg)?;
    let (begin, end) = (
        format!("-----BEGIN {label}-----"),
        format!("-----END {label}-----"),
    );
    text.split(&begin)
        .skip(1)
        .map(|rest| {
            let (body, _) = rest.split_once(&end)?;
            decode_base64(body).filter(|der| !der.is_empty())
        })
        .map(|block| block.ok_or(NvModStatus::InvalidArg))
        .collect()
}

/// Decodes padded base64, ignoring white space.
fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut digits, mut padding) = (0u32, 0u32, 0u32);
    for c in text.bytes().filter(|c| !c.is_ascii_whitespace()) {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => {
                padding += 1;
                continue;
            }
            _ => return None,
        };
        if padding > 0 {
            return None;
        }
        bits = bits << 6 | u32::from(value);
        digits += 1;
        if digits % 4 == 0 {
            out.extend_from_slice(&bits.to_be_bytes()[1..]);
            bits = 0;
        }
    }
    match (digits % 4, padding) {
        (0, 0) => {}
        (2, 2) => out.push((bits >> 4) as u8),
        (3, 1) => out.extend_from_slice(&((bits >> 2) as u16).to_be_bytes()),
        _ => return None,
    }
    Some(out)
}

/// The public keys a session accepts, by host.
#[derive(Debug, Default)]
pub(crate) struct HostPins(Vec<HttpHostPin>);

impl HostPins {
    pub(crate) fn new(pins: &[HttpHostPin]) -> Result<Self, NvModStatus> {
        let valid = |pin: &HttpHostPin| {
            // An empty or malformed set would leave the host unprotected.
            let host = pin.host.trim().trim_end_matches('.');
            !host.is_empty()
                && !host.contains('*')
                && !pin.spki_sha256_pins.is_empty()
                && pin
                    .spki_sha256_pins
                    .iter()
                    .all(|digest| digest.len() == PIN_BYTES)
        };
        if pins.iter().all(valid) {
            Ok(Self(pins.to_vec()))
        } else {
            Err(NvModStatus::InvalidArg)
        }
    }

    /// Digests acceptable for `host`, joined; empty when nothing pins it.
    pub(crate) fn digests(&self, host: &str) -> Vec<u8> {
        let host = host.trim_end_matches('.');
        self.0
            .iter()
            .filter(|pin| {
                let pinned = pin.host.trim().trim_end_matches('.');
                host.eq_ignore_ascii_case(pinned)
                    || (pin.include_subdomains && crate::proxy::is_within(host, pinned))
            })
            .flat_map(|pin| pin.spki_sha256_pins.iter().flatten().copied())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_requires_canonical_padding() {
        for (text, bytes) in [
            ("", &b""[..]),
            ("Zg==", b"f"),
            ("Zm8=", b"fo"),
            ("Zm9v", b"foo"),
            ("Zm9v\r\nYm\nE=", b"fooba"),
            ("+/+/", &[0xFB, 0xFF, 0xBF]),
        ] {
            assert_eq!(decode_base64(text).as_deref(), Some(bytes), "{text}");
        }
        for text in ["Z", "Zg", "Zg=", "Zm8==", "Zg==Zg==", "Z-_v", "===="] {
            assert_eq!(decode_base64(text), None, "{text}");
        }
    }

    #[test]
    fn pem_blocks_are_found_by_label() {
        let pem = b"junk\n-----BEGIN CERTIFICATE-----\nZm9v\n-----END CERTIFICATE-----\n\
            -----BEGIN PRIVATE KEY-----\nZg==\n-----END PRIVATE KEY-----\n\
            -----BEGIN CERTIFICATE-----\nZm8=\n-----END CERTIFICATE-----\n";
        assert_eq!(
            certificates(pem).unwrap(),
            [b"foo".to_vec(), b"fo".to_vec()]
        );
        assert_eq!(pem_blocks(pem, "PRIVATE KEY").unwrap(), [b"f".to_vec()]);
        for broken in [
            &b"-----BEGIN CERTIFICATE-----\nZm9v"[..],
            b"-----BEGIN CERTIFICATE-----\n%%%%\n-----END CERTIFICATE-----",
            b"-----BEGIN CERTIFICATE-----\n-----END CERTIFICATE-----",
            b"nothing here",
            b"\xFF",
        ] {
            assert_eq!(certificates(broken), Err(NvModStatus::InvalidArg));
        }
        let sec1 = HttpClientIdentity::Pem {
            cert_pem: pem.to_vec(),
            key_pem: b"-----BEGIN EC PRIVATE KEY-----\nZg==\n-----END EC PRIVATE KEY-----".to_vec(),
        };
        assert_eq!(Identity::new(&sec1), Err(NvModStatus::Unsupported));
    }

    #[test]
    fn pins_apply_to_their_host_and_on_request_to_subdomains() {
        let pin = |host: &str, byte: u8, include_subdomains| HttpHostPin {
            host: host.into(),
            spki_sha256_pins: vec![vec![byte; 32]],
            include_subdomains,
        };
        let pins = HostPins::new(&[
            pin("Example.com", 1, false),
            pin("example.com", 2, true),
            pin("other.test", 3, false),
        ])
        .unwrap();
        let both = [[1u8; 32], [2; 32]].concat();
        assert_eq!(pins.digests("example.com"), both);
        assert_eq!(
            pins.digests("EXAMPLE.com."),
            both,
            "same host, spelled differently"
        );
        assert_eq!(pins.digests("a.b.example.com"), [2; 32]);
        assert!(pins.digests("notexample.com").is_empty());
        assert!(pins.digests("sub.other.test").is_empty());

        let mut empty = pin("a.test", 1, false);
        empty.spki_sha256_pins.clear();
        let mut short = pin("a.test", 1, false);
        short.spki_sha256_pins[0].pop();
        for bad in [
            empty,
            short,
            pin("", 1, false),
            pin(".", 1, false),
            pin("...", 1, false),
            pin("*.a.test", 1, false),
        ] {
            assert_eq!(HostPins::new(&[bad]).unwrap_err(), NvModStatus::InvalidArg);
        }
    }
}
