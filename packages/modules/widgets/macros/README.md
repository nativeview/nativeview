<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-widgets-macros`

[![crates.io](https://img.shields.io/crates/v/nativeview-widgets-macros.svg)](https://crates.io/crates/nativeview-widgets-macros)
[![docs.rs](https://docs.rs/nativeview-widgets-macros/badge.svg)](https://docs.rs/nativeview-widgets-macros)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-widgets-macros) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/widgets/macros)

Procedural macros (`#[widget_action]`, `#[widget_rpc]`) for `nativeview-widgets`.

Both macros generate pure compile-time descriptors (zero `inventory`/`linkme`/`ctor`
static-init registration), deterministic `ACTION_ID` + `SCHEMA_HASH` constants via
`nativeview_hash::xxh64`, canonical `NvEncode`/`NvDecode` argument encoding, and `#[toggle_value]`
parameter splicing for interactive `Switch` / toggle controls.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
