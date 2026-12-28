<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-app-lifecycle`

[![crates.io](https://img.shields.io/crates/v/nativeview-app-lifecycle.svg)](https://crates.io/crates/nativeview-app-lifecycle)
[![docs.rs](https://docs.rs/nativeview-app-lifecycle/badge.svg)](https://docs.rs/nativeview-app-lifecycle)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/app-lifecycle) · [API Reference](https://docs.rs/nativeview-app-lifecycle) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/app-lifecycle)

Process-level app lifecycle hooks: reactive foreground/background visibility, `pagehide` /
`pageshow` bfcache transitions, RAII `beforeunload` unsaved-work guards, and OS background task
scheduling (`BGTaskScheduler` on Apple, `WorkManager` on Android).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
