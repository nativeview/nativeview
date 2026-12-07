//! Compile-time SVG icon baking for `nv.svg`: [`svg_picture!`] parses an SVG file with
//! `SvgPicture::decode` (the `svg_decoders` chain, markup decoder) while the app compiles and embeds only the canonical flat picture
//! words, so app binaries and web bundles never link an XML parser.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use std::path::{Path, PathBuf};

use nativeview_store::FlatResource;
use nativeview_svg::macro_support::{
    compile_error, ident, single_string_arg, static_words_block, svg_picture_const_tokens,
};
use nativeview_svg::SvgPicture;
use proc_macro::TokenStream;

/// `svg_picture!("assets/icons/house.svg")`: the [`nativeview_svg::SvgPicture`] of an SVG file (path
/// relative to the calling crate's `Cargo.toml`), parsed and validated at compile time. Markup
/// outside the static icon subset is a compile error naming the file and the reason; editing the
/// file rebuilds the caller. The calling crate depends on `nativeview-svg` (the expansion names
/// `::nativeview_svg`). Evaluates to a zero-decode, zero-rehash, zero-allocation static-word
/// picture usable directly in `const` items.
#[proc_macro]
pub fn svg_picture(input: TokenStream) -> TokenStream {
    single_string_arg(input, "svg_picture!")
        .and_then(|relative| {
            let dir = std::env::var_os("CARGO_MANIFEST_DIR")
                .ok_or("CARGO_MANIFEST_DIR is not set")?;
            bake(&PathBuf::from(dir).join(relative))
        })
        .map_or_else(|e| compile_error(&e), emit_baked_picture)
}

#[derive(Debug, PartialEq, Eq)]
struct BakedPicture {
    path: String,
    words: Vec<u32>,
}

fn emit_baked_picture(baked: BakedPicture) -> TokenStream {
    let mut tail = svg_picture_const_tokens();
    tail.push(ident("PIC"));
    static_words_block(&baked.path, &baked.words, tail)
}

/// Decodes and validates the SVG file at `path` into canonical flat `SvgPicture` words.
fn bake(path: &Path) -> Result<BakedPicture, String> {
    let shown = path.display();
    let markup = std::fs::read_to_string(path).map_err(|e| format!("{shown}: {e}"))?;
    let picture = SvgPicture::decode(markup.as_bytes()).map_err(|e| format!("{shown}: {e}"))?;
    let mut words = Vec::new();
    if !picture.write_words(&mut words) {
        return Err(format!("{shown}: the picture exceeds the nv.svg wire caps"));
    }
    let path_str = path
        .to_str()
        .ok_or_else(|| format!("{shown}: path is not UTF-8"))?
        .to_owned();
    Ok(BakedPicture { path: path_str, words })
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
        let baked = bake(&path).expect("bakes");
        let mut words = Vec::new();
        assert!(SvgPicture::from_markup(svg).expect("valid").write_words(&mut words));
        assert_eq!(baked.words, words);
        assert_eq!(baked.path, path.to_str().expect("utf-8"));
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
