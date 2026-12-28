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

use nativeview_lottie::LottieAsset;

pub use nativeview_resources::word_pack::{
    is_directional_icon_name, is_valid_pack_segment as is_valid_segment, pack_key as icon_key,
    pack_key_parts as icon_key_parts, split_pack_id as split_icon_id,
};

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
