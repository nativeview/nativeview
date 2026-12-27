//! Zero-dependency `proc_macro` token-stream builders shared by `nativeview-svg-macros` and
//! `nativeview-icons-macros`.
//!
//! Emitting tokens directly via [`proc_macro`] pins every token to [`Span::call_site`] with zero
//! intermediate source-string formatting, zero re-lexing, and immunity to the `rust-analyzer`
//! string-parsed span offset bug (`docs/UPSTREAM.md`).

extern crate proc_macro;

use proc_macro::{Delimiter, Group, Ident, Literal, Punct, Spacing, Span, TokenStream, TokenTree};

use crate::flat::{compute_svg_resource_hash_const, validate_svg_words_const};
#[cfg(feature = "markup")]
pub use crate::markup::{parse_view_box, MAX_DEPTH as MAX_XML_DEPTH, MAX_XML_NODES};

/// Maximum local SVG file size, checked before parsing and before allocating color probes.
#[cfg(feature = "markup")]
pub const MAX_SVG_FILE_BYTES: usize = 8 * 1024 * 1024;

/// Use the same SVG grammar for bundled artwork of every size. Only this build-host
/// entry point can spend the file budget and the full picture geometry budget.
#[cfg(feature = "markup")]
pub fn parse_svg_file(markup: &str) -> Result<crate::SvgPicture, crate::SvgMarkupError> {
    crate::SvgPicture::parse_markup(
        markup,
        crate::markup::MarkupLimits {
            bytes: MAX_SVG_FILE_BYTES,
            path_bytes: MAX_SVG_FILE_BYTES,
            path_commands: crate::MAX_SVG_CMDS,
            picture_commands: crate::MAX_SVG_OPS,
        },
    )
}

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

/// How a macro consumes the validated picture in its result expression.
pub enum PictureBinding {
    /// Move the picture out of a constant, as in `svg_picture!`.
    Value,
    /// Give the picture a stable address so `icon!` can borrow it for `'static`.
    Static,
}

/// Validates the exact words embedded in the `PIC` block and computes both hashes on
/// the macro host. Running the same loops again in the caller's const evaluator can exceed
/// rustc's evaluation budget for large pictures.
#[must_use]
pub fn svg_picture_block(
    sources: &[String],
    words: &[u32],
    binding: PictureBinding,
    tail: Vec<TokenTree>,
) -> TokenStream {
    let Some(meta) = validate_svg_words_const(words) else {
        return compile_error(&format!("{}: invalid canonical SVG picture", sources.join(", ")));
    };
    let hash = compute_svg_resource_hash_const(words);
    // SAFETY: emit the proof and its WORDS together. The validator enforces the resource
    // bound, the hash uses the picture kind seed, and SVG pictures have no child resources.
    // No caller-supplied expression participates in the generated unsafe block.
    let mut proof = path(&["nativeview_svg", "BakedSvgWords", "new_unchecked"]);
    let args = [
        punct('&'),
        ident("WORDS"),
        punct(','),
        TokenTree::Literal(Literal::u64_suffixed(hash)),
    ];
    proof.push(group(Delimiter::Parenthesis, args.into_iter().collect()));
    let args = [
        ident("unsafe"),
        group(Delimiter::Brace, proof.into_iter().collect()),
        punct(','),
        ident(if meta.has_current_color { "true" } else { "false" }),
        punct(','),
        ident(if meta.has_defs { "true" } else { "false" }),
    ];
    let mut out = Vec::with_capacity(28 + tail.len());
    out.push(ident(match binding {
        PictureBinding::Value => "const",
        PictureBinding::Static => "static",
    }));
    out.push(ident("PIC"));
    out.push(punct(':'));
    out.extend(path(&["nativeview_svg", "SvgPicture"]));
    out.push(punct('='));
    out.extend(path(&["nativeview_svg", "SvgPicture", "from_baked_words"]));
    out.push(group(Delimiter::Parenthesis, args.into_iter().collect()));
    out.push(punct(';'));
    out.extend(tail);
    static_words_block(sources, words, out)
}

/// Emits `{ const _: &[u8] = ::core::include_bytes!(source); const WORDS: [u32; N] = [...]; <tail> }`,
/// with one constant for each of the `sources` whose change rebuilds the caller.
#[must_use]
pub fn static_words_block(sources: &[String], words: &[u32], tail: Vec<TokenTree>) -> TokenStream {
    let mut body = Vec::with_capacity(32 + tail.len());

    // `const _: &[u8] = ::core::include_bytes!(<source>);`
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
