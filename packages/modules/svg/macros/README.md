# `nativeview-svg-macros`

Compile-time SVG lowering and baking for `nv.svg`.

## Role & API

- `svg_picture!("assets/illustrations/card.svg")` reads the file (relative to the calling crate's
  `Cargo.toml`) at compile time, lowers it to canonical flat `SvgPicture` words, and expands to a
  `const`-evaluable `nativeview_svg::SvgPicture` borrowing static words directly (zero runtime
  decode, zero rehash, zero heap allocation).
- Local UTF-8 files can be up to 8 MiB. The macro ignores the standard SVG 1.1 public doctype
  without loading a DTD or external resources. It preserves the authored `viewBox` origin
  and `currentColor` paints. The runtime markup parser keeps its 1 MiB limit.
- Uses the same SVG grammar for all file sizes with the picture's geometry limits.
  Host-only `usvg` handles CSS `<style>` rules, `<symbol>`/`<use>`, gradient inheritance (`xlink:href`,
  `objectBoundingBox`, `gradientTransform`), `<clipPath>`, and Figma `<filter>` drop-shadow/blur
  chains.
- Markup outside the supported vector subset (`<text>`, `<image>`, `<mask>`, `<pattern>`,
  non-normal blend modes, unsupported filter primitives) is a compile error naming the file and
  the reason; editing the file rebuilds the caller (`include_bytes!` dependency).
- Default centered artwork keeps its authored view box. With a custom root
  `preserveAspectRatio`, the picture uses the already fitted viewport so the
  renderer applies the requested alignment only once.
- CSS paint declarations support `currentColor` in inline styles and embedded
  stylesheets. Mixed-case keywords and XML character references work as well.
- The calling crate depends on `nativeview-svg` (the expansion names `::nativeview_svg`).

## Invariants

- Host-only proc-macro: neither `roxmltree` nor `usvg` reaches the caller's target build or WASM
  bundle; app binaries carry only the canonical flat picture words.
- Simple icon files match `SvgPicture::from_markup` bit-for-bit (`tests/picture.rs`), and Figma
  illustrations round-trip through `SvgPicture::validate` and inline `<svg>` emission with zero
  steady-state allocations (`tests/figma_illustrations.rs`).

## Verification

```bash
cargo test -p nativeview-svg-macros
```
