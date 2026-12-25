//! Deterministic `NVAP` v1 binary animated icon packs, compile-time zero-allocation
//! [`AnimatedIconDef`] / [`StaticAnimatedIconPack`] handles, and a memory-pressure-aware
//! [`AnimatedIconRegistry`] built on [`nativeview_lottie`] (`nv.res.lottie` v2).
//!
//! Pair this crate with `nativeview-animated-icons-macros` (`animated_icon!()` /
//! `animated_icon_pack!()`) for zero-runtime-JSON compile-time embedding, and `nativeview-ui`'s
//! `AnimatedIcon` component for SF-Symbols-inspired slot rendering modes, style variants,
//! stateful toggle triggers, RTL mirroring, and `prefers-reduced-motion` support.

#![warn(missing_docs)]

mod builder;
mod def;
mod format;
#[cfg(all(feature = "proc-macro", not(target_family = "wasm")))]
pub mod macro_support;
mod pack;
mod registry;
mod static_pack;

pub use builder::{AnimatedIconPackBuildError, AnimatedIconPackBuilder};
pub use def::{AnimatedIconDef, AnimatedIconFlags, ResolvedAnimatedIcon};
pub use format::{
    AnimatedIconIndexEntry, AnimatedIconPackError, AnimatedIconPackHeader, AnimatedIconPackInfo,
    ByteLen, WordLen, MAX_ICON_NAME_BYTES, MAX_META_BYTES, MAX_PACK_BYTES, MAX_PACK_ICONS,
    NVAP_ALL_FLAGS, NVAP_FLAG_HAS_NAMES, NVAP_HEADER_BYTES, NVAP_HEADER_WORDS,
    NVAP_INDEX_ENTRY_BYTES, NVAP_INDEX_ENTRY_WORDS, NVAP_MAGIC, NVAP_VERSION,
};
pub use nativeview_lottie::BakedLottieWords;
pub use pack::{AnimatedIconPack, OwnedAnimatedIconPack};
pub use registry::{AnimatedIconRegistry, DEFAULT_ANIMATED_ICON_ASSET_DIR};
pub use static_pack::StaticAnimatedIconPack;

use nativeview_hash::{Key64, Xxh64Hasher};
use nativeview_lottie::LottieAsset;

/// Splits a canonical animated icon identifier `"<prefix>:<name>"` into `(prefix, name)`.
///
/// Rejects empty prefixes, empty names, uppercase characters, whitespace, and path separators.
#[inline]
#[must_use]
pub fn split_icon_id(id: &str) -> Option<(&str, &str)> {
    let (prefix, name) = id.split_once(':')?;
    if !is_valid_segment(prefix) || !is_valid_segment(name) {
        return None;
    }
    Some((prefix, name))
}

/// Validates one animated icon identifier segment (`prefix` or `name`): non-empty ASCII
/// `[a-z0-9_.-]`, up to 128 bytes, never containing `/` or `\`.
#[inline]
#[must_use]
pub const fn is_valid_segment(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_ICON_NAME_BYTES {
        return false;
    }
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        let valid = b.is_ascii_lowercase()
            || b.is_ascii_digit()
            || b == b'-'
            || b == b'_'
            || b == b'.';
        if !valid {
            return false;
        }
        i += 1;
    }
    true
}

/// Canonical `Key64` (`const fn xxh64`) for a full `"<prefix>:<name>"` identifier.
#[inline]
#[must_use]
pub const fn icon_key(full_id: &str) -> Key64 {
    Key64::of(full_id)
}

/// Canonical `Key64` (`const fn xxh64`) for a `(prefix, name)` pair without allocating.
#[inline]
#[must_use]
pub const fn icon_key_parts(prefix: &str, name: &str) -> Key64 {
    let mut h = Xxh64Hasher::new(0);
    h.update(prefix.as_bytes());
    h.update(b":");
    h.update(name.as_bytes());
    Key64(h.digest())
}

/// Heuristic for directional icon names (arrows, chevrons, undo/redo, reply/forward, login/logout,
/// indent/outdent, media transport) that should default to [`AnimatedIconFlags::MIRROR_RTL`].
#[must_use]
pub fn is_directional_icon_name(name: &str) -> bool {
    const EXACT: &[&str] = &[
        "arrow-left",
        "arrow-right",
        "chevron-left",
        "chevron-right",
        "chevrons-left",
        "chevrons-right",
        "corner-up-left",
        "corner-up-right",
        "corner-down-left",
        "corner-down-right",
        "undo",
        "redo",
        "undo-2",
        "redo-2",
        "reply",
        "reply-all",
        "forward",
        "log-in",
        "log-out",
        "sign-in",
        "sign-out",
        "external-link",
        "indent",
        "outdent",
        "send",
        "step-back",
        "step-forward",
        "skip-back",
        "skip-forward",
        "rewind",
        "fast-forward",
    ];
    if EXACT.contains(&name) {
        return true;
    }
    const SUFFIXES: &[&str] = &[
        "-left",
        "-right",
        "-back",
        "-forward",
        "-previous",
        "-next",
        "-prev",
        "-indent",
        "-outdent",
    ];
    SUFFIXES.iter().any(|suffix| name.ends_with(suffix))
}

/// Infers [`AnimatedIconFlags`] from a compiled [`LottieAsset`] and short icon name:
/// - [`AnimatedIconFlags::HAS_SLOTS`] when `asset.header().slot_count > 0`
/// - [`AnimatedIconFlags::STATEFUL`] when the asset declares any of `"active"`, `"select"`,
///   `"deselect"`, or `"reverse"` markers (or when `has_companion_reverse` is `true`)
/// - [`AnimatedIconFlags::MIRROR_RTL`] when [`is_directional_icon_name`] matches `short_name`
#[must_use]
pub fn detect_animated_icon_flags(
    short_name: &str,
    asset: &LottieAsset,
    has_companion_reverse: bool,
) -> AnimatedIconFlags {
    let mut flags = AnimatedIconFlags::NONE;
    if is_directional_icon_name(short_name) {
        flags = flags.union(AnimatedIconFlags::MIRROR_RTL);
    }
    if asset.header().slot_count > 0 {
        flags = flags.union(AnimatedIconFlags::HAS_SLOTS);
    }
    let color_slot_count = (0..asset.header().slot_count as usize)
        .filter_map(|i| asset.view().slot_at(i))
        .filter(|s| s.kind == nativeview_lottie::policy::LOTTIE_SLOT_COLOR)
        .count();
    if asset.header().gradient_count > 0
        || color_slot_count >= 2
        || asset.slot("color.secondary").is_some()
        || asset.slot("color.accent").is_some()
        || asset.slot("color.surface").is_some()
    {
        flags = flags.union(AnimatedIconFlags::MULTICOLOR);
    }
    let has_stateful_marker = asset.marker("active").is_some()
        || asset.marker("select").is_some()
        || asset.marker("deselect").is_some()
        || asset.marker("reverse").is_some();
    if has_companion_reverse || has_stateful_marker {
        flags = flags.union(AnimatedIconFlags::STATEFUL);
    }
    flags
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifier_and_directional_helpers_work() {
        assert_eq!(icon_key("signature:heart"), icon_key_parts("signature", "heart"));
        assert_eq!(split_icon_id("signature:heart"), Some(("signature", "heart")));
        assert_eq!(split_icon_id("signature:"), None);
        assert_eq!(split_icon_id(":heart"), None);
        assert_eq!(split_icon_id("../bad:heart"), None);
        assert_eq!(split_icon_id("signature:Heart"), None);
        assert!(is_directional_icon_name("arrow-right"));
        assert!(is_directional_icon_name("chevron-left"));
        assert!(is_directional_icon_name("step-next"));
        assert!(!is_directional_icon_name("heart"));
    }
}
