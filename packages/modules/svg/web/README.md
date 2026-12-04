# `nativeview-svg-web`

Thin Web (`nativeview-backend-web`) leaf adapter rendering `nativeview-svg` `Svg` nodes as sanitized inline `<svg>` elements across SSR and WASM DOM.

## Role & API

- Exports `register_svg_web_system(registry: &mut WebTableRegistry)` implementing `WebTableSystem` for `Svg`.

## Invariants

- Leaf backend adapter only; `nativeview-backend-web` has zero dependency on `nativeview-svg`.
- Strips unsafe script/event-handler SVG payloads before emitting markup.

## Verification

```bash
cargo test -p nativeview-svg-web
```
