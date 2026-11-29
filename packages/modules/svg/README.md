# `nve-svg`

Pure-spec capability crate for vector pictures: the `Svg` (`nve.svg`) node table and the
content-hashed `SvgPicture` resource (`nve.res.svg_picture`, a flat-op stream every native host
draws with its platform path API).

## Role & API

- `Svg { picture: Res<SvgPicture>, tint: Option<Rgba>, mirror_directional: bool }`. A tint recolors
  every fill and stroke the picture has and never adds one: bind a theme color for
  `currentColor`-style icons.
- `SvgPicture::from_markup(&str)` parses static icon markup (`<svg viewBox>`, `<g>`, `<path>`,
  `<rect>`, `<circle>`, `<ellipse>`, `<line>`, `<polyline>`, `<polygon>`, inherited
  `fill`/`stroke`/`stroke-width`/`fill-rule`/`*-opacity`/`color`/`transform`/`style`). Anything
  that would render differently than written (gradients, `opacity`, dashes, clips, masks, text,
  `<use>`, non-round caps/joins, non-`meet` aspect ratios) is an `SvgMarkupError`, never a silent
  approximation.
- `SvgPicture::new(view_box, shapes)` / `VectorShape::{filled, stroked}` / `parse_svg_path_data`
  build pictures in code. Path data covers every SVG command; arcs become cubic Béziers.
- Pictures render `xMidYMid meet` into the node box; strokes use round caps and joins.
- Leaf backend adapters live in `web/` (inline `<svg>`) and `skia/`; native hosts read the
  generated picture readers (`[INV:svg-native-every-host]`).

## Invariants

- Pure specification crate with zero backend or platform dependencies.
- Optional capability module never imported by core crates or backends.

## Verification

```bash
cargo test -p nve-svg
```
