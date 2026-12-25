<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-particles-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-particles-web.svg)](https://crates.io/crates/nativeview-particles-web)
[![docs.rs](https://docs.rs/nativeview-particles-web/badge.svg)](https://docs.rs/nativeview-particles-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-particles-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/particles/web)

Web DOM & Canvas2D [`WebTableSystem`](https://docs.rs/nativeview-particles-web/latest/nativeview_particles_web/?search=WebTableSystem) adapter for `nativeview-particles` (`nv.particles`).

Attaches a non-interactive `<canvas data-nv-decoration>` overlay (`pointer-events: none;
position: absolute; inset: 0; width: 100%; height: 100%`) driven by `requestAnimationFrame`
**only** while particles are active or streaming (**0 Hz at rest**), supporting DPR scaling,
3D confetti tumble, stars/sparkles/circles/rings, and `prefers-reduced-motion`.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
