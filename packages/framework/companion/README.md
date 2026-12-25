<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-companion`

[![crates.io](https://img.shields.io/crates/v/nativeview-companion.svg)](https://crates.io/crates/nativeview-companion)
[![docs.rs](https://docs.rs/nativeview-companion/badge.svg)](https://docs.rs/nativeview-companion)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-companion) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/companion)

Native View Companion Shell: canonical URI router, [`CompanionController`](https://docs.rs/nativeview-companion/latest/nativeview_companion/?search=CompanionController), binary
`nativeview-storage` recents & origin store, declarative `nativeview-view` + `nativeview-ui`
Launcher and host-isolated Dev Sheet apps, and the `nv_companion_*` C ABI.

**Rust-only crate:** `nativeview-companion` is the Rust state machine, `view!` UI, and
shell-specific C ABI for the Native View Companion Shell application; it does not ship
standalone Swift, Kotlin, Dart, C++, or TypeScript app SDKs. For embedding Native View
surfaces or calling multi-language modules, see
[Language SDKs](https://nativeview.org/docs/sdks) and
[Live Pairing](https://nativeview.org/docs/guides/live-pairing).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
