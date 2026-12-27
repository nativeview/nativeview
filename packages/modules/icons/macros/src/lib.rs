//! Compile-time zero-cost [`icon!`] and [`icon_pack!`] proc-macros for **Native View Engine**.
//!
//! `nativeview-icons-macros` resolves Iconify vector icons from local `NVIP` v1 `.nvpack` files at
//! compile time and embeds only the validated `u32` word blobs as `const` items — zero runtime
//! XML/JSON parsing, zero hashing, and zero heap allocations.
//!
//! Most applications depend on [`nativeview`](https://crates.io/crates/nativeview) or
//! [`nativeview-icons`](https://crates.io/crates/nativeview-icons) alongside these macros.
//!
//! ![nativeview-icons Compile-Time Vector Icons](https://nativeview.org/assets/docs/module-icons.svg)
//!
//! ## Quick Start
//!
//! Bake a single icon into a `const IconDef` (32 bytes, `Copy`, zero runtime cost) or embed an
//! entire 4-byte-aligned `StaticIconPack` for O(log N) dynamic lookup:
//!
//! ```rust,ignore
//! use nativeview_icons::{IconDef, StaticIconPack};
//! use nativeview_icons_macros::{icon, icon_pack};
//!
//! // Embeds ONLY the single icon's canonical `SvgPicture` words:
//! pub const SEARCH: IconDef = icon!("lucide:search");
//! pub const CHEVRON: IconDef = icon!("lucide:chevron-right", pack = "assets/icons/lucide.nvpack");
//!
//! // Embeds an entire validated pack for zero-allocation dynamic lookup:
//! pub const LUCIDE: StaticIconPack = icon_pack!("assets/icons/lucide.nvpack");
//!
//! let resolved = LUCIDE.get("lucide:search").expect("icon in pack");
//! ```
//!
//! ## Macros
//!
//! - [`icon!`] — Resolves `"<prefix>:<name>"` at compile time into a `const` `nativeview_icons::IconDef`
//!   with Levenshtein typo suggestions on missing names.
//! - [`icon_pack!`] — Validates and embeds an entire `.nvpack` file as a 4-byte-aligned `const`
//!   `nativeview_icons::StaticIconPack`.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

use std::path::{Path, PathBuf};

use nativeview_icons::{split_icon_id, IconPack};
use nativeview_svg::macro_support::{
    compile_error, group, ident, parse_plain_string, path, punct, single_string_arg,
    static_words_block, svg_picture_block, PictureBinding,
};
use proc_macro::{Delimiter, Literal, TokenStream, TokenTree};

/// `icon!("lucide:search")` or `icon!("lucide:search", pack = "assets/icons/lucide.nvpack")`:
/// resolves a single icon from an `NVIP` `.nvpack` file at compile time and expands to a `const`
/// `nativeview_icons::IconDef` borrowing its canonical flat `SvgPicture` words.
///
/// Pack search order when `pack = "..."` is omitted:
/// 1. `$NV_ICONS_DIR/<prefix>.nvpack`
/// 2. `<CARGO_MANIFEST_DIR>/assets/icons/<prefix>.nvpack`
/// 3. Ancestor directories containing `assets/icons/<prefix>.nvpack` or
///    `.nativeview/icons/<prefix>.nvpack`
///
/// # Examples
///
/// ```rust,ignore
/// use nativeview_icons::IconDef;
/// use nativeview_icons_macros::icon;
///
/// const SEARCH: IconDef = icon!("lucide:search");
/// const HOME: IconDef = icon!("lucide:home", pack = "assets/icons/lucide.nvpack");
/// ```
#[proc_macro]
pub fn icon(input: TokenStream) -> TokenStream {
    parse_icon_args(input)
        .and_then(|(id, explicit_pack)| {
            let manifest_dir = std::env::var_os("CARGO_MANIFEST_DIR")
                .map(PathBuf::from)
                .ok_or("CARGO_MANIFEST_DIR is not set")?;
            bake_icon(&id, explicit_pack.as_deref(), &manifest_dir)
        })
        .map_or_else(|e| compile_error(&e), emit_baked_icon)
}

/// `icon_pack!("assets/icons/lucide.nvpack")`: validates an `NVIP` v1 pack at compile time and
/// expands to a 4-byte-aligned `const` `nativeview_icons::StaticIconPack` supporting zero-alloc
/// dynamic lookup (`pack.get("lucide:search")`).
///
/// # Examples
///
/// ```rust,ignore
/// use nativeview_icons::StaticIconPack;
/// use nativeview_icons_macros::icon_pack;
///
/// const LUCIDE: StaticIconPack = icon_pack!("assets/icons/lucide.nvpack");
/// ```
#[proc_macro]
pub fn icon_pack(input: TokenStream) -> TokenStream {
    single_string_arg(input, "icon_pack!")
        .and_then(|rel| {
            let manifest_dir = std::env::var_os("CARGO_MANIFEST_DIR")
                .map(PathBuf::from)
                .ok_or("CARGO_MANIFEST_DIR is not set")?;
            bake_pack(&manifest_dir.join(rel))
        })
        .map_or_else(|e| compile_error(&e), emit_baked_pack)
}

#[derive(Debug, PartialEq, Eq)]
struct BakedIcon {
    path: String,
    full_id: String,
    flags: u32,
    words: Vec<u32>,
}

#[derive(Debug, PartialEq, Eq)]
struct BakedPack {
    path: String,
    prefix: String,
    words: Vec<u32>,
}

fn emit_baked_icon(baked: BakedIcon) -> TokenStream {
    let mut tail = Vec::new();
    tail.push(ident("const"));
    tail.push(ident("ICON"));
    tail.push(punct(':'));
    tail.extend(path(&["nativeview_icons", "IconDef"]));
    tail.push(punct('='));
    tail.extend(path(&["nativeview_icons", "IconDef", "new"]));

    let mut flags_expr = path(&["nativeview_icons", "IconFlags"]);
    flags_expr.push(group(
        Delimiter::Parenthesis,
        TokenStream::from(TokenTree::Literal(Literal::u32_unsuffixed(baked.flags))),
    ));

    let mut args = vec![
        TokenTree::Literal(Literal::string(&baked.full_id)),
        punct(','),
        punct('&'),
        ident("PIC"),
        punct(','),
    ];
    args.extend(flags_expr);
    tail.push(group(Delimiter::Parenthesis, args.into_iter().collect()));
    tail.push(punct(';'));
    tail.push(ident("ICON"));

    svg_picture_block(&[baked.path], &baked.words, PictureBinding::Static, tail)
}

fn emit_baked_pack(baked: BakedPack) -> TokenStream {
    let mut tail = Vec::with_capacity(32);
    tail.push(ident("const"));
    tail.push(ident("PACK"));
    tail.push(punct(':'));
    tail.extend(path(&["nativeview_icons", "StaticIconPack"]));
    tail.push(punct('='));
    tail.extend(path(&[
        "nativeview_icons",
        "StaticIconPack",
        "from_static_words_const",
    ]));
    let args: TokenStream = [
        punct('&'),
        ident("WORDS"),
        punct(','),
        TokenTree::Literal(Literal::string(&baked.prefix)),
    ]
    .into_iter()
    .collect();
    tail.push(group(Delimiter::Parenthesis, args));
    tail.push(punct(';'));
    tail.push(ident("PACK"));

    static_words_block(&[baked.path], &baked.words, tail)
}

fn parse_icon_args(input: TokenStream) -> Result<(String, Option<String>), String> {
    let mut tokens = input.into_iter();
    let Some(first) = tokens.next() else {
        return Err(r#"icon! takes an icon id like icon!("lucide:search")"#.into());
    };
    let id = parse_plain_string(first, "icon!")?;
    let Some(next) = tokens.next() else {
        return Ok((id, None));
    };
    let TokenTree::Punct(p) = next else {
        return Err(r#"icon! expected `, pack = "path.nvpack"` after icon id"#.into());
    };
    if p.as_char() != ',' {
        return Err(r#"icon! expected `, pack = "path.nvpack"` after icon id"#.into());
    }
    let Some(TokenTree::Ident(key)) = tokens.next() else {
        return Err(r#"icon! expected `pack = "path.nvpack"`"#.into());
    };
    if key.to_string() != "pack" {
        return Err(format!("icon! unknown option `{key}` (only `pack` is supported)"));
    }
    let Some(TokenTree::Punct(eq)) = tokens.next() else {
        return Err(r#"icon! expected `=` after `pack`"#.into());
    };
    if eq.as_char() != '=' {
        return Err(r#"icon! expected `=` after `pack`"#.into());
    }
    let Some(val) = tokens.next() else {
        return Err(r#"icon! expected string literal path after `pack =`"#.into());
    };
    let pack = parse_plain_string(val, "icon!")?;
    if tokens.next().is_some() {
        return Err("icon! unexpected trailing tokens".into());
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
        return Err(format!("icon pack not found at {}", p.display()));
    }
    let filename = format!("{prefix}.nvpack");
    if let Ok(env_dir) = std::env::var("NV_ICONS_DIR")
        && !env_dir.is_empty()
    {
        let p = PathBuf::from(&env_dir).join(&filename);
        if p.is_file() {
            return Ok(p);
        }
    }
    for ancestor in manifest_dir.ancestors() {
        for sub in ["assets/icons", ".nativeview/icons"] {
            let p = ancestor.join(sub).join(&filename);
            if p.is_file() {
                return Ok(p);
            }
        }
    }
    Err(format!(
        "could not find `{filename}` in $NV_ICONS_DIR, `assets/icons/`, or `.nativeview/icons/` \
         (run `nv icons fetch {prefix}` or pass `pack = \"path/to/{filename}\"`)"
    ))
}

fn bake_icon(
    full_id: &str,
    explicit_pack: Option<&str>,
    manifest_dir: &Path,
) -> Result<BakedIcon, String> {
    let Some((prefix, name)) = split_icon_id(full_id) else {
        return Err(format!(
            "invalid icon id {full_id:?}: expected lowercase `\"<prefix>:<name>\"` (e.g. \"lucide:search\")"
        ));
    };
    let pack_path = resolve_pack_path(prefix, explicit_pack, manifest_dir)?;
    let shown = pack_path.display();
    let bytes = std::fs::read(&pack_path).map_err(|e| format!("{shown}: {e}"))?;
    let pack = IconPack::parse(&bytes).map_err(|e| format!("{shown}: {e}"))?;
    if pack.prefix() != prefix {
        return Err(format!(
            "{shown}: pack prefix {:?} does not match icon id {full_id:?}",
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
        return Err(format!("icon {full_id:?} not found in {shown}{hint}"));
    };
    let mut words = Vec::with_capacity(entry.word_len.as_usize());
    if !pack.read_words_into(entry, &mut words) {
        return Err(format!("{shown}: failed to read icon {full_id:?} blob words"));
    }
    let path_str = pack_path
        .to_str()
        .ok_or_else(|| format!("{shown}: path is not valid UTF-8"))?
        .to_owned();
    Ok(BakedIcon {
        path: path_str,
        full_id: full_id.to_owned(),
        flags: entry.flags.0,
        words,
    })
}

fn bake_pack(pack_path: &Path) -> Result<BakedPack, String> {
    let shown = pack_path.display();
    let bytes = std::fs::read(pack_path).map_err(|e| format!("{shown}: {e}"))?;
    let pack = IconPack::parse(&bytes).map_err(|e| format!("{shown}: {e}"))?;
    let prefix = pack.prefix().to_owned();
    let path_str = pack_path
        .to_str()
        .ok_or_else(|| format!("{shown}: path is not valid UTF-8"))?
        .to_owned();
    Ok(BakedPack {
        path: path_str,
        prefix,
        words: pack.to_words(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_icons::{IconFlags, IconPackBuilder};
    use nativeview_svg::SvgPicture;

    fn write_test_pack(dir: &Path) -> PathBuf {
        let mut b = IconPackBuilder::new("lucide").license_spdx("ISC");
        let pic = SvgPicture::from_markup(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="11" cy="11" r="8"/></svg>"#,
        )
        .expect("svg");
        b.add_icon("search", &pic, IconFlags::NONE).expect("add");
        b.add_icon("arrow-right", &pic, IconFlags::MIRROR_RTL)
            .expect("add");
        let bytes = b.build().expect("build");
        let path = dir.join("assets/icons/lucide.nvpack");
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(&path, bytes).expect("write");
        path
    }

    #[test]
    fn bake_icon_embeds_words_and_suggests_typos() {
        let dir = std::env::temp_dir().join(format!("nv-icons-macros-{}", std::process::id()));
        let pack_path = write_test_pack(&dir);

        let baked = bake_icon("lucide:search", None, &dir).expect("bake icon");
        assert_eq!(baked.full_id, "lucide:search");
        assert_eq!(baked.flags, IconFlags::NONE.0);
        assert!(!baked.words.is_empty());
        assert_eq!(baked.path, pack_path.to_str().expect("utf-8"));

        let rtl = bake_icon("lucide:arrow-right", None, &dir).expect("bake rtl icon");
        assert_eq!(rtl.flags, IconFlags::MIRROR_RTL.0);

        let err = bake_icon("lucide:serch", None, &dir).expect_err("typo");
        assert!(err.contains("did you mean \"lucide:search\"?"), "{err}");

        let pack_baked = bake_pack(&pack_path).expect("bake pack");
        assert_eq!(pack_baked.prefix, "lucide");
        let packed = nativeview_icons::StaticIconPack::from_static_words(
            Box::leak(pack_baked.words.into_boxed_slice()),
            "lucide",
        )
        .expect("complete validated pack");
        let search = packed.get_name("search").expect("compiled search icon");
        assert_eq!(search.picture.as_static_words(), Some(baked.words.as_slice()));
        assert!(packed.get_name("arrow-right").expect("arrow").mirror_rtl());
        assert_eq!(pack_baked.path, pack_path.to_str().expect("utf-8"));
    }
}
