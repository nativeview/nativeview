<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-primitives`

[![crates.io](https://img.shields.io/crates/v/nativeview-primitives.svg)](https://crates.io/crates/nativeview-primitives)
[![docs.rs](https://docs.rs/nativeview-primitives/badge.svg)](https://docs.rs/nativeview-primitives)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-primitives) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/primitives)

Unstyled, accessible, compound Radix/Base-UI-style headless UI primitives
(`nativeview-primitives`).

Every primitive owns ARIA roles/relations, keyboard navigation, focus management, overlay
close-request routing, `data-slot` attributes, and native semantic tables (`nv.pressable`,
`Overlay`) with **zero visual opinions**.

Both `nativeview-ui` (styled `recipe!`-driven design system) and `nv add` copy-in components
compose directly over `nativeview-primitives`.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
