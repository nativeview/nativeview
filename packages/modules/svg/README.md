# `nativeview-svg`

Pure-spec capability crate for vector pictures: the `Svg` (`nv.svg`) node table and the
content-hashed `SvgPicture` resource (`nv.res.svg_picture`, a flat-op stream every native host
draws with its platform path API).

## Role & API

- `Svg { picture: Res<SvgPicture>, tint: Option<Rgba>, mirror_directional: bool }`. The tint is the
  CSS `color` of the picture: it reaches only `currentColor` paints (`Paint::CurrentColor`, keeping
  their `fill-opacity` / `stroke-opacity`); fixed colors (`Paint::Color`) never change, and a tint
  never adds a paint. Untinted, `currentColor` is opaque black (CSS's initial `color`). Bind a
  theme color here.
- Wire: `PaintPath.flags` carries `PAINT_FILL_CURRENT_COLOR` / `PAINT_STROKE_CURRENT_COLOR`; such a
  paint's word is its untinted color (`rgb == 0`, `a` = opacity), so an untinted host draws every
  word as is and a tint paints `tint.rgb` at `(tint.a * a + 127) / 255` (`Paint::resolve`,
  mirrored bit-exactly by every host driver and checked by the shared fixture).
- `nativeview_svg_macros::svg_picture!("assets/icon.svg")` (`macros/`) parses an SVG file at compile time
  and embeds only its flat words: apps never link the XML parser.
- `SvgPicture::from_markup(&str)` (feature `markup`, for markup that only exists at run time)
  parses static icon markup (`<svg viewBox>`, `<g>`, `<path>`,
  `<rect>`, `<circle>`, `<ellipse>`, `<line>`, `<polyline>`, `<polygon>`, inherited
  `fill`/`stroke`/`stroke-width`/`fill-rule`/`*-opacity`/`color`/`transform`/`style`). Anything
  that would render differently than written (gradients, `opacity`, dashes, clips, masks, text,
  `<use>`, non-round caps/joins, non-`meet` aspect ratios) is an `SvgMarkupError`, never a silent
  approximation. A `currentColor` paint stays tintable unless the element itself or one of its
  ancestors sets `color` (the nearest `color` wins, as in CSS; `inherit` keeps the parent's).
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
cargo test -p nativeview-svg -p nativeview-svg-macros -p nativeview-svg-skia -p nativeview-svg-web
```
