//! Compile-time zero-cost [`animated_icon!`] and [`animated_icon_pack!`] proc-macros for
//! **Native View Engine**.
//!
//! Resolves animated icons from local `NVAP` v1 `.nvapack` files at compile time and embeds only
//! the validated `nv.res.lottie` (`NVLT` v2) `u32` word blobs as `const` items — zero runtime JSON
//! parsing, zero runtime validation, zero hashing, and zero heap allocations.

#![warn(missing_docs)]

use std::path::{Path, PathBuf};

use nativeview_animated_icons::macro_support::{
    animated_icon_def_block, bake_pack_archive, bake_pack_item, compile_error,
    parse_pack_item_args, single_string_arg, static_animated_icon_pack_block, BakedPackArchive,
    BakedPackItem, PackMacroConfig,
};
use nativeview_animated_icons::AnimatedIconPack;
use proc_macro::TokenStream;

const ANIMATED_ICON_MACRO_CFG: PackMacroConfig = PackMacroConfig {
    macro_name: "animated_icon!",
    item_kind: "animated icon",
    example_id: "signature:heart",
    ext: "nvapack",
    env_var: "NV_ANIMATED_ICONS_DIR",
    subdirs: &["assets/animated-icons", ".nativeview/animated-icons"],
    fetch_cmd: "nv icons fetch-animated",
};

/// `animated_icon!("signature:heart")` or
/// `animated_icon!("signature:heart", pack = "assets/animated-icons/signature.nvapack")`:
/// resolves a single animated icon from an `NVAP` v1 `.nvapack` file at compile time and expands
/// to a `const` `nativeview_animated_icons::AnimatedIconDef` borrowing its pre-validated `NVLT` v2
/// words.
///
/// Pack search order when `pack = "..."` is omitted:
/// 1. `$NV_ANIMATED_ICONS_DIR/<prefix>.nvapack`
/// 2. `<CARGO_MANIFEST_DIR>/assets/animated-icons/<prefix>.nvapack`
/// 3. Ancestor directories containing `assets/animated-icons/<prefix>.nvapack` or
///    `.nativeview/animated-icons/<prefix>.nvapack`
#[proc_macro]
pub fn animated_icon(input: TokenStream) -> TokenStream {
    parse_pack_item_args(input, &ANIMATED_ICON_MACRO_CFG)
        .and_then(|(id, explicit_pack)| {
            let manifest_dir = std::env::var_os("CARGO_MANIFEST_DIR")
                .map(PathBuf::from)
                .ok_or("CARGO_MANIFEST_DIR is not set")?;
            bake_animated_icon(&id, explicit_pack.as_deref(), &manifest_dir)
        })
        .map_or_else(
            |e| compile_error(&e),
            |baked| animated_icon_def_block(&baked.path, &baked.full_id, baked.flags, &baked.words),
        )
}

/// `animated_icon_pack!("assets/animated-icons/signature.nvapack")`: validates an `NVAP` v1 pack
/// at compile time and expands to a 4-byte-aligned `const`
/// `nativeview_animated_icons::StaticAnimatedIconPack` supporting zero-alloc dynamic lookup.
#[proc_macro]
pub fn animated_icon_pack(input: TokenStream) -> TokenStream {
    single_string_arg(input, "animated_icon_pack!")
        .and_then(|rel| {
            let manifest_dir = std::env::var_os("CARGO_MANIFEST_DIR")
                .map(PathBuf::from)
                .ok_or("CARGO_MANIFEST_DIR is not set")?;
            bake_animated_pack(&manifest_dir.join(rel))
        })
        .map_or_else(
            |e| compile_error(&e),
            |baked| static_animated_icon_pack_block(&baked.path, &baked.prefix, &baked.words),
        )
}

fn bake_animated_icon(
    full_id: &str,
    explicit_pack: Option<&str>,
    manifest_dir: &Path,
) -> Result<BakedPackItem, String> {
    bake_pack_item::<AnimatedIconPack<'static>>(
        full_id,
        explicit_pack,
        manifest_dir,
        &ANIMATED_ICON_MACRO_CFG,
    )
}

fn bake_animated_pack(pack_path: &Path) -> Result<BakedPackArchive, String> {
    bake_pack_archive::<AnimatedIconPack<'static>>(pack_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_animated_icons::{
        AnimatedIconFlags, AnimatedIconPackBuilder, StaticAnimatedIconPack,
    };
    use nativeview_lottie::LottieAsset;

    const SAMPLE_JSON: &str = r#"{
      "v": "5.12.0", "fr": 60, "ip": 0, "op": 60, "w": 24, "h": 24,
      "markers": [
        {"cm": "rest", "tm": 0, "dr": 0},
        {"cm": "select", "tm": 0, "dr": 30},
        {"cm": "active", "tm": 30, "dr": 0},
        {"cm": "deselect", "tm": 30, "dr": 30}
      ],
      "slots": {
        "color.primary": {"p": {"a": 0, "k": [0.1, 0.2, 0.3, 1]}}
      },
      "layers": [{
        "ty": 4, "ind": 1, "ip": 0, "op": 60,
        "ks": {"a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[12,12]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}},
        "shapes": [{"ty":"gr","it":[
          {"ty":"el","p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[16,16]}},
          {"ty":"fl","c":{"sid":"color.primary","a":0,"k":[0,0,0,1]},"o":{"a":0,"k":100},"r":1},
          {"ty":"tr","a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}}
        ]}]
      }]
    }"#;

    fn write_test_pack(dir: &Path) -> PathBuf {
        let asset = LottieAsset::from_json(SAMPLE_JSON).expect("lottie");
        let mut b = AnimatedIconPackBuilder::new("signature").license_spdx("MIT");
        b.add_icon(
            "heart",
            &asset,
            AnimatedIconFlags::STATEFUL.union(AnimatedIconFlags::HAS_SLOTS),
        )
        .expect("add heart");
        b.add_icon("arrow-right", &asset, AnimatedIconFlags::MIRROR_RTL)
            .expect("add arrow");
        let bytes = b.build().expect("build");
        let path = dir.join("assets/animated-icons/signature.nvapack");
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(&path, bytes).expect("write");
        path
    }

    #[test]
    fn bake_animated_icon_embeds_words_flags_and_suggests_typos() {
        let dir =
            std::env::temp_dir().join(format!("nv-animated-icons-macros-{}", std::process::id()));
        let pack_path = write_test_pack(&dir);

        let baked = bake_animated_icon("signature:heart", None, &dir).expect("bake heart");
        assert_eq!(baked.full_id, "signature:heart");
        assert!(AnimatedIconFlags(baked.flags).stateful());
        assert!(AnimatedIconFlags(baked.flags).has_slots());
        assert!(!baked.words.is_empty());
        assert_eq!(baked.path, pack_path.to_str().expect("utf-8"));

        let rtl = bake_animated_icon("signature:arrow-right", None, &dir).expect("bake arrow");
        assert!(AnimatedIconFlags(rtl.flags).mirror_rtl());
        assert!(AnimatedIconFlags(rtl.flags).has_slots());

        let err = bake_animated_icon("signature:hert", None, &dir).expect_err("typo");
        assert!(err.contains("did you mean \"signature:heart\"?"), "{err}");

        let pack_baked = bake_animated_pack(&pack_path).expect("bake pack");
        assert_eq!(pack_baked.prefix, "signature");
        let static_pack = StaticAnimatedIconPack::from_static_words(
            Box::leak(pack_baked.words.into_boxed_slice()),
            "signature",
        )
        .expect("validated static pack");
        let heart = static_pack.get_name("heart").expect("heart");
        assert_eq!(heart.asset.as_static_words(), Some(baked.words.as_slice()));
        assert!(heart.stateful());
        assert!(heart.has_slots());
        assert!(static_pack.get_name("arrow-right").expect("arrow").mirror_rtl());
    }
}
