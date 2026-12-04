# `nativeview-web-html-web`

Thin Web (`nativeview-backend-web`) leaf adapter emitting semantic HTML5 tags and attributes for `nativeview-web-html` tables across SSR and live WASM DOM.

## Role & API

- Exports `register_web_html_systems(registry: &mut WebTableRegistry)` implementing `WebTableSystem` for all `nativeview-web-html` tables.

## Invariants

- Leaf backend adapter only; `nativeview-backend-web` stays free of HTML5-specific framework widgets when unused.
- Maintains exact SSR-to-WASM attribute parity for zero-mismatch hydration.

## Verification

```bash
cargo test -p nativeview-web-html-web
```
