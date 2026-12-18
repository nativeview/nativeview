<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-button-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-button-web.svg)](https://crates.io/crates/nativeview-button-web)
[![docs.rs](https://docs.rs/nativeview-button-web/badge.svg)](https://docs.rs/nativeview-button-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-button-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/button/web)

Web DOM & SSR [`WebTableSystem`](https://docs.rs/nativeview-button-web/latest/nativeview_button_web/?search=WebTableSystem) leaf adapters for `nativeview-button`:

- [`ButtonWebSystem`](https://docs.rs/nativeview-button-web/latest/nativeview_button_web/?search=ButtonWebSystem) (`nv.button`): renders `<button type="..." data-nv-button-variant="..."
  data-nv-button-size="...">` with `--nv-button-tint` inline custom property, `disabled` (only
  when disabled, never on loading so keyboard focus is preserved), `aria-disabled` / `aria-busy`,
  `SSR_INNER` (`data-nv-html-hash`) label text sync when no visual children exist, and
  `@layer nv-base` default variant styles (including Safari UA `appearance:none;margin:0;`) that
  user `TypedStyle` rules in `@layer nv-s` cleanly override. Variant colors resolve through
  `light-dark()` against the inherited CSS `color-scheme` (the surface's `ColorSchemeHint`, the
  same signal Skia reads as `is_dark_color_scheme`), and hover / press draw a `currentColor`
  state layer ([`BUTTON_STATES_CSS`](https://docs.rs/nativeview-button-web/latest/nativeview_button_web/?search=BUTTON_STATES_CSS)) so every variant has visible feedback in both schemes.
- [`PressableWebSystem`](https://docs.rs/nativeview-button-web/latest/nativeview_button_web/?search=PressableWebSystem) (`nv.pressable`): renders `<button type="..." data-nv-pressable="">`
  when compatible with `<button>` (deferring tag choice when an incompatible `AriaRole` or
  higher-priority plugin like `Link` owns the tag, and gating `type="..."` on `tag == "button"`),
  with zero-allocation `@layer nv-base` chrome reset that **never** overrides user `TypedStyle`.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
