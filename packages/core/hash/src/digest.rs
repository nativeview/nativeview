//! Content digests shared by every crate that addresses bytes by SHA-256 (asset caches, wasm
//! manifests, release tooling): one hex encoder, one digest validator, and (feature `sha256`) one
//! SHA-256 entry point.

#[cfg(feature = "alloc")]
use alloc::string::String;

#[cfg(feature = "alloc")]
const HEX_LOWER: &[u8; 16] = b"0123456789abcdef";

#[cfg(feature = "alloc")]
/// Lowercase hexadecimal encoding of `bytes` (two ASCII characters per byte).
#[must_use]
pub fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX_LOWER[usize::from(b >> 4)] as char);
        out.push(HEX_LOWER[usize::from(b & 0x0f)] as char);
    }
    out
}

/// `true` when `s` is a canonical SHA-256 digest: exactly 64 lowercase hexadecimal characters.
#[must_use]
pub const fn is_sha256_hex(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 64 {
        return false;
    }
    let mut i = 0;
    while i < b.len() {
        if !matches!(b[i], b'0'..=b'9' | b'a'..=b'f') {
            return false;
        }
        i += 1;
    }
    true
}

/// Raw 32-byte SHA-256 digest of `bytes`.
#[cfg(feature = "sha256")]
#[must_use]
pub fn sha256_bytes(bytes: &[u8]) -> [u8; 32] {
    use sha2::Digest as _;
    sha2::Sha256::digest(bytes).into()
}

/// Lowercase 64-character hexadecimal SHA-256 digest of `bytes`.
#[cfg(feature = "sha256")]
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex_lower(&sha256_bytes(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_hex_validation_is_exact_and_lowercase() {
        assert!(is_sha256_hex(&"0123456789abcdef".repeat(4)));
        assert!(!is_sha256_hex(&"0123456789ABCDEF".repeat(4)));
        assert!(!is_sha256_hex(&"a".repeat(63)));
        assert!(!is_sha256_hex(&"a".repeat(65)));
        assert!(!is_sha256_hex(&"g".repeat(64)));
        assert!(!is_sha256_hex(""));
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn hex_lower_encodes_every_nibble() {
        assert_eq!(hex_lower(&[]), "");
        assert_eq!(hex_lower(&[0x00, 0x0f, 0xa5, 0xff]), "000fa5ff");
    }

    #[cfg(feature = "sha256")]
    #[test]
    fn sha256_matches_fips_180_vectors() {
        assert_eq!(sha256_hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert!(is_sha256_hex(&sha256_hex(b"nativeview")));
        assert_eq!(hex_lower(&sha256_bytes(b"abc")), sha256_hex(b"abc"));
    }
}
