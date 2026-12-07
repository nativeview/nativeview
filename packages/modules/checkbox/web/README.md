# `nativeview-checkbox-web`

Web DOM & SSR `WebTableSystem` leaf for `nativeview-checkbox` (`nv.checkbox`).

## Behavior

- Standalone `nv.checkbox` nodes (`!has_visual_children`) render `<input type="checkbox">` with `checked`, `disabled`, `aria-checked="true|false|mixed"`, fallback `aria-label`, and `data-nv-checkbox-state`.
- On `wasm32`, syncs `HtmlInputElement` `.checked`, `.indeterminate`, and `.disabled` IDL properties and prevents default checkbox mutation on click so Rust remains the single writer of state.
- Emits `@layer nv-base` rules (`nv-checkbox`, `nv-checkbox-dis`, and hashed `nv-cb-*` tint rules) strictly below user `TypedStyle` (`@layer nv-s`) so dark/light SSR polarities diff cleanly.
- Composite checkboxes with visual children keep their existing tag and children untouched while syncing ARIA and `data-nv-checkbox-*` attributes.

## Registration

```rust
use nativeview_backend_web::WebBackend;

let mut web = WebBackend::new();
nativeview_checkbox_web::register(web.table_registry_mut());
```
