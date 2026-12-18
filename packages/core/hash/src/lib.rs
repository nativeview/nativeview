//! Zero-dependency, `no_std`, 100% safe **XXH64** hashing and compile-time identity keys shared
//! across every Native View Engine crate and foreign-language host.
//!
//! ![NodeStore Data-Oriented Layout](https://nativeview.org/assets/docs/nodestore-layout.svg)
//!
//! Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
//! crate (which re-exports this crate as `nativeview::hash`). Depend on `nativeview-hash` directly
//! when building low-level schema tables, binary wire protocols, or host bindings that need
//! deterministic 64-bit identities at compile time.
//!
//! ## Quick Start
//!
//! Compute deterministic `const` table/schema keys and stream runtime digests with identical
//! Cyan4973 XXH64 output:
//!
//! ```rust
//! use nativeview_hash::{const_id, xxh64, AnchorKey, Key64, Xxh64Hasher};
//!
//! // Compile-time identity keys (resolved once at build time):
//! const VISUAL_TABLE: Key64 = Key64::of("nv.visual");
//! const RAW_ID: u64 = const_id("nv.visual");
//! assert_eq!(VISUAL_TABLE.0, RAW_ID);
//!
//! // Split into 32-bit halves for 53-bit JavaScript / Dart-web hosts:
//! assert_eq!(Key64::from_halves(VISUAL_TABLE.lo(), VISUAL_TABLE.hi()), VISUAL_TABLE);
//!
//! // Streaming hasher produces the exact same digest as one-shot `xxh64`:
//! let mut hasher = Xxh64Hasher::new(0);
//! hasher.update(b"native");
//! hasher.update(b"view");
//! assert_eq!(hasher.digest(), xxh64(b"nativeview", 0));
//!
//! // Cross-platform AST anchor key for hot-reload patching:
//! let a = AnchorKey::compute("./src\\app.rs", 0, &[1, 2]);
//! let b = AnchorKey::compute("src/app.rs", 0, &[1, 2]);
//! assert_eq!(a, b);
//! assert!(a.is_some());
//! ```
//!
//! ## Architecture & Key Types
//!
//! - [`xxh64`] & [`const_id`] — `const fn` Cyan4973-compatible 64-bit XXH64 over `&[u8]` and `&str`.
//! - [`Key64`] — `#[repr(transparent)]` 64-bit identity key with [`Key64::lo`] / [`Key64::hi`]
//!   32-bit halves so 53-bit JavaScript and Dart-web runtimes compare keys without `BigInt`.
//! - [`AnchorKey`] — Collision-free 64-bit AST site anchor normalized across Windows/POSIX paths
//!   (`0` maps to `1`; [`AnchorKey::NONE`] marks unkeyed patches).
//! - [`Xxh64Hasher`] — Streaming `const`-capable hasher implementing [`core::hash::Hasher`] with
//!   canonical float hashing ([`Xxh64Hasher::update_f32`]).
//! - `is_sha256_hex`, `hex_lower` (feature `alloc`) and `sha256_bytes` / `sha256_hex` (feature
//!   `sha256`) — the one lowercase-hex encoder and SHA-256 entry point for content-addressed bytes.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]
#![no_std]

#[cfg(feature = "alloc")]
extern crate alloc;

mod digest;
#[cfg(feature = "alloc")]
pub use digest::hex_lower;
pub use digest::is_sha256_hex;
#[cfg(feature = "sha256")]
pub use digest::{sha256_bytes, sha256_hex};

use core::fmt;
use core::hash::Hasher;

/// XXH64 reference prime constant `PRIME64_1`.
pub const PRIME1: u64 = 0x9E37_79B1_85EB_CA87;
/// XXH64 reference prime constant `PRIME64_2`.
pub const PRIME2: u64 = 0xC2B2_AE3D_27D4_EB4F;
/// XXH64 reference prime constant `PRIME64_3`.
pub const PRIME3: u64 = 0x1656_67B1_9E37_79F9;
/// XXH64 reference prime constant `PRIME64_4`.
pub const PRIME4: u64 = 0x85EB_CA77_C2B2_AE63;
/// XXH64 reference prime constant `PRIME64_5`.
pub const PRIME5: u64 = 0x27D4_EB2F_1656_67C5;

#[inline(always)]
const fn read_u64(b: &[u8], i: usize) -> u64 {
    u64::from_le_bytes([
        b[i],
        b[i + 1],
        b[i + 2],
        b[i + 3],
        b[i + 4],
        b[i + 5],
        b[i + 6],
        b[i + 7],
    ])
}

#[inline(always)]
const fn read_u32(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

#[inline(always)]
const fn round(acc: u64, lane: u64) -> u64 {
    acc.wrapping_add(lane.wrapping_mul(PRIME2))
        .rotate_left(31)
        .wrapping_mul(PRIME1)
}

#[inline(always)]
const fn merge_round(acc: u64, val: u64) -> u64 {
    (acc ^ round(0, val))
        .wrapping_mul(PRIME1)
        .wrapping_add(PRIME4)
}

#[inline(always)]
const fn converge(v: [u64; 4]) -> u64 {
    let h = v[0]
        .rotate_left(1)
        .wrapping_add(v[1].rotate_left(7))
        .wrapping_add(v[2].rotate_left(12))
        .wrapping_add(v[3].rotate_left(18));
    merge_round(
        merge_round(merge_round(merge_round(h, v[0]), v[1]), v[2]),
        v[3],
    )
}

#[inline(always)]
const fn init_lanes(seed: u64) -> [u64; 4] {
    [
        seed.wrapping_add(PRIME1).wrapping_add(PRIME2),
        seed.wrapping_add(PRIME2),
        seed,
        seed.wrapping_sub(PRIME1),
    ]
}

#[inline(always)]
const fn stripe(mut v: [u64; 4], b: &[u8], i: usize) -> [u64; 4] {
    v[0] = round(v[0], read_u64(b, i));
    v[1] = round(v[1], read_u64(b, i + 8));
    v[2] = round(v[2], read_u64(b, i + 16));
    v[3] = round(v[3], read_u64(b, i + 24));
    v
}

/// Consumes the `< 32` byte tail `b[i..end]` and avalanches.
#[inline(always)]
const fn finalize(mut h: u64, b: &[u8], mut i: usize, end: usize) -> u64 {
    while i + 8 <= end {
        h ^= round(0, read_u64(b, i));
        h = h.rotate_left(27).wrapping_mul(PRIME1).wrapping_add(PRIME4);
        i += 8;
    }
    if i + 4 <= end {
        h ^= (read_u32(b, i) as u64).wrapping_mul(PRIME1);
        h = h.rotate_left(23).wrapping_mul(PRIME2).wrapping_add(PRIME3);
        i += 4;
    }
    while i < end {
        h ^= (b[i] as u64).wrapping_mul(PRIME5);
        h = h.rotate_left(11).wrapping_mul(PRIME1);
        i += 1;
    }
    h ^= h >> 33;
    h = h.wrapping_mul(PRIME2);
    h ^= h >> 29;
    h = h.wrapping_mul(PRIME3);
    h ^ (h >> 32)
}

/// Canonical 64-bit **XXH64** digest of `bytes` with `seed` (Cyan4973 reference compatible).
///
/// # Examples
///
/// ```rust
/// use nativeview_hash::xxh64;
///
/// // Empty input with seed 0 matches the Cyan4973 reference vector:
/// assert_eq!(xxh64(b"", 0), 0xEF46_DB37_51D8_E999);
/// assert_ne!(xxh64(b"hello", 0), xxh64(b"hello", 1));
/// ```
#[inline]
pub const fn xxh64(bytes: &[u8], seed: u64) -> u64 {
    let len = bytes.len();
    let mut i = 0;
    let h = if len >= 32 {
        let mut v = init_lanes(seed);
        while i + 32 <= len {
            v = stripe(v, bytes, i);
            i += 32;
        }
        converge(v)
    } else {
        seed.wrapping_add(PRIME5)
    };
    finalize(h.wrapping_add(len as u64), bytes, i, len)
}

/// Canonical 64-bit **XXH64** digest over a slice of little-endian `u32` words (zero allocations).
#[inline]
pub const fn xxh64_words(words: &[u32], seed: u64) -> u64 {
    let mut h = Xxh64Hasher::new(seed);
    let mut i = 0;
    while i < words.len() {
        h.update_u32(words[i]);
        i += 1;
    }
    h.digest()
}

/// Compile-time identity of a UTF-8 name: `xxh64(name, 0)`.
///
/// # Examples
///
/// ```rust
/// use nativeview_hash::{const_id, xxh64};
///
/// const LAYOUT_ID: u64 = const_id("nv.layout");
/// assert_eq!(LAYOUT_ID, xxh64(b"nv.layout", 0));
/// ```
#[inline]
pub const fn const_id(name: &str) -> u64 {
    xxh64(name.as_bytes(), 0)
}

/// Base interface ID for automatically derived hybrid specs (`>= 0x1000_0000`), keeping the low
/// range (`0x0000_0000..=0x0FFF_FFFF`, including core `NV_IFACE_*` and `SERVICE_CHANNEL` /
/// `SERVICE_WINDOW`) permanently reserved.
pub const NV_HYBRID_INTERFACE_ID_BASE: u32 = 0x1000_0000;

/// Bitmask for the 28-bit deterministic hash payload inside a hybrid `interface_id`.
pub const NV_HYBRID_INTERFACE_ID_MASK: u32 = 0x0FFF_FFFF;

/// Computes the canonical deterministic raw `u32` interface ID (`>= 0x1000_0000`) for a hybrid
/// module or view from `(kind, name)` via `const fn` XXH64.
///
/// # Examples
///
/// ```rust
/// use nativeview_hash::{hybrid_interface_id_raw, NV_HYBRID_INTERFACE_ID_BASE};
///
/// const CLIPBOARD_ID: u32 = hybrid_interface_id_raw("module", "Clipboard");
/// assert!(CLIPBOARD_ID >= NV_HYBRID_INTERFACE_ID_BASE);
/// assert_eq!(CLIPBOARD_ID, hybrid_interface_id_raw("module", "Clipboard"));
/// assert_ne!(CLIPBOARD_ID, hybrid_interface_id_raw("module", "Storage"));
/// ```
#[inline]
pub const fn hybrid_interface_id_raw(kind: &str, name: &str) -> u32 {
    let mut h = Xxh64Hasher::new(0);
    h.update(b"nv.hybrid.iface.v1:");
    h.update(kind.as_bytes());
    h.update(b":");
    h.update(name.as_bytes());
    let k = Key64(h.digest());
    let folded = (k.lo() ^ k.hi()) & NV_HYBRID_INTERFACE_ID_MASK;
    NV_HYBRID_INTERFACE_ID_BASE | folded
}

/// 64-bit compile-time identity key (table keys, schema hashes, interface ids, static keys).
///
/// Crosses every ABI as two `u32` halves so 53-bit JavaScript / Dart-web integers stay exact.
///
/// # Examples
///
/// ```rust
/// use nativeview_hash::Key64;
///
/// const KEY: Key64 = Key64::of("com.acme.map_view");
/// let roundtrip = Key64::from_halves(KEY.lo(), KEY.hi());
/// assert_eq!(roundtrip, KEY);
/// ```
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Key64(pub u64);

impl Key64 {
    /// Key of a reverse-DNS or plain name, e.g. `Key64::of("nv.visual")`.
    #[inline]
    pub const fn of(name: &str) -> Self {
        Self(const_id(name))
    }

    /// Order-dependent key of the pair `(self, local)`: `xxh64_words([self.lo, self.hi,
    /// local.lo, local.hi], 0)`, never `0` (`0 -> 1`), so callers can keep `Key64(0)` as "unset".
    ///
    /// Namespaces a local key under a scope key (e.g. a `LayoutGroup` around `layout_id`s).
    ///
    /// ```rust
    /// use nativeview_hash::Key64;
    ///
    /// let (tabs_a, tabs_b) = (Key64::of("tabs-a"), Key64::of("tabs-b"));
    /// let pill = Key64::of("pill");
    /// assert_ne!(tabs_a.combine(pill), tabs_b.combine(pill));
    /// assert_ne!(tabs_a.combine(pill), pill.combine(tabs_a));
    /// assert_eq!(tabs_a.combine(pill), tabs_a.combine(pill));
    /// ```
    #[inline]
    pub const fn combine(self, local: Self) -> Self {
        let h = xxh64_words(&[self.lo(), self.hi(), local.lo(), local.hi()], 0);
        Self(if h == 0 { 1 } else { h })
    }

    /// Reconstructs a [`Key64`] from its little-endian low and high 32-bit halves.
    #[inline]
    pub const fn from_halves(lo: u32, hi: u32) -> Self {
        Self((hi as u64) << 32 | lo as u64)
    }

    /// Returns the lower 32 bits of this key.
    #[inline]
    pub const fn lo(self) -> u32 {
        self.0 as u32
    }

    /// Returns the upper 32 bits of this key.
    #[inline]
    pub const fn hi(self) -> u32 {
        (self.0 >> 32) as u32
    }
}

/// Collision-free 64-bit `XXH64` anchor identity for a patchable `view!` AST site:
/// `xxh64(normalized_rel_file \0 ordinal_le \0 static_ast_path_u16_le)` (`0 -> 1`).
///
/// `AnchorKey::NONE` (`0`) is reserved for unkeyed patches (e.g. `target_test_id` or untargeted
/// exact `text_replacements`).
///
/// # Examples
///
/// ```rust
/// use nativeview_hash::AnchorKey;
///
/// let key = AnchorKey::compute("src/views/card.rs", 0, &[0, 3]);
/// assert!(key.is_some());
/// assert_eq!(AnchorKey::from_raw(key.raw()), Some(key));
/// assert_eq!(AnchorKey::from_raw(0), None);
/// ```
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct AnchorKey(pub u64);

impl AnchorKey {
    /// Sentinel value meaning "no anchor key".
    pub const NONE: Self = Self(0);

    /// Wraps a raw `u64` value as an [`AnchorKey`] (where `0` represents [`Self::NONE`]).
    #[inline]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// Converts a non-zero raw `u64` into `Some(AnchorKey)`, returning `None` for `0`.
    #[inline]
    pub const fn from_raw(raw: u64) -> Option<Self> {
        if raw == 0 { None } else { Some(Self(raw)) }
    }

    /// Returns the underlying raw `u64` value (`0` for [`Self::NONE`]).
    #[inline]
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// Returns `true` if this key is [`Self::NONE`] (`0`).
    #[inline]
    pub const fn is_none(self) -> bool {
        self.0 == 0
    }

    /// Returns `true` if this key is non-zero.
    #[inline]
    pub const fn is_some(self) -> bool {
        self.0 != 0
    }

    /// Computes the canonical `AnchorKey` for `(rel_file, ordinal, static_ast_path)` with zero
    /// heap allocations.
    ///
    /// Normalizes Windows `\` separators to `/` and strips leading `./` or `.\` segments so
    /// compile-time `view!` macro anchors and `nv dev` (`view_diff`) always agree across OSes.
    /// Never returns [`AnchorKey::NONE`] (`0` maps to `1`).
    pub fn compute(rel_file: &str, ordinal: u32, static_ast_path: &[u16]) -> Self {
        let mut h = Xxh64Hasher::new(0);
        let mut bytes = rel_file.as_bytes();
        while bytes.len() >= 2 && bytes[0] == b'.' && (bytes[1] == b'/' || bytes[1] == b'\\') {
            bytes = &bytes[2..];
        }
        let mut seg_start = 0usize;
        for (i, &b) in bytes.iter().enumerate() {
            if b == b'\\' {
                if seg_start < i {
                    h.update(&bytes[seg_start..i]);
                }
                h.update(b"/");
                seg_start = i + 1;
            }
        }
        if seg_start < bytes.len() {
            h.update(&bytes[seg_start..]);
        }
        h.update(b"\0");
        h.update_u32(ordinal);
        h.update(b"\0");
        for &step in static_ast_path {
            h.update(&step.to_le_bytes());
        }
        let digest = h.digest();
        Self(if digest == 0 { 1 } else { digest })
    }
}

impl From<u64> for AnchorKey {
    #[inline]
    fn from(raw: u64) -> Self {
        Self(raw)
    }
}

impl From<AnchorKey> for u64 {
    #[inline]
    fn from(key: AnchorKey) -> Self {
        key.0
    }
}

impl fmt::Display for AnchorKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AnchorKey(0x{:016x})", self.0)
    }
}

#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default)]
struct StreamByteLen(u64);

#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default)]
struct StripeBufLen(usize);

/// Streaming **XXH64** producing digests identical to [`xxh64`] for any chunking.
///
/// All core update methods are `const fn`, allowing compile-time schema hashes and runtime wire
/// digests to share one implementation.
///
/// # Examples
///
/// ```rust
/// use nativeview_hash::{xxh64, Xxh64Hasher};
///
/// let mut h = Xxh64Hasher::new(0);
/// h.update(b"hello ");
/// h.update(b"world");
/// assert_eq!(h.digest(), xxh64(b"hello world", 0));
///
/// // Canonical float hashing treats -0.0 and +0.0 identically:
/// let (mut a, mut b) = (Xxh64Hasher::default(), Xxh64Hasher::default());
/// a.update_f32(-0.0);
/// b.update_f32(0.0);
/// assert_eq!(a.digest(), b.digest());
/// ```
#[derive(Debug, Clone)]
pub struct Xxh64Hasher {
    total_len: StreamByteLen,
    seed: u64,
    lanes: [u64; 4],
    buf: [u8; 32],
    buf_len: StripeBufLen,
}

impl Xxh64Hasher {
    /// Creates a new streaming XXH64 hasher initialized with `seed`.
    #[inline]
    pub const fn new(seed: u64) -> Self {
        Self {
            total_len: StreamByteLen(0),
            seed,
            lanes: init_lanes(seed),
            buf: [0; 32],
            buf_len: StripeBufLen(0),
        }
    }

    /// Feeds `bytes` into the digest. `const`, so compile-time schema hashes stream like runtime ones.
    pub const fn update(&mut self, bytes: &[u8]) {
        self.total_len.0 = self.total_len.0.wrapping_add(bytes.len() as u64);
        let mut i = 0;
        if self.buf_len.0 > 0 {
            while self.buf_len.0 < 32 && i < bytes.len() {
                self.buf[self.buf_len.0] = bytes[i];
                self.buf_len.0 += 1;
                i += 1;
            }
            if self.buf_len.0 < 32 {
                return;
            }
            self.lanes = stripe(self.lanes, &self.buf, 0);
            self.buf_len.0 = 0;
        }
        while i + 32 <= bytes.len() {
            self.lanes = stripe(self.lanes, bytes, i);
            i += 32;
        }
        while i < bytes.len() {
            self.buf[self.buf_len.0] = bytes[i];
            self.buf_len.0 += 1;
            i += 1;
        }
    }

    /// Feeds `v` as 8 little-endian bytes.
    #[inline]
    pub const fn update_u64(&mut self, v: u64) {
        self.update(&v.to_le_bytes());
    }

    /// Feeds `v` as 4 little-endian bytes.
    #[inline]
    pub const fn update_u32(&mut self, v: u32) {
        self.update(&v.to_le_bytes());
    }

    /// Feeds canonical `f32` bits: `±0.0` and every non-finite value hash as `0`, so structurally
    /// equal floats (style values, geometry) always produce equal digests.
    #[inline]
    pub const fn update_f32(&mut self, v: f32) {
        self.update_u32(if !v.is_finite() || v == 0.0 { 0 } else { v.to_bits() });
    }

    /// Digest of everything fed so far (the hasher stays usable).
    #[inline]
    pub const fn digest(&self) -> u64 {
        let h = if self.total_len.0 >= 32 {
            converge(self.lanes)
        } else {
            self.seed.wrapping_add(PRIME5)
        };
        finalize(h.wrapping_add(self.total_len.0), &self.buf, 0, self.buf_len.0)
    }
}

impl Default for Xxh64Hasher {
    #[inline]
    fn default() -> Self {
        Self::new(0)
    }
}

impl Hasher for Xxh64Hasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.digest()
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        self.update(bytes);
    }
}

#[cfg(test)]
mod tests;
