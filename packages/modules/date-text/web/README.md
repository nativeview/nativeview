# `nativeview-date-text-web`

Thin Web (`nativeview-backend-web`) leaf adapter rendering `nativeview-date-text` `DateText` nodes as semantic
HTML `<time datetime="...">` elements across SSR and live `wasm32` DOM.

## Role & API

- Exports `DateTextWebSystem` implementing `WebTableSystem` for `DateText` (`nv.date_text`).
- Formats text via `DateTextRef::format_at` and emits valid ISO-8601 UTC `datetime` attributes.
- Supports `DateTextWebSystem::with_fixed_now(epoch_s)` for deterministic SSR and tests.

## Invariants

- Leaf backend adapter only; `nativeview-backend-web` has zero dependency on `nativeview-date-text`.
- Escapes fallback text cleanly before emitting SSR or live inner HTML.

## Verification

```bash
cargo test -p nativeview-date-text-web
```
