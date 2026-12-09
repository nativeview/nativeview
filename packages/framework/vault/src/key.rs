//! 256-bit zeroized [`MasterKey`] and checksummed Crockford Base32 recovery key encoding.

use std::fmt;

use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::error::{VaultError, VaultResult};

/// Master key length in bytes (256 bits).
pub const MASTER_KEY_LEN: usize = 32;

/// Human-readable prefix prepended to serialized recovery keys.
pub const RECOVERY_KEY_PREFIX: &str = "NVVK";

const RECOVERY_CHECKSUM_DOMAIN: &[u8] = b"nativeview-vault:recovery-key:v1";
const CROCKFORD_ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Zeroized 256-bit vault master key.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct MasterKey {
    bytes: [u8; MASTER_KEY_LEN],
}

impl MasterKey {
    /// Generate a fresh 256-bit master key from the OS CSPRNG.
    pub fn generate() -> VaultResult<Self> {
        let mut bytes = [0u8; MASTER_KEY_LEN];
        getrandom::fill(&mut bytes).map_err(|e| VaultError::Randomness(e.to_string()))?;
        Ok(Self { bytes })
    }

    /// Construct a master key from raw 32-byte key material.
    #[must_use]
    pub fn from_bytes(bytes: [u8; MASTER_KEY_LEN]) -> Self {
        Self { bytes }
    }

    /// Parse a master key from a slice, requiring exact [`MASTER_KEY_LEN`] length.
    pub fn from_slice(slice: &[u8]) -> VaultResult<Self> {
        if slice.len() != MASTER_KEY_LEN {
            return Err(VaultError::InvalidKey(format!(
                "expected {MASTER_KEY_LEN} key bytes, got {}",
                slice.len()
            )));
        }
        let mut bytes = [0u8; MASTER_KEY_LEN];
        bytes.copy_from_slice(slice);
        Ok(Self { bytes })
    }

    /// Borrow the raw 32-byte key material.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; MASTER_KEY_LEN] {
        &self.bytes
    }

    /// Encode this master key into a human-typable Crockford Base32 recovery key with a 16-bit
    /// SHA-256 checksum (`NVVK-XXXX-XXXX-...`, 55 Base32 chars grouped in 4s).
    #[must_use]
    pub fn to_recovery_key(&self) -> Zeroizing<String> {
        let mut payload = Zeroizing::new([0u8; MASTER_KEY_LEN + 2]);
        payload[..MASTER_KEY_LEN].copy_from_slice(&self.bytes);
        let csum = recovery_checksum(&self.bytes);
        payload[MASTER_KEY_LEN..].copy_from_slice(&csum);

        let encoded = encode_crockford_base32(payload.as_slice());
        let mut out = String::with_capacity(RECOVERY_KEY_PREFIX.len() + encoded.len() + 16);
        out.push_str(RECOVERY_KEY_PREFIX);
        for chunk in encoded.as_bytes().chunks(4) {
            out.push('-');
            for &b in chunk {
                out.push(char::from(b));
            }
        }
        Zeroizing::new(out)
    }

    /// Parse and checksum-verify a recovery key previously created by [`Self::to_recovery_key`].
    ///
    /// Ignores ASCII whitespace and hyphens, accepts case-insensitive Crockford aliases (`I/L -> 1`,
    /// `O -> 0`), and verifies the 16-bit checksum in constant time.
    pub fn from_recovery_key(input: &str) -> VaultResult<Self> {
        let mut cleaned = Zeroizing::new(String::with_capacity(input.len()));
        for ch in input.chars() {
            if ch.is_ascii_whitespace() || ch == '-' || ch == '_' {
                continue;
            }
            cleaned.push(ch.to_ascii_uppercase());
        }
        let body = cleaned
            .strip_prefix(RECOVERY_KEY_PREFIX)
            .ok_or_else(|| {
                VaultError::InvalidRecoveryKey(format!(
                    "recovery key must start with `{RECOVERY_KEY_PREFIX}`"
                ))
            })?;
        // 34 bytes = 272 bits -> ceil(272 / 5) = 55 Base32 characters.
        if body.len() != 55 {
            return Err(VaultError::InvalidRecoveryKey(format!(
                "expected 55 Base32 characters after `{RECOVERY_KEY_PREFIX}`, got {}",
                body.len()
            )));
        }

        let decoded = Zeroizing::new(decode_crockford_base32(body, MASTER_KEY_LEN + 2)?);
        let mut key_bytes = [0u8; MASTER_KEY_LEN];
        key_bytes.copy_from_slice(&decoded[..MASTER_KEY_LEN]);
        let expected_csum = recovery_checksum(&key_bytes);
        let actual_csum = &decoded[MASTER_KEY_LEN..];
        if !bool::from(expected_csum.ct_eq(actual_csum)) {
            key_bytes.zeroize();
            return Err(VaultError::InvalidRecoveryKey(
                "recovery key checksum mismatch (typo or corrupted key)".to_owned(),
            ));
        }
        Ok(Self { bytes: key_bytes })
    }
}

impl PartialEq for MasterKey {
    fn eq(&self, other: &Self) -> bool {
        bool::from(self.bytes.ct_eq(&other.bytes))
    }
}

impl Eq for MasterKey {}

impl fmt::Debug for MasterKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MasterKey([REDACTED])")
    }
}

fn recovery_checksum(key: &[u8; MASTER_KEY_LEN]) -> [u8; 2] {
    let mut hasher = Sha256::new();
    hasher.update(RECOVERY_CHECKSUM_DOMAIN);
    hasher.update(key);
    let digest = hasher.finalize();
    [digest[0], digest[1]]
}

fn encode_crockford_base32(data: &[u8]) -> Zeroizing<String> {
    let mut out = String::with_capacity((data.len() * 8).div_ceil(5));
    let mut acc: u32 = 0;
    let mut bits: u32 = 0;
    for &byte in data {
        acc = (acc << 8) | u32::from(byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            let idx = ((acc >> bits) & 0x1F) as usize;
            out.push(char::from(CROCKFORD_ALPHABET[idx]));
        }
    }
    if bits > 0 {
        let idx = ((acc << (5 - bits)) & 0x1F) as usize;
        out.push(char::from(CROCKFORD_ALPHABET[idx]));
    }
    Zeroizing::new(out)
}

fn decode_crockford_base32(encoded: &str, expected_bytes: usize) -> VaultResult<Vec<u8>> {
    let mut out = Vec::with_capacity(expected_bytes + 1);
    let mut acc: u32 = 0;
    let mut bits: u32 = 0;
    for ch in encoded.chars() {
        let val = crockford_value(ch).ok_or_else(|| {
            VaultError::InvalidRecoveryKey(format!("invalid character `{ch}` in recovery key"))
        })?;
        acc = (acc << 5) | u32::from(val);
        bits += 5;
        while bits >= 8 {
            bits -= 8;
            out.push(((acc >> bits) & 0xFF) as u8);
        }
    }
    // Reject non-zero trailing padding bits so encoding is canonical.
    if bits > 0 && (acc & ((1 << bits) - 1)) != 0 {
        out.zeroize();
        return Err(VaultError::InvalidRecoveryKey(
            "non-canonical trailing bits in recovery key".to_owned(),
        ));
    }
    if out.len() != expected_bytes {
        out.zeroize();
        return Err(VaultError::InvalidRecoveryKey(format!(
            "decoded recovery payload length {}, expected {expected_bytes}",
            out.len()
        )));
    }
    Ok(out)
}

fn crockford_value(ch: char) -> Option<u8> {
    match ch {
        '0' | 'O' => Some(0),
        '1' | 'I' | 'L' => Some(1),
        '2' => Some(2),
        '3' => Some(3),
        '4' => Some(4),
        '5' => Some(5),
        '6' => Some(6),
        '7' => Some(7),
        '8' => Some(8),
        '9' => Some(9),
        'A' => Some(10),
        'B' => Some(11),
        'C' => Some(12),
        'D' => Some(13),
        'E' => Some(14),
        'F' => Some(15),
        'G' => Some(16),
        'H' => Some(17),
        'J' => Some(18),
        'K' => Some(19),
        'M' => Some(20),
        'N' => Some(21),
        'P' => Some(22),
        'Q' => Some(23),
        'R' => Some(24),
        'S' => Some(25),
        'T' => Some(26),
        'V' => Some(27),
        'W' => Some(28),
        'X' => Some(29),
        'Y' => Some(30),
        'Z' => Some(31),
        _ => None,
    }
}
