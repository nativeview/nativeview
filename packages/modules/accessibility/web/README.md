<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-accessibility-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-accessibility-web.svg)](https://crates.io/crates/nativeview-accessibility-web)
[![docs.rs](https://docs.rs/nativeview-accessibility-web/badge.svg)](https://docs.rs/nativeview-accessibility-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-accessibility-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/accessibility/web)

Web DOM & SSR [`WebTableSystem`](https://docs.rs/nativeview-accessibility-web/latest/nativeview_accessibility_web/?search=WebTableSystem) leaf adapter for `nv.table_semantics`
([`TableSemanticsWebSystem`](https://docs.rs/nativeview-accessibility-web/latest/nativeview_accessibility_web/?search=TableSemanticsWebSystem)).

Emits WAI-ARIA table/grid metadata (`aria-rowcount`, `aria-colcount`, `aria-rowindex`,
`aria-colindex`, `aria-rowspan`, `aria-colspan`, `aria-sort`) identically in SSR
(`write_ssr_attrs`) and live DOM (`commit_node`) with dirty-word gating and stack-formatted
integers (zero heap allocations on SSR).

## Registration

[`install_accessibility_web`](https://docs.rs/nativeview-accessibility-web/latest/nativeview_accessibility_web/?search=install_accessibility_web) registers the system on a `WebBackend`;
[`register_accessibility_web_tables`](https://docs.rs/nativeview-accessibility-web/latest/nativeview_accessibility_web/?search=register_accessibility_web_tables) does the same on a bare `WebTableRegistry`.

```rust
let mut web = nativeview_backend_web::WebBackend::new();
nativeview_accessibility_web::install_accessibility_web(&mut web);
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
