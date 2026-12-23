<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-svg-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-svg-web.svg)](https://crates.io/crates/nativeview-svg-web)
[![docs.rs](https://docs.rs/nativeview-svg-web/badge.svg)](https://docs.rs/nativeview-svg-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-svg-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/svg/web)

Web DOM & SSR adapter for `nativeview-svg` (`WebTableSystem`).

[`SvgWebSystem`](https://docs.rs/nativeview-svg-web/latest/nativeview_svg_web/?search=SvgWebSystem) renders `nv.svg` nodes as inline `<svg>` elements in SSR and the live `wasm32`
DOM. The markup is generated from the node's validated `SvgPicture` vector data rather than copied
from the source file, `<defs>` IDs include the surface scope and node to distinguish `url(#...)`,
`tint` maps to `currentColor` through `--nv-svg-tint`, and directional icons carry
`data-nv-mirror="directional"` so they flip in right-to-left layouts.

## Registration

```rust
let mut web = nativeview_backend_web::WebBackend::new();
web.table_registry_mut().register(nativeview_svg_web::SvgWebSystem);
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
