<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-svg-macros`

[![crates.io](https://img.shields.io/crates/v/nativeview-svg-macros.svg)](https://crates.io/crates/nativeview-svg-macros)
[![docs.rs](https://docs.rs/nativeview-svg-macros/badge.svg)](https://docs.rs/nativeview-svg-macros)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-svg-macros) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/svg/macros)

Compile-time SVG baking for `nv.svg`: [`svg_picture!`](https://docs.rs/nativeview-svg-macros/latest/nativeview_svg_macros/?search=svg_picture) lowers an SVG file at compile time
(using the shared markup parser with build-time limits and host-only `usvg` lowering as a
fallback for CSS `<style>`, `<symbol>`, complex `<use>`, gradient inheritance, and Figma
drop-shadow/blur filter graphs) into canonical flat picture words, so app binaries and web
bundles never link an XML parser or `usvg`.

## Usage

`svg_picture!("assets/illustrations/card.svg")` reads the file (relative to the calling crate's
`Cargo.toml`) at compile time and expands to a `const`-evaluable `nativeview_svg::SvgPicture`
that borrows static words directly: no runtime decoding, rehashing, or heap allocation. The
calling crate must depend on `nativeview-svg` (the expansion names `::nativeview_svg`).

```rust
use nativeview_svg::SvgPicture;
use nativeview_svg_macros::svg_picture;

const MIXED: SvgPicture = svg_picture!("tests/mixed.svg");
assert!(MIXED.shape_count() > 0);
```

- Local UTF-8 files can be up to 8 MiB (the runtime markup parser keeps its 1 MiB limit). The
  standard SVG 1.1 public doctype is ignored without loading a DTD or external resources.
- The authored `viewBox` origin and `currentColor` paints are preserved; CSS paint declarations
  accept `currentColor` in inline styles and embedded stylesheets, mixed-case keywords, and XML
  character references.
- Default centered artwork keeps its authored view box. With a custom root
  `preserveAspectRatio`, the picture uses the already fitted viewport so the renderer applies the
  requested alignment only once.
- `usvg` (host only) handles CSS `<style>` rules, `<symbol>`/`<use>`, gradient inheritance
  (`xlink:href`, `objectBoundingBox`, `gradientTransform`), `<clipPath>`, and Figma `<filter>`
  drop-shadow/blur chains.
- `<text>` becomes outlines of the fonts that `[[web.fonts]]` declares in the `nativeview.toml` next
  to the calling crate's `Cargo.toml` (TTF, OTF, WOFF or WOFF2, also variable), so it looks the same
  on every platform. The fonts of the build machine are never used: a family or a character that no
  declared font has is a compile error. The text itself is not in the picture, so describe it where
  the picture is shown.
- Markup outside the supported vector subset (`<image>`, `<mask>`, `<pattern>`, non-normal blend
  modes, unsupported filter primitives) is a compile error naming the file and the reason.
- Editing the file, or the fonts of a picture with text, rebuilds the calling crate.
- Neither `roxmltree` nor `usvg` reaches the caller's target build or WASM bundle; app binaries
  carry only the flat picture words.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
