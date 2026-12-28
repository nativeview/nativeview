//! Zero-dependency `proc_macro` token-stream and binary word-pack baking helpers shared across
//! `nativeview-svg-macros`, `nativeview-icons-macros`, and `nativeview-animated-icons-macros`.
//!
//! Emitting tokens directly via [`proc_macro`] pins every token to [`Span::call_site`] with zero
//! intermediate source-string formatting and immunity to the `rust-analyzer` string-parsed span
//! offset bug (`docs/UPSTREAM.md`).

extern crate proc_macro;

use std::path::{Path, PathBuf};

use proc_macro::{Delimiter, Group, Ident, Literal, Punct, Spacing, Span, TokenStream, TokenTree};

use crate::word_pack::{split_pack_id, WordPackFormat, WordPackLookup};

pub use nativeview_abi::codec::html_entity::write_xml_escaped;

/// Builds `::core::compile_error!(msg)` at [`Span::call_site`].
#[must_use]
pub fn compile_error(msg: &str) -> TokenStream {
    let mut out = path(&["core", "compile_error"]);
    out.push(punct('!'));
    out.push(group(
        Delimiter::Parenthesis,
        TokenStream::from(TokenTree::Literal(Literal::string(msg))),
    ));
    out.into_iter().collect()
}

/// Parses one unescaped double-quoted string literal token.
pub fn parse_plain_string(tt: TokenTree, macro_name: &str) -> Result<String, String> {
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

/// Parses a single-argument proc-macro invocation taking one plain string literal.
pub fn single_string_arg(input: TokenStream, macro_name: &str) -> Result<String, String> {
    let mut tokens = input.into_iter();
    let Some(first) = tokens.next() else {
        return Err(format!("{macro_name} takes one string literal path"));
    };
    if tokens.next().is_some() {
        return Err(format!("{macro_name} takes exactly one argument"));
    }
    parse_plain_string(first, macro_name)
}

/// Builds a call-site [`Ident`].
#[inline]
#[must_use]
pub fn ident(name: &str) -> TokenTree {
    TokenTree::Ident(Ident::new(name, Span::call_site()))
}

/// Builds a standalone call-site [`Punct`].
#[inline]
#[must_use]
pub fn punct(ch: char) -> TokenTree {
    TokenTree::Punct(Punct::new(ch, Spacing::Alone))
}

/// Builds a delimited [`Group`] with [`Span::call_site`].
#[inline]
#[must_use]
pub fn group(delim: Delimiter, stream: TokenStream) -> TokenTree {
    let mut g = Group::new(delim, stream);
    g.set_span(Span::call_site());
    TokenTree::Group(g)
}

/// Builds a leading-`::` absolute path (`::seg0::seg1::...`) at [`Span::call_site`].
#[must_use]
pub fn path(segments: &[&str]) -> Vec<TokenTree> {
    let mut out = Vec::with_capacity(segments.len() * 3);
    for seg in segments {
        out.push(TokenTree::Punct(Punct::new(':', Spacing::Joint)));
        out.push(punct(':'));
        out.push(ident(seg));
    }
    out
}

/// Emits `{ const _: &[u8] = ::core::include_bytes!(source); const WORDS: [u32; N] = [...]; <tail> }`,
/// with one `include_bytes!` rebuild dependency per source path.
#[must_use]
pub fn static_words_block(sources: &[String], words: &[u32], tail: Vec<TokenTree>) -> TokenStream {
    let mut body = Vec::with_capacity(32 + tail.len());

    for source in sources {
        body.push(ident("const"));
        body.push(ident("_"));
        body.push(punct(':'));
        body.push(punct('&'));
        body.push(group(Delimiter::Bracket, TokenStream::from(ident("u8"))));
        body.push(punct('='));
        body.extend(path(&["core", "include_bytes"]));
        body.push(punct('!'));
        body.push(group(
            Delimiter::Parenthesis,
            TokenStream::from(TokenTree::Literal(Literal::string(source))),
        ));
        body.push(punct(';'));
    }

    body.push(ident("const"));
    body.push(ident("WORDS"));
    body.push(punct(':'));
    let arr_ty: TokenStream = [
        ident("u32"),
        punct(';'),
        TokenTree::Literal(Literal::usize_unsuffixed(words.len())),
    ]
    .into_iter()
    .collect();
    body.push(group(Delimiter::Bracket, arr_ty));
    body.push(punct('='));
    let mut elems = Vec::with_capacity(words.len() * 2);
    for &w in words {
        elems.push(TokenTree::Literal(Literal::u32_unsuffixed(w)));
        elems.push(punct(','));
    }
    body.push(group(Delimiter::Bracket, elems.into_iter().collect()));
    body.push(punct(';'));

    body.extend(tail);
    TokenStream::from(group(Delimiter::Brace, body.into_iter().collect()))
}

/// Descriptor parameterizing pack resolution and diagnostics for `icon!()` / `animated_icon!()`.
#[derive(Debug, Clone, Copy)]
pub struct PackMacroConfig {
    /// Macro invocation name for error messages (e.g. `"icon!"`).
    pub macro_name: &'static str,
    /// Human-readable item kind (e.g. `"icon"` or `"animated icon"`).
    pub item_kind: &'static str,
    /// Example identifier shown in diagnostics (e.g. `"lucide:search"`).
    pub example_id: &'static str,
    /// File extension without leading dot (e.g. `"nvpack"` or `"nvapack"`).
    pub ext: &'static str,
    /// Environment variable override for pack search directory (e.g. `"NV_ICONS_DIR"`).
    pub env_var: &'static str,
    /// Ancestor relative subdirectories searched when `pack = "..."` is omitted.
    pub subdirs: &'static [&'static str],
    /// CLI fetch command prefix shown in missing-pack hints (e.g. `"nv icons fetch"`).
    pub fetch_cmd: &'static str,
}

/// Host-baked single item extracted from a validated binary word-pack.
#[derive(Debug, PartialEq, Eq)]
pub struct BakedPackItem {
    /// Absolute UTF-8 path to the source pack file (for `include_bytes!` tracking).
    pub path: String,
    /// Full `"<prefix>:<name>"` identifier.
    pub full_id: String,
    /// Raw 32-bit item flags.
    pub flags: u32,
    /// Validated payload `u32` words.
    pub words: Vec<u32>,
}

/// Host-baked full binary word-pack ready for `const` embedding.
#[derive(Debug, PartialEq, Eq)]
pub struct BakedPackArchive {
    /// Absolute UTF-8 path to the source pack file.
    pub path: String,
    /// Validated collection prefix.
    pub prefix: String,
    /// Entire pack contents as little-endian `u32` words.
    pub words: Vec<u32>,
}

/// Parses `macro!("prefix:name")` or `macro!("prefix:name", pack = "path.<ext>")`.
pub fn parse_pack_item_args(
    input: TokenStream,
    cfg: &PackMacroConfig,
) -> Result<(String, Option<String>), String> {
    let name = cfg.macro_name;
    let ext = cfg.ext;
    let mut tokens = input.into_iter();
    let Some(first) = tokens.next() else {
        return Err(format!(
            "{name} takes an icon id like {name}(\"{}\")",
            cfg.example_id
        ));
    };
    let id = parse_plain_string(first, name)?;
    let Some(next) = tokens.next() else {
        return Ok((id, None));
    };
    let TokenTree::Punct(p) = next else {
        return Err(format!("{name} expected `, pack = \"path.{ext}\"` after icon id"));
    };
    if p.as_char() != ',' {
        return Err(format!("{name} expected `, pack = \"path.{ext}\"` after icon id"));
    }
    let Some(TokenTree::Ident(key)) = tokens.next() else {
        return Err(format!("{name} expected `pack = \"path.{ext}\"`"));
    };
    if key.to_string() != "pack" {
        return Err(format!("{name} unknown option `{key}` (only `pack` is supported)"));
    }
    let Some(TokenTree::Punct(eq)) = tokens.next() else {
        return Err(format!("{name} expected `=` after `pack`"));
    };
    if eq.as_char() != '=' {
        return Err(format!("{name} expected `=` after `pack`"));
    }
    let Some(val) = tokens.next() else {
        return Err(format!("{name} expected string literal path after `pack =`"));
    };
    let pack = parse_plain_string(val, name)?;
    if tokens.next().is_some() {
        return Err(format!("{name} unexpected trailing tokens"));
    }
    Ok((id, Some(pack)))
}

/// Resolves the path of `<prefix>.<ext>` using explicit override, env var, and ancestor subdirs.
pub fn resolve_pack_path(
    prefix: &str,
    explicit_pack: Option<&str>,
    manifest_dir: &Path,
    cfg: &PackMacroConfig,
) -> Result<PathBuf, String> {
    if let Some(rel) = explicit_pack {
        let p = manifest_dir.join(rel);
        if p.is_file() {
            return Ok(p);
        }
        return Err(format!("{} pack not found at {}", cfg.item_kind, p.display()));
    }
    let filename = format!("{prefix}.{}", cfg.ext);
    if let Ok(env_dir) = std::env::var(cfg.env_var)
        && !env_dir.is_empty()
    {
        let p = PathBuf::from(&env_dir).join(&filename);
        if p.is_file() {
            return Ok(p);
        }
    }
    for ancestor in manifest_dir.ancestors() {
        for sub in cfg.subdirs {
            let p = ancestor.join(sub).join(&filename);
            if p.is_file() {
                return Ok(p);
            }
        }
    }
    Err(format!(
        "could not find `{filename}` in ${}, `{}`, or `{}` (run `{} {prefix}` or pass `pack = \"path/to/{filename}\"`)",
        cfg.env_var,
        cfg.subdirs.first().copied().unwrap_or(""),
        cfg.subdirs.get(1).copied().unwrap_or(""),
        cfg.fetch_cmd,
    ))
}

/// Extracts and validates one item from a binary word-pack file on disk using format `F`.
pub fn bake_pack_item<F: WordPackFormat>(
    full_id: &str,
    explicit_pack: Option<&str>,
    manifest_dir: &Path,
    cfg: &PackMacroConfig,
) -> Result<BakedPackItem, String> {
    let Some((prefix, name)) = split_pack_id(full_id) else {
        return Err(format!(
            "invalid {} id {full_id:?}: expected lowercase `\"<prefix>:<name>\"` (e.g. {:?})",
            cfg.item_kind, cfg.example_id
        ));
    };
    let pack_path = resolve_pack_path(prefix, explicit_pack, manifest_dir, cfg)?;
    let shown = pack_path.display();
    let bytes = std::fs::read(&pack_path).map_err(|e| format!("{shown}: {e}"))?;
    let pack = F::parse(&bytes).map_err(|e| format!("{shown}: {e}"))?;
    if pack.pack_prefix() != prefix {
        return Err(format!(
            "{shown}: pack prefix {:?} does not match {} id {full_id:?}",
            pack.pack_prefix(),
            cfg.item_kind
        ));
    }
    let Some(entry) = pack.lookup_raw_name(name) else {
        return Err(format_missing_pack_item_error(
            cfg.item_kind,
            full_id,
            prefix,
            &pack_path,
            pack.suggest_raw(name, 3),
        ));
    };
    let mut words = Vec::with_capacity(entry.word_len.as_usize());
    if !pack.read_raw_words_into(entry, &mut words) {
        return Err(format!("{shown}: failed to read {} {full_id:?} blob words", cfg.item_kind));
    }
    let path_str = pack_path
        .to_str()
        .ok_or_else(|| format!("{shown}: path is not valid UTF-8"))?
        .to_owned();
    Ok(BakedPackItem {
        path: path_str,
        full_id: full_id.to_owned(),
        flags: entry.flags,
        words,
    })
}

/// Validates and loads a full binary pack archive on disk using format `F`.
pub fn bake_pack_archive<F: WordPackFormat>(pack_path: &Path) -> Result<BakedPackArchive, String> {
    let shown = pack_path.display();
    let bytes = std::fs::read(pack_path).map_err(|e| format!("{shown}: {e}"))?;
    let pack = F::parse(&bytes).map_err(|e| format!("{shown}: {e}"))?;
    let prefix = pack.pack_prefix().to_owned();
    let path_str = pack_path
        .to_str()
        .ok_or_else(|| format!("{shown}: path is not valid UTF-8"))?
        .to_owned();
    Ok(BakedPackArchive {
        path: path_str,
        prefix,
        words: pack.into_pack_words(),
    })
}

/// Formats a missing-item diagnostic with optional `"did you mean ...?"` suggestions.
#[must_use]
pub fn format_missing_pack_item_error(
    kind: &str,
    full_id: &str,
    prefix: &str,
    pack_path: &Path,
    suggestions: Vec<&str>,
) -> String {
    let hint = if suggestions.is_empty() {
        String::new()
    } else {
        let formatted: Vec<String> = suggestions
            .into_iter()
            .map(|s| format!("\"{prefix}:{s}\""))
            .collect();
        format!("; did you mean {}?", formatted.join(", "))
    };
    format!("{kind} {full_id:?} not found in {}{hint}", pack_path.display())
}
