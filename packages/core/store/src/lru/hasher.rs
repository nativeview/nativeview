//! Fast non-cryptographic `BuildHasher` implementations (`IdentityU64BuildHasher` and
//! `FastBuildHasher`) for [`super::SlabLru`] cache keys.

use std::hash::{BuildHasher, Hasher};

use nativeview_abi::Xxh64Hasher;

/// Zero-overhead identity hasher for keys that are already uniformly distributed `u64` digests
/// (such as pre-computed `xxh64` hashes).
///
/// Must receive **at most one** `write_u64` / `write_u32` call per hashed key; debug builds
/// assert against accidental multi-field overwrites (use [`FastBuildHasher`] for composite keys).
#[derive(Debug, Default, Clone, Copy)]
pub struct IdentityU64Hasher {
    hash: u64,
    #[cfg(debug_assertions)]
    written: bool,
}

impl Hasher for IdentityU64Hasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.hash
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        self.hash = nativeview_abi::xxh64(bytes, self.hash);
        #[cfg(debug_assertions)]
        {
            self.written = true;
        }
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        #[cfg(debug_assertions)]
        {
            debug_assert!(
                !self.written,
                "IdentityU64Hasher accepts only one pre-hashed u64 write; use FastBuildHasher for multi-field keys"
            );
            self.written = true;
        }
        self.hash = i;
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        #[cfg(debug_assertions)]
        {
            debug_assert!(
                !self.written,
                "IdentityU64Hasher accepts only one pre-hashed u32 write; use FastBuildHasher for multi-field keys"
            );
            self.written = true;
        }
        self.hash = u64::from(i);
    }
}

/// [`BuildHasher`] producing [`IdentityU64Hasher`] (zero SipHash overhead on pre-hashed keys).
#[derive(Debug, Default, Clone, Copy)]
pub struct IdentityU64BuildHasher;

impl BuildHasher for IdentityU64BuildHasher {
    type Hasher = IdentityU64Hasher;

    #[inline]
    fn build_hasher(&self) -> Self::Hasher {
        IdentityU64Hasher::default()
    }
}

/// Fast non-cryptographic `Hasher` backed by `nativeview_abi::Xxh64Hasher` (zero SipHash/FNV overhead
/// for small struct cache keys).
#[derive(Debug, Clone)]
pub struct FastKeyHasher(Xxh64Hasher);

impl Default for FastKeyHasher {
    #[inline]
    fn default() -> Self {
        Self(Xxh64Hasher::new(0))
    }
}

impl Hasher for FastKeyHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0.digest()
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.0.update_u32(i);
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0.update_u64(i);
    }
}

/// [`BuildHasher`] producing [`FastKeyHasher`] (`XXH64`).
#[derive(Debug, Default, Clone, Copy)]
pub struct FastBuildHasher;

impl BuildHasher for FastBuildHasher {
    type Hasher = FastKeyHasher;

    #[inline]
    fn build_hasher(&self) -> Self::Hasher {
        FastKeyHasher::default()
    }
}
