# `nativeview-web-html`

Pure-spec capability crate defining semantic HTML5 word tables (`HtmlTag`, `HtmlForm`, `HtmlDialog`, `HtmlPopover`, `HtmlDetails`, `HtmlDataAttrs`, `HtmlHeading`, `HtmlCode`, `HtmlTable`) used by `nativeview-ui` and `nativeview-docs`.

## Role & API

- Provides typed `#[derive(NvTable)]` tables for native HTML5 semantics (`<dialog>`, `<details>`, `<form>`, `popover`, `commandfor`, `data-*` attributes) without polluting core `nativeview-tables`.
- Web leaf adapter lives in `web/`.

## Invariants

- Pure specification crate with zero backend or platform dependencies.
- Zero `set_raw_prop` or stringly typed maps on the runtime hot path.

## Verification

```bash
cargo test -p nativeview-web-html
```
