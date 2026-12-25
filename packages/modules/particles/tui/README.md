<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-particles-tui`

[![crates.io](https://img.shields.io/crates/v/nativeview-particles-tui.svg)](https://crates.io/crates/nativeview-particles-tui)
[![docs.rs](https://docs.rs/nativeview-particles-tui/badge.svg)](https://docs.rs/nativeview-particles-tui)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-particles-tui) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/particles/tui)

TUI [`TuiTableSystem`](https://docs.rs/nativeview-particles-tui/latest/nativeview_particles_tui/?search=TuiTableSystem) leaf adapter for `nativeview-particles` (`nv.particles`).

Steps each emitter node's zero-allocation [`ParticlePool`](https://docs.rs/nativeview-particles-tui/latest/nativeview_particles_tui/?search=ParticlePool) and paints crisp Unicode / Braille
confetti and sparkle glyphs onto terminal cells while preserving underlying cell backgrounds,
returning to 0 Hz when all particles expire.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
