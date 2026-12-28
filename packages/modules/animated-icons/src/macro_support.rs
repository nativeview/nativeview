//! Zero-dependency `proc_macro` token-stream builders for `nativeview-animated-icons-macros`.
//!
//! Validates `nv.res.lottie` (`NVLT` v2) words and `NVAP` v1 packs on the macro host and emits
//! call-site-spanned `const` blocks requiring zero runtime JSON parsing, validation, or heap
//! allocation.

extern crate proc_macro;

use proc_macro::{Delimiter, Literal, TokenStream, TokenTree};

pub use nativeview_resources::macro_support::{
    bake_pack_archive, bake_pack_item, compile_error, format_missing_pack_item_error, group, ident,
    parse_pack_item_args, parse_plain_string, path, punct, resolve_pack_path, single_string_arg,
    static_words_block, BakedPackArchive, BakedPackItem, PackMacroConfig,
};

use nativeview_lottie::{compute_lottie_resource_hash, validate_lottie_words};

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

    static_words_block(&[source_path.to_owned()], words, tail)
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

    static_words_block(&[source_path.to_owned()], words, tail)
}
