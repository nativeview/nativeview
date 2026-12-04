# `nativeview-svg-skia`

Thin Skia (`nativeview-backend-skia`) leaf adapter drawing `nativeview-svg` `Svg` nodes as native Skia paths.

## Role & API

- Exports `SvgSkiaSystem` implementing `SkiaTableSystem` for `Svg` (`paint`, `trim_memory`).
- Exports `record_svg_picture` and the byte-budgeted `SvgCache` (`SvgCacheKey { content_hash, tint }`): each SVG content + tint is recorded once into a resolution-independent `skia_safe::Picture` in viewBox space and shared by every node and size.
- `paint` draws the cached picture with the node's `xMidYMid meet` transform (mirrored for `mirror_directional` in RTL); the renderer records that into its per-node plugin picture ([INV:plugins-native-skia]).

## Invariants

- Leaf backend adapter only; `nativeview-backend-skia` carries zero SVG code.
- Draws only through the Skia API: no CPU rasterizer, no bitmap cache, no texture upload; zoom and HiDPI changes replay vectors.
- A cache hit verifies the canonical picture words, so a 64-bit `content_hash` collision never serves another picture.
- Handles empty and degenerate pictures (zero viewBox, non-finite coordinates) without drawing or panicking.

## Verification

```bash
cargo test -p nativeview-svg-skia
```
