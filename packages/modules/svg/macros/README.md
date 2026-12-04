# `nativeview-svg-macros`

Compile-time SVG icon baking for `nv.svg`.

## Role & API

- `svg_picture!("assets/icons/house.svg")` reads the file (relative to the calling crate's
  `Cargo.toml`), parses it with `SvgPicture::from_markup` while the app compiles, and expands to
  an `nativeview_svg::SvgPicture` decoded from the embedded canonical flat words.
- Markup outside the static icon subset is a compile error naming the file and the reason;
  editing the file rebuilds the caller (`include_bytes!` dependency).
- The calling crate depends on `nativeview-svg` (the expansion names `::nativeview_svg`); keep the result in a
  `LazyLock`, since every evaluation decodes the words.

## Invariants

- Host-only proc-macro: the `roxmltree` markup parser (`nativeview-svg/markup`) never reaches the
  caller's target build, so web bundles carry only the encoded pictures.
- The baked picture equals the runtime parse of the same file (`tests/svg_picture.rs`).

## Verification

```bash
cargo test -p nativeview-svg-macros
```
