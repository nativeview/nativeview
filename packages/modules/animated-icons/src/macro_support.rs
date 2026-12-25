//! Zero-dependency `proc_macro` token-stream builders for `nativeview-animated-icons-macros`.
//!
//! Validates `nv.res.lottie` (`NVLT` v2) words and `NVAP` v1 packs on the macro host and emits
//! call-site-spanned `const` blocks requiring zero runtime JSON parsing, validation, or heap
//! allocation.

extern crate proc_macro;

use proc_macro::{Delimiter, Group, Ident, Literal, Punct, Spacing, Span, TokenStream, TokenTree};

use nativeview_lottie::{compute_lottie_resource_hash, validate_lottie_words};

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

/// Emits a `const` `::nativeview_animated_icons::AnimatedIconDef` expression backed by static
/// pre-validated `NVLT` v2 words (`include_bytes!` tracks the source `.nvapack` for rebuilds).
#[must_use]
pub fn animated_icon_def_block(
    source_path: &str,
    full_id: &str,
    flags: u32,
    words: &[u32],
) -> TokenStream {
    if !validate_lottie_words(words) {
        return compile_error(&format!("{source_path}: invalid nv.res.lottie v2 blob"));
    }
    let hash = compute_lottie_resource_hash(words);

    let mut proof_call = path(&[
        "nativeview_animated_icons",
        "BakedLottieWords",
        "new_unchecked",
    ]);
    let proof_args: TokenStream = [
        punct('&'),
        ident("WORDS"),
        punct(','),
        TokenTree::Literal(Literal::u64_suffixed(hash)),
    ]
    .into_iter()
    .collect();
    proof_call.push(group(Delimiter::Parenthesis, proof_args));

    let mut flags_expr = path(&["nativeview_animated_icons", "AnimatedIconFlags"]);
    flags_expr.push(group(
        Delimiter::Parenthesis,
        TokenStream::from(TokenTree::Literal(Literal::u32_unsuffixed(flags))),
    ));

    let mut ctor_args = vec![
        TokenTree::Literal(Literal::string(full_id)),
        punct(','),
        ident("unsafe"),
        group(Delimiter::Brace, proof_call.into_iter().collect()),
        punct(','),
    ];
    ctor_args.extend(flags_expr);

    let mut tail = Vec::with_capacity(32);
    tail.push(ident("const"));
    tail.push(ident("ICON"));
    tail.push(punct(':'));
    tail.extend(path(&["nativeview_animated_icons", "AnimatedIconDef"]));
    tail.push(punct('='));
    tail.extend(path(&[
        "nativeview_animated_icons",
        "AnimatedIconDef",
        "from_baked_words",
    ]));
    tail.push(group(Delimiter::Parenthesis, ctor_args.into_iter().collect()));
    tail.push(punct(';'));
    tail.push(ident("ICON"));

    static_words_block(source_path, words, tail)
}

/// Emits a `const` `::nativeview_animated_icons::StaticAnimatedIconPack` expression backed by
/// aligned static `NVAP` v1 words.
#[must_use]
pub fn static_animated_icon_pack_block(
    source_path: &str,
    prefix: &str,
    words: &[u32],
) -> TokenStream {
    let mut call = path(&[
        "nativeview_animated_icons",
        "StaticAnimatedIconPack",
        "from_baked_words_const",
    ]);
    let args: TokenStream = [
        punct('&'),
        ident("WORDS"),
        punct(','),
        TokenTree::Literal(Literal::string(prefix)),
    ]
    .into_iter()
    .collect();
    call.push(group(Delimiter::Parenthesis, args));

    let mut tail = Vec::with_capacity(32);
    tail.push(ident("const"));
    tail.push(ident("PACK"));
    tail.push(punct(':'));
    tail.extend(path(&[
        "nativeview_animated_icons",
        "StaticAnimatedIconPack",
    ]));
    tail.push(punct('='));
    tail.push(ident("unsafe"));
    tail.push(group(Delimiter::Brace, call.into_iter().collect()));
    tail.push(punct(';'));
    tail.push(ident("PACK"));

    static_words_block(source_path, words, tail)
}

/// Emits `{ const _: &[u8] = ::core::include_bytes!(path); const WORDS: [u32; N] = [...]; <tail> }`.
#[must_use]
pub fn static_words_block(source_path: &str, words: &[u32], tail: Vec<TokenTree>) -> TokenStream {
    let mut body = Vec::with_capacity(32 + tail.len());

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
        TokenStream::from(TokenTree::Literal(Literal::string(source_path))),
    ));
    body.push(punct(';'));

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
