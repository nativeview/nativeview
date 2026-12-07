# `nativeview-date-picker-web`

Web DOM & SSR `WebTableSystem` leaf for `nativeview-date-picker` (`nv.date_picker`).

## Behavior

- Standalone `nv.date_picker` nodes (`!has_visual_children`) render native `<input type="date">` elements with ISO-8601 `value`, `min`, and `max` attributes (omitted when unset `0`), `disabled`, fallback `aria-label`, and `data-nv-date-picker*` attributes.
- Styles live in `@layer nv-base` (`.nv-date-picker`, `.nv-date-picker-dis`, and hashed `.nv-dp-*` tint rules), strictly below caller `TypedStyle` (`@layer nv-s`) and preserving Compact hydration inference.
- On `wasm32`, syncs `HtmlInputElement` `.value` and `.disabled` IDL properties and attaches a lazy root `change` listener forwarding clamped dates into `DatePickerEvent::Change` with controlled snapback whenever Rust rejects/clamps the date or has no listener.
- Composite nodes owning visual children keep their default container tag (`<div>`) and children untouched while syncing ARIA and `data-nv-date-picker*` attributes.
