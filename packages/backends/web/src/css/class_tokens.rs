//! Class tokens: the attribute-only classes shared by the inline fragment writer and the
//! stylesheet renderer, and the naming of generated content-addressed classes.

use core::fmt::Write as _;

use nativeview_abi::hash::HashSet;
use nativeview_store::{NodeId, NodeStore};

use super::state::{group_class_with, peer_class_with};
use crate::WebTableRegistry;

/// Exactly the two classes the DOM shadow records. A text leaf can establish an inline
/// context but only a paragraph with children actually gets `nv-p`.
#[inline]
pub(crate) fn inline_flags(store: &NodeStore, id: NodeId) -> (bool, bool) {
    if id == NodeId::ROOT {
        return (false, false);
    }
    (store.is_inline(id), store.is_inline_context_root(id) && !store.children(id).is_empty())
}

/// The classes of `id` that depend only on its place in the tree. Every renderer starts from them,
/// with and without a style compiler.
pub(crate) fn structural_classes(store: &NodeStore, id: NodeId) -> &'static str {
    if id == NodeId::ROOT {
        return "nv nv-r";
    }
    match inline_flags(store, id) {
        (true, _) => "nv nv-i",
        (false, true) => "nv nv-p",
        (false, false) => "nv",
    }
}

impl WebTableRegistry {
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn has_class_tokens(&self, store: &NodeStore, id: NodeId) -> bool {
        let mask = self.active_mask(store, id) & self.class_tokens_mask();
        if mask == 0 {
            return false;
        }
        let mut found = false;
        self.for_each_in_mask(mask, |sys| {
            if !found && !sys.class_tokens(store, id).trim().is_empty() {
                found = true;
            }
        });
        found
    }

    pub(crate) fn append_class_tokens(
        &self,
        store: &NodeStore,
        id: NodeId,
        active: u128,
        out: &mut String,
    ) {
        let mask = active & self.class_tokens_mask();
        if mask == 0 {
            return;
        }
        self.for_each_in_mask(mask, |sys| append_tokens(out, sys.class_tokens(store, id)));
    }
}

// Short lists need no scratch storage. Seventeen nonempty tokens require at least
// 33 bytes with separators, so ordinary small inputs avoid a second scan.
pub(crate) fn many_tokens(list: &str) -> bool {
    const LINEAR_LIMIT: usize = 16;
    list.len() > 2 * LINEAR_LIMIT && list.split_ascii_whitespace().nth(LINEAR_LIMIT).is_some()
}

// NUL cannot round-trip through the HTML parser. Renderer-owned markers and
// generated names have the same meaning in fragments and in both naming modes.
fn app_token(token: &str) -> bool {
    !token.contains('\0')
        && token != "nv"
        && !token.starts_with("nv-")
        && token != group_class_with(CssClassNaming::Compact)
        && token != peer_class_with(CssClassNaming::Compact)
        && CssClassNaming::infer_from_class(token).is_none()
}

fn append_tokens(out: &mut String, list: &str) {
    if list.is_empty() {
        return;
    }
    let tokens = list.split_ascii_whitespace().filter(|t| app_token(t));
    if many_tokens(list) {
        // Borrow both inputs while building the union in first-seen order.
        let prefix = std::mem::take(out);
        let mut seen: HashSet<_> = prefix.split_ascii_whitespace().collect();
        out.reserve(prefix.len() + list.len() + 1);
        out.push_str(&prefix);
        for token in tokens {
            if seen.insert(token) {
                append(out, token);
            }
        }
    } else {
        for token in tokens {
            if !out.split(' ').any(|old| old == token) {
                append(out, token);
            }
        }
    }
}

pub(super) fn append(out: &mut String, token: &str) {
    if !out.is_empty() {
        out.push(' ');
    }
    out.push_str(token);
}

const BASE62: &[u8; 62] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";

/// Naming style for generated CSS utility and content-addressed classes.
///
/// Defaults to [`Self::Readable`] in debug builds (`cfg!(debug_assertions)`) for self-describing
/// DevTools markup (`nv-c-pointer`, `nv-s-02c9ed85`), and [`Self::Compact`] in release builds
/// for short namespaced tokens (`_c1`, `_s1K9p2a`). Override per [`crate::WebBackend`] or
/// [`crate::StyleSheetCache`] when SSR and client need an explicit mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CssClassNaming {
    /// Human-readable prefixes + 8-hex 32-bit XXH64 hash (`n<8hex>`, `nv-s-<8hex>`, `nv-c-pointer`).
    Readable,
    /// Compact namespaced prefixes + 6-char base-62 32-bit XXH64 hash (`_n<6b62>`, `_s<6b62>`, `_c1`).
    Compact,
}

impl Default for CssClassNaming {
    #[inline]
    fn default() -> Self {
        if cfg!(debug_assertions) {
            Self::Readable
        } else {
            Self::Compact
        }
    }
}

impl CssClassNaming {
    /// Parses `"readable"` / `"dev"` or `"compact"` / `"short"` / `"prod"` (case-insensitive).
    pub fn parse(s: &str) -> Option<Self> {
        let trimmed = s.trim();
        if trimmed.eq_ignore_ascii_case("readable") || trimmed.eq_ignore_ascii_case("dev") {
            Some(Self::Readable)
        } else if trimmed.eq_ignore_ascii_case("compact")
            || trimmed.eq_ignore_ascii_case("short")
            || trimmed.eq_ignore_ascii_case("prod")
        {
            Some(Self::Compact)
        } else {
            None
        }
    }

    /// Infers the naming mode from an SSR-emitted class token in `data-nv-hashes`, returning
    /// `None` for shared static classes (such as `nv-ch`) or unrelated tokens.
    pub(crate) fn infer_from_class(cls: &str) -> Option<Self> {
        let bytes = cls.as_bytes();
        // Match complete compact tokens, so app classes like `_card` or `_nav` stay available.
        if matches!(bytes, [b'_', b'c', b'0'..=b'9' | b'a'..=b'd'])
            || (bytes.len() == 8
                && matches!(
                    bytes.get(..2),
                    Some(b"_n" | b"_s" | b"_m" | b"_q" | b"_p" | b"_r" | b"_g" | b"_e")
                )
                && matches!(bytes[2], b'0'..=b'4') // Leading digit of a six-digit base62 u32.
                && bytes[3..].iter().all(u8::is_ascii_alphanumeric))
        {
            return Some(Self::Compact);
        }
        if cls.starts_with("nv-") {
            // Static naming-agnostic base classes (`nv-ch`, `nv-pressable`, etc.) are identical in
            // both `Compact` and `Readable` builds; only cursor utilities (`nv-c-*`) and hashed
            // readable classes (`nv-*-<8hex>`) identify `Readable`.
            if cls.starts_with("nv-c-")
                || (bytes.len() >= 12
                    && bytes[bytes.len() - 9] == b'-'
                    && bytes[bytes.len() - 8..].iter().all(u8::is_ascii_hexdigit))
            {
                return Some(Self::Readable);
            }
            return None;
        }
        if bytes.len() == 9
            && bytes[0] == b'n'
            && bytes[1..].iter().all(u8::is_ascii_hexdigit)
        {
            return Some(Self::Readable);
        }
        None
    }
}

#[inline]
fn digest_u32(parts: &[&[u8]]) -> u32 {
    let mut h = nativeview_abi::Xxh64Hasher::new(0);
    for part in parts {
        h.update(part);
    }
    let d = h.digest();
    (d ^ (d >> 32)) as u32
}

#[inline]
fn write_u32_base62_6(mut v: u32, out: &mut String) {
    let mut buf = [b'0'; 6];
    for slot in buf.iter_mut().rev() {
        *slot = BASE62[(v % 62) as usize];
        v /= 62;
    }
    for &b in &buf {
        out.push(b as char);
    }
}

/// Formats a deterministic content-addressed class token under `naming`:
/// `<readable_prefix><8hex>` in [`CssClassNaming::Readable`] or `<compact_prefix><6base62>`
/// in [`CssClassNaming::Compact`], from the same 32-bit folded XXH64 digest (`62^6 > 2^32`).
pub fn format_content_class_with(
    naming: CssClassNaming,
    readable_prefix: &str,
    compact_prefix: &str,
    parts: &[&[u8]],
) -> String {
    let v = digest_u32(parts);
    match naming {
        CssClassNaming::Readable => {
            let mut out = String::with_capacity(readable_prefix.len() + 8);
            let _ = write!(&mut out, "{readable_prefix}{v:08x}");
            out
        }
        CssClassNaming::Compact => {
            let mut out = String::with_capacity(compact_prefix.len() + 6);
            out.push_str(compact_prefix);
            write_u32_base62_6(v, &mut out);
            out
        }
    }
}

/// Formats a deterministic plugin content-addressed class token under `naming`:
/// `<readable_prefix><8hex>` in [`CssClassNaming::Readable`] or `_p<6base62>` (with
/// `readable_prefix` mixed into the digest to keep plugin namespaces distinct) in
/// [`CssClassNaming::Compact`].
pub fn format_plugin_class(
    naming: CssClassNaming,
    readable_prefix: &str,
    parts: &[&[u8]],
) -> String {
    match naming {
        CssClassNaming::Readable => {
            format_content_class_with(naming, readable_prefix, readable_prefix, parts)
        }
        CssClassNaming::Compact => {
            let mut h = nativeview_abi::Xxh64Hasher::new(0);
            h.update(readable_prefix.as_bytes());
            h.update(&[0]);
            for part in parts {
                h.update(part);
            }
            let d = h.digest();
            let v = (d ^ (d >> 32)) as u32;
            let mut out = String::with_capacity(8);
            out.push_str("_p");
            write_u32_base62_6(v, &mut out);
            out
        }
    }
}

/// Formats a deterministic content-addressed class token using [`CssClassNaming::default`].
pub fn format_content_class(prefix: &str, parts: &[&[u8]]) -> String {
    format_plugin_class(CssClassNaming::default(), prefix, parts)
}
