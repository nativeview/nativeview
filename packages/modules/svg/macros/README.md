# `nve-svg-macros`

Compile-time SVG icon baking for `nve.svg`.

## Role & API

- `svg_picture!("assets/icons/house.svg")` reads the file (relative to the calling crate's
  `Cargo.toml`), parses it with `SvgPicture::from_markup` while the app compiles, and expands to
  an `nve_svg::SvgPicture` decoded from the embedded canonical flat words.
- Markup outside the static icon subset is a compile error naming the file and the reason;
  editing the file rebuilds the caller (`include_bytes!` dependency).
- The calling crate depends on `nve-svg` (the expansion names `::nve_svg`); keep the result in a
  `LazyLock`, since every evaluation decodes the words.

## Invariants

- Host-only proc-macro: the `roxmltree` markup parser (`nve-svg/markup`) never reaches the
  caller's target build, so web bundles carry only the encoded pictures.
- The baked picture equals the runtime parse of the same file (`tests/svg_picture.rs`).

## Verification

```bash
cargo test -p nve-svg-macros
```
