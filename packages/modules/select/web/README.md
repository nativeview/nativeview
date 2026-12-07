# `nativeview-select-web`

Web DOM & SSR `WebTableSystem` leaf for `nativeview-select` (`nv.select`).

## Behavior

- Standalone `nv.select` nodes (`!has_visual_children`) render native `<select>` elements with `<option>` children for both SSR and live DOM commits, emitting a hidden disabled placeholder `<option value="" disabled hidden selected>` whenever `selected_index < 0` or out of bounds.
- Styles live in `@layer nv-base` (`.nv-select`, `.nv-select-dis`, and hashed `.nv-slc-*` tint rules), strictly below caller `TypedStyle` (`@layer nv-s`) and preserving Compact hydration inference.
- On `wasm32`, syncs `HtmlSelectElement` `.selectedIndex` and `.disabled` IDL properties and attaches a lazy root `change` listener forwarding selected option indices into `SelectEvent::Change` with controlled snapback whenever Rust rejects/clamps the change or has no listener.
- Composite nodes owning visual children keep their default container tag (`<div>`) and children untouched while syncing ARIA and `data-nv-select*` attributes.
