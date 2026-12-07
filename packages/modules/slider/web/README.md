# `nativeview-slider-web`

Web DOM & SSR `WebTableSystem` leaf for `nativeview-slider` (`nv.slider`).

## Behavior

- Standalone `nv.slider` nodes (`!has_visual_children`) render `<input type="range">` with `min`, `max`, `step` (`"any"` when `step <= 0.0`), `value`, `disabled`, `aria-orientation="vertical"` when vertical, fallback `aria-label`, and `data-nv-slider=""`.
- On `wasm32`, syncs `HtmlInputElement` `.value` and `.disabled` IDL properties and attaches lazy root `input` / `change` listeners forwarding values into `SliderEvent::Change` and `SliderEvent::Commit`.
- Emits `@layer nv-base` rules (`nv-slider`, `nv-slider-v`, `nv-slider-dis`, and hashed `nv-sl-*` tint rules) strictly below user `TypedStyle` (`@layer nv-s`) so dark/light SSR polarities diff cleanly.
- Composite sliders with visual children keep their existing tag and children untouched while syncing ARIA and `data-nv-slider*` attributes.

## Registration

```rust
use nativeview_backend_web::WebBackend;

let mut web = WebBackend::new();
nativeview_slider_web::register(web.table_registry_mut());
```
