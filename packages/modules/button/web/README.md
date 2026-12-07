<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-button-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-button-web.svg)](https://crates.io/crates/nativeview-button-web)
[![docs.rs](https://docs.rs/nativeview-button-web/badge.svg)](https://docs.rs/nativeview-button-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-button-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/button/web)

Web DOM & SSR [`WebTableSystem`](https://docs.rs/nativeview-button-web/latest/nativeview_button_web/?search=WebTableSystem) leaf adapters for `nativeview-button`:

- [`ButtonWebSystem`](https://docs.rs/nativeview-button-web/latest/nativeview_button_web/?search=ButtonWebSystem) (`nv.button`): renders `<button type="..." data-nv-button-variant="..."
  data-nv-button-size="...">` with `--nv-button-tint` inline custom property, `disabled` /
  `aria-busy`, label text sync when no visual children exist, and `@layer nv-base` default
  variant styles that user `TypedStyle` rules in `@layer nv-s` cleanly override.
- [`PressableWebSystem`](https://docs.rs/nativeview-button-web/latest/nativeview_button_web/?search=PressableWebSystem) (`nv.pressable`): renders `<button type="..." data-nv-pressable="">`
  with `disabled` / `aria-busy` and a `@layer nv-base` chrome reset (`appearance:none;
  background:transparent;border:0;padding:0;margin:0;font:inherit;color:inherit;text-align:inherit;`)
  that **never** overrides user `TypedStyle` rules.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
