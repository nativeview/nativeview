//! Zero-dependency `proc_macro` token-stream builders shared by `nativeview-svg-macros` and
//! `nativeview-icons-macros`.
//!
//! Emitting tokens directly via [`proc_macro`] pins every token to [`Span::call_site`] with zero
//! intermediate source-string formatting, zero re-lexing, and immunity to the `rust-analyzer`
//! string-parsed span offset bug (`docs/UPSTREAM.md`).

extern crate proc_macro;

use proc_macro::{Delimiter, Group, Ident, Literal, Punct, Spacing, Span, TokenStream, TokenTree};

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

/// Emits `const PIC: ::nativeview_svg::SvgPicture = ::nativeview_svg::SvgPicture::from_static_words_const(&WORDS);`.
#[must_use]
pub fn svg_picture_const_tokens() -> Vec<TokenTree> {
    let mut out = Vec::with_capacity(28);
    out.push(ident("const"));
    out.push(ident("PIC"));
    out.push(punct(':'));
    out.extend(path(&["nativeview_svg", "SvgPicture"]));
    out.push(punct('='));
    out.extend(path(&["nativeview_svg", "SvgPicture", "from_static_words_const"]));
    let arg: TokenStream = [punct('&'), ident("WORDS")].into_iter().collect();
    out.push(group(Delimiter::Parenthesis, arg));
    out.push(punct(';'));
    out
}

/// Emits `{ const _: &[u8] = ::core::include_bytes!(path); const WORDS: [u32; N] = [...]; <tail> }`.
#[must_use]
pub fn static_words_block(source_path: &str, words: &[u32], tail: Vec<TokenTree>) -> TokenStream {
    let mut body = Vec::with_capacity(32 + tail.len());

    // `const _: &[u8] = ::core::include_bytes!(<source_path>);`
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

    // `const WORDS: [u32; <N>] = [<w0>, <w1>, ...];`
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
