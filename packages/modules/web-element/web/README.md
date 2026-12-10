# `nativeview-web-element-web`

Thin Web (`nativeview-backend-web`) leaf adapter rendering `nativeview-web-element` custom HTML tags and attributes across SSR and WASM DOM.

## Role & API

- Exports `WebElementWebSystem`, a `WebTableSystem` plugin for `WebElement` registered via `registry.register(WebElementWebSystem)`.

## Invariants

- Leaf backend adapter only; `nativeview-backend-web` has zero dependency on `nativeview-web-element`.
- Rejects raw `<script>`/event-handler attribute injection on both SSR and WASM paths.

## Verification

```bash
cargo test -p nativeview-web-element-web
```
