//! Versioned XChaCha20-Poly1305 authenticated envelopes for keychain-backed storage and
//! Argon2id passphrase-wrapped portable transfer bundles.

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::XChaCha20Poly1305;
use hkdf::Hkdf;
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::error::{VaultError, VaultResult};
use crate::key::{MASTER_KEY_LEN, MasterKey};

/// Binary magic header (`NVVT`) identifying NativeView encrypted vault envelopes.
pub const ENVELOPE_MAGIC: [u8; 4] = *b"NVVT";

/// Binary envelope format version.
pub const ENVELOPE_VERSION: u8 = 1;

const KIND_KEYCHAIN_HKDF: u8 = 1;
const KIND_PORTABLE_ARGON2ID: u8 = 2;

const NONCE_LEN: usize = 24;
const SALT_LEN: usize = 16;
const POLY1305_TAG_LEN: usize = 16;

const KEY_HEADER_LEN: usize = 4 + 1 + 1 + NONCE_LEN; // 30 bytes
const PORTABLE_HEADER_LEN: usize = 4 + 1 + 1 + 4 + 4 + 4 + SALT_LEN + NONCE_LEN; // 58 bytes

// Safety bounds for untrusted Argon2id headers (prevents memory/CPU DoS when importing bundles).
const MIN_M_COST_KIB: u32 = 64;
const MAX_M_COST_KIB: u32 = 512 * 1024; // 512 MiB cap
const MIN_T_COST: u32 = 1;
const MAX_T_COST: u32 = 16;
const MIN_P_COST: u32 = 1;
const MAX_P_COST: u32 = 16;

/// Argon2id parameters for passphrase-wrapped portable transfer bundles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KdfParams {
    /// Memory cost in KiB.
    pub m_cost_kib: u32,
    /// Number of iterations.
    pub t_cost: u32,
    /// Degree of parallelism.
    pub p_cost: u32,
}

impl KdfParams {
    /// Production-grade Argon2id defaults (64 MiB, 3 iterations, 1 lane).
    #[must_use]
    pub const fn standard() -> Self {
        Self {
            m_cost_kib: 64 * 1024,
            t_cost: 3,
            p_cost: 1,
        }
    }

    /// Lighter interactive profile suitable for mobile/low-RAM devices (16 MiB, 2 iterations).
    #[must_use]
    pub const fn interactive() -> Self {
        Self {
            m_cost_kib: 16 * 1024,
            t_cost: 2,
            p_cost: 1,
        }
    }

    /// Fast parameters strictly for deterministic unit tests (never use for production bundles).
    #[must_use]
    pub const fn fast_for_tests() -> Self {
        Self {
            m_cost_kib: 256,
            t_cost: 1,
            p_cost: 1,
        }
    }

    fn validate(self) -> VaultResult<Params> {
        if !(MIN_M_COST_KIB..=MAX_M_COST_KIB).contains(&self.m_cost_kib)
            || !(MIN_T_COST..=MAX_T_COST).contains(&self.t_cost)
            || !(MIN_P_COST..=MAX_P_COST).contains(&self.p_cost)
        {
            return Err(VaultError::InvalidEnvelope(format!(
                "Argon2id parameters out of safe bounds: m={} KiB, t={}, p={}",
                self.m_cost_kib, self.t_cost, self.p_cost
            )));
        }
        Params::new(self.m_cost_kib, self.t_cost, self.p_cost, Some(MASTER_KEY_LEN))
            .map_err(|e| VaultError::KdfFailed(e.to_string()))
    }
}

/// Encrypt `plaintext` under a domain-separated subkey derived from `master_key` via HKDF-SHA256.
pub fn seal_with_key(
    master_key: &MasterKey,
    domain: &str,
    aad: &[u8],
    plaintext: &[u8],
) -> VaultResult<Vec<u8>> {
    if domain.is_empty() {
        return Err(VaultError::InvalidKey("domain must not be empty".to_owned()));
    }
    let mut nonce = [0u8; NONCE_LEN];
    getrandom::fill(&mut nonce).map_err(|e| VaultError::Randomness(e.to_string()))?;

    let mut header = Vec::with_capacity(KEY_HEADER_LEN);
    header.extend_from_slice(&ENVELOPE_MAGIC);
    header.push(ENVELOPE_VERSION);
    header.push(KIND_KEYCHAIN_HKDF);
    header.extend_from_slice(&nonce);

    let subkey = derive_domain_subkey(master_key, domain, &nonce)?;
    let full_aad = build_authenticated_aad(&header, domain.as_bytes(), aad);
    let cipher = XChaCha20Poly1305::new((&*subkey).into());
    let ciphertext = cipher
        .encrypt(
            (&nonce).into(),
            Payload {
                msg: plaintext,
                aad: &full_aad,
            },
        )
        .map_err(|_| VaultError::AuthenticationFailed)?;

    let mut out = header;
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

/// Authenticate and decrypt an envelope previously created by [`seal_with_key`].
pub fn open_with_key(
    master_key: &MasterKey,
    domain: &str,
    aad: &[u8],
    envelope: &[u8],
) -> VaultResult<Zeroizing<Vec<u8>>> {
    if domain.is_empty() {
        return Err(VaultError::InvalidKey("domain must not be empty".to_owned()));
    }
    if envelope.len() < KEY_HEADER_LEN + POLY1305_TAG_LEN {
        return Err(VaultError::InvalidEnvelope("envelope too short".to_owned()));
    }
    validate_magic_and_version(envelope, KIND_KEYCHAIN_HKDF)?;
    let header = &envelope[..KEY_HEADER_LEN];
    let nonce = &header[6..KEY_HEADER_LEN];
    let ciphertext = &envelope[KEY_HEADER_LEN..];

    let subkey = derive_domain_subkey(master_key, domain, nonce)?;
    let full_aad = build_authenticated_aad(header, domain.as_bytes(), aad);
    let nonce_arr: &[u8; NONCE_LEN] = nonce
        .try_into()
        .map_err(|_| VaultError::InvalidEnvelope("invalid nonce length".to_owned()))?;
    let cipher = XChaCha20Poly1305::new((&*subkey).into());
    let plaintext = cipher
        .decrypt(
            nonce_arr.into(),
            Payload {
                msg: ciphertext,
                aad: &full_aad,
            },
        )
        .map_err(|_| VaultError::AuthenticationFailed)?;
    Ok(Zeroizing::new(plaintext))
}

/// Encrypt `plaintext` into a self-contained Argon2id + XChaCha20-Poly1305 portable bundle for
/// cross-device transfer or offline backup.
pub fn seal_portable(
    passphrase: &str,
    aad: &[u8],
    plaintext: &[u8],
    params: KdfParams,
) -> VaultResult<Vec<u8>> {
    if passphrase.is_empty() {
        return Err(VaultError::InvalidPassphrase(
            "passphrase must not be empty",
        ));
    }
    let argon_params = params.validate()?;
    let mut salt = [0u8; SALT_LEN];
    let mut nonce = [0u8; NONCE_LEN];
    getrandom::fill(&mut salt).map_err(|e| VaultError::Randomness(e.to_string()))?;
    getrandom::fill(&mut nonce).map_err(|e| VaultError::Randomness(e.to_string()))?;

    let mut header = Vec::with_capacity(PORTABLE_HEADER_LEN);
    header.extend_from_slice(&ENVELOPE_MAGIC);
    header.push(ENVELOPE_VERSION);
    header.push(KIND_PORTABLE_ARGON2ID);
    header.extend_from_slice(&params.m_cost_kib.to_le_bytes());
    header.extend_from_slice(&params.t_cost.to_le_bytes());
    header.extend_from_slice(&params.p_cost.to_le_bytes());
    header.extend_from_slice(&salt);
    header.extend_from_slice(&nonce);

    let derived = derive_passphrase_key(passphrase.as_bytes(), &salt, argon_params)?;
    let full_aad = build_authenticated_aad(&header, b"portable", aad);
    let cipher = XChaCha20Poly1305::new((&*derived).into());
    let ciphertext = cipher
        .encrypt(
            (&nonce).into(),
            Payload {
                msg: plaintext,
                aad: &full_aad,
            },
        )
        .map_err(|_| VaultError::AuthenticationFailed)?;

    let mut out = header;
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

/// Authenticate and decrypt a portable passphrase-wrapped bundle created by [`seal_portable`].
pub fn open_portable(
    passphrase: &str,
    aad: &[u8],
    envelope: &[u8],
) -> VaultResult<Zeroizing<Vec<u8>>> {
    if passphrase.is_empty() {
        return Err(VaultError::InvalidPassphrase(
            "passphrase must not be empty",
        ));
    }
    if envelope.len() < PORTABLE_HEADER_LEN + POLY1305_TAG_LEN {
        return Err(VaultError::InvalidEnvelope(
            "portable envelope too short".to_owned(),
        ));
    }
    validate_magic_and_version(envelope, KIND_PORTABLE_ARGON2ID)?;
    let header = &envelope[..PORTABLE_HEADER_LEN];
    let m_cost_kib = u32::from_le_bytes([header[6], header[7], header[8], header[9]]);
    let t_cost = u32::from_le_bytes([header[10], header[11], header[12], header[13]]);
    let p_cost = u32::from_le_bytes([header[14], header[15], header[16], header[17]]);
    let params = KdfParams {
        m_cost_kib,
        t_cost,
        p_cost,
    };
    let argon_params = params.validate()?;

    let salt = &header[18..18 + SALT_LEN];
    let nonce = &header[18 + SALT_LEN..PORTABLE_HEADER_LEN];
    let ciphertext = &envelope[PORTABLE_HEADER_LEN..];

    let derived = derive_passphrase_key(passphrase.as_bytes(), salt, argon_params)?;
    let full_aad = build_authenticated_aad(header, b"portable", aad);
    let nonce_arr: &[u8; NONCE_LEN] = nonce
        .try_into()
        .map_err(|_| VaultError::InvalidEnvelope("invalid nonce length".to_owned()))?;
    let cipher = XChaCha20Poly1305::new((&*derived).into());
    let plaintext = cipher
        .decrypt(
            nonce_arr.into(),
            Payload {
                msg: ciphertext,
                aad: &full_aad,
            },
        )
        .map_err(|_| VaultError::AuthenticationFailed)?;
    Ok(Zeroizing::new(plaintext))
}

fn validate_magic_and_version(envelope: &[u8], expected_kind: u8) -> VaultResult<()> {
    if envelope.len() < 6 || envelope[..4] != ENVELOPE_MAGIC {
        return Err(VaultError::InvalidEnvelope("bad magic header".to_owned()));
    }
    if envelope[4] != ENVELOPE_VERSION {
        return Err(VaultError::InvalidEnvelope(format!(
            "unsupported envelope version {}",
            envelope[4]
        )));
    }
    if envelope[5] != expected_kind {
        return Err(VaultError::InvalidEnvelope(format!(
            "envelope kind mismatch: expected {expected_kind}, found {}",
            envelope[5]
        )));
    }
    Ok(())
}

fn derive_domain_subkey(
    master_key: &MasterKey,
    domain: &str,
    nonce: &[u8],
) -> VaultResult<Zeroizing<[u8; MASTER_KEY_LEN]>> {
    let hk = Hkdf::<Sha256>::new(Some(nonce), master_key.as_bytes());
    let mut subkey = Zeroizing::new([0u8; MASTER_KEY_LEN]);
    let info_slices: [&[u8]; 2] = [b"nativeview-vault:subkey:v1:", domain.as_bytes()];
    hk.expand_multi_info(&info_slices, subkey.as_mut())
        .map_err(|e| VaultError::KdfFailed(e.to_string()))?;
    Ok(subkey)
}

fn derive_passphrase_key(
    passphrase: &[u8],
    salt: &[u8],
    params: Params,
) -> VaultResult<Zeroizing<[u8; MASTER_KEY_LEN]>> {
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut out = Zeroizing::new([0u8; MASTER_KEY_LEN]);
    argon2
        .hash_password_into(passphrase, salt, out.as_mut())
        .map_err(|e| VaultError::KdfFailed(e.to_string()))?;
    Ok(out)
}

fn build_authenticated_aad(header: &[u8], label: &[u8], caller_aad: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(header.len() + label.len() + caller_aad.len() + 8);
    out.extend_from_slice(header);
    out.extend_from_slice(&(label.len() as u32).to_le_bytes());
    out.extend_from_slice(label);
    out.extend_from_slice(&(caller_aad.len() as u32).to_le_bytes());
    out.extend_from_slice(caller_aad);
    out
}
