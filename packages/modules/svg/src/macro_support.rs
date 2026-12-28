//! Zero-dependency `proc_macro` token-stream builders shared by `nativeview-svg-macros` and
//! `nativeview-icons-macros`.
//!
//! Emitting tokens directly via [`proc_macro`] pins every token to [`Span::call_site`] with zero
//! intermediate source-string formatting, zero re-lexing, and immunity to the `rust-analyzer`
//! string-parsed span offset bug (`docs/UPSTREAM.md`).

extern crate proc_macro;

use proc_macro::{Delimiter, Literal, TokenStream, TokenTree};

pub use nativeview_resources::macro_support::{
    bake_pack_archive, bake_pack_item, compile_error, format_missing_pack_item_error, group, ident,
    parse_pack_item_args, parse_plain_string, path, punct, resolve_pack_path, single_string_arg,
    static_words_block, write_xml_escaped, BakedPackArchive, BakedPackItem, PackMacroConfig,
};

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
            work_bytes: MAX_SVG_FILE_BYTES * 4,
        },
    )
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
