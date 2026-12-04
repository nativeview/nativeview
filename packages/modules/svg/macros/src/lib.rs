//! Compile-time SVG icon baking for `nv.svg`: [`svg_picture!`] parses an SVG file with
//! `SvgPicture::decode` (the `svg_decoders` chain, markup decoder) while the app compiles and embeds only the canonical flat picture
//! words, so app binaries and web bundles never link an XML parser.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use nativeview_store::FlatResource;
use nativeview_svg::SvgPicture;
use proc_macro::{Delimiter, Group, Ident, Literal, Punct, Spacing, Span, TokenStream, TokenTree};

/// `svg_picture!("assets/icons/house.svg")`: the [`nativeview_svg::SvgPicture`] of an SVG file (path
/// relative to the calling crate's `Cargo.toml`), parsed at compile time. Markup outside the
/// static icon subset is a compile error naming the file and the reason; editing the file
/// rebuilds the caller. The calling crate depends on `nativeview-svg` (the expansion names
/// `::nativeview_svg`). Each evaluation decodes the embedded words, so keep the result in a
/// `LazyLock` (clones share their shapes).
#[proc_macro]
pub fn svg_picture(input: TokenStream) -> TokenStream {
    path_argument(input)
        .and_then(|relative| {
            let dir = std::env::var_os("CARGO_MANIFEST_DIR").ok_or("CARGO_MANIFEST_DIR is not set")?;
            bake(&PathBuf::from(dir).join(relative))
        })
        .and_then(|code| code.parse::<TokenStream>().map_err(|e| format!("svg_picture! emitted invalid tokens: {e}")))
        .map_or_else(|e| compile_error(&e), |tokens| respan(tokens, Span::call_site()))
}

/// `compile_error!("msg")`, built from tokens (nothing to fail).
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

/// Pins every token to `span`: rust-analyzer keeps string-parsed token ranges as byte offsets
/// into the emitted source, which point past the call site (see docs/UPSTREAM.md).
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

/// The one plain string literal argument (no escapes, no raw strings).
fn path_argument(input: TokenStream) -> Result<String, String> {
    let mut tokens = input.into_iter();
    let (Some(TokenTree::Literal(lit)), None) = (tokens.next(), tokens.next()) else {
        return Err("svg_picture! takes one string literal: the SVG file path".into());
    };
    let text = lit.to_string();
    text.strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .filter(|t| !t.contains('\\'))
        .map(str::to_owned)
        .ok_or_else(|| format!("svg_picture! takes a plain string literal path, got {text}"))
}

/// The expansion for the SVG file at `path`: a block evaluating to its `SvgPicture`, or the
/// compile error message.
fn bake(path: &Path) -> Result<String, String> {
    let shown = path.display();
    let markup = std::fs::read_to_string(path).map_err(|e| format!("{shown}: {e}"))?;
    let picture = SvgPicture::decode(markup.as_bytes()).map_err(|e| format!("{shown}: {e}"))?;
    let mut words = Vec::new();
    if !picture.write_words(&mut words) {
        return Err(format!("{shown}: the picture exceeds the nv.svg wire caps"));
    }
    let path_lit = format!("{:?}", path.to_str().ok_or_else(|| format!("{shown}: path is not UTF-8"))?);
    let mut code = String::with_capacity(160 + words.len() * 12);
    // `include_bytes!` makes the caller depend on the file: editing it re-bakes the picture.
    let _ = write!(
        code,
        "{{ const _: &[u8] = ::core::include_bytes!({path_lit}); static WORDS: [u32; {}] = [",
        words.len()
    );
    for w in &words {
        let _ = write!(code, "{w:#x},");
    }
    code.push_str("]; match ::nativeview_svg::SvgPicture::from_words(&WORDS) { ::core::option::Option::Some(p) => p, ::core::option::Option::None => ::core::unreachable!() } }");
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(name: &str, body: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nv-svg-macros-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join(name);
        std::fs::write(&path, body).expect("write svg");
        path
    }

    #[test]
    fn bake_embeds_the_canonical_words_and_tracks_the_file() {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 4 4"><path d="M0 0H4V4Z" fill="currentColor"/></svg>"#;
        let path = write("ok.svg", svg);
        let code = bake(&path).expect("bakes");
        let mut words = Vec::new();
        assert!(SvgPicture::from_markup(svg).expect("valid").write_words(&mut words));
        let listed: Vec<String> = words.iter().map(|w| format!("{w:#x}")).collect();
        assert!(code.contains(&format!("[u32; {}] = [{},]", words.len(), listed.join(","))), "{code}");
        assert!(code.contains(&format!("include_bytes!({:?})", path.to_str().expect("utf-8"))), "{code}");
    }

    #[test]
    fn bake_errors_name_the_file_and_the_reason() {
        let bad = write("bad.svg", r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 4 4"><text>x</text></svg>"#);
        let e = bake(&bad).expect_err("unsupported element");
        assert!(e.contains("bad.svg") && e.contains("unsupported SVG element <text>"), "{e}");
        let missing = bake(Path::new("/nonexistent/icon.svg")).expect_err("missing file");
        assert!(missing.starts_with("/nonexistent/icon.svg: "), "{missing}");
    }
}
