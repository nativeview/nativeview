<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-glass-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-glass-web.svg)](https://crates.io/crates/nativeview-glass-web)
[![docs.rs](https://docs.rs/nativeview-glass-web/badge.svg)](https://docs.rs/nativeview-glass-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-glass-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/glass/web)

Web DOM & SSR adapter for `nativeview-glass` (`WebTableSystem`).

- **Chromium (live DOM)**: attaches an invisible `<svg data-nv-decoration>` `<filter>` carrying
  an optical lens normal map (`feImage` + `feDisplacementMap`) computed from core
  [`nativeview_glass::sdf::encode_lens_displacement_png`](https://docs.rs/nativeview-glass/latest/nativeview_glass/?search=sdf%3A%3Aencode_lens_displacement_png), combined with `backdrop-filter:
  blur(...) url(#nv-glass-...) saturate(...) brightness(...)`, luminous tint wash, and dual
  opposing specular rim highlights.
- **Safari, Firefox, & SSR**: emits crisp `backdrop-filter: blur(...) saturate(...)
  brightness(...)` + `-webkit-backdrop-filter` + translucent tint + dual specular rim
  highlights without `url(#...)` so non-Chromium engines never drop backdrop blur.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
