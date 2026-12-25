//! Compile-time zero-cost [`animated_icon!`] and [`animated_icon_pack!`] proc-macros for
//! **Native View Engine**.
//!
//! Resolves animated icons from local `NVAP` v1 `.nvapack` files at compile time and embeds only
//! the validated `nv.res.lottie` (`NVLT` v2) `u32` word blobs as `const` items — zero runtime JSON
//! parsing, zero runtime validation, zero hashing, and zero heap allocations.

#![warn(missing_docs)]

use std::path::{Path, PathBuf};

use nativeview_animated_icons::macro_support::{
    animated_icon_def_block, compile_error, parse_plain_string, single_string_arg,
    static_animated_icon_pack_block,
};
use nativeview_animated_icons::{split_icon_id, AnimatedIconPack};
use proc_macro::{TokenStream, TokenTree};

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
    parse_animated_icon_args(input)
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

#[derive(Debug, PartialEq, Eq)]
struct BakedAnimatedIcon {
    path: String,
    full_id: String,
    flags: u32,
    words: Vec<u32>,
}

#[derive(Debug, PartialEq, Eq)]
struct BakedAnimatedPack {
    path: String,
    prefix: String,
    words: Vec<u32>,
}

fn parse_animated_icon_args(input: TokenStream) -> Result<(String, Option<String>), String> {
    let mut tokens = input.into_iter();
    let Some(first) = tokens.next() else {
        return Err(
            r#"animated_icon! takes an icon id like animated_icon!("signature:heart")"#.into(),
        );
    };
    let id = parse_plain_string(first, "animated_icon!")?;
    let Some(next) = tokens.next() else {
        return Ok((id, None));
    };
    let TokenTree::Punct(p) = next else {
        return Err(
            r#"animated_icon! expected `, pack = "path.nvapack"` after icon id"#.into(),
        );
    };
    if p.as_char() != ',' {
        return Err(
            r#"animated_icon! expected `, pack = "path.nvapack"` after icon id"#.into(),
        );
    }
    let Some(TokenTree::Ident(key)) = tokens.next() else {
        return Err(r#"animated_icon! expected `pack = "path.nvapack"`"#.into());
    };
    if key.to_string() != "pack" {
        return Err(format!(
            "animated_icon! unknown option `{key}` (only `pack` is supported)"
        ));
    }
    let Some(TokenTree::Punct(eq)) = tokens.next() else {
        return Err(r#"animated_icon! expected `=` after `pack`"#.into());
    };
    if eq.as_char() != '=' {
        return Err(r#"animated_icon! expected `=` after `pack`"#.into());
    }
    let Some(val) = tokens.next() else {
        return Err(r#"animated_icon! expected string literal path after `pack =`"#.into());
    };
    let pack = parse_plain_string(val, "animated_icon!")?;
    if tokens.next().is_some() {
        return Err("animated_icon! unexpected trailing tokens".into());
    }
    Ok((id, Some(pack)))
}

fn resolve_pack_path(
    prefix: &str,
    explicit_pack: Option<&str>,
    manifest_dir: &Path,
) -> Result<PathBuf, String> {
    if let Some(rel) = explicit_pack {
        let p = manifest_dir.join(rel);
        if p.is_file() {
            return Ok(p);
        }
        return Err(format!("animated icon pack not found at {}", p.display()));
    }
    let filename = format!("{prefix}.nvapack");
    if let Ok(env_dir) = std::env::var("NV_ANIMATED_ICONS_DIR")
        && !env_dir.is_empty()
    {
        let p = PathBuf::from(&env_dir).join(&filename);
        if p.is_file() {
            return Ok(p);
        }
    }
    for ancestor in manifest_dir.ancestors() {
        for sub in ["assets/animated-icons", ".nativeview/animated-icons"] {
            let p = ancestor.join(sub).join(&filename);
            if p.is_file() {
                return Ok(p);
            }
        }
    }
    Err(format!(
        "could not find `{filename}` in $NV_ANIMATED_ICONS_DIR, `assets/animated-icons/`, or \
         `.nativeview/animated-icons/` (run `nv icons fetch-animated {prefix}` or pass \
         `pack = \"path/to/{filename}\"`)"
    ))
}

fn bake_animated_icon(
    full_id: &str,
    explicit_pack: Option<&str>,
    manifest_dir: &Path,
) -> Result<BakedAnimatedIcon, String> {
    let Some((prefix, name)) = split_icon_id(full_id) else {
        return Err(format!(
            "invalid animated icon id {full_id:?}: expected lowercase `\"<prefix>:<name>\"` \
             (e.g. \"signature:heart\")"
        ));
    };
    let pack_path = resolve_pack_path(prefix, explicit_pack, manifest_dir)?;
    let shown = pack_path.display();
    let bytes = std::fs::read(&pack_path).map_err(|e| format!("{shown}: {e}"))?;
    let pack = AnimatedIconPack::parse(&bytes).map_err(|e| format!("{shown}: {e}"))?;
    if pack.prefix() != prefix {
        return Err(format!(
            "{shown}: pack prefix {:?} does not match animated icon id {full_id:?}",
            pack.prefix()
        ));
    }
    let Some(entry) = pack.lookup_name(name) else {
        let suggestions = pack.suggest(name, 3);
        let hint = if suggestions.is_empty() {
            String::new()
        } else {
            let formatted: Vec<String> = suggestions
                .into_iter()
                .map(|s| format!("\"{prefix}:{s}\""))
                .collect();
            format!("; did you mean {}?", formatted.join(", "))
        };
        return Err(format!(
            "animated icon {full_id:?} not found in {shown}{hint}"
        ));
    };
    let mut words = Vec::with_capacity(entry.word_len.as_usize());
    if !pack.read_words_into(entry, &mut words) {
        return Err(format!(
            "{shown}: failed to read animated icon {full_id:?} blob words"
        ));
    }
    let path_str = pack_path
        .to_str()
        .ok_or_else(|| format!("{shown}: path is not valid UTF-8"))?
        .to_owned();
    Ok(BakedAnimatedIcon {
        path: path_str,
        full_id: full_id.to_owned(),
        flags: entry.flags.0,
        words,
    })
}

fn bake_animated_pack(pack_path: &Path) -> Result<BakedAnimatedPack, String> {
    let shown = pack_path.display();
    let bytes = std::fs::read(pack_path).map_err(|e| format!("{shown}: {e}"))?;
    let pack = AnimatedIconPack::parse(&bytes).map_err(|e| format!("{shown}: {e}"))?;
    let prefix = pack.prefix().to_owned();
    let path_str = pack_path
        .to_str()
        .ok_or_else(|| format!("{shown}: path is not valid UTF-8"))?
        .to_owned();
    Ok(BakedAnimatedPack {
        path: path_str,
        prefix,
        words: pack.to_words(),
    })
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
