//! Compile-time SVG baking for `nv.svg`: [`svg_picture!`] lowers an SVG file at compile time
//! (using `SvgPicture::from_markup` on the fast path and full host-only `usvg` lowering as a
//! fallback for CSS `<style>`, `<symbol>`, complex `<use>`, gradient inheritance, and Figma
//! drop-shadow/blur filter graphs) into canonical flat picture words, so app binaries and web
//! bundles never link an XML parser or `usvg`.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

mod color_matrix;
mod filter;
mod lower;
mod paint;
mod source;

use std::path::{Path, PathBuf};

use nativeview_store::FlatResource;
use nativeview_svg::macro_support::{compile_error, ident, single_string_arg, svg_picture_block};
use nativeview_svg::{SvgMarkupError, SvgPicture, MAX_SVG_MARKUP_BYTES};
use proc_macro::TokenStream;

/// `svg_picture!("assets/icons/house.svg")`: the [`nativeview_svg::SvgPicture`] of an SVG file (path
/// relative to the calling crate's `Cargo.toml`), lowered and validated at compile time. Local
/// UTF-8 files can be up to 8 MiB. The standard SVG 1.1 public doctype is ignored without
/// fetching the DTD. The usual picture and resource limits still apply. Markup
/// outside the supported vector illustration subset (`<text>`, `<image>`, `<mask>`, `<pattern>`,
/// non-normal blend modes, unsupported filter primitives) is a compile error naming the file and
/// the reason; editing the file rebuilds the caller. The calling crate depends on `nativeview-svg`
/// (the expansion names `::nativeview_svg`). Evaluates to a zero-decode, zero-rehash,
/// zero-allocation static-word picture usable directly in `const` items.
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
    svg_picture_block(&baked.path, &baked.words, vec![ident("PIC")])
}

/// Decodes (fast path via `SvgPicture::from_markup`, fallback via host-only `usvg` lowering) and
/// validates the SVG file at `path` into canonical flat `SvgPicture` words.
fn bake(path: &Path) -> Result<BakedPicture, String> {
    let shown = path.display();
    let markup = source::read_svg(path).map_err(|e| format!("{shown}: {e}"))?;
    let picture = lower_markup(&markup).map_err(|e| format!("{shown}: {e}"))?;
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

fn lower_markup(markup: &str) -> Result<SvgPicture, String> {
    // Choose the host parser by source length. A TooLarge from an attempted runtime
    // parse is a structural limit (nodes, nesting, shapes, etc.), not a retry signal.
    if markup.len() > MAX_SVG_MARKUP_BYTES {
        return lower::lower_via_usvg(markup);
    }
    match SvgPicture::from_markup(markup) {
        Ok(pic) => Ok(pic),
        Err(
            err @ (SvgMarkupError::Xml(_) | SvgMarkupError::NotSvg | SvgMarkupError::TooLarge),
        ) => Err(err.to_string()),
        Err(_) => lower::lower_via_usvg(markup),
    }
}

#[cfg(test)]
mod tests {
    mod artwork;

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

    #[test]
    fn bake_rejects_mask_pattern_image_and_blend_mode() {
        let cases = [
            (
                "mask.svg",
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><defs><mask id="m"><rect width="24" height="24" fill="white"/></mask></defs><rect width="24" height="24" fill="red" mask="url(#m)"/></svg>"#,
                "<mask>",
            ),
            (
                "pattern.svg",
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><defs><pattern id="p" width="4" height="4" patternUnits="userSpaceOnUse"><rect width="2" height="2" fill="red"/></pattern></defs><rect width="24" height="24" fill="url(#p)"/></svg>"#,
                "<pattern>",
            ),
            (
                "image.svg",
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><image href="foo.png" width="24" height="24"/></svg>"#,
                "<image>",
            ),
            (
                "blend.svg",
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><style>.b{mix-blend-mode:multiply}</style><rect class="b" width="24" height="24" fill="red"/></svg>"#,
                "mix-blend-mode",
            ),
            (
                "turbulence.svg",
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><defs><filter id="f"><feTurbulence type="fractalNoise" baseFrequency="0.05"/></filter></defs><rect width="24" height="24" fill="red" filter="url(#f)"/></svg>"#,
                "<feTurbulence>",
            ),
            (
                "aniso_stroke.svg",
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><style>.s{stroke:#000;stroke-width:2;fill:none}</style><g transform="scale(2 1)"><rect class="s" width="10" height="10"/></g></svg>"#,
                "anisotropic",
            ),
        ];
        for (name, body, expected) in cases {
            let p = write(name, body);
            let err = bake(&p).expect_err(name);
            assert!(
                err.contains(name) && err.contains(expected),
                "case {name}: expected `{expected}` in error `{err}`"
            );
        }
    }

    #[test]
    fn bake_preserves_current_color_through_css_style_fallback() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">
            <style>
                .icon { fill: currentColor; fill-opacity: 0.5; }
                .fixed { fill: #ff0000; }
            </style>
            <rect class="icon" x="2" y="2" width="10" height="10"/>
            <rect class="fixed" x="12" y="12" width="10" height="10"/>
        </svg>"##;
        let path = write("css_current_color.svg", svg);
        let baked = bake(&path).expect("bakes css currentColor");
        let pic = SvgPicture::from_words(&baked.words).expect("valid words");
        assert!(pic.has_current_color());
        let shapes = pic.shapes();
        assert_eq!(shapes.len(), 2);
        assert_eq!(shapes[0].fill, Some(nativeview_svg::Paint::CurrentColor { alpha: 128 }));
        assert_eq!(
            shapes[1].fill,
            Some(nativeview_svg::Paint::Color(nativeview_svg::ColorRgba::rgb(255, 0, 0)))
        );
    }

    #[test]
    fn bake_normalizes_current_color_in_filter_flood_without_leaking_sentinel() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">
            <style>.i { fill: currentColor; }</style>
            <defs>
                <filter id="ds">
                    <feDropShadow dx="1" dy="2" stdDeviation="1" flood-color="currentColor" flood-opacity="0.5"/>
                </filter>
            </defs>
            <g filter="url(#ds)"><rect class="i" x="4" y="4" width="16" height="16"/></g>
        </svg>"##;
        let path = write("css_cc_filter.svg", svg);
        let baked = bake(&path).expect("bakes css currentColor + filter");
        let pic = SvgPicture::from_words(&baked.words).expect("valid words");
        assert!(pic.has_current_color());
        let items = pic.items();
        assert_eq!(items.len(), 1);
        if let nativeview_svg::SvgItem::Layer { effect, .. } = &items[0] {
            let sh = effect.drop_shadow.expect("drop shadow");
            assert_eq!(sh.color, nativeview_svg::ColorRgba::rgba(0, 0, 0, 128));
        } else {
            assert!(matches!(items[0], nativeview_svg::SvgItem::Layer { .. }));
        }
    }

    #[test]
    fn bake_lowers_figma_drop_shadow_and_layer_blur() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100" viewBox="0 0 100 100" fill="none">
            <g filter="url(#filter0_d)">
                <rect x="20" y="20" width="60" height="60" rx="12" fill="url(#paint0_linear)"/>
            </g>
            <g filter="url(#filter1_f)">
                <circle cx="50" cy="50" r="10" fill="#FFFFFF"/>
            </g>
            <defs>
                <filter id="filter0_d" x="10" y="14" width="80" height="80" filterUnits="userSpaceOnUse" color-interpolation-filters="sRGB">
                    <feFlood flood-opacity="0" result="BackgroundImageFix"/>
                    <feColorMatrix in="SourceAlpha" type="matrix" values="0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 127 0" result="hardAlpha"/>
                    <feOffset dx="2" dy="4"/>
                    <feGaussianBlur stdDeviation="3"/>
                    <feComposite in2="hardAlpha" operator="out"/>
                    <feColorMatrix type="matrix" values="0 0 0 0 0.06 0 0 0 0 0.09 0 0 0 0 0.16 0 0 0 0.25 0"/>
                    <feBlend mode="normal" in2="BackgroundImageFix" result="effect1_dropShadow"/>
                    <feBlend mode="normal" in="SourceGraphic" in2="effect1_dropShadow" result="shape"/>
                </filter>
                <filter id="filter1_f" x="32" y="32" width="36" height="36" filterUnits="userSpaceOnUse" color-interpolation-filters="sRGB">
                    <feFlood flood-opacity="0" result="BackgroundImageFix"/>
                    <feBlend mode="normal" in="SourceGraphic" in2="BackgroundImageFix" result="shape"/>
                    <feGaussianBlur stdDeviation="4" result="effect1_foregroundBlur"/>
                </filter>
                <linearGradient id="paint0_linear" x1="20" y1="20" x2="80" y2="80" gradientUnits="userSpaceOnUse">
                    <stop stop-color="#6366F1"/>
                    <stop offset="1" stop-color="#EC4899"/>
                </linearGradient>
            </defs>
        </svg>"##;
        let path = write("figma_effects.svg", svg);
        let baked = bake(&path).expect("bakes Figma effects");
        let pic = SvgPicture::from_words(&baked.words).expect("valid words");
        assert!(pic.has_defs());
        let items = pic.items();
        assert_eq!(items.len(), 2);
        assert!(matches!(items[0], nativeview_svg::SvgItem::Layer { .. }), "expected drop-shadow layer, got {:?}", items[0]);
        if let nativeview_svg::SvgItem::Layer { effect, children } = &items[0] {
            assert_eq!(effect.opacity, 1.0);
            assert_eq!(effect.blur_sigma, 0.0);
            let sh = effect.drop_shadow.expect("drop shadow");
            assert!((sh.dx - 2.0).abs() < 1e-3);
            assert!((sh.dy - 4.0).abs() < 1e-3);
            assert!((sh.sigma - 3.0).abs() < 1e-3);
            assert_eq!(sh.color.r, 15);
            assert_eq!(sh.color.g, 23);
            assert_eq!(sh.color.b, 41);
            assert_eq!(sh.color.a, 64);
            assert_eq!(children.len(), 1);
        }
        assert!(matches!(items[1], nativeview_svg::SvgItem::Layer { .. }), "expected blur layer, got {:?}", items[1]);
        if let nativeview_svg::SvgItem::Layer { effect, .. } = &items[1] {
            assert!((effect.blur_sigma - 4.0).abs() < 1e-3);
            assert!(effect.drop_shadow.is_none());
        }
    }
}
