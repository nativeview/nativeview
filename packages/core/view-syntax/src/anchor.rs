//! Deterministic `XXH64` [`AnchorKey`] computation and Tier-1 direct-root patchable allowlist.

use core::fmt;

use nativeview_hash::Xxh64Hasher;

/// Collision-free 64-bit `XXH64` anchor identity for a `view!` AST node:
/// `xxh64(normalized_rel_file \0 ordinal_le \0 static_ast_path_u16_le)` (`0 -> 1`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct AnchorKey(pub u64);

impl AnchorKey {
    /// Sentinel value representing no anchor key.
    pub const NONE: Self = Self(0);

    #[inline]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    #[inline]
    pub const fn raw(self) -> u64 {
        self.0
    }

    #[inline]
    pub const fn is_none(self) -> bool {
        self.0 == 0
    }

    /// Computes the canonical `AnchorKey` for `(rel_file, ordinal, static_ast_path)` with zero
    /// heap allocations.
    ///
    /// Normalizes Windows `\` separators to `/` and strips leading `./` or `.\` segments so
    /// compile-time `view!` macro anchors and `nv dev` (`view_diff`) always agree across OSes.
    /// Never returns `AnchorKey::NONE` (`0` maps to `1`).
    #[inline]
    pub fn compute(rel_file: &str, ordinal: u32, static_ast_path: &[u16]) -> Self {
        compute_anchor_key(rel_file, ordinal, static_ast_path)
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

/// Computes the canonical `AnchorKey = xxh64(rel_file \0 ordinal_le \0 static_ast_path)` (`0 -> 1`).
pub fn compute_anchor_key(rel_file: &str, ordinal: u32, static_ast_path: &[u16]) -> AnchorKey {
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
    AnchorKey(if digest == 0 { 1 } else { digest })
}

/// Normalizes a relative source path to forward slashes without leading `./` segments.
pub fn normalize_rel_file(raw: &str) -> String {
    let mut s = raw.replace('\\', "/");
    while let Some(rest) = s.strip_prefix("./") {
        s = rest.to_owned();
    }
    s
}

/// Exact Tier-1 direct-root patchable tag allowlist.
///
/// Composite components (`Button`, `Card`, `Dialog`, etc.) are intentionally excluded and fall back
/// cleanly to Tier-2 reload.
pub const DIRECT_ROOT_PATCHABLE_TAGS: &[&str] = &[
    "Node",
    "LeafNode",
    "Text",
    "Pressable",
    "ScrollView",
    "Column",
    "Row",
];

/// Returns `true` iff an unqualified element tag is directly patchable at Tier-1 via `AnchoredView`.
///
/// Composite components (`Button`, `Card`, `Dialog`, etc.) return `false` (-> Tier-2).
#[inline]
pub fn is_direct_root_patchable(tag: &str) -> bool {
    matches!(
        tag,
        "Node" | "LeafNode" | "Text" | "Pressable" | "ScrollView" | "Column" | "Row"
    )
}
