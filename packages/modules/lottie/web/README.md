<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-lottie-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-lottie-web.svg)](https://crates.io/crates/nativeview-lottie-web)
[![docs.rs](https://docs.rs/nativeview-lottie-web/badge.svg)](https://docs.rs/nativeview-lottie-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-lottie-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/lottie/web)

Web DOM & Canvas2D [`WebTableSystem`](https://docs.rs/nativeview-lottie-web/latest/nativeview_lottie_web/?search=WebTableSystem) adapter for `nativeview-lottie` (`nv.lottie`).

Attaches a DPR-scaled `<canvas data-nv-decoration>` driven by `requestAnimationFrame` **only**
while at least one Lottie node is actively playing (**0 Hz at rest** when paused, scrubbed,
completed, or under `prefers-reduced-motion`), supports Lottie 2.0 property slots, inherited
text color, RTL mirroring, gradients, dashed strokes, and track mattes, and dispatches
[`LottieEvent::Complete`](https://docs.rs/nativeview-lottie-web/latest/nativeview_lottie_web/?search=LottieEvent%3A%3AComplete) back into the Web runtime's event queue.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
