<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-animated-icons`

[![crates.io](https://img.shields.io/crates/v/nativeview-animated-icons.svg)](https://crates.io/crates/nativeview-animated-icons)
[![docs.rs](https://docs.rs/nativeview-animated-icons/badge.svg)](https://docs.rs/nativeview-animated-icons)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/animated-icons) · [API Reference](https://docs.rs/nativeview-animated-icons) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/animated-icons)

Deterministic `NVAP` v1 binary animated icon packs, compile-time zero-allocation
[`AnimatedIconDef`](https://docs.rs/nativeview-animated-icons/latest/nativeview_animated_icons/?search=AnimatedIconDef) / [`StaticAnimatedIconPack`](https://docs.rs/nativeview-animated-icons/latest/nativeview_animated_icons/?search=StaticAnimatedIconPack) handles, and a memory-pressure-aware
[`AnimatedIconRegistry`](https://docs.rs/nativeview-animated-icons/latest/nativeview_animated_icons/?search=AnimatedIconRegistry) built on [`nativeview_lottie`](https://docs.rs/nativeview-lottie/latest/nativeview_lottie/) (`nv.res.lottie` v2).

Pair this crate with `nativeview-animated-icons-macros` (`animated_icon!()` /
`animated_icon_pack!()`) for zero-runtime-JSON compile-time embedding, and `nativeview-ui`'s
`AnimatedIcon` component for SF-Symbols-inspired slot rendering modes, style variants,
stateful toggle triggers, RTL mirroring, and `prefers-reduced-motion` support.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
