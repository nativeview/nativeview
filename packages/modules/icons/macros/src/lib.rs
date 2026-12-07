//! Compile-time zero-cost icon macros for `nativeview-icons`:
//! - [`icon!`]: resolves `"<prefix>:<name>"` from a local `.nvpack` at compile time and embeds
//!   only that icon's canonical flat `nv.res.svg_picture` words as a `const IconDef` (zero runtime
//!   parsing, zero hashing, zero heap allocation).
//! - [`icon_pack!`]: validates and embeds a 4-byte-aligned `const StaticIconPack` for zero-alloc
//!   runtime lookup by `"<prefix>:<name>"`.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use nativeview_icons::{split_icon_id, IconPack};
use proc_macro::{Delimiter, Group, Ident, Literal, Punct, Spacing, Span, TokenStream, TokenTree};

/// `icon!("lucide:search")` or `icon!("lucide:search", pack = "assets/icons/lucide.nvpack")`:
/// resolves a single icon from an `NVIP` `.nvpack` file at compile time and expands to a `const`
/// [`nativeview_icons::IconDef`] borrowing its canonical flat `SvgPicture` words.
///
/// Pack search order when `pack = "..."` is omitted:
/// 1. `$NV_ICONS_DIR/<prefix>.nvpack`
/// 2. `<CARGO_MANIFEST_DIR>/assets/icons/<prefix>.nvpack`
/// 3. Ancestor directories containing `assets/icons/<prefix>.nvpack` or
///    `.nativeview/icons/<prefix>.nvpack`
#[proc_macro]
pub fn icon(input: TokenStream) -> TokenStream {
    parse_icon_args(input)
        .and_then(|(id, explicit_pack)| {
            let manifest_dir = std::env::var_os("CARGO_MANIFEST_DIR")
                .map(PathBuf::from)
                .ok_or("CARGO_MANIFEST_DIR is not set")?;
            bake_icon(&id, explicit_pack.as_deref(), &manifest_dir)
        })
        .and_then(|code| {
            code.parse::<TokenStream>()
                .map_err(|e| format!("icon! emitted invalid tokens: {e}"))
        })
        .map_or_else(|e| compile_error(&e), |ts| respan(ts, Span::call_site()))
}

/// `icon_pack!("assets/icons/lucide.nvpack")`: validates an `NVIP` v1 pack at compile time and
/// expands to a 4-byte-aligned `const` [`nativeview_icons::StaticIconPack`] supporting zero-alloc
/// dynamic lookup (`pack.get("lucide:search")`).
#[proc_macro]
pub fn icon_pack(input: TokenStream) -> TokenStream {
    single_string_arg(input, "icon_pack!")
        .and_then(|rel| {
            let manifest_dir = std::env::var_os("CARGO_MANIFEST_DIR")
                .map(PathBuf::from)
                .ok_or("CARGO_MANIFEST_DIR is not set")?;
            bake_pack(&manifest_dir.join(rel))
        })
        .and_then(|code| {
            code.parse::<TokenStream>()
                .map_err(|e| format!("icon_pack! emitted invalid tokens: {e}"))
        })
        .map_or_else(|e| compile_error(&e), |ts| respan(ts, Span::call_site()))
}

fn compile_error(msg: &str) -> TokenStream {
    let args = TokenStream::from(TokenTree::Literal(Literal::string(msg)));
    [
        TokenTree::Ident(Ident::new("compile_error", Span::call_site())),
        TokenTree::Punct(Punct::new('!', Spacing::Alone)),
        TokenTree::Group(Group::new(Delimiter::Parenthesis, args)),
    ]
    .into_iter()
    .collect()
}

fn respan(stream: TokenStream, span: Span) -> TokenStream {
    stream
        .into_iter()
        .map(|mut tt| {
            if let TokenTree::Group(g) = &tt {
                tt = TokenTree::Group(Group::new(g.delimiter(), respan(g.stream(), span)));
            }
            tt.set_span(span);
            tt
        })
        .collect()
}

fn parse_plain_string(tt: TokenTree, macro_name: &str) -> Result<String, String> {
    let TokenTree::Literal(lit) = tt else {
        return Err(format!("{macro_name} expects a plain string literal"));
    };
    let text = lit.to_string();
    text.strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .filter(|t| !t.contains('\\'))
        .map(str::to_owned)
        .ok_or_else(|| format!("{macro_name} expects a plain string literal, got {text}"))
}

fn single_string_arg(input: TokenStream, macro_name: &str) -> Result<String, String> {
    let mut tokens = input.into_iter();
    let Some(first) = tokens.next() else {
        return Err(format!("{macro_name} takes one string literal path"));
    };
    if tokens.next().is_some() {
        return Err(format!("{macro_name} takes exactly one argument"));
    }
    parse_plain_string(first, macro_name)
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
) -> Result<String, String> {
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
    let path_lit = format!(
        "{:?}",
        pack_path
            .to_str()
            .ok_or_else(|| format!("{shown}: path is not valid UTF-8"))?
    );
    let mut code = String::with_capacity(256 + words.len() * 12);
    let _ = write!(
        code,
        "{{ const _: &[u8] = ::core::include_bytes!({path_lit}); const WORDS: [u32; {}] = [",
        words.len()
    );
    for w in &words {
        let _ = write!(code, "{w:#x},");
    }
    let _ = write!(
        code,
        "]; const PIC: ::nativeview_svg::SvgPicture = \
         ::nativeview_svg::SvgPicture::from_static_words_const(&WORDS); \
         const ICON: ::nativeview_icons::IconDef = ::nativeview_icons::IconDef::new(\
         {full_id:?}, &PIC, ::nativeview_icons::IconFlags({:#x})); ICON }}",
        entry.flags.0
    );
    Ok(code)
}

fn bake_pack(pack_path: &Path) -> Result<String, String> {
    let shown = pack_path.display();
    let bytes = std::fs::read(pack_path).map_err(|e| format!("{shown}: {e}"))?;
    let pack = IconPack::parse(&bytes).map_err(|e| format!("{shown}: {e}"))?;
    let prefix = pack.prefix();
    let word_count = bytes.len() / 4;
    let path_lit = format!(
        "{:?}",
        pack_path
            .to_str()
            .ok_or_else(|| format!("{shown}: path is not valid UTF-8"))?
    );
    let mut code = String::with_capacity(256 + word_count * 12);
    let _ = write!(
        code,
        "{{ const _: &[u8] = ::core::include_bytes!({path_lit}); const WORDS: [u32; {word_count}] = ["
    );
    for chunk in bytes.as_chunks::<4>().0 {
        let w = u32::from_le_bytes(*chunk);
        let _ = write!(code, "{w:#x},");
    }
    let _ = write!(
        code,
        "]; const PACK: ::nativeview_icons::StaticIconPack = \
         ::nativeview_icons::StaticIconPack::from_static_words_const(&WORDS, {prefix:?}); PACK }}"
    );
    Ok(code)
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

        let code = bake_icon("lucide:search", None, &dir).expect("bake icon");
        assert!(code.contains("from_static_words_const(&WORDS)"), "{code}");
        assert!(code.contains("IconDef::new(\"lucide:search\""), "{code}");
        assert!(code.contains("include_bytes!"), "{code}");

        let err = bake_icon("lucide:serch", None, &dir).expect_err("typo");
        assert!(err.contains("did you mean \"lucide:search\"?"), "{err}");

        let pack_code = bake_pack(&pack_path).expect("bake pack");
        assert!(
            pack_code.contains("StaticIconPack::from_static_words_const(&WORDS, \"lucide\")"),
            "{pack_code}"
        );
    }
}
